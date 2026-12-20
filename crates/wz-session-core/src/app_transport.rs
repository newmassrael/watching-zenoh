// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A transport the program supplies, as every engine reads it: the program's calls
//! ([`AppPort`]), the table of its links ([`AppLinkTable`]) behind the platform's lock
//! ([`wz_platform::sync::Lock`]), and the calls the program makes into it.
//!
//! The object is the same whichever engine runs the session, so a C ABI makes one, hands its
//! program a handle to it, and gives it to the engine the build has: the tokio engine's links
//! (`wz_runtime_tokio::app_link`) and the cooperative engine's (`wz_runtime_coop::app_link`) both
//! read it here.
//!
//! # Locks and calls
//!
//! The table's lock is held for one table method at a time and for nothing else: no call into the
//! program (`open`, `send`, `close`, `drained`) and no wake is made while it is held. A program
//! call that comes back into the transport (a `close` that reports the link closed, a `send` that
//! hands bytes to another link) therefore finds the lock free. A call of the program's never waits
//! on the session: it copies its bytes into the table, collects what the host must do, and does it
//! after the lock is let go. The lock is the platform's, a host's mutex or an image's critical
//! section, which every ABI's build picks by its features, so a crossing is a take of that lock
//! and the table's method, with no call through a table of methods between.
//!
//! # The drive thread
//!
//! A program whose stack must be called from one thread it owns opens its sessions driven by the
//! application, and the transport is then bound to that thread ([`AppTransport::bind_drive`]):
//! every call into the program is made on it. A call that would reach the program from another
//! thread is not made there. A send answers that the program took nothing, so the link holds the
//! bytes (the cooperative link's remainder); a close and a drained stay due in the table, which
//! [`AppTransport::settle`] performs on the drive thread at the next step; an open is refused. The
//! binding needs the ABI's reader of the calling thread ([`AppTransport::with_thread_reader`]), so
//! a transport made without one is never bound and calls the program from any thread, as before.

use alloc::boxed::Box;
// The links of a session share the transport, and `Arc` needs atomic pointers.
#[cfg(target_has_atomic = "ptr")]
use alloc::sync::Arc;

use core::sync::atomic::{AtomicBool, Ordering};
use core::task::Waker;

use wz_platform::sync::Lock;

pub use crate::app_link_table::DriveRefused;
use crate::app_link_table::{
    AppLinkKind, AppLinkTable, DatagramFacts, DatagramMeta, Due, Effects, InboundRefusal, Lender,
    LinkHandle, LinkInterest, ProgramEvent, ProgramOpen, ProgramSend, SendGate, SendStep,
};
#[cfg(target_has_atomic = "ptr")]
use crate::app_link_table::{KeptQueues, LentQueues};
use crate::limit_binding::Quota;
#[cfg(target_has_atomic = "ptr")]
use crate::limits::SessionLimits;

/// The program's side of a transport: what the session calls. Each call is made with no lock of
/// the transport held, from a thread of the session's: the drive thread alone while the transport
/// is bound to one.
pub trait AppPort: Send + Sync {
    /// Open `link`, a link of `kind`, for `locator`, which is at most the
    /// [`AppLinkKind::longest_locator`] of `kind` bytes ([`AppTransport::begin_open`]).
    fn open(&self, link: LinkHandle, kind: AppLinkKind, locator: &str) -> ProgramOpen;
    /// Send `bytes` on `link`.
    fn send(&self, link: LinkHandle, bytes: &[u8]) -> ProgramSend;
    /// Close `link`. The program reports nothing more of it after this returns.
    fn close(&self, link: LinkHandle);
    /// `link`, which refused the program's bytes for being full, has been read down: the program
    /// may hand bytes in again. A program that does not listen for it retries on its own.
    fn drained(&self, link: LinkHandle) {
        let _ = link;
    }
}

/// A run of a link's remainder lent by [`AppTransport::offer_remainder`], given back when it is
/// dropped, so a writer that unwinds out of its offer still gives it back.
struct LentRemainder<'t> {
    transport: &'t AppTransport,
    link: LinkHandle,
    taken: usize,
}

impl Drop for LentRemainder<'_> {
    fn drop(&mut self) {
        let effects = self
            .transport
            .with(|table| table.give_back_remainder(self.link, self.taken));
        self.transport.perform(effects);
    }
}

/// The mark of a call into the program under way ([`AppTransport::call`]), put back as it was when
/// dropped, so a call that unwinds leaves no mark.
struct CallMark<'t> {
    transport: &'t AppTransport,
    /// The mark to put back; `None` once the call's answer put it back under the same hold.
    before: Option<usize>,
}

impl Drop for CallMark<'_> {
    fn drop(&mut self) {
        if let Some(before) = self.before {
            self.transport.with(|table| table.leave_call(before));
        }
    }
}

/// What one offer of bytes to the program came to ([`AppTransport::send_once`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Sent {
    /// The program took this many bytes.
    Took(usize),
    /// It took none now: it would block, the link is not up yet, or another call is out on it.
    NotNow,
    /// The calling thread may not call the program of a transport bound to another thread.
    NotHere,
    /// The link is closing or closed.
    Closed,
    /// The program's send failed; the link is closed.
    Failed,
}

/// What an offer of a link's held bytes came to ([`AppTransport::offer_remainder`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Offered {
    /// The front run was offered: how many of its bytes the program took, and its length.
    Run { taken: usize, len: usize },
    /// Another writer is offering the link's bytes now, so they are still held.
    Lent,
    /// The link holds nothing for the program.
    Empty,
}

/// A transport the program supplies: its port and the table of its links.
pub struct AppTransport {
    table: Lock<AppLinkTable>,
    port: Box<dyn AppPort>,
    /// The ABI's word for the calling thread, never 0, which names the drive thread; `None` for a
    /// transport that is never bound.
    thread: Option<fn() -> usize>,
    /// Whether the table owes the program a close or a drained ([`AppLinkTable::owes_calls`]),
    /// written in [`Self::with`] alone, under the lock, as the hold that changed it ends: what
    /// [`Self::settle`] reads without the lock, so a step that owes nothing takes none. A settle
    /// that reads it just before a hold sets it leaves the call to the next settle, as one made
    /// just before that hold would.
    calls_owed: AtomicBool,
}

impl AppTransport {
    /// A transport over `port`, whose links are `table`'s, held under the platform's lock.
    pub fn new(table: AppLinkTable, port: Box<dyn AppPort>) -> Self {
        Self {
            table: Lock::new(table),
            port,
            thread: None,
            calls_owed: AtomicBool::new(false),
        }
    }

    /// The transport, able to be bound to a drive thread, which `thread` names: the ABI's word
    /// for the calling thread, never 0, that no other thread has while this one runs.
    pub fn with_thread_reader(mut self, thread: fn() -> usize) -> Self {
        self.thread = Some(thread);
        self
    }

    /// The word of the calling thread, 0 for a transport given no reader.
    pub fn caller(&self) -> usize {
        self.thread.map_or(0, |thread| thread())
    }

    /// Bind the transport to the calling thread for one more session driven by the application:
    /// the word it is bound by, which the session hands back to [`Self::release_drive`].
    /// Refused for a transport given no reader, and while another thread holds the binding.
    pub fn bind_drive(&self) -> Result<usize, DriveRefused> {
        let word = self.caller();
        self.with(|table| table.bind_drive(word)).map(|()| word)
    }

    /// One session bound by `word` lets its binding go. Once the last has, the calls the other
    /// threads left due are performed on this one, any thread now being allowed to make them.
    pub fn release_drive(&self, word: usize) {
        self.with(|table| table.release_drive(word));
        self.settle();
    }

    /// Make `f`'s call into the program. On a transport that can be bound the call is marked as
    /// under way for its length ([`Self::in_program_call`]), the mark put back however `f` ends.
    pub fn call<R>(&self, f: impl FnOnce(&dyn AppPort) -> R) -> R {
        if self.thread.is_none() {
            return f(self.port.as_ref());
        }
        let word = self.caller();
        let _mark = CallMark {
            transport: self,
            before: Some(self.with(|table| table.enter_call(word))),
        };
        f(self.port.as_ref())
    }

    /// Whether the calling thread is inside a call into the program of a bound transport: a
    /// call back into the session from there would re-enter what made the call.
    pub fn in_program_call(&self) -> bool {
        if self.thread.is_none() {
            return false;
        }
        let word = self.caller();
        self.with(|table| table.in_call(word))
    }

    /// Whether a wait for a program event must be a look of no time: on a bound transport the
    /// program may hand its events in on the drive thread alone, after the call that would wait.
    pub fn waits_are_looks(&self) -> bool {
        self.thread.is_some() && self.with(|table| table.is_bound())
    }

    /// Count a datagram send not made because the calling thread may not call the program.
    pub fn count_send_not_made(&self) {
        self.with(AppLinkTable::count_send_not_made);
    }

    /// The datagram sends not made since the last take.
    pub fn take_sends_not_made(&self) -> u32 {
        self.with(AppLinkTable::take_sends_not_made)
    }

    /// What the program hands with every group datagram of this transport
    /// ([`AppLinkTable::state_datagram_facts`]).
    pub fn datagram_facts(&self) -> DatagramFacts {
        self.with(|table| table.datagram_facts())
    }

    /// The group datagrams handed with a destination no open group link kept, dropped since the
    /// last take ([`AppLinkTable::take_datagrams_for_no_link`]).
    pub fn take_datagrams_for_no_link(&self) -> u32 {
        self.with(AppLinkTable::take_datagrams_for_no_link)
    }

    /// Whether the calling thread may call the program now: any thread for a transport that is
    /// not bound, else the drive thread alone.
    pub fn may_call(&self) -> bool {
        if self.thread.is_none() {
            return true;
        }
        let word = self.caller();
        self.with(|table| table.may_call(word))
    }

    /// Perform, on a thread that may call the program, the closes and drained that a thread that
    /// may not left due ([`Self::perform`]). The drive thread settles at each step; on any other
    /// thread, and on a transport that is never bound, this does nothing.
    pub fn settle(&self) {
        if self.thread.is_none() || !self.calls_owed.load(Ordering::Relaxed) {
            return;
        }
        let word = self.caller();
        if self.with(|table| table.may_call(word) && table.owes_calls()) {
            self.perform_due(word);
        }
    }

    /// Run `f` on the table with the lock held, and hand back what it returns, which is released
    /// after the lock is.
    pub fn with<R>(&self, f: impl FnOnce(&mut AppLinkTable) -> R) -> R {
        self.table.with(|table| {
            let answer = f(table);
            // Relaxed: a settle that reads it set takes the lock, which orders the table for it.
            self.calls_owed.store(table.owes_calls(), Ordering::Relaxed);
            answer
        })
    }

    /// The program's calls, unmarked: a call made through [`Self::call`] is marked as under way.
    pub fn port(&self) -> &dyn AppPort {
        self.port.as_ref()
    }

    /// Do what a table method asked for, with the lock let go: the program's close of each link
    /// due, the drained links told to the program, then the wakes, each taken from the table in
    /// turn ([`AppLinkTable::next_due`]), so nothing is collected to do it. What a close's report
    /// makes due is done in the same turn.
    ///
    /// On a thread that may not call the program ([`Self::may_call`]) only the wakes are
    /// performed: the closes and drained stay due for the drive thread ([`Self::settle`]).
    pub fn perform(&self, effects: Effects) {
        if effects.is_empty() {
            return;
        }
        self.perform_due(self.caller());
    }

    /// [`Self::perform`] for the thread whose word is `word`.
    fn perform_due(&self, word: usize) {
        while let Some(due) = self.with(|table| {
            let calls = table.may_call(word);
            table.next_due_where(calls)
        }) {
            match due {
                Due::Close(link) => {
                    self.call(|port| port.close(link));
                    // What the report makes due is the table's, and this loop takes it.
                    let _ = self.with(|table| table.close_done(link));
                }
                Due::Drained(link) => {
                    self.call(|port| port.drained(link));
                    let _ = self.with(|table| table.drained_done(link));
                }
                Due::Wake(waker) => waker.wake(),
            }
        }
    }

    /// Whether what `interest` asks of `link` is there now, under the table's lock alone and never
    /// the session's: [`AppLinkTable::wait_link`], whose waker is woken by the call of the program's
    /// that brings it, outside the lock ([`Self::perform`]). A stale `link` answers `true` at once.
    pub fn wait_link(&self, link: LinkHandle, interest: LinkInterest, waker: &Waker) -> bool {
        self.with(|table| table.wait_link(link, interest, Some(waker)))
    }

    /// Offer `offer` the bytes `link` holds for the program, in place, with no lock held: the
    /// front run of its remainder, lent until `offer` answers how many of them the program took
    /// (`AppLinkTable::lend_remainder`), which then leave it. Nothing is copied. What was taken
    /// and the length of the run offered, which a writer that was given all of it asks again for
    /// the rest; or, asked under the same hold, whether the bytes are lent to another writer now or
    /// none are held, so a writer learns whether new bytes go behind held ones with no other look.
    pub fn offer_remainder(&self, link: LinkHandle, offer: impl FnOnce(&[u8]) -> usize) -> Offered {
        let lend = self.with(|table| {
            table
                .lend_remainder(link)
                .ok_or_else(|| table.holds_remainder(link))
        });
        let (base, len) = match lend {
            Ok(run) => run,
            Err(true) => return Offered::Lent,
            Err(false) => return Offered::Empty,
        };
        let mut lent = LentRemainder {
            transport: self,
            link,
            taken: 0,
        };
        // SAFETY: `[base, base + len)` is the front run of the link's remainder, lent by the table
        // until `give_back_remainder`, which the guard calls: until then the table writes no byte of
        // it, frees neither its storage nor the row that holds it, and lends it to no one else
        // (`AppLinkTable::lend_remainder`). The table outlives this call, which borrows `self`.
        let bytes = unsafe { core::slice::from_raw_parts(base.as_ptr(), len) };
        lent.taken = offer(bytes).min(len);
        Offered::Run {
            taken: lent.taken,
            len,
        }
    }

    /// Offer the program `bytes` on `link` once, as far as it takes them now, a send the table
    /// answers a retry of made again. The gate, the mark of the call under way and the thread's
    /// leave to call are one hold of the table, and the answer and the mark put back another, so a
    /// send is two crossings. On a thread that may not call the program nothing of the link is
    /// marked and the program is not called ([`Sent::NotHere`]).
    pub fn send_once(&self, link: LinkHandle, bytes: &[u8]) -> Sent {
        let word = self.caller();
        let marks = self.thread.is_some();
        loop {
            let gate = self.with(|table| {
                if !table.may_call(word) {
                    return None;
                }
                let gate = table.begin_send(link, None);
                let before = match gate {
                    SendGate::Go(_) if marks => Some(table.enter_call(word)),
                    _ => None,
                };
                Some((gate, before))
            });
            let (ticket, before) = match gate {
                None => return Sent::NotHere,
                Some((SendGate::Go(ticket), before)) => (ticket, before),
                Some((SendGate::Closed, _)) => return Sent::Closed,
                Some((SendGate::Blocked | SendGate::Opening | SendGate::Busy, _)) => {
                    return Sent::NotNow
                }
            };
            // Put back by the answer's hold, or by its drop where the program's send unwinds.
            let mut mark = CallMark {
                transport: self,
                before,
            };
            let answer = self.port.send(link, bytes);
            let (step, effects) = self.with(|table| {
                if let Some(before) = mark.before.take() {
                    table.leave_call(before);
                }
                table.send_answered(ticket, bytes.len(), answer)
            });
            self.perform(effects);
            match step {
                SendStep::Retry => {}
                SendStep::Wrote(taken) => return Sent::Took(taken),
                SendStep::Blocked => return Sent::NotNow,
                SendStep::Closed => return Sent::Closed,
                SendStep::Failed => return Sent::Failed,
            }
        }
    }

    /// How many links the transport holds.
    pub fn link_count(&self) -> usize {
        self.with(|table| table.len())
    }

    /// The program hands in `bytes` that arrived on `link`, and the locator a datagram came from.
    /// The bytes are copied before this returns.
    pub fn received(
        &self,
        link: LinkHandle,
        bytes: &[u8],
        source: Option<&str>,
    ) -> Result<(), InboundRefusal> {
        let effects = self.with(|table| table.received(link, bytes, source))?;
        self.perform(effects);
        Ok(())
    }

    /// [`Self::received`] with what the program hands with the datagram: a group datagram with a
    /// destination goes to the group links that keep it ([`AppLinkTable::received_meta`]).
    pub fn received_meta(
        &self,
        link: LinkHandle,
        bytes: &[u8],
        meta: DatagramMeta<'_>,
    ) -> Result<(), InboundRefusal> {
        let effects = self.with(|table| table.received_meta(link, bytes, meta))?;
        self.perform(effects);
        Ok(())
    }

    /// The program says `event` happened to `link`.
    pub fn event(&self, link: LinkHandle, event: ProgramEvent) -> Result<(), InboundRefusal> {
        let effects = self.with(|table| table.event(link, event))?;
        self.perform(effects);
        Ok(())
    }

    /// The program says `link` failed for `cause`: stated and closed in one step under the
    /// table's lock ([`AppLinkTable::fail`]), so no reach of the session finds the link ended
    /// before its cause is there.
    pub fn failed(
        &self,
        link: LinkHandle,
        cause: crate::link::LinkCause,
    ) -> Result<(), InboundRefusal> {
        let effects = self.with(|table| table.fail(link, cause))?;
        self.perform(effects);
        Ok(())
    }

    /// The program accepted a stream on `listener`, whose remote end it names `remote`: the
    /// handle of the new link, which it uses for the stream from here on.
    pub fn accepted(
        &self,
        listener: LinkHandle,
        remote: &str,
    ) -> Result<LinkHandle, InboundRefusal> {
        let (link, effects) = self.with(|table| table.accepted(listener, remote))?;
        self.perform(effects);
        Ok(link)
    }

    /// Reserve a link of `kind` for `locator`, which queues at most `queue` bytes in each
    /// direction ([`AppLinkTable::reserve`]), and ask the program to open it, the lock let go
    /// while it does: the link's handle, whose standing [`AppLinkTable::poll_open`] reads. On a
    /// thread that may not call the program the open is not asked and the link is refused, and so
    /// is one for a locator past its kind's bound ([`AppLinkKind::longest_locator`]), whichever
    /// engine names it: a port then holds every locator it is handed in a row of
    /// [`AppLinkKind::LONGEST_LOCATOR`] bytes.
    pub fn begin_open(&self, kind: AppLinkKind, locator: &str, queue: Quota) -> LinkHandle {
        // Never refused: only a lender's rows run out.
        self.open_in(kind, locator, queue, None).unwrap_or_default()
    }

    /// [`Self::begin_open`], in a row of `lender`'s for a link of a session that lent the table
    /// some ([`AppLinkTable::reserve_open_lent`]): `None`, with the program not asked, when every
    /// one of them holds a link.
    fn open_in(
        &self,
        kind: AppLinkKind,
        locator: &str,
        queue: Quota,
        lender: Option<Lender>,
    ) -> Option<LinkHandle> {
        let handle = self.with(|table| table.open_row(kind, queue, lender, locator))?;
        let answer = if locator.len() > kind.longest_locator() {
            ProgramOpen::Refused
        } else if self.may_call() {
            self.call(|port| port.open(handle, kind, locator))
        } else {
            ProgramOpen::Refused
        };
        let effects = self.with(|table| table.opened(handle, answer));
        self.perform(effects);
        Some(handle)
    }

    /// The session lets `link` go: a link that is not closed is closed on the program.
    pub fn release(&self, link: LinkHandle) {
        let effects = self.with(|table| table.release(link));
        self.perform(effects);
    }
}

/// A transport as one session opens its links over it: the transport, and the most bytes each
/// link the session opens queues in either direction, the session's `APP_LINK_QUEUE_BYTES`. One
/// transport may carry the links of several sessions, each link held to its own session's bound.
#[cfg(target_has_atomic = "ptr")]
#[derive(Clone)]
pub struct SessionTransport {
    /// The transport.
    pub transport: Arc<AppTransport>,
    /// The bound of each link the session opens over it.
    pub queue: Quota,
    /// The session's lend of rows to the transport's table ([`Self::lend_rows`]), which every
    /// link it opens takes a row of; `None` while it lent none, when each link takes a row of the
    /// heap.
    pub rows: Option<Lender>,
}

/// A session's lend of rows to its transport's table ([`SessionTransport::lend_rows`]), given
/// back when it drops, and with it `K`, what the storage the rows lie in stands by. The storage
/// cannot go back before the rows do, whatever order the session's parts go in: an open that is
/// refused lets go of its arena before the links it was handed. A lease forgotten keeps both.
#[cfg(target_has_atomic = "ptr")]
pub struct RowsLease<K> {
    transport: Arc<AppTransport>,
    lender: Lender,
    /// Held for its drop alone, which a field's is after the drop of what holds it: after the rows
    /// are withdrawn.
    _hold: K,
}

#[cfg(target_has_atomic = "ptr")]
impl<K> Drop for RowsLease<K> {
    fn drop(&mut self) {
        let lender = self.lender;
        self.transport.with(|table| table.withdraw(lender));
    }
}

#[cfg(target_has_atomic = "ptr")]
impl SessionTransport {
    /// `transport` as a session whose limits are `limits` opens its links over it.
    pub fn new(transport: Arc<AppTransport>, limits: &SessionLimits) -> Self {
        Self {
            transport,
            queue: limits.app_link_queue_bytes(),
            rows: None,
        }
    }

    /// Take now, in the transport's table, the room for the rows of the session's `links` links
    /// and `ports` ports ([`AppLinkTable::count_rows`]): no link or port it opens later grows it.
    pub fn count_rows(&self, links: usize, ports: usize) {
        self.transport.with(|table| table.count_rows(links, ports));
    }

    /// Lend the transport's table `queues`, storage of the session's, as the rows of its links:
    /// every link the session opens from now on, and every one the
    /// program accepts on its listeners, takes one of them and none past them. Storage of no row,
    /// or rows held to a bound narrower than the session's, is lent nothing, and the session's
    /// links take rows of the heap. The lease gives the rows back when it drops, and what they were
    /// kept by after them.
    pub fn lend_rows<K>(&mut self, lent: KeptQueues<K>) -> Option<RowsLease<K>> {
        let KeptQueues { queues, hold } = lent;
        debug_assert_eq!(
            queues.queue(),
            self.queue,
            "the session's rows are laid out to its own bound"
        );
        if queues.rows() == 0
            || LentQueues::row_bytes(queues.queue()) < LentQueues::row_bytes(self.queue)
        {
            return None;
        }
        let lender = self.transport.with(|table| table.lend_rows(queues));
        self.rows = Some(lender);
        Some(RowsLease {
            transport: Arc::clone(&self.transport),
            lender,
            _hold: hold,
        })
    }

    /// [`AppTransport::begin_open`] of a link held to the session's bound, in a row of the
    /// session's where it lent the table some ([`Self::lend_rows`]): `None`, the program not
    /// asked, when every one of them holds a link.
    pub fn begin_open(&self, kind: AppLinkKind, locator: &str) -> Option<LinkHandle> {
        self.transport.open_in(kind, locator, self.queue, self.rows)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app_link_table::TestSpan;
    use alloc::string::String;
    use alloc::sync::Arc;
    use alloc::vec::Vec;
    use std::sync::Mutex;

    #[derive(Default)]
    struct Calls {
        opens: Mutex<Vec<LinkHandle>>,
        /// The locator of each open asked, in order.
        locators: Mutex<Vec<String>>,
        closes: Mutex<Vec<LinkHandle>>,
        drained: Mutex<Vec<LinkHandle>>,
    }

    struct Port(Arc<Calls>);

    impl AppPort for Port {
        fn open(&self, link: LinkHandle, _kind: AppLinkKind, locator: &str) -> ProgramOpen {
            self.0.opens.lock().unwrap().push(link);
            self.0.locators.lock().unwrap().push(locator.into());
            ProgramOpen::Up
        }
        fn send(&self, _link: LinkHandle, bytes: &[u8]) -> ProgramSend {
            ProgramSend::Wrote(bytes.len())
        }
        fn close(&self, link: LinkHandle) {
            self.0.closes.lock().unwrap().push(link);
        }
        fn drained(&self, link: LinkHandle) {
            self.0.drained.lock().unwrap().push(link);
        }
    }

    fn transport() -> (Arc<Calls>, AppTransport) {
        let calls = Arc::new(Calls::default());
        let transport = AppTransport::new(AppLinkTable::new(), Box::new(Port(Arc::clone(&calls))));
        (calls, transport)
    }

    std::thread_local! {
        static MARK: u8 = const { 0 };
    }

    /// The calling thread's word: the address of its own mark, which no other running thread
    /// shares, and never 0.
    fn this_thread() -> usize {
        MARK.with(|mark| core::ptr::from_ref(mark) as usize)
    }

    /// A transport over `Port` that can be bound to a drive thread.
    fn bindable() -> (Arc<Calls>, AppTransport) {
        let (calls, transport) = transport();
        (calls, transport.with_thread_reader(this_thread))
    }

    /// A stream link of `transport`, opened from the calling thread.
    fn open(transport: &AppTransport) -> LinkHandle {
        transport.begin_open(
            AppLinkKind::StreamDial,
            "tcp/192.0.2.1:7447",
            Quota::at_most(64),
        )
    }

    /// A session that lent its transport rows opens its links in them alone: once every one holds
    /// a link, an open is refused with the port never asked. Its lease gives the rows back when it
    /// drops, and a link still in one then refuses what the program hands in. Turned red by an
    /// open of a lent session that takes a row of the heap, or a lease whose drop leaves the rows
    /// over storage that went back.
    #[test]
    fn a_session_opens_in_the_rows_it_lent_and_its_lease_gives_them_back() {
        let queue = Quota::at_most(64);
        let (storage, queues) = TestSpan::lend(1, 0, queue);
        let (calls, transport) = transport();
        let mut session = SessionTransport {
            transport: Arc::new(transport),
            queue,
            rows: None,
        };
        // SAFETY: the test holds the storage past the lease.
        let lease = session
            .lend_rows(unsafe { queues.kept_by(()) })
            .expect("one row lent");
        assert!(session.rows.is_some());
        let link = session
            .begin_open(AppLinkKind::StreamDial, "tcp/192.0.2.1:7447")
            .expect("the lent row");
        assert_eq!(
            session.begin_open(AppLinkKind::StreamDial, "tcp/192.0.2.2:7447"),
            None,
            "no row left"
        );
        assert_eq!(
            calls.opens.lock().unwrap().as_slice(),
            [link],
            "the refused open never reached the port"
        );
        assert!(session
            .transport
            .with(|table| table.received(link, b"abc", None))
            .is_ok());
        assert_eq!(
            storage.queues().get(..3),
            Some(&b"abc"[..]),
            "the bytes lie in the lent row"
        );
        drop(lease);
        assert_eq!(
            session
                .transport
                .with(|table| table.received(link, b"d", None)),
            Err(InboundRefusal::TooLarge),
            "the row went back with the lease"
        );
    }

    /// What a session's storage stands by goes after its rows left the table, and only then: the
    /// storage itself is the hold here, given back as the lease drops. CONTROL: the lease standing,
    /// the hold is not dropped and the table holds the row. Turned red by a lease that drops its
    /// hold before it withdraws the rows, or one that keeps no hold.
    #[test]
    fn a_lease_gives_the_storage_back_after_its_rows() {
        /// The storage of a lend, which notes the rows the table reaches as it goes.
        struct Noting {
            _storage: TestSpan,
            transport: Arc<AppTransport>,
            rows_left: Arc<Mutex<Option<usize>>>,
        }

        impl Drop for Noting {
            fn drop(&mut self) {
                let rows = self.transport.with(|table| table.lent_rows());
                *self.rows_left.lock().unwrap() = Some(rows);
            }
        }

        let queue = Quota::at_most(64);
        let (storage, queues) = TestSpan::lend(1, 0, queue);
        let (_calls, transport) = transport();
        let transport = Arc::new(transport);
        let mut session = SessionTransport {
            transport: Arc::clone(&transport),
            queue,
            rows: None,
        };
        let rows_left = Arc::new(Mutex::new(None));
        let hold = Noting {
            _storage: storage,
            transport: Arc::clone(&transport),
            rows_left: Arc::clone(&rows_left),
        };
        // SAFETY: the hold owns the storage.
        let lease = session
            .lend_rows(unsafe { queues.kept_by(hold) })
            .expect("one row lent");
        assert_eq!(transport.with(|table| table.lent_rows()), 1, "CONTROL");
        assert_eq!(*rows_left.lock().unwrap(), None, "CONTROL: the hold stands");
        drop(lease);
        assert_eq!(
            *rows_left.lock().unwrap(),
            Some(0),
            "the rows left the table before the storage went back"
        );
    }

    /// Two sessions over one transport each open in the rows of their own storage, and the one
    /// that closes first takes its rows back alone: its link refuses what the program hands in
    /// and no link of the table, the other session's or a session's on the heap, writes into the
    /// storage that went back, while the other session's link still lands in its own. Turned red
    /// by a withdraw that keeps the closed session's rows under another session's links, gives the
    /// other session's rows back with it, or lets a later link take a row over the storage that
    /// went back.
    #[test]
    fn a_session_that_closes_takes_back_its_rows_alone_from_a_shared_transport() {
        let queue = Quota::at_most(64);
        let (mut first_storage, first_queues) = TestSpan::lend(1, 0, queue);
        let (second_storage, second_queues) = TestSpan::lend(1, 0, queue);
        let (_calls, transport) = transport();
        let transport = Arc::new(transport);
        let session = || SessionTransport {
            transport: Arc::clone(&transport),
            queue,
            rows: None,
        };
        let (mut first, mut second, heap) = (session(), session(), session());
        // SAFETY: the test holds each storage past its lease.
        let (first_queues, second_queues) =
            unsafe { (first_queues.kept_by(()), second_queues.kept_by(())) };
        let first_lease = first.lend_rows(first_queues).expect("lent");
        let second_lease = second.lend_rows(second_queues).expect("lent");
        assert_ne!(
            first.rows, second.rows,
            "each session lends under its own name"
        );
        let gone = first
            .begin_open(AppLinkKind::StreamDial, "tcp/192.0.2.1:7447")
            .expect("the first session's row");
        let kept = second
            .begin_open(AppLinkKind::StreamDial, "tcp/192.0.2.2:7447")
            .expect("the second session's row");
        drop(first_lease);
        // Whatever the table still wrote into the storage that went back would show here.
        first_storage.fill(0xa5);
        assert_eq!(
            transport.with(|table| table.received(gone, b"x", None)),
            Err(InboundRefusal::TooLarge),
            "the closed session's link holds no row"
        );
        assert!(transport
            .with(|table| table.received(kept, b"abc", None))
            .is_ok());
        assert_eq!(
            second_storage.queues().get(..3),
            Some(&b"abc"[..]),
            "the other session's row stays"
        );
        assert_eq!(
            second.begin_open(AppLinkKind::StreamDial, "tcp/192.0.2.3:7447"),
            None,
            "the closed session's row is not the other session's to take"
        );
        let later = heap
            .begin_open(AppLinkKind::StreamDial, "tcp/192.0.2.4:7447")
            .expect("a row of the heap");
        assert!(transport
            .with(|table| table.received(later, b"def", None))
            .is_ok());
        assert!(
            first_storage.all(0xa5),
            "nothing writes into the storage that went back, its rows included"
        );
        drop(second_lease);
        assert_eq!(
            transport.with(|table| table.received(kept, b"g", None)),
            Err(InboundRefusal::TooLarge),
            "CONTROL: the other session's rows go back with its own lease"
        );
    }

    /// Storage of no row is lent nothing: the session's links take rows of the heap. Turned red
    /// by a lend of no row that makes every open of the session refused.
    #[test]
    fn a_lend_of_no_row_leaves_the_session_on_the_heap() {
        let (_calls, transport) = transport();
        let queue = Quota::at_most(64);
        let mut session = SessionTransport {
            transport: Arc::new(transport),
            queue,
            rows: None,
        };
        // SAFETY: no row: nothing is reached through the pointer.
        let none = unsafe { LentQueues::over(core::ptr::NonNull::dangling(), 0, 0, queue) };
        // SAFETY: no row lies in it.
        assert!(session.lend_rows(unsafe { none.kept_by(()) }).is_none());
        assert_eq!(session.rows, None);
        assert!(session
            .begin_open(AppLinkKind::StreamDial, "tcp/192.0.2.1:7447")
            .is_some());
    }

    /// A locator past the build's `MAX_LOCATOR_LEN` is refused at the transport, the port never
    /// asked, so the link will not come up. The CONTROL is a locator at the bound, which the port
    /// is asked for. Turned red by the bound left out of `begin_open` (the port asked for the long
    /// one) or set a byte short (the control refused).
    #[test]
    fn a_locator_past_the_bound_is_refused_without_asking_the_port() {
        use crate::app_link_table::OpenProgress;
        let (calls, transport) = transport();
        let at_bound = "l".repeat(crate::caps::MAX_LOCATOR_LEN);
        let asked = transport.begin_open(AppLinkKind::StreamDial, &at_bound, Quota::at_most(64));
        assert_eq!(
            calls.opens.lock().unwrap().as_slice(),
            [asked],
            "CONTROL: a locator at the bound is asked for"
        );
        let past = "l".repeat(crate::caps::MAX_LOCATOR_LEN + 1);
        let refused = transport.begin_open(AppLinkKind::StreamDial, &past, Quota::at_most(64));
        assert_eq!(
            calls.opens.lock().unwrap().as_slice(),
            [asked],
            "the port is not asked for a locator past the bound"
        );
        assert_eq!(
            transport.with(|table| table.poll_open(refused, None)),
            OpenProgress::Closed
        );
    }

    /// Each kind's locator is held to its own bound: a group endpoint of `MAX_GROUP_ENDPOINT_LEN`
    /// bytes and a stream locator of a locator's bound each reach the port as written, and each
    /// one a byte longer is refused without asking it. Between the two bounds the kinds part: a
    /// locator a byte past the shorter bound is refused for the kind that bound is, and asked for
    /// the other (the CONTROL), whichever bound a build makes the longer. Turned red by a bound
    /// read off one kind's for every kind.
    #[test]
    fn a_group_endpoint_is_handed_to_its_own_bound_and_refused_past_it() {
        use crate::app_link_table::OpenProgress;
        use crate::caps::MAX_GROUP_ENDPOINT_LEN;
        let (calls, transport) = transport();
        let group = AppLinkKind::Group.longest_locator();
        let stream = AppLinkKind::StreamDial.longest_locator();
        assert_eq!(group, MAX_GROUP_ENDPOINT_LEN);
        assert_ne!(group, stream, "the bounds this test tells apart");
        assert_eq!(
            AppLinkKind::LONGEST_LOCATOR,
            group.max(stream),
            "a port's row holds the longest kind's locator"
        );
        let head = "udp/239.7.7.7:7447#iface=lan7;pad=";
        let open = |kind: AppLinkKind, len: usize| {
            let locator = if kind == AppLinkKind::Group {
                alloc::format!("{head}{}", "1".repeat(len - head.len()))
            } else {
                "t".repeat(len)
            };
            assert_eq!(locator.len(), len);
            let handle = transport.begin_open(kind, &locator, Quota::at_most(64));
            (handle, locator)
        };

        let (mut asked, mut written, mut refused) = (Vec::new(), Vec::new(), Vec::new());
        for (kind, bound) in [
            (AppLinkKind::Group, group),
            (AppLinkKind::StreamDial, stream),
        ] {
            let (handle, locator) = open(kind, bound);
            asked.push(handle);
            written.push(locator);
            refused.push(open(kind, bound + 1).0);
        }
        let (shorter, longer) = if group < stream {
            (AppLinkKind::Group, AppLinkKind::StreamDial)
        } else {
            (AppLinkKind::StreamDial, AppLinkKind::Group)
        };
        let between = group.min(stream) + 1;
        refused.push(open(shorter, between).0);
        let (control, locator) = open(longer, between);
        asked.push(control);
        written.push(locator);

        assert_eq!(
            calls.opens.lock().unwrap().as_slice(),
            asked.as_slice(),
            "no locator past its own kind's bound is asked, and every other one is"
        );
        assert_eq!(
            calls.locators.lock().unwrap().as_slice(),
            written.as_slice(),
            "each locator asked reaches the port as written"
        );
        for handle in refused {
            assert_eq!(
                transport.with(|table| table.poll_open(handle, None)),
                OpenProgress::Closed
            );
        }
    }

    /// On a bound transport a close another thread makes due is not made there: it waits for the
    /// drive thread, whose settle makes it once; another thread's settle makes nothing. The CONTROL
    /// is the transport before it is bound, whose release on another thread closes at once. Turned
    /// red by a close made off the drive thread, and by one never made.
    #[test]
    fn a_close_made_due_off_the_drive_thread_is_made_by_the_drive_threads_settle() {
        let (calls, transport) = bindable();
        let unbound = open(&transport);
        std::thread::scope(|scope| {
            scope.spawn(|| transport.release(unbound));
        });
        assert_eq!(
            calls.closes.lock().unwrap().as_slice(),
            [unbound],
            "CONTROL: not bound, closed where released"
        );
        let link = open(&transport);
        let word = transport
            .bind_drive()
            .expect("the opener binds the transport");
        std::thread::scope(|scope| {
            scope.spawn(|| {
                transport.release(link);
                transport.settle();
            });
        });
        assert_eq!(
            calls.closes.lock().unwrap().as_slice(),
            [unbound],
            "nothing closed off the drive thread"
        );
        transport.settle();
        assert_eq!(calls.closes.lock().unwrap().as_slice(), [unbound, link]);
        transport.settle();
        assert_eq!(
            calls.closes.lock().unwrap().as_slice(),
            [unbound, link],
            "made once"
        );
        transport.release_drive(word);
    }

    /// What a settle reads without the lock follows the table at the end of every hold: set by the
    /// hold that leaves a close due, so a settle that read it clear before that hold leaves the
    /// close to the next settle, which makes it, and clear once it is made. Turned red by a hold
    /// that leaves it unwritten, and by one that writes it as anything but the table's due.
    #[test]
    fn the_unlocked_due_follows_the_table_at_each_hold() {
        let (calls, transport) = bindable();
        let link = open(&transport);
        let word = transport
            .bind_drive()
            .expect("the opener binds the transport");
        transport.settle();
        assert!(
            !transport.calls_owed.load(Ordering::Relaxed),
            "CONTROL: nothing due"
        );
        std::thread::scope(|scope| {
            scope.spawn(|| transport.release(link));
        });
        assert!(
            transport.calls_owed.load(Ordering::Relaxed),
            "the hold that left the close due set it"
        );
        assert!(calls.closes.lock().unwrap().is_empty());
        transport.settle();
        assert_eq!(calls.closes.lock().unwrap().as_slice(), [link]);
        assert!(
            !transport.calls_owed.load(Ordering::Relaxed),
            "clear once made"
        );
        transport.release_drive(word);
    }

    /// The last binder's release makes what other threads left due, any thread being allowed to
    /// make it from then on. Turned red by a release that leaves a close due with no binder left.
    #[test]
    fn the_last_release_of_the_binding_makes_what_was_left_due() {
        let (calls, transport) = bindable();
        let link = open(&transport);
        let word = transport.bind_drive().expect("binds");
        std::thread::scope(|scope| {
            scope.spawn(|| transport.release(link));
        });
        assert!(calls.closes.lock().unwrap().is_empty(), "CONTROL: left due");
        transport.release_drive(word);
        assert_eq!(calls.closes.lock().unwrap().as_slice(), [link]);
    }

    /// On a bound transport an open asked off the drive thread asks the program nothing and is
    /// refused; the drive thread's open is asked. Turned red by a program asked to open from
    /// another thread.
    #[test]
    fn an_open_off_the_drive_thread_asks_the_program_nothing_and_is_refused() {
        let (calls, transport) = bindable();
        let word = transport.bind_drive().expect("binds");
        let link = std::thread::scope(|scope| {
            scope
                .spawn(|| open(&transport))
                .join()
                .expect("the other thread")
        });
        assert!(
            calls.opens.lock().unwrap().is_empty(),
            "the program was asked to open nothing"
        );
        assert_ne!(
            transport.with(|table| table.state(link)),
            Some(crate::app_link::AppLinkState::Open)
        );
        let own = open(&transport);
        assert_eq!(
            calls.opens.lock().unwrap().as_slice(),
            [own],
            "CONTROL: the drive thread's open is asked"
        );
        transport.release_drive(word);
    }

    /// A transport given no reader of the calling thread is never bound; one that has a reader is
    /// bound by one thread, which another cannot take over, until its binder lets it go. While
    /// bound, its waits are looks. Turned red by a binding a second thread takes, or a bound
    /// transport whose waits are waits.
    #[test]
    fn only_the_binding_thread_may_call_a_bound_transport() {
        let (_, plain) = transport();
        assert_eq!(plain.bind_drive(), Err(DriveRefused::NoThread));
        assert!(plain.may_call());
        assert!(!plain.waits_are_looks());
        let (_, transport) = bindable();
        assert!(!transport.waits_are_looks(), "CONTROL: not bound yet");
        let word = transport.bind_drive().expect("binds");
        assert!(transport.waits_are_looks());
        let other = std::thread::scope(|scope| {
            scope
                .spawn(|| (transport.bind_drive(), transport.may_call()))
                .join()
                .expect("the other thread")
        });
        assert_eq!(other, (Err(DriveRefused::OtherThread), false));
        assert!(transport.may_call());
        transport.release_drive(word);
        assert!(!transport.waits_are_looks(), "the binder let it go");
        let freed = std::thread::scope(|scope| {
            scope
                .spawn(|| transport.may_call())
                .join()
                .expect("the other thread")
        });
        assert!(freed);
    }

    /// A call into the program of a bound transport is marked for its length on the calling thread
    /// alone, nested calls included, and the mark is gone once the call returns or unwinds. The
    /// CONTROL is the transport before it is bound, which reads no mark. Turned red by a mark left
    /// after a call, and by one another thread reads.
    #[test]
    fn a_call_into_the_program_is_marked_for_its_length() {
        let (_, transport) = bindable();
        assert!(
            !transport.call(|_| transport.in_program_call()),
            "CONTROL: not bound, no mark read"
        );
        let word = transport.bind_drive().expect("binds");
        assert!(transport.call(|_| transport.in_program_call()));
        assert!(
            transport.call(|_| transport.call(|_| transport.in_program_call())),
            "nested"
        );
        assert!(
            transport.call(|_| {
                let _ = transport.call(|_| 0u8);
                transport.in_program_call()
            }),
            "a nested call's return leaves the outer one marked"
        );
        assert!(!transport.in_program_call(), "the mark goes with the call");
        let elsewhere = transport.call(|_| {
            std::thread::scope(|scope| {
                scope
                    .spawn(|| transport.in_program_call())
                    .join()
                    .expect("the other thread")
            })
        });
        assert!(!elsewhere, "another thread is not inside the call");
        let unwound = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            transport.call(|_| -> u8 { panic!("the program's call unwinds") })
        }));
        assert!(unwound.is_err());
        assert!(
            !transport.in_program_call(),
            "an unwound call leaves no mark"
        );
        transport.release_drive(word);
    }

    /// Datagram sends not made are counted until taken, then counted anew. Turned red by a count
    /// that is lost or not reset.
    #[test]
    fn sends_not_made_are_counted_until_taken() {
        let (_, transport) = bindable();
        assert_eq!(transport.take_sends_not_made(), 0);
        transport.count_send_not_made();
        transport.count_send_not_made();
        assert_eq!(transport.take_sends_not_made(), 2);
        assert_eq!(transport.take_sends_not_made(), 0);
    }

    /// An open stream link of `transport` holding `held` for the program.
    fn holding(transport: &AppTransport, held: &[u8]) -> LinkHandle {
        let link = transport.begin_open(
            AppLinkKind::StreamDial,
            "tcp/192.0.2.1:7447",
            Quota::at_most(64),
        );
        transport
            .with(|table| table.hold_remainder(link, held))
            .expect("an open link holds a remainder");
        link
    }

    /// The bytes offered by an offer that takes nothing.
    fn offered(transport: &AppTransport, link: LinkHandle) -> Option<Vec<u8>> {
        let mut seen = None;
        let _ = transport.offer_remainder(link, |bytes| {
            seen = Some(bytes.to_vec());
            0
        });
        seen
    }

    /// An offer lends the front run in place and takes what the program took from it; an offer
    /// made while another is out is lent nothing, and the run comes back to the next. Turned red
    /// by a run lent twice at once, or one not given back.
    #[test]
    fn an_offer_lends_the_front_run_to_one_writer_and_takes_what_was_taken() {
        let (_, transport) = transport();
        let link = holding(&transport, b"abcdef");
        let nested = transport.offer_remainder(link, |bytes| {
            assert_eq!(bytes, b"abcdef");
            assert_eq!(
                transport.offer_remainder(link, |_| 0),
                Offered::Lent,
                "a second writer is lent nothing while the run is out, and told it is held"
            );
            // Appended around the lent run, which stays as it was.
            transport
                .with(|table| table.hold_remainder(link, b"gh"))
                .expect("room in the ring");
            assert_eq!(bytes, b"abcdef");
            4
        });
        assert_eq!(nested, Offered::Run { taken: 4, len: 6 });
        assert_eq!(offered(&transport, link).as_deref(), Some(&b"efgh"[..]));
        assert_eq!(
            transport.offer_remainder(link, <[u8]>::len),
            Offered::Run { taken: 4, len: 4 }
        );
        assert_eq!(
            transport.offer_remainder(link, |_| panic!("nothing is held to offer")),
            Offered::Empty,
            "a link that holds nothing offers nothing and says so"
        );
    }

    /// A writer that unwinds out of its offer still gives the run back, with nothing taken: the
    /// next offer is lent it again. Turned red by a run that stays lent after an unwind.
    #[test]
    fn an_offer_that_unwinds_gives_the_run_back() {
        let (_, transport) = transport();
        let link = holding(&transport, b"abc");
        let unwound = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            transport.offer_remainder(link, |_| panic!("the writer fails mid-offer"))
        }));
        assert!(unwound.is_err());
        assert_eq!(offered(&transport, link).as_deref(), Some(&b"abc"[..]));
    }

    #[test]
    fn an_open_the_program_answers_up_is_open_and_its_release_closes_it_on_the_program() {
        let (calls, transport) = transport();
        let link = transport.begin_open(
            AppLinkKind::StreamDial,
            "tcp/192.0.2.1:7447",
            Quota::at_most(64),
        );
        assert_eq!(
            transport.with(|table| table.state(link)),
            Some(crate::app_link::AppLinkState::Open)
        );
        transport.release(link);
        assert_eq!(calls.closes.lock().unwrap().as_slice(), [link]);
        assert_eq!(transport.link_count(), 0);
    }

    #[test]
    fn a_full_link_refuses_the_program_and_tells_it_once_read_down() {
        let (calls, transport) = transport();
        let link = transport.begin_open(
            AppLinkKind::StreamDial,
            "tcp/192.0.2.1:7447",
            Quota::at_most(4),
        );
        transport.received(link, b"abcd", None).unwrap();
        assert_eq!(
            transport.received(link, b"e", None),
            Err(InboundRefusal::Full)
        );
        let effects = transport.with(|table| {
            let mut buf = [0u8; 4];
            let _ = table.read_stream(link, &mut buf, None);
            table.take_drained()
        });
        assert!(
            calls.drained.lock().unwrap().is_empty(),
            "told only by perform"
        );
        transport.perform(effects);
        assert_eq!(calls.drained.lock().unwrap().as_slice(), [link]);
        transport.received(link, b"e", None).unwrap();
    }

    /// A program whose send answers what the test lines up, notes whether the calling thread was
    /// marked inside a call into the program, and unwinds on `Failed` with `unwind` set.
    #[derive(Default)]
    struct Probe {
        transport: std::sync::OnceLock<std::sync::Weak<AppTransport>>,
        answers: Mutex<Vec<ProgramSend>>,
        marked: Mutex<Vec<bool>>,
        unwind: std::sync::atomic::AtomicBool,
    }

    struct ProbePort(Arc<Probe>);

    impl AppPort for ProbePort {
        fn open(&self, _link: LinkHandle, _kind: AppLinkKind, _locator: &str) -> ProgramOpen {
            ProgramOpen::Up
        }
        fn send(&self, _link: LinkHandle, _bytes: &[u8]) -> ProgramSend {
            let marked = self
                .0
                .transport
                .get()
                .and_then(std::sync::Weak::upgrade)
                .is_some_and(|transport| transport.in_program_call());
            self.0.marked.lock().unwrap().push(marked);
            if self.0.unwind.load(std::sync::atomic::Ordering::Relaxed) {
                panic!("the program's send unwinds");
            }
            self.0.answers.lock().unwrap().remove(0)
        }
        fn close(&self, _link: LinkHandle) {}
    }

    /// A transport over a `Probe`, given the reader of the calling thread when `bindable`.
    fn probed(bindable: bool) -> (Arc<Probe>, Arc<AppTransport>) {
        let probe = Arc::new(Probe::default());
        let made = AppTransport::new(AppLinkTable::new(), Box::new(ProbePort(Arc::clone(&probe))));
        let transport = Arc::new(if bindable {
            made.with_thread_reader(this_thread)
        } else {
            made
        });
        let _ = probe.transport.set(Arc::downgrade(&transport));
        (probe, transport)
    }

    /// One send is the gate and the program's call: what the program took, nothing now while it
    /// would block (and the program not asked again while the link is blocked), nothing on a
    /// thread that may not call it (the program not asked), and the end of a released link. On a
    /// bound transport the program is called marked as inside a call and the mark is gone after,
    /// whether the call returned or unwound; the CONTROL is a transport never bound, whose call
    /// reads no mark. Turned red by a send that leaves the mark set, one that calls the program
    /// unmarked or from a thread that may not, or one that asks a blocked link's program again.
    #[test]
    fn a_send_is_one_gate_and_one_marked_call_of_the_program() {
        let (probe, plain) = probed(false);
        let link = open(&plain);
        probe.answers.lock().unwrap().push(ProgramSend::Wrote(2));
        assert_eq!(plain.send_once(link, b"ab"), Sent::Took(2));
        assert_eq!(
            probe.marked.lock().unwrap().as_slice(),
            [false],
            "CONTROL: a transport never bound marks nothing"
        );

        let (probe, transport) = probed(true);
        let word = transport.bind_drive().expect("binds");
        let link = open(&transport);
        probe.answers.lock().unwrap().push(ProgramSend::Wrote(3));
        assert_eq!(transport.send_once(link, b"abcdef"), Sent::Took(3));
        assert_eq!(probe.marked.lock().unwrap().as_slice(), [true]);
        assert!(!transport.in_program_call(), "the mark goes with the call");

        let elsewhere = std::thread::scope(|scope| {
            scope
                .spawn(|| transport.send_once(link, b"x"))
                .join()
                .expect("the other thread")
        });
        assert_eq!(elsewhere, Sent::NotHere);
        assert_eq!(
            probe.marked.lock().unwrap().len(),
            1,
            "the program is not asked"
        );

        probe.answers.lock().unwrap().push(ProgramSend::WouldBlock);
        assert_eq!(transport.send_once(link, b"def"), Sent::NotNow);
        assert_eq!(transport.send_once(link, b"def"), Sent::NotNow);
        assert_eq!(
            probe.marked.lock().unwrap().len(),
            2,
            "a blocked link's program is not asked again"
        );
        transport.event(link, ProgramEvent::Writable).unwrap();

        probe
            .unwind
            .store(true, std::sync::atomic::Ordering::Relaxed);
        let unwound = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            transport.send_once(link, b"def")
        }));
        assert!(unwound.is_err());
        assert!(
            !transport.in_program_call(),
            "an unwound send leaves no mark"
        );

        transport.release(link);
        assert_eq!(transport.send_once(link, b"def"), Sent::Closed);
        transport.release_drive(word);
    }
}
