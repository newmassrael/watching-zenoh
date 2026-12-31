// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A transport the program supplies, as every engine reads it: the program's calls
//! ([`AppPort`]), the table of its links ([`AppLinkTable`]) behind the platform's lock
//! ([`wz_platform::sync::ThreadsLock`]), and the calls the program makes into it.
//!
//! A C ABI makes one, hands its program a handle to it, and gives it to the cooperative engine,
//! whose links (`wz_runtime_coop::app_link`) read it here; the tokio engine carries no program's
//! transport.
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
//! In a build of one thread every other call of the library comes from one thread at a time, and
//! the program's calls into the transport stay the exception: a thread of its own may hand in what
//! arrived while a call of the library stands on another. The table's lock keeps threads out there
//! too, and a wake reaches its waiter past nothing but words of the wake's own. What such a call
//! may not do there is let go of anything counted ([`ONE_THREAD_LETS_GO`]): the counts are the
//! library's calls' alone, and the last one of a session gives its memory back. So the waiter is
//! woken with the table's lock held, by the waker its row keeps, and a run of rows the call
//! retired stays in the table for the library's next (`Performer::Program`).
//!
//! # The drive thread
//!
//! A program whose stack must be called from one thread it owns opens its sessions driven by the
//! application, and the links of each such session are then that thread's
//! ([`SessionTransport::driven_on`]): every call into the program for one of them is made on it. A
//! call that would reach the program from another thread is not made there. A send answers that the
//! program took nothing, so the frame stays in the link's send ring for the drive thread's next step
//! to write; a close and a drained stay due in the table, which [`AppTransport::settle`] performs on
//! the drive thread at the next step; an open is refused. Which thread it is lies in each link's row,
//! and in a word a send reads with no hold of the table while one thread drives them all,
//! so one transport carries the links of sessions driven on several threads and of sessions the
//! library drives, whose calls any thread makes, each as if it were alone. The rule needs the ABI's
//! reader of the calling thread ([`AppTransport::with_thread_reader`]).

#[cfg(target_has_atomic = "ptr")]
use alloc::boxed::Box;

#[cfg(target_has_atomic = "ptr")]
use core::cell::UnsafeCell;
use core::ffi::{c_char, c_void, CStr};
use core::sync::atomic::Ordering;
use core::task::Waker;

use crate::atomic::{AtomicBool, AtomicU32, AtomicUsize};

use wz_own::ONE_THREAD_LETS_GO;
use wz_platform::sync::ThreadsLock;

use crate::app_link_table::ReadyWord;
use crate::app_link_table::{
    AppLinkKind, AppLinkTable, CallsAt, DatagramFacts, DatagramMeta, Due, Effects, HeldTable,
    InboundRefusal, Lender, LinkHandle, LinkInterest, ProgramEvent, ProgramOpen, ProgramSend,
    Retired, SendGate, SendStep, NAMES_CALLER,
};
#[cfg(feature = "app-link-lend")]
use crate::app_link_table::{Committed, LentPlace};
#[cfg(target_has_atomic = "ptr")]
use crate::app_link_table::{
    KeepsStorage, KeptQueues, LentQueues, LinkCallsWord, QueueRows, RunKeep,
};
use crate::limit_binding::Quota;
#[cfg(target_has_atomic = "ptr")]
use crate::limits::SessionLimits;
// The links of a session share the transport, and the count of its holds needs atomic pointers.
#[cfg(target_has_atomic = "ptr")]
use crate::program_storage::StorageHold;
use crate::transport_refusal::LinkOpenError;

/// The program's side of a transport: what the session calls. Each call is made with no lock of
/// the transport held, from a thread of the session's whose link it is for: the drive thread alone
/// for a session the program drives. Calls for two links may come from two threads at once.
pub trait AppPort: Send + Sync {
    /// Open `link`, a link of `kind`, for `locator`, which is at most the
    /// [`AppLinkKind::longest_locator`] of `kind` bytes ([`AppTransport::begin_open`]). A
    /// dial of an endpoint is named by the endpoint's locator as it is written, its address not
    /// written again (`wz-capi-port/include/zext/transport.h`, the program's transport).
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

/// The program's `open(context, link, kind, locator)`; `locator` is NUL-terminated and valid for
/// the call.
pub type OpenFn = unsafe extern "C" fn(*mut c_void, u64, u8, *const c_char) -> i8;

/// The program's `send(context, link, data, len, written)`; `data` is valid for the call only.
pub type SendFn = unsafe extern "C" fn(*mut c_void, u64, *const u8, usize, *mut usize) -> i8;

/// The program's `close(context, link)` and `drained(context, link)`.
pub type LinkFn = unsafe extern "C" fn(*mut c_void, u64);

/// The program's `drop(context)`, run once when the transport is gone.
pub type DropFn = unsafe extern "C" fn(*mut c_void);

/// The program's open or send is done: the link is up, or the send took `*written` bytes.
pub const LINK_OK: i8 = 0;
/// Not now: the open is under way, or the send took nothing and `writable` follows.
pub const LINK_WOULD_BLOCK: i8 = 1;
/// The link is closed.
pub const LINK_CLOSED: i8 = 2;
/// The open or the send failed.
pub const LINK_FAILED: i8 = 3;

/// A call of the program's open as the transport makes it. The `-unwind` form of each call lets a
/// Rust program's panic unwind as out of a Rust call, and a call of the plain C ABI may be made
/// through it.
type OpenCall = unsafe extern "C-unwind" fn(*mut c_void, u64, u8, *const c_char) -> i8;
/// A call of the program's send as the transport makes it.
type SendCall = unsafe extern "C-unwind" fn(*mut c_void, u64, *const u8, usize, *mut usize) -> i8;
/// A call of the program's close or drained as the transport makes it.
type LinkCall = unsafe extern "C-unwind" fn(*mut c_void, u64);
/// A call of the program's drop as the transport makes it.
type DropCall = unsafe extern "C-unwind" fn(*mut c_void);

/// The program's calls as the transport holds them, by value: a C program's as it handed them
/// ([`Self::of_program`]), or a Rust program's port made the same calls
/// ([`AppTransport::over_port`]), so a call into the program is one call of the program's own.
/// The program's drop runs once, when the transport is let go of.
pub struct PortCalls {
    context: *mut c_void,
    open: OpenCall,
    send: SendCall,
    close: LinkCall,
    drained: Option<LinkCall>,
    drop: Option<DropCall>,
}

// SAFETY: the context and the calls are the program's: a Rust port is `Send + Sync` (`AppPort`),
// and each ABI's header states the threading contract by which a C program promises its calls may
// be made from the session's threads.
unsafe impl Send for PortCalls {}
// SAFETY: as above; the calls hold no state of their own, so a shared reference adds nothing.
unsafe impl Sync for PortCalls {}

impl PortCalls {
    /// The calls a C program handed a door, the required ones present, read out of the door's
    /// own table: `drained` and `drop` may be absent.
    pub fn of_program(
        context: *mut c_void,
        open: OpenFn,
        send: SendFn,
        close: LinkFn,
        drained: Option<LinkFn>,
        drop: Option<DropFn>,
    ) -> Self {
        // SAFETY (each transmute): a call of the C ABI made through a pointer of its `-unwind`
        // form is ABI-compatible (`fn`, "ABI compatibility"); the signatures are otherwise the same.
        Self {
            context,
            open: unsafe { core::mem::transmute::<OpenFn, OpenCall>(open) },
            send: unsafe { core::mem::transmute::<SendFn, SendCall>(send) },
            close: unsafe { core::mem::transmute::<LinkFn, LinkCall>(close) },
            drained: drained
                .map(|drained| unsafe { core::mem::transmute::<LinkFn, LinkCall>(drained) }),
            drop: drop.map(|drop| unsafe { core::mem::transmute::<DropFn, DropCall>(drop) }),
        }
    }

    /// The calls of the Rust port `P` at `port`, which `drop` lets go of.
    fn of_port<P: AppPort>(port: *mut P, drop: DropCall) -> Self {
        unsafe extern "C-unwind" fn open<P: AppPort>(
            context: *mut c_void,
            link: u64,
            kind: u8,
            locator: *const c_char,
        ) -> i8 {
            // SAFETY: the context is the port, which stands until the drop; the locator is the
            // NUL-terminated row the transport's open hands for the call.
            let (port, locator) = unsafe { (&*context.cast::<P>(), CStr::from_ptr(locator)) };
            let (Some(kind), Ok(locator)) = (AppLinkKind::of_code(kind), locator.to_str()) else {
                return LINK_FAILED;
            };
            match port.open(link, kind, locator) {
                ProgramOpen::Up => LINK_OK,
                ProgramOpen::Pending => LINK_WOULD_BLOCK,
                ProgramOpen::Refused => LINK_FAILED,
            }
        }
        unsafe extern "C-unwind" fn send<P: AppPort>(
            context: *mut c_void,
            link: u64,
            data: *const u8,
            len: usize,
            written: *mut usize,
        ) -> i8 {
            // SAFETY: as `open`'s; the bytes are the transport's own, valid for the call, and
            // `written` its local.
            let (port, bytes) = unsafe {
                (
                    &*context.cast::<P>(),
                    core::slice::from_raw_parts(data, len),
                )
            };
            match port.send(link, bytes) {
                ProgramSend::Wrote(took) => {
                    // SAFETY: as above.
                    unsafe { written.write(took) };
                    LINK_OK
                }
                ProgramSend::WouldBlock => LINK_WOULD_BLOCK,
                ProgramSend::Closed => LINK_CLOSED,
                ProgramSend::Failed => LINK_FAILED,
            }
        }
        unsafe extern "C-unwind" fn close<P: AppPort>(context: *mut c_void, link: u64) {
            // SAFETY: as `open`'s.
            unsafe { &*context.cast::<P>() }.close(link);
        }
        unsafe extern "C-unwind" fn drained<P: AppPort>(context: *mut c_void, link: u64) {
            // SAFETY: as `open`'s.
            unsafe { &*context.cast::<P>() }.drained(link);
        }
        Self {
            context: port.cast(),
            open: open::<P>,
            send: send::<P>,
            close: close::<P>,
            drained: Some(drained::<P>),
            drop: Some(drop),
        }
    }
}

/// The bytes of [`CLocator`]: the longest locator a port is handed for a link of any kind
/// (`AppLinkKind::LONGEST_LOCATOR`, a group's endpoint where it is the longer), and the NUL after
/// them.
const C_LOCATOR_ROW: usize = AppLinkKind::LONGEST_LOCATOR + 1;

/// A locator as the C string the program's open reads, held in a row of the caller's stack, so
/// naming a link to the program takes nothing of the heap.
struct CLocator([u8; C_LOCATOR_ROW]);

impl CLocator {
    /// The empty string, which a locator is written over where it lies ([`Self::write`]).
    const fn new() -> Self {
        Self([0; C_LOCATOR_ROW])
    }

    /// Write `locator` over the empty string: the C string, valid while the row is held, or
    /// `None` for one the program could not read whole: with a NUL of its own, or too long to
    /// leave the row its NUL.
    // Written in place, not returned: a row handed back by value is a second one of the frame.
    fn write(&mut self, locator: &str) -> Option<*const c_char> {
        let bytes = locator.as_bytes();
        if bytes.len() >= C_LOCATOR_ROW || bytes.contains(&0) {
            return None;
        }
        self.0.get_mut(..bytes.len())?.copy_from_slice(bytes);
        Some(self.0.as_ptr().cast())
    }
}

/// `call`, a call into the program: what the calling thread's last failure is told by is kept from
/// what the program calls inside it (`crate::write_failure::in_callback`).
#[inline(always)]
fn in_program<R>(call: impl FnOnce() -> R) -> R {
    #[cfg(feature = "call-cause")]
    {
        crate::write_failure::in_callback(call)
    }
    #[cfg(not(feature = "call-cause"))]
    {
        call()
    }
}

impl AppPort for PortCalls {
    fn open(&self, link: LinkHandle, kind: AppLinkKind, locator: &str) -> ProgramOpen {
        let mut row = CLocator::new();
        let Some(text) = row.write(locator) else {
            return ProgramOpen::Refused;
        };
        // SAFETY: the program's open, with its own context and a string valid for the call.
        let answer = in_program(|| unsafe { (self.open)(self.context, link, kind as u8, text) });
        open_answer(answer)
    }

    fn send(&self, link: LinkHandle, bytes: &[u8]) -> ProgramSend {
        let mut written = 0usize;
        // SAFETY: the program's send, with its own context and bytes valid for the call.
        let answer = in_program(|| unsafe {
            (self.send)(
                self.context,
                link,
                bytes.as_ptr(),
                bytes.len(),
                &mut written,
            )
        });
        send_answer(answer, written)
    }

    fn close(&self, link: LinkHandle) {
        // SAFETY: the program's close, with its own context.
        in_program(|| unsafe { (self.close)(self.context, link) });
    }

    fn drained(&self, link: LinkHandle) {
        if let Some(drained) = self.drained {
            // SAFETY: the program's drained, with its own context.
            in_program(|| unsafe { drained(self.context, link) });
        }
    }
}

impl Drop for PortCalls {
    fn drop(&mut self) {
        if let Some(drop) = self.drop {
            // SAFETY: the program's drop, once, after the last call of the others.
            in_program(|| unsafe { drop(self.context) });
        }
    }
}

/// What an `open` answer means. Any value but the four is a failure.
fn open_answer(answer: i8) -> ProgramOpen {
    match answer {
        LINK_OK => ProgramOpen::Up,
        LINK_WOULD_BLOCK => ProgramOpen::Pending,
        _ => ProgramOpen::Refused,
    }
}

/// What a `send` answer means. Any value but the four is a failure; the table refuses a count
/// past what was offered.
fn send_answer(answer: i8, written: usize) -> ProgramSend {
    match answer {
        LINK_OK => ProgramSend::Wrote(written),
        LINK_WOULD_BLOCK => ProgramSend::WouldBlock,
        LINK_CLOSED => ProgramSend::Closed,
        _ => ProgramSend::Failed,
    }
}

/// A call into the program that did not answer yet: dropped with none, as an unwind drops it, the
/// call is out no more ([`HeldTable::call_lost`]), so no session finds itself inside it for good.
struct Unanswered<'t> {
    transport: &'t AppTransport,
    link: LinkHandle,
    /// Where a close or a drained is counted; `None` for an open or a send, counted by the link's
    /// row.
    due_at: Option<CallsAt>,
}

impl Unanswered<'_> {
    /// The call answered: its answer's own hold ends it.
    fn answered(self) {
        core::mem::forget(self);
    }
}

impl Drop for Unanswered<'_> {
    fn drop(&mut self) {
        self.transport.with(|table| {
            match self.due_at {
                None => table.call_lost(self.link),
                Some(calls_at) => table.due_lost(self.link, calls_at),
            }
            self.transport.returned();
        });
    }
}

/// What one offer of bytes to the program came to ([`AppTransport::send_once`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Sent {
    /// The program took this many bytes.
    Took(usize),
    /// It took none now: it would block, or the link is not up yet.
    NotNow,
    /// It was not offered them: another thread's call is out on the link, whose end wakes the
    /// waker given. The link may have room.
    Behind,
    /// It was not offered them: the calling thread is inside another call on the link, whose end it
    /// may not wait for.
    Within,
    /// It was not offered them: the link's session is driven on another thread, which alone may call
    /// the program for it.
    NotHere,
    /// The link is closing or closed.
    Closed,
    /// The program's send failed; the link is closed.
    Failed,
}

/// A transport the program supplies: its port and the table of its links.
pub struct AppTransport {
    table: ThreadsLock<AppLinkTable>,
    port: PortCalls,
    /// The ABI's word for the calling thread, never 0, which names a session's drive thread; `None`
    /// for a transport that carries no session its program drives.
    thread: Option<fn() -> usize>,
    /// The word of the thread the program drives links of the table on, read with no hold of it
    /// ([`Self::left_to_step`]): 0 until it drove one, and [`DRIVES_APART`] for good once it drove
    /// links on more threads than one. Written in the hold of the table that takes a link so driven.
    drive: AtomicUsize,
    /// Whether the table owes the program a close or a drained ([`AppLinkTable::owes_calls`]),
    /// what [`Self::settle`] reads without the lock, so a step that owes nothing takes none.
    /// Written at its two changes alone, each in the hold of the table that ends a
    /// [`Self::perform`]: set by a thread that may not call the program and leaves a call due,
    /// which every table method that queues one hands to `perform` as its effects, and cleared
    /// by the one that leaves none due. A settle that reads it just before such
    /// a hold sets it leaves the call to the next settle, as one made just before that hold would.
    calls_owed: AtomicBool,
    /// How many calls into the program are out. Written in a hold of the table alone, as a read and
    /// a write apart, and read with none by a thread that asks of itself
    /// ([`Self::in_program_call`]).
    out: AtomicU32,
    /// The word every link of the table is marked in, read with no hold of the table. It lies
    /// beside the table and not in it: a hold reaches the table as its one reach of every byte of
    /// it, so a word in it read with no hold would be read through a reach the next hold ended. It
    /// is written in a hold of the table alone, which is lent it ([`HeldTable`]).
    ready: ReadyWord,
}

/// The word of a transport that carries links the program drives on several threads: which one
/// drives a link is then in its row alone.
const DRIVES_APART: usize = usize::MAX;

/// Who does what is due ([`AppTransport::take_due`]).
#[derive(Clone, Copy)]
enum Performer {
    /// The thread of this word, which makes the calls into the program that are its to make
    /// ([`AppLinkTable::next_due_of`]), for the session whose word they are counted in: what called
    /// the library holds what is that session's.
    Thread(usize, CallsAt),
    /// The thread of this word, in a call the program makes into the transport: as
    /// [`Self::Thread`], and, where one thread alone lets go of a count
    /// ([`ONE_THREAD_LETS_GO`]), it lets go of none.
    Program(usize),
    /// A commit of a lent place, which makes no call into the program from any thread: its caller
    /// may be the program's stack in the middle of one, holding what the program's calls take.
    #[cfg(feature = "app-link-lend")]
    Commit,
}

impl Performer {
    /// The thread it calls the program on, `None` for one that calls it for no link.
    fn calls_on(self) -> Option<usize> {
        match self {
            Self::Thread(word, _) | Self::Program(word) => Some(word),
            #[cfg(feature = "app-link-lend")]
            Self::Commit => None,
        }
    }

    /// Whether what this one takes of the table may be let go of on its thread.
    fn lets_go(self) -> bool {
        !(ONE_THREAD_LETS_GO && matches!(self, Self::Program(_)))
    }

    /// The word of its thread, 0 for one that makes no call.
    fn word(self) -> usize {
        match self {
            Self::Thread(word, _) | Self::Program(word) => word,
            #[cfg(feature = "app-link-lend")]
            Self::Commit => 0,
        }
    }

    /// Where the calls it makes into the program are counted: nobody's for a call of the program's
    /// own, which holds nothing of a session's.
    fn calls_at(self) -> CallsAt {
        match self {
            Self::Thread(_, calls_at) => calls_at,
            Self::Program(_) => CallsAt::NOBODY,
            #[cfg(feature = "app-link-lend")]
            Self::Commit => CallsAt::NOBODY,
        }
    }
}

/// What a hold of the table took of what is due ([`AppTransport::take_due`]).
enum Taken {
    /// Nothing is due: the perform ended in that hold.
    Done,
    /// The last thing due, a wake: the perform ended in that hold, and the wake is made after it.
    Last(Waker),
    /// A thing due, more of which may follow it.
    Next(Due),
}

impl AppTransport {
    /// A transport over `port`, whose links are `table`'s, held under the platform's lock.
    pub fn new(table: AppLinkTable, port: PortCalls) -> Self {
        Self {
            table: ThreadsLock::new(table),
            port,
            thread: None,
            drive: AtomicUsize::new(0),
            calls_owed: AtomicBool::new(false),
            out: AtomicU32::new(0),
            ready: ReadyWord::new(),
        }
    }

    /// The transport, able to carry sessions driven each on one thread, which `thread` names: the
    /// ABI's word for the calling thread, never 0, that no other thread has while this one runs.
    pub fn with_thread_reader(mut self, thread: fn() -> usize) -> Self {
        self.thread = Some(thread);
        self
    }

    /// The word of the calling thread, 0 for a transport given no reader.
    pub fn caller(&self) -> usize {
        self.thread.map_or(0, |thread| thread())
    }

    /// A session driven on the thread whose word is `word` is over, its links let go of: what other
    /// threads left due for them is performed on the calling one. Called from another thread, it
    /// takes that one for gone, and performs on its own what is due for every link let go of there.
    pub fn end_drive(&self, word: usize) {
        if self.caller() != word {
            self.with(|table| table.end_drive(word));
        }
        self.settle();
    }

    /// A call into the program is out from here until [`Self::returned`]: both in a hold of the
    /// table.
    #[inline(always)]
    fn called(&self) {
        let out = self.out.load(Ordering::Relaxed);
        self.out.store(out.wrapping_add(1), Ordering::Relaxed);
    }

    /// The call into the program on `link` that is made next ([`Unanswered`]).
    #[inline(always)]
    fn unanswered(&self, link: LinkHandle, due_at: Option<CallsAt>) -> Unanswered<'_> {
        Unanswered {
            transport: self,
            link,
            due_at,
        }
    }

    #[inline(always)]
    fn returned(&self) {
        let out = self.out.load(Ordering::Relaxed);
        self.out.store(out.wrapping_sub(1), Ordering::Relaxed);
    }

    /// Whether the thread whose word is `word`, the calling one's as its caller read it, is inside a
    /// call into the program, for whichever session's link it was made: a step of any session from
    /// there would re-enter what made the call. Never for a transport given no reader, whose calls
    /// name no thread.
    pub fn in_program_call(&self, word: usize) -> bool {
        // Read with no hold: a call of the thread's own was counted by it.
        self.out.load(Ordering::Relaxed) != 0
            && word != 0
            && self.with(|table| table.is_calling_any(word))
    }

    /// Whether the calling thread is inside a call into the program made for the session whose
    /// links' calls `calls_at` counts, asked once that count holds one: a call is
    /// named with the thread it is made on. Of a transport given no reader of the thread, a call out
    /// is taken as the calling thread's.
    pub fn calls_program_for(&self, calls_at: CallsAt) -> bool {
        self.with(|table| table.calls_for(calls_at, self.caller()))
    }

    /// Whether a wait for a program event on `link` must be a look of no time: the program may hand
    /// the events of a session it drives in on the drive thread alone, after the call that would
    /// wait. A transport given no reader carries no such session.
    pub fn waits_are_looks(&self, link: LinkHandle) -> bool {
        self.thread.is_some() && self.with(|table| table.is_driven(link))
    }

    /// Whether what the calling thread sends on `link` waits for a step of the program's
    /// (`HeldTable::left_to_step`). A transport given no reader carries no such link.
    ///
    /// A link known to be `stepped` is answered with no hold of the table while one thread drives
    /// every link the program drives. Its row's thread was told before its open returned the link,
    /// so whoever asks of it reads that thread's word or that several drive links. Of the word the
    /// calling thread learns only whether it is its own: no other thread's doing changes that.
    pub fn left_to_step(&self, link: LinkHandle, stepped: bool) -> Option<bool> {
        let thread = self.thread?();
        if stepped {
            let drive = self.drive.load(Ordering::Acquire);
            if drive != DRIVES_APART {
                return Some(drive != thread);
            }
        }
        self.with(|table| table.left_to_step(link, thread))
    }

    /// The program drives a link on the thread whose word is `thread`: told in the hold of the
    /// table that takes the link. One accepted on it is driven there too, which this told.
    fn drives_on(&self, thread: usize) {
        let told = self.drive.load(Ordering::Relaxed);
        if told != thread {
            let word = if told == 0 { thread } else { DRIVES_APART };
            self.drive.store(word, Ordering::Release);
        }
    }

    /// What the program hands with every group datagram of this transport
    /// ([`AppLinkTable::state_datagram_facts`]).
    pub fn datagram_facts(&self) -> DatagramFacts {
        self.with(|table| table.datagram_facts())
    }

    /// The group datagrams handed with a destination no open group link kept, dropped since the
    /// last take ([`AppLinkTable::take_datagrams_for_no_link`]).
    pub fn take_datagrams_for_no_link(&self) -> u32 {
        self.with(|table| table.take_datagrams_for_no_link())
    }

    /// Perform the closes and drained that a thread that may not call the program for their links
    /// left due ([`Self::perform`]), those the calling thread may make. The drive thread of a session
    /// settles at each step; another thread leaves that session's due.
    #[inline]
    pub fn settle(&self) {
        if self.calls_owed.load(Ordering::Acquire) {
            self.settle_owed();
        }
    }

    /// [`Self::settle`] once the calls are owed: out of line, as a step that owes nothing does
    /// not take it.
    #[cold]
    #[inline(never)]
    fn settle_owed(&self) {
        let word = self.caller();
        // Made by a caller that holds nothing of a session's: a session settles before its step.
        let by = Performer::Thread(word, CallsAt::NOBODY);
        let mut retired = None;
        let first = self.with(|table| self.take_due(table, by, &mut retired));
        self.perform_from(by, first, retired);
    }

    /// Run `f` on the table with the lock held, and hand back what it returns, which is released
    /// after the lock is.
    pub fn with<R>(&self, f: impl FnOnce(&mut HeldTable<'_>) -> R) -> R {
        self.table.with(|table| f(&mut table.held(&self.ready)))
    }

    /// Do what a table method asked for on `link`, for the session of it, with the lock let go: the program's close of each link
    /// due, the drained links told to the program, then the wakes, each taken from the table in
    /// turn ([`AppLinkTable::next_due`]), so nothing is collected to do it. What a close's report
    /// makes due is done in the same turn.
    ///
    /// The closes and drained of a link whose session is driven on another thread stay due for that
    /// one ([`Self::settle`]).
    #[inline(always)]
    pub fn perform(&self, link: LinkHandle, effects: Effects) {
        if !effects.is_empty() {
            self.perform_due(link);
        }
    }

    /// [`Self::perform`] of a table method that left something due.
    // Out of line: a send's frame holds none of what is due. Behind the call that leaves nothing,
    // as in `Self::held_then_performed`.
    #[cold]
    #[inline(never)]
    fn perform_due(&self, link: LinkHandle) {
        let caller = self.caller();
        let mut retired = None;
        let (by, first) = self.with(|table| {
            let by = Performer::Thread(caller, table.calls_at(link));
            (by, self.take_due(table, by, &mut retired))
        });
        self.perform_from(by, first, retired);
    }

    /// Run `f`, a call of the program's, on the table with the lock held and do what it left due
    /// ([`Self::perform`]) on the calling thread, the first of it taken in the same hold: a call
    /// that leaves one wake, or none, holds the lock once.
    fn held_then_performed<T>(&self, f: impl FnOnce(&mut HeldTable<'_>) -> (T, Effects)) -> T {
        let mut retired = None;
        let mut by = Performer::Program(0);
        // What a call leaves due is a call into the program or a wake of a waiter, beside whose cost
        // the way to it is nothing: it lies behind the call that leaves none.
        let (value, first) = self.with(|table| {
            let (value, effects) = f(table);
            if effects.is_empty() {
                return (value, None);
            }
            core::hint::cold_path();
            by = Performer::Program(self.caller());
            (value, Some(self.take_due(table, by, &mut retired)))
        });
        if let Some(first) = first {
            core::hint::cold_path();
            self.perform_from(by, first, retired);
        }
        value
    }

    /// Take the next thing due for `by` in this hold of the table. The hold that finds nothing past
    /// what it takes ends the perform: a call another thread alone may make is left for that one's
    /// settle, one behind a call out for the end of that, and the runs retired meanwhile
    /// go to `retired`, whose keeps go back once the hold is let go. One that lets go of nothing
    /// ([`Performer::lets_go`]) leaves the wakes and those runs for a settle too.
    fn take_due(
        &self,
        table: &mut HeldTable<'_>,
        by: Performer,
        retired: &mut Option<Retired>,
    ) -> Taken {
        let calls_on = by.calls_on();
        let lets_go = by.lets_go();
        let taken = match table.next_due_of(calls_on, lets_go) {
            None => Taken::Done,
            Some(Due::Wake(waker)) if !table.has_due_of(calls_on.is_some(), lets_go) => {
                Taken::Last(waker)
            }
            Some(due) => {
                if let Due::Close(link) | Due::Drained(link) = due {
                    self.called();
                    table.due_begun(link, by.word(), by.calls_at());
                }
                return Taken::Next(due);
            }
        };
        let left = !lets_go && table.owes_letting_go();
        self.calls_owed
            .store(left || table.owes_calls(), Ordering::Release);
        if lets_go {
            *retired = Some(table.take_retired());
        }
        taken
    }

    /// Do `first` and what is due after it for `by`, each with the lock let go; the report of a
    /// call and the take of what follows it are one hold.
    fn perform_from(&self, by: Performer, first: Taken, mut retired: Option<Retired>) {
        let mut next = first;
        loop {
            let due = match next {
                Taken::Done => break,
                Taken::Last(waker) => {
                    waker.wake();
                    break;
                }
                Taken::Next(due) => due,
            };
            next = match due {
                Due::Close(link) => {
                    let out = self.unanswered(link, Some(by.calls_at()));
                    self.port.close(link);
                    out.answered();
                    // What the report makes due is the table's, and the take that follows finds it.
                    self.with(|table| {
                        self.returned();
                        table.due_ended(link, by.calls_at());
                        let _ = table.close_done(link);
                        self.take_due(table, by, &mut retired)
                    })
                }
                Due::Drained(link) => {
                    let out = self.unanswered(link, Some(by.calls_at()));
                    self.port.drained(link);
                    out.answered();
                    self.with(|table| {
                        self.returned();
                        table.due_ended(link, by.calls_at());
                        let _ = table.drained_done(link);
                        self.take_due(table, by, &mut retired)
                    })
                }
                Due::Wake(waker) => {
                    waker.wake();
                    self.with(|table| self.take_due(table, by, &mut retired))
                }
            };
        }
        drop(retired);
    }

    /// Whether what `interest` asks of `link` is there now, under the table's lock alone and never
    /// the session's: [`HeldTable::wait_link`], whose waker is woken by the call of the program's
    /// that brings it, outside the lock ([`Self::perform`]). A stale `link` answers `true` at once.
    pub fn wait_link(&self, link: LinkHandle, interest: LinkInterest, waker: &Waker) -> bool {
        self.with(|table| table.wait_link(link, interest, Some(waker)))
    }

    /// Offer the program `bytes` on `link` once, as far as it takes them now, a send the table
    /// answers a retry of made again. The gate and the thread's leave to call are one hold of the
    /// table, and the answer another, so a send is two crossings, and the call is counted as out in
    /// them. What an answer left due, which few do, is taken in a hold of its
    /// own ([`Self::perform`]), so nothing of it lies on the frame the program's send stands on.
    /// On a thread that may not call the program for the link nothing of it is
    /// marked and the program is not called ([`Sent::NotHere`]).
    pub fn send_once(&self, link: LinkHandle, bytes: &[u8]) -> Sent {
        self.send_by(link, bytes, None)
    }

    /// [`Self::send_once`] with the `waker` woken as the link takes a send again, kept where it does
    /// not now: another thread's call out on it returned ([`Sent::Behind`]), or room came.
    pub fn send_by(&self, link: LinkHandle, bytes: &[u8], waker: Option<&Waker>) -> Sent {
        let word = if NAMES_CALLER { self.caller() } else { 0 };
        loop {
            let (gate, within) = self.with(|table| {
                let caller = || if NAMES_CALLER { word } else { self.caller() };
                let gate = table.begin_send_by(link, caller, waker);
                if matches!(gate, SendGate::Go(_)) {
                    self.called();
                }
                (gate, gate == SendGate::Busy && table.is_calling(link, word))
            });
            let ticket = match gate {
                SendGate::Go(ticket) => ticket,
                SendGate::NotHere => return Sent::NotHere,
                SendGate::Closed => return Sent::Closed,
                SendGate::Busy if within => return Sent::Within,
                SendGate::Busy => return Sent::Behind,
                SendGate::Blocked | SendGate::Opening => return Sent::NotNow,
            };
            let out = self.unanswered(link, None);
            let answer = self.port.send(link, bytes);
            out.answered();
            let (step, effects) = self.with(|table| {
                self.returned();
                table.send_answered(ticket, bytes.len(), answer)
            });
            self.perform(link, effects);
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
        self.held_then_performed(|table| answered(table.received(link, bytes, source)))
    }

    /// [`Self::received`] with what the program hands with the datagram: a group datagram with a
    /// destination goes to the group links that keep it ([`HeldTable::received_meta`]).
    pub fn received_meta(
        &self,
        link: LinkHandle,
        bytes: &[u8],
        meta: DatagramMeta<'_>,
    ) -> Result<(), InboundRefusal> {
        self.held_then_performed(|table| answered(table.received_meta(link, bytes, meta)))
    }

    /// Lend the program's stack the place the next bytes of stream `link` are received into
    /// ([`HeldTable::lend_place`]).
    #[cfg(feature = "app-link-lend")]
    pub fn lend_place(&self, link: LinkHandle) -> Result<LentPlace, InboundRefusal> {
        self.with(|table| table.lend_place(link))
    }

    /// The stack wrote `taken` bytes into the place lent of `link` as `loan` and writes there no
    /// more ([`HeldTable::commit_place`]): `None` for a loan that is not out, else what the commit
    /// that ended it answers. The session is woken, and no call into the program is made: one due
    /// meanwhile stays for whoever left it.
    #[cfg(feature = "app-link-lend")]
    pub fn commit_place(&self, link: LinkHandle, loan: u64, taken: usize) -> Option<Committed> {
        let mut retired = None;
        let (answer, first) = self.with(|table| {
            let (answer, effects) = table.commit_place(link, loan, taken);
            let first = (!effects.is_empty())
                .then(|| self.take_due(table, Performer::Commit, &mut retired));
            (answer, first)
        });
        if let Some(first) = first {
            self.perform_from(Performer::Commit, first, retired);
        }
        answer
    }

    /// The program says `event` happened to `link`.
    pub fn event(&self, link: LinkHandle, event: ProgramEvent) -> Result<(), InboundRefusal> {
        self.held_then_performed(|table| answered(table.event(link, event)))
    }

    /// The program says `link` failed for `cause`: stated and closed in one step under the
    /// table's lock ([`HeldTable::fail`]), so no reach of the session finds the link ended
    /// before its cause is there.
    pub fn failed(
        &self,
        link: LinkHandle,
        cause: crate::link::LinkCause,
    ) -> Result<(), InboundRefusal> {
        self.held_then_performed(|table| answered(table.fail(link, cause)))
    }

    /// The program accepted a stream on `listener`, whose remote end it names `remote`: the
    /// handle of the new link, which it uses for the stream from here on.
    pub fn accepted(
        &self,
        listener: LinkHandle,
        remote: &str,
    ) -> Result<LinkHandle, InboundRefusal> {
        self.held_then_performed(|table| match table.accepted(listener, remote) {
            Ok((link, effects)) => (Ok(link), effects),
            Err(refusal) => (Err(refusal), Effects::default()),
        })
    }

    /// Reserve a link of `kind` for `locator`, which queues at most `queue` bytes in each
    /// direction ([`HeldTable::reserve`]), and ask the program to open it, the lock let go
    /// while it does: the link's handle, whose standing [`HeldTable::poll_open`] reads. The link
    /// is refused with the open not asked for a locator past its kind's bound ([`AppLinkKind::longest_locator`]), whichever
    /// engine names it: a port then holds every locator it is handed in a row of
    /// [`AppLinkKind::LONGEST_LOCATOR`] bytes.
    pub fn begin_open(&self, kind: AppLinkKind, locator: &str, queue: Quota) -> LinkHandle {
        // Refused by a heap with no room alone, with the handle of no link.
        self.open_in(kind, locator, queue, None, CallsAt::NOBODY, 0)
            .unwrap_or_default()
    }

    /// [`Self::begin_open`], in a row of `lender`'s for a link of a session that lent the table
    /// some ([`HeldTable::reserve_open_lent`]): refused, with the program not asked, when every
    /// one of them holds a link and when the heap has no room for it. For a session driven on the thread whose word is `drive`, 0 for one
    /// the library drives, an open on any other is refused, the program not asked.
    fn open_in(
        &self,
        kind: AppLinkKind,
        locator: &str,
        queue: Quota,
        lender: Option<Lender>,
        calls_at: CallsAt,
        drive: usize,
    ) -> Result<LinkHandle, LinkOpenError> {
        // What a call of the program's left for the library to let go of, where no session's step
        // settles: a row this open takes may lie in a run that one retired.
        if ONE_THREAD_LETS_GO {
            self.settle();
        }
        let caller = if NAMES_CALLER || drive != 0 {
            self.caller()
        } else {
            0
        };
        let handle = self.with(|table| {
            let handle = table.open_row(kind, queue, lender, locator, calls_at, caller)?;
            if drive != 0 {
                table.drive_on(handle, drive);
                self.drives_on(drive);
            }
            self.called();
            Ok(handle)
        })?;
        self.ask_open(handle, kind, locator, drive == 0 || drive == caller);
        Ok(handle)
    }

    /// Ask the program to open `handle`, whose row holds what it says meanwhile, and keep what it
    /// answered: refused, the program not asked, on a thread that may not call it (`here`). What the answer leaves due, which is nothing unless the link was waited on or let
    /// go of inside the call, is taken in a hold of its own ([`Self::perform`]), so nothing of it
    /// lies on the frame the program's open and the link's machine stand on.
    // Out of line: the row is taken, which may map its memory, on a frame that holds none of this.
    #[inline(never)]
    fn ask_open(&self, handle: LinkHandle, kind: AppLinkKind, locator: &str, here: bool) {
        let answer = if locator.len() > kind.longest_locator() {
            ProgramOpen::Refused
        } else if here {
            let out = self.unanswered(handle, None);
            let answer = self.port.open(handle, kind, locator);
            out.answered();
            answer
        } else {
            ProgramOpen::Refused
        };
        let effects = self.with(|table| {
            self.returned();
            table.opened(handle, answer)
        });
        self.perform(handle, effects);
    }

    /// The session lets `link` go: a link that is not closed is closed on the program.
    pub fn release(&self, link: LinkHandle) {
        let caller = self.caller();
        let mut retired = None;
        // Read before the release, which leaves the link no session.
        let (by, first) = self.with(|table| {
            let by = Performer::Thread(caller, table.calls_at(link));
            let effects = table.release(link);
            let first = (!effects.is_empty()).then(|| self.take_due(table, by, &mut retired));
            (by, first)
        });
        if let Some(first) = first {
            self.perform_from(by, first, retired);
        }
    }
}

/// A program's call the table answered with `answer`, as [`AppTransport::held_then_performed`]
/// takes it: nothing due where it was refused.
fn answered(answer: Result<Effects, InboundRefusal>) -> (Result<(), InboundRefusal>, Effects) {
    match answer {
        Ok(effects) => (Ok(()), effects),
        Err(refusal) => (Err(refusal), Effects::default()),
    }
}

/// The bytes of a transport's storage, which a C program gives the door that makes its transport:
/// room for the transport and the count of its holds, on a 64-bit target, the largest. One size on
/// every target: the storage of a 32-bit one is the 64-bit one's, so a program's storage is one size
/// whichever target its library is built for. A program is compiled with it, so a transport that
/// shrinks leaves it as it is.
pub const TRANSPORT_STORAGE_BYTES: usize = 200;

/// Where a transport lies ([`StorageHold::place`]): storage of the program's, which the transport
/// and the count of its holds lie in until the last hold goes; the program's drop then says it is
/// the program's again. An ABI whose programs are compiled with another size states its `WORDS`.
#[cfg(target_has_atomic = "ptr")]
#[repr(C)]
pub struct TransportStorage<const WORDS: usize = { TRANSPORT_STORAGE_BYTES / 8 }> {
    words: UnsafeCell<[u64; WORDS]>,
}

#[cfg(target_has_atomic = "ptr")]
impl<const WORDS: usize> TransportStorage<WORDS> {
    /// Storage all zero.
    pub const fn new() -> Self {
        Self {
            words: UnsafeCell::new([0; WORDS]),
        }
    }
}

// SAFETY: the storage is written only through the transport placed in it, which is `Sync`, and at
// its place, before any hold of it exists.
#[cfg(target_has_atomic = "ptr")]
unsafe impl<const WORDS: usize> Sync for TransportStorage<WORDS> {}

#[cfg(target_has_atomic = "ptr")]
impl<const WORDS: usize> Default for TransportStorage<WORDS> {
    fn default() -> Self {
        Self::new()
    }
}

/// A hold of a transport, as a door's handle, a config and each session keep one: a clone is
/// another hold, and the transport goes, and the program's drop runs, with the last.
#[cfg(target_has_atomic = "ptr")]
pub type TransportHold = StorageHold<AppTransport>;

#[cfg(target_has_atomic = "ptr")]
impl AppTransport {
    /// A transport over a Rust program's `port`, whose links are `table`'s, naming the calling
    /// thread by `thread` where the caller has such a reader ([`Self::with_thread_reader`]). The
    /// port and the transport's storage are one block of the heap, which the port's drop lets go
    /// of with the last hold; the port is called through the calls a C program's are
    /// ([`PortCalls`]).
    pub fn over_port<P: AppPort + 'static>(
        table: AppLinkTable,
        port: P,
        thread: Option<fn() -> usize>,
    ) -> TransportHold {
        /// The port and the storage its transport lies in; the port first, so the block's address
        /// is the port's.
        #[repr(C)]
        struct Block<Q> {
            port: Q,
            storage: TransportStorage,
        }
        unsafe extern "C-unwind" fn let_go<Q>(context: *mut c_void) {
            // SAFETY: the block `over_port` let go of, taken back once, by the drop of the transport
            // that lay in it, moved out of it before it is dropped.
            drop(unsafe { Box::from_raw(context.cast::<Block<Q>>()) });
        }
        let block = Box::into_raw(Box::new(Block {
            port,
            storage: TransportStorage::new(),
        }));
        let transport = Self::new(table, PortCalls::of_port(block.cast::<P>(), let_go::<P>));
        let transport = match thread {
            Some(thread) => transport.with_thread_reader(thread),
            None => transport,
        };
        // SAFETY: the storage is the block's, which stays where it is until the port's drop, run
        // by the last hold's.
        unsafe { StorageHold::place(core::ptr::addr_of_mut!((*block).storage), transport) }
    }
}

/// A transport as one session opens its links over it: the transport, and the most bytes each
/// link the session opens queues in either direction, the session's `APP_LINK_QUEUE_BYTES`. One
/// transport may carry the links of several sessions, each link held to its own session's bound.
#[cfg(target_has_atomic = "ptr")]
#[derive(Clone)]
pub struct SessionTransport {
    /// The transport.
    pub transport: TransportHold,
    /// The bound of each link the session opens over it.
    pub queue: Quota,
    /// The session's lend of rows to the transport's table ([`Self::lend_rows`]), which every
    /// link it opens takes a row of; `None` while it lent none, when each link takes a row of the
    /// heap.
    pub rows: Option<Lender>,
    /// The session's word, which counts the calls into the program each link it opens makes
    /// ([`Self::lend_word`]); nobody's until it is lent.
    pub calls_at: CallsAt,
    /// The word of the thread the program drives the session on ([`Self::driven_on`]), 0 for a
    /// session the library drives.
    pub drive: usize,
}

/// A session's lend of rows to its transport's table ([`SessionTransport::lend_rows`]), withdrawn
/// when it drops. What the storage the rows lie in stands by is the table's, kept with the rows
/// until the last of their links is done, so the storage cannot go back before the rows do,
/// whatever order the session's parts go in: an open that is refused lets go of its arena before
/// the links it was handed. A lease forgotten keeps the rows lent.
#[cfg(target_has_atomic = "ptr")]
pub struct RowsLease {
    transport: TransportHold,
    lender: Lender,
}

impl AppTransport {
    /// Whether the link of `handle` may have something to read: input, a link accepted, the
    /// answer to its open or its end, read with no hold of the table from the word every link of
    /// it is marked in, whichever rows the link lies in. It stands until a read leaves the link
    /// with none, so one seen and not read is seen again; a link that shares the word's last bit
    /// with others is always marked, and the table is asked for it.
    pub fn marked(&self, handle: LinkHandle) -> bool {
        self.ready.marked(handle)
    }

    /// The bit of [`Self::marks`] the link of `handle` is marked by, for as long as it is open
    /// ([`Self::marked`]).
    pub fn mark_of(&self, handle: LinkHandle) -> u32 {
        ReadyWord::bit_of(handle)
    }

    /// The marks of every link of the transport ([`Self::marked`]), read once.
    pub fn marks(&self) -> u32 {
        self.ready.marks()
    }
}

#[cfg(target_has_atomic = "ptr")]
impl Drop for RowsLease {
    fn drop(&mut self) {
        let lender = self.lender;
        // A run no link holds retires at once; what it kept goes back after the lock.
        let retired = self.transport.with(|table| {
            table.withdraw(lender);
            table.take_retired()
        });
        drop(retired);
    }
}

#[cfg(target_has_atomic = "ptr")]
impl SessionTransport {
    /// `transport` as a session whose limits are `limits` opens its links over it.
    pub fn new(transport: TransportHold, limits: &SessionLimits) -> Self {
        Self {
            transport,
            queue: limits.app_link_queue_bytes(),
            rows: None,
            calls_at: CallsAt::NOBODY,
            drive: 0,
        }
    }

    /// The same transport for a session the program drives on the thread whose word is `thread`, as
    /// the transport's reader names it ([`AppTransport::caller`]): every link opened from now on, and
    /// every one accepted on one of them, is called for on that thread alone.
    #[must_use]
    pub fn driven_on(mut self, thread: usize) -> Self {
        self.drive = thread;
        self
    }

    /// Count in `word`, the session's, the calls into the program every link opened from now on
    /// makes, and every one a listener opened from now on accepts.
    ///
    /// # Safety
    /// As [`CallsAt::of`]'s, for each of those links.
    pub unsafe fn lend_word(&mut self, word: core::ptr::NonNull<LinkCallsWord>) {
        // SAFETY: the caller's.
        self.calls_at = unsafe { CallsAt::of(word) };
    }

    /// Take now, in the transport's table, the room for the rows of the session's `links` links
    /// and `ports` ports ([`AppLinkTable::count_rows`]): no link or port it opens later grows it.
    pub fn count_rows(&self, links: usize, ports: usize) {
        self.transport.with(|table| table.count_rows(links, ports));
    }

    /// Lend the transport's table `queues`, storage of the session's, as the rows of its links:
    /// every link the session opens from now on, and every one the
    /// program accepts on its listeners, takes one of them and none past them. Storage of no row,
    /// rows held to a bound narrower than the session's, or a lend while every tag of the table is
    /// a linked run's, is lent nothing, and the session's links take rows of the heap; what kept
    /// it goes back at once. The table keeps the rows' keep until the last of their links is done,
    /// and the lease withdraws them when it drops.
    pub fn lend_rows<K: KeepsStorage>(&mut self, lent: KeptQueues<K>) -> Option<RowsLease> {
        let KeptQueues { queues, hold } = lent;
        let QueueRows { rows, queue, .. } = queues.links();
        debug_assert_eq!(
            queue, self.queue,
            "the session's rows are laid out to its own bound"
        );
        if rows == 0 || LentQueues::row_bytes(queue) < LentQueues::row_bytes(self.queue) {
            return None;
        }
        // A keep the table does not take goes back as `hold` drops, after the lock.
        let mut hold = Some(hold);
        let lender = self
            .transport
            .with(|table| table.lend_rows(queues, || hold.take().and_then(RunKeep::of)))?;
        self.rows = Some(lender);
        Some(RowsLease {
            transport: self.transport.clone(),
            lender,
        })
    }

    /// [`AppTransport::begin_open`] of a link held to the session's bound, in a row of the
    /// session's where it lent the table some ([`Self::lend_rows`]): refused, the program not
    /// asked, as exhausted when every one of them holds a link and as out of memory when the heap has
    /// no room for it.
    pub fn begin_open(
        &self,
        kind: AppLinkKind,
        locator: &str,
    ) -> Result<LinkHandle, LinkOpenError> {
        self.transport.open_in(
            kind,
            locator,
            self.queue,
            self.rows,
            self.calls_at,
            self.drive,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app_link_table::TestSpan;
    use crate::atomic::AtomicUsize;
    use alloc::string::String;
    use alloc::sync::Arc;
    use alloc::vec::Vec;
    use wz_host_sync::Mutex;

    #[derive(Default)]
    struct Calls {
        opens: Mutex<Vec<LinkHandle>>,
        /// The locator of each open asked, in order.
        locators: Mutex<Vec<String>>,
        closes: Mutex<Vec<LinkHandle>>,
        drained: Mutex<Vec<LinkHandle>>,
        /// What the program does inside its next close, once.
        on_close: Mutex<Option<Box<dyn FnOnce() + Send>>>,
        /// What the program does inside its next open, once, handed the link.
        on_open: Mutex<Option<OnOpen>>,
    }

    type OnOpen = Box<dyn FnOnce(LinkHandle) + Send>;

    struct Port(Arc<Calls>);

    impl AppPort for Port {
        fn open(&self, link: LinkHandle, _kind: AppLinkKind, locator: &str) -> ProgramOpen {
            self.0.opens.lock().push(link);
            self.0.locators.lock().push(locator.into());
            let inside = self.0.on_open.lock().take();
            if let Some(inside) = inside {
                inside(link);
            }
            ProgramOpen::Up
        }
        fn send(&self, _link: LinkHandle, bytes: &[u8]) -> ProgramSend {
            ProgramSend::Wrote(bytes.len())
        }
        fn close(&self, link: LinkHandle) {
            self.0.closes.lock().push(link);
            let inside = self.0.on_close.lock().take();
            if let Some(inside) = inside {
                inside();
            }
        }
        fn drained(&self, link: LinkHandle) {
            self.0.drained.lock().push(link);
        }
    }

    fn transport() -> (Arc<Calls>, TransportHold) {
        let calls = Arc::new(Calls::default());
        let transport =
            AppTransport::over_port(AppLinkTable::new(), Port(Arc::clone(&calls)), None);
        (calls, transport)
    }

    /// A transport over `Port` whose calling thread `thread` names.
    fn read_by(thread: fn() -> usize) -> (Arc<Calls>, TransportHold) {
        let calls = Arc::new(Calls::default());
        let transport =
            AppTransport::over_port(AppLinkTable::new(), Port(Arc::clone(&calls)), Some(thread));
        (calls, transport)
    }

    /// The word of the thread a test drives its transport on, which it poses as unless it says
    /// otherwise.
    const DRIVE: usize = 1;
    /// The word of another thread of the program's.
    const OTHER: usize = 2;

    std::thread_local! {
        /// The word the calling thread poses as (`posed`).
        static POSED: core::cell::Cell<usize> = const { core::cell::Cell::new(DRIVE) };
    }

    /// What `f` answers with the calling thread posing as another of the program's.
    fn elsewhere<R>(f: impl FnOnce() -> R) -> R {
        let own = POSED.replace(OTHER);
        let answer = f();
        POSED.set(own);
        answer
    }

    /// The word the calling thread poses as, so one thread of a test is the drive thread and
    /// another in turn, every hold of the table in the order the test makes it.
    fn posed() -> usize {
        POSED.get()
    }

    /// A transport over `Port` that can carry sessions the program drives.
    fn bindable() -> (Arc<Calls>, TransportHold) {
        read_by(posed)
    }

    /// A stream link of `transport`, opened from the calling thread.
    fn open(transport: &AppTransport) -> LinkHandle {
        transport.begin_open(
            AppLinkKind::StreamDial,
            "tcp/192.0.2.1:7447",
            Quota::at_most(64),
        )
    }

    /// A stream link of a session of `transport`'s driven on `DRIVE`, opened from the calling thread.
    fn open_driven(transport: &TransportHold) -> LinkHandle {
        driven(transport)
            .begin_open(AppLinkKind::StreamDial, "tcp/192.0.2.1:7447")
            .expect("a row of the heap")
    }

    /// `transport` as a session the program drives on `DRIVE` opens links over it.
    fn driven(transport: &TransportHold) -> SessionTransport {
        SessionTransport {
            transport: transport.clone(),
            queue: Quota::at_most(64),
            rows: None,
            calls_at: CallsAt::NOBODY,
            drive: 0,
        }
        .driven_on(DRIVE)
    }

    /// A session that lent its transport rows opens its links in them alone: once every one holds
    /// a link, an open is refused with the port never asked. Its lease withdraws the rows when it
    /// drops: a link still in one reads in it until its close is done, when the rows leave the
    /// table. Turned red by an open of a lent session that takes a row of the heap, a lease whose
    /// drop takes the row from a link still in it, or rows that stay past their last link.
    #[test]
    fn a_session_opens_in_the_rows_it_lent_and_its_lease_withdraws_them() {
        let queue = Quota::at_most(64);
        let (storage, queues) = TestSpan::lend(1, 0, queue);
        let (calls, transport) = transport();
        let mut session = SessionTransport {
            transport,
            queue,
            rows: None,
            calls_at: CallsAt::NOBODY,
            drive: 0,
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
            Err(LinkOpenError::Exhausted),
            "no row left"
        );
        assert_eq!(
            calls.opens.lock().as_slice(),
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
        assert!(session
            .transport
            .with(|table| table.received(link, b"d", None))
            .is_ok());
        assert_eq!(
            storage.queues().get(..4),
            Some(&b"abcd"[..]),
            "the link reads in its row past the lease"
        );
        session.transport.release(link);
        assert_eq!(calls.closes.lock().as_slice(), [link]);
        assert_eq!(
            session.transport.with(|table| table.lent_rows()),
            0,
            "the rows left with the link's close"
        );
    }

    /// What a session's storage stands by goes after its rows left the table, and only then, with
    /// no lock of the table held: the storage itself is the hold here, which reads the table as it
    /// goes. With no link in the rows it goes as the lease drops; with one, once that link's close
    /// is done. CONTROL: the lease standing, the hold is not dropped and the table holds the row.
    /// Turned red by a hold dropped before its rows left the table, one dropped under the table's
    /// lock, which the hold's read then waits on, and one kept past the last link.
    #[test]
    fn a_lease_gives_the_storage_back_after_its_rows() {
        /// The storage of a lend, which notes the rows the table reaches as it goes.
        struct Noting {
            _storage: TestSpan,
            transport: TransportHold,
            rows_left: Arc<Mutex<Option<usize>>>,
        }

        impl KeepsStorage for Noting {
            fn into_word(self) -> Option<core::ptr::NonNull<()>> {
                Some(core::ptr::NonNull::from(Box::leak(Box::new(self))).cast())
            }

            unsafe fn let_go(word: core::ptr::NonNull<()>) {
                // SAFETY: the box `into_word` leaked, given back once.
                drop(unsafe { Box::from_raw(word.as_ptr().cast::<Noting>()) });
            }
        }

        impl Drop for Noting {
            fn drop(&mut self) {
                let rows = self.transport.with(|table| table.lent_rows());
                *self.rows_left.lock() = Some(rows);
            }
        }

        let queue = Quota::at_most(64);
        let (_calls, transport) = transport();
        let mut session = SessionTransport {
            transport: transport.clone(),
            queue,
            rows: None,
            calls_at: CallsAt::NOBODY,
            drive: 0,
        };
        let lend = |session: &mut SessionTransport| {
            let (storage, queues) = TestSpan::lend(1, 0, queue);
            let rows_left = Arc::new(Mutex::new(None));
            let hold = Noting {
                _storage: storage,
                transport: transport.clone(),
                rows_left: Arc::clone(&rows_left),
            };
            // SAFETY: the hold owns the storage.
            let lease = session
                .lend_rows(unsafe { queues.kept_by(hold) })
                .expect("one row lent");
            (lease, rows_left)
        };

        let (lease, rows_left) = lend(&mut session);
        assert_eq!(transport.with(|table| table.lent_rows()), 1, "CONTROL");
        assert_eq!(*rows_left.lock(), None, "CONTROL: the hold stands");
        drop(lease);
        assert_eq!(
            *rows_left.lock(),
            Some(0),
            "the rows left the table before the storage went back"
        );

        let (lease, rows_left) = lend(&mut session);
        let link = session
            .begin_open(AppLinkKind::StreamDial, "tcp/192.0.2.1:7447")
            .expect("the lent row");
        drop(lease);
        assert_eq!(*rows_left.lock(), None, "the link keeps the hold");
        transport.release(link);
        assert_eq!(
            *rows_left.lock(),
            Some(0),
            "the hold went with the link's close, after its rows"
        );
    }

    /// A commit wakes the session and calls nothing of the program's: a `drained` of another link,
    /// due when the commit is made, stays for whoever left it, and is told then. Turned red by a
    /// commit that does what is due as the calling thread, which any other call of the program's
    /// into the transport does.
    #[cfg(feature = "app-link-lend")]
    #[test]
    fn a_commit_leaves_a_call_of_the_programs_that_is_due() {
        struct Woken(AtomicUsize);
        impl alloc::task::Wake for Woken {
            fn wake(self: Arc<Self>) {
                self.0.fetch_add(1, Ordering::SeqCst);
            }
        }

        let (calls, transport) = transport();
        let (link, other) = (open(&transport), open(&transport));
        transport.received(other, &[1; 64], None).expect("taken");
        assert_eq!(
            transport.received(other, b"x", None),
            Err(InboundRefusal::Full)
        );
        let left = transport.with(|table| {
            let _ = table.hold_stream(other, None);
            table.let_go_stream(other, 32).0
        });
        assert!(
            !left.is_empty(),
            "a place is free, and the program not told"
        );

        let woken = Arc::new(Woken(AtomicUsize::new(0)));
        let waker = Waker::from(Arc::clone(&woken));
        let _ = transport.with(|table| table.hold_stream(link, Some(&waker)));
        let place = transport.lend_place(link).expect("a place");
        // SAFETY: the place is lent to this test for as long as the loan is out.
        unsafe { place.at.write(7) };
        let next = transport.commit_place(link, place.loan, 1);
        let next = next.expect("out").expect("taken").expect("the other");
        assert_eq!(woken.0.load(Ordering::SeqCst), 1, "the session is woken");
        assert_eq!(transport.commit_place(link, next.loan, 0), Some(Ok(None)));
        assert_eq!(transport.commit_place(link, next.loan, 0), None);
        assert!(calls.drained.lock().is_empty());
        transport.perform(other, left);
        assert_eq!(calls.drained.lock().as_slice(), [other]);
    }

    /// Two sessions over one transport each open in the rows of their own storage, and the one
    /// that closes first, its link done, takes its rows back alone: its handle names nothing and
    /// no link of the table, the other session's or a session's on the heap, writes into the
    /// storage that went back, while the other session's link still lands in its own, past its
    /// own lease until it is done. Turned red by a withdraw that keeps the closed session's rows
    /// under another session's links, takes the other session's rows with it, or lets a later
    /// link take a row over the storage that went back.
    #[test]
    fn a_session_that_closes_takes_back_its_rows_alone_from_a_shared_transport() {
        let queue = Quota::at_most(64);
        let (mut first_storage, first_queues) = TestSpan::lend(1, 0, queue);
        let (second_storage, second_queues) = TestSpan::lend(1, 0, queue);
        let (_calls, transport) = transport();
        let session = || SessionTransport {
            transport: transport.clone(),
            queue,
            rows: None,
            calls_at: CallsAt::NOBODY,
            drive: 0,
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
        transport.release(gone);
        drop(first_lease);
        assert_eq!(
            transport.with(|table| table.lent_rows()),
            1,
            "its rows left"
        );
        // Whatever the table still wrote into the storage that went back would show here.
        first_storage.fill(0xa5);
        assert_eq!(
            transport.with(|table| table.received(gone, b"x", None)),
            Err(InboundRefusal::NoSuchLink),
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
            Err(LinkOpenError::Exhausted),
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
        assert!(
            transport
                .with(|table| table.received(kept, b"g", None))
                .is_ok(),
            "the other session's link keeps its row past its own lease"
        );
        transport.release(kept);
        assert_eq!(
            transport.with(|table| table.lent_rows()),
            0,
            "CONTROL: the other session's rows go with its link's close"
        );
    }

    /// Storage of no row is lent nothing: the session's links take rows of the heap. Turned red
    /// by a lend of no row that makes every open of the session refused.
    #[test]
    fn a_lend_of_no_row_leaves_the_session_on_the_heap() {
        let (_calls, transport) = transport();
        let queue = Quota::at_most(64);
        let mut session = SessionTransport {
            transport,
            queue,
            rows: None,
            calls_at: CallsAt::NOBODY,
            drive: 0,
        };
        // SAFETY: no row: nothing is reached through the pointer.
        let none =
            unsafe { LentQueues::over(core::ptr::NonNull::dangling(), QueueRows::of(0, 0, queue)) };
        // SAFETY: no row lies in it.
        assert!(session.lend_rows(unsafe { none.kept_by(()) }).is_none());
        assert_eq!(session.rows, None);
        assert!(session
            .begin_open(AppLinkKind::StreamDial, "tcp/192.0.2.1:7447")
            .is_ok());
    }

    /// The transport tells which links have something to read, however often it is asked, until
    /// each is read, whichever rows they lie in: the rows a session lent, two or more than the word
    /// has bits, and the heap's. Turned red by a link of a lent run marked in a word of its own
    /// (`Rows::find_marked`), two links open on one bit (`Rows::count_from`), or a look that lowers
    /// what it finds (`ReadyWord::marked`).
    #[test]
    fn the_transport_tells_which_links_have_something_to_read_until_they_are_read() {
        let queue = Quota::at_most(64);
        let (_storage, queues) = TestSpan::lend(2, 0, queue);
        let (_long_storage, long) = TestSpan::lend(33, 0, queue);
        let (_calls, transport) = transport();
        let over = || SessionTransport {
            transport: transport.clone(),
            queue,
            rows: None,
            calls_at: CallsAt::NOBODY,
            drive: 0,
        };
        let (mut two, mut many, heap) = (over(), over(), over());
        // SAFETY: the test holds the storage past the lease.
        let two_lease = two.lend_rows(unsafe { queues.kept_by(()) });
        // SAFETY: as above.
        let many_lease = many.lend_rows(unsafe { long.kept_by(()) });
        assert!(
            two_lease.is_some() && many_lease.is_some(),
            "CONTROL: both lent"
        );
        let dial = |session: &SessionTransport| {
            let dial = session
                .begin_open(AppLinkKind::StreamDial, "tcp/192.0.2.1:7447")
                .expect("a row");
            let _ = transport.with(|table| table.read_stream(dial, &mut [0u8; 8], None));
            dial
        };
        let links = [dial(&two), dial(&two), dial(&many), dial(&heap)];
        assert!(
            links.iter().all(|&link| !transport.marked(link)),
            "CONTROL: nothing came"
        );
        for &link in &links {
            transport.received(link, b"abc", None).unwrap();
            for _ in 0..2 {
                for &other in &links {
                    assert_eq!(transport.marked(other), other == link);
                }
            }
            let _ = transport.with(|table| table.read_stream(link, &mut [0u8; 8], None));
            assert!(!transport.marked(link), "read empty");
        }
        drop((two_lease, many_lease));
    }

    /// The word the links are marked in lies outside the table's bytes, which every hold reaches
    /// as its one reach, so a look that reads it with no hold reads it through no reach a later
    /// hold ended: a mark read after the holds that raised and lowered it reads what they wrote.
    /// The interpreter's lane (Vmiri) reads the reads themselves. Turned red by the word kept in
    /// the table (`Rows`), whose bytes then hold it.
    #[test]
    fn the_word_lies_where_no_hold_of_the_table_reaches() {
        let (_calls, transport) = transport();
        let session = SessionTransport {
            transport: transport.clone(),
            queue: Quota::at_most(64),
            rows: None,
            calls_at: CallsAt::NOBODY,
            drive: 0,
        };
        let link = session
            .begin_open(AppLinkKind::StreamDial, "tcp/192.0.2.1:7447")
            .expect("a row of the heap");
        let word = core::ptr::addr_of!(transport.ready) as usize;
        let (table, bytes) = transport.with(|table| {
            let table: &AppLinkTable = table;
            (
                core::ptr::from_ref(table) as usize,
                core::mem::size_of::<AppLinkTable>(),
            )
        });
        assert!(
            !(table..table + bytes).contains(&word),
            "the word lies outside the table's bytes"
        );
        transport.received(link, b"abc", None).unwrap();
        assert!(transport.marked(link), "raised by the hold that brought it");
        let _ = transport.with(|table| table.read_stream(link, &mut [0u8; 8], None));
        assert!(
            !transport.marked(link),
            "lowered by the read that emptied it"
        );
    }

    /// The marks of a transport's links, and whether a thread is inside a call into the program while
    /// none is out, are read with no hold of its table, as at every look and every step: a thread
    /// asks them while another holds the table and waits for the answer, in every schedule of the
    /// two. The CONTROL is the same answers with the table free. Turned red by a reading made in a
    /// hold (`AppTransport::marked`, `in_program_call`), which is a deadlock the model checker's
    /// search fails on.
    #[cfg(feature = "model")]
    #[test]
    fn a_bound_transport_and_its_marks_are_read_while_another_holds_the_table() {
        use wz_host_sync::model::{check, scope};
        check(|| {
            let (_, transport) = bindable();
            let link = open_driven(&transport);
            transport.received(link, b"abc", None).unwrap();
            let read = || {
                elsewhere(|| {
                    (
                        transport.in_program_call(transport.caller()),
                        transport.marked(link),
                    )
                })
            };
            let answers = (false, true);
            assert_eq!(read(), answers, "CONTROL: the table free");
            scope(|threads| {
                transport.with(|_| {
                    assert_eq!(threads.spawn(read).join(), answers, "the table held");
                });
            });
        });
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
            calls.opens.lock().as_slice(),
            [asked],
            "CONTROL: a locator at the bound is asked for"
        );
        let past = "l".repeat(crate::caps::MAX_LOCATOR_LEN + 1);
        let refused = transport.begin_open(AppLinkKind::StreamDial, &past, Quota::at_most(64));
        assert_eq!(
            calls.opens.lock().as_slice(),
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
            calls.opens.lock().as_slice(),
            asked.as_slice(),
            "no locator past its own kind's bound is asked, and every other one is"
        );
        assert_eq!(
            calls.locators.lock().as_slice(),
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

    /// A close another thread makes due of a link of a session the program drives is not made there:
    /// it waits for the drive thread, whose settle makes it once; another thread's settle makes
    /// nothing. The CONTROL is a link beside it of a session the library drives, whose release on
    /// another thread closes at once. Turned red by a close made off the drive thread, and by one
    /// never made.
    #[test]
    fn a_close_made_due_off_the_drive_thread_is_made_by_the_drive_threads_settle() {
        let (calls, transport) = bindable();
        let (unbound, link) = (open(&transport), open_driven(&transport));
        elsewhere(|| transport.release(unbound));
        assert_eq!(
            calls.closes.lock().as_slice(),
            [unbound],
            "CONTROL: the library's, closed where released"
        );
        elsewhere(|| {
            transport.release(link);
            transport.settle();
        });
        assert_eq!(
            calls.closes.lock().as_slice(),
            [unbound],
            "nothing closed off the drive thread"
        );
        transport.settle();
        assert_eq!(calls.closes.lock().as_slice(), [unbound, link]);
        transport.settle();
        assert_eq!(calls.closes.lock().as_slice(), [unbound, link], "made once");
    }

    /// What a settle reads without the lock is set by the perform of a thread that left a close
    /// due, so a settle that read it clear before leaves the close to the next settle, which makes
    /// it, and clear once it is made. Turned red by a perform that leaves it unwritten, and by one
    /// that writes it as anything but the table's due.
    #[test]
    fn the_unlocked_due_follows_the_table_at_each_hold() {
        let (calls, transport) = bindable();
        let link = open_driven(&transport);
        transport.settle();
        assert!(
            !transport.calls_owed.load(Ordering::Relaxed),
            "CONTROL: nothing due"
        );
        elsewhere(|| transport.release(link));
        assert!(
            transport.calls_owed.load(Ordering::Relaxed),
            "the hold that left the close due set it"
        );
        assert!(calls.closes.lock().is_empty());
        transport.settle();
        assert_eq!(calls.closes.lock().as_slice(), [link]);
        assert!(
            !transport.calls_owed.load(Ordering::Relaxed),
            "clear once made"
        );
    }

    /// A close another thread queues is never left behind a clear bit, wherever it falls beside
    /// the drive thread's settle: after a settle that found nothing due, the next settle of the
    /// drive thread makes it, another thread's making none; while the drive thread's settle is
    /// inside a call of the program, between its holds, that settle makes it before it ends; and
    /// the bit is clear after each. Turned red by a perform that clears the bit on a thread that
    /// may not call, or leaves it clear behind a close it could not make, and by a settle that
    /// leaves it set once every close is made.
    #[test]
    fn a_close_queued_beside_a_settle_is_never_left_behind_a_clear_bit() {
        let (calls, transport) = bindable();
        let (first, second) = (open_driven(&transport), open_driven(&transport));
        let owed = || transport.calls_owed.load(Ordering::Acquire);
        transport.settle();
        assert!(!owed(), "CONTROL: nothing due");

        POSED.set(OTHER);
        transport.release(first);
        transport.settle();
        assert!(
            calls.closes.lock().is_empty(),
            "CONTROL: another thread makes no close"
        );
        assert!(owed(), "the close another thread queued is owed");
        POSED.set(DRIVE);
        transport.settle();
        assert_eq!(calls.closes.lock().as_slice(), [first]);
        assert!(!owed(), "clear once made");

        let beside = transport.clone();
        *calls.on_close.lock() = Some(Box::new(move || {
            POSED.set(OTHER);
            beside.release(second);
            POSED.set(DRIVE);
        }));
        let third = open_driven(&transport);
        POSED.set(OTHER);
        transport.release(third);
        POSED.set(DRIVE);
        transport.settle();
        assert_eq!(
            calls.closes.lock().as_slice(),
            [first, third, second],
            "the close queued inside the settle's call is made by that settle"
        );
        assert!(!owed(), "clear once every close is made");
    }

    /// The end of a session's drive makes what other threads left due for its links, on its drive
    /// thread or, that thread gone, on the one that ends it.
    #[test]
    fn the_end_of_a_drive_makes_what_was_left_due() {
        for gone in [false, true] {
            let (calls, transport) = bindable();
            let link = open_driven(&transport);
            elsewhere(|| transport.release(link));
            assert!(calls.closes.lock().is_empty(), "CONTROL: left due");
            if gone {
                elsewhere(|| transport.end_drive(DRIVE));
            } else {
                transport.end_drive(DRIVE);
            }
            assert_eq!(calls.closes.lock().as_slice(), [link], "gone {gone}");
        }
    }

    /// An open of a session the program drives, made off its drive thread, asks the program nothing
    /// and is refused; the drive thread's open is asked, and so is the library's own beside it from
    /// any thread. Turned red by a program asked to open from another thread than the session's.
    #[test]
    fn an_open_off_the_drive_thread_asks_the_program_nothing_and_is_refused() {
        let (calls, transport) = bindable();
        let link = elsewhere(|| open_driven(&transport));
        assert!(
            calls.opens.lock().is_empty(),
            "the program was asked to open nothing"
        );
        assert_ne!(
            transport.with(|table| table.state(link)),
            Some(crate::app_link::AppLinkState::Open)
        );
        let own = open_driven(&transport);
        let library = elsewhere(|| open(&transport));
        assert_eq!(
            calls.opens.lock().as_slice(),
            [own, library],
            "CONTROL: the drive thread's open is asked, and the library's"
        );
    }

    /// The links of a session the program drives and of one the library drives, over one transport:
    /// the first's waits are looks and its sends its drive thread's alone, and the second's are
    /// neither, whichever was opened first.
    #[test]
    fn a_driven_session_leaves_the_librarys_beside_it_as_it_was() {
        let (_, transport) = bindable();
        let first = open(&transport);
        let own = open_driven(&transport);
        let second = open(&transport);
        assert!(transport.waits_are_looks(own));
        assert_eq!(elsewhere(|| transport.send_once(own, b"ab")), Sent::NotHere);
        assert_eq!(transport.send_once(own, b"ab"), Sent::Took(2));
        for library in [first, second] {
            assert!(!transport.waits_are_looks(library));
            assert_eq!(transport.send_once(library, b"ab"), Sent::Took(2));
            let beside = elsewhere(|| transport.send_once(library, b"abc"));
            assert_eq!(beside, Sent::Took(3));
        }
    }

    /// What a thread sends on a link the program steps waits for a step where another thread drives
    /// it, and not on the thread that does, whether the link is told stepped or read from its row,
    /// and whether one thread drives every such link or two drive one each; the library's link waits
    /// for none. Turned red by a word of one thread's kept as a second thread's link opens, or by a
    /// link of no program's answered from it.
    #[test]
    fn a_stepped_link_is_left_to_the_thread_that_drives_it() {
        let (_, transport) = bindable();
        let library = open(&transport);
        let mine = open_driven(&transport);
        let asks = |link, here, there| {
            for stepped in [false, true] {
                let at = |stepped| transport.left_to_step(link, stepped);
                assert_eq!(at(stepped), Some(here), "{link} here, {stepped}");
                assert_eq!(elsewhere(|| at(stepped)), Some(there), "{link}, {stepped}");
            }
        };
        asks(mine, false, true);
        assert_eq!(transport.left_to_step(library, false), None);
        let theirs = elsewhere(|| {
            driven(&transport)
                .driven_on(OTHER)
                .begin_open(AppLinkKind::StreamDial, "tcp/192.0.2.1:7447")
                .expect("a row of the heap")
        });
        asks(mine, false, true);
        asks(theirs, true, false);
        assert_eq!(transport.left_to_step(library, false), None);
    }

    /// `transport` as a session that counts its links' calls in a word opens links over it, and the
    /// word, which stands for the test's length.
    fn counting(transport: &TransportHold) -> (SessionTransport, &'static LinkCallsWord) {
        let word: &'static LinkCallsWord = Box::leak(Box::new(LinkCallsWord::new()));
        let mut session = SessionTransport {
            transport: transport.clone(),
            queue: Quota::at_most(64),
            rows: None,
            calls_at: CallsAt::NOBODY,
            drive: 0,
        };
        // SAFETY: the word is leaked, so it stands past every link.
        unsafe { session.lend_word(core::ptr::NonNull::from(word)) };
        (session, word)
    }

    /// Open a link of `session` whose program runs `inside` in the open.
    fn opened_with(
        calls: &Calls,
        session: &SessionTransport,
        inside: impl FnOnce(LinkHandle) + Send + 'static,
    ) -> LinkHandle {
        *calls.on_open.lock() = Some(Box::new(inside));
        session
            .begin_open(AppLinkKind::StreamDial, "tcp/192.0.2.1:7447")
            .expect("a row of the heap")
    }

    /// A call into the program is counted in its link's session's word for its length and named
    /// with the thread it is made on, whoever drives the session, nested calls each counted, and an
    /// unwind ends it as a return does. Another session's word counts none of it. Turned red by a
    /// count left after a call, a call another thread reads as its own, or one a session reads of
    /// another's link.
    #[test]
    fn a_call_into_the_program_is_counted_for_its_length() {
        let (calls, transport) = bindable();
        let (session, word) = counting(&transport);
        let (other, others) = counting(&transport);
        let read = move |transport: &AppTransport, session: CallsAt| {
            let beside = elsewhere(|| transport.calls_program_for(session));
            let seen = word.load(Ordering::Acquire);
            assert!(LinkCallsWord::calls(seen) && LinkCallsWord::stage(seen) == 0);
            assert_eq!(others.load(Ordering::Acquire), 0);
            assert!(transport.calls_program_for(session));
            assert_eq!(beside, !NAMES_CALLER, "another thread is not inside it");
            transport.in_program_call(transport.caller())
        };
        let (at, beside) = (session.calls_at, other.calls_at);
        let held = transport.clone();
        let link = opened_with(&calls, &session, move |_| {
            assert!(read(&held, at), "the thread is inside it");
            assert_eq!(held.calls_program_for(beside), !NAMES_CALLER);
        });
        assert_eq!(
            word.load(Ordering::Acquire),
            0,
            "the count goes with the call"
        );
        assert!(!transport.calls_program_for(at) || !NAMES_CALLER);

        let session = session.driven_on(DRIVE);
        let (held, inner) = (transport.clone(), transport.clone());
        let word_inside = word;
        *calls.on_close.lock() = Some(Box::new(move || {
            assert!(read(&inner, at), "its drive thread is inside it");
            assert_eq!(word_inside.load(Ordering::Acquire), 2 * LinkCallsWord::CALL);
        }));
        let _ = opened_with(&calls, &session, move |_| {
            held.release(link);
            assert!(read(&held, at), "a nested call leaves the outer one out");
        });
        assert_eq!(word.load(Ordering::Acquire), 0);
        assert!(!transport.in_program_call(transport.caller()));

        let unwound = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            opened_with(&calls, &session, |_| panic!("the program's call unwinds"))
        }));
        assert!(unwound.is_err());
        assert_eq!(
            word.load(Ordering::Acquire),
            0,
            "an unwound call is out no more"
        );
        assert!(!transport.in_program_call(transport.caller()));
    }

    /// A transport given no reader of the thread cannot tell its callers apart, so a call out for a
    /// session is taken as anyone's: its doors refuse, and none waits on itself. CONTROL: with the call
    /// returned, none is. Turned red by an unnamed caller taken for another thread.
    #[test]
    fn a_call_out_of_a_transport_with_no_reader_is_any_callers() {
        let (calls, transport) = transport();
        let (session, _) = counting(&transport);
        let at = session.calls_at;
        let held = transport.clone();
        let _ = opened_with(&calls, &session, move |_| {
            assert!(held.calls_program_for(at));
        });
        assert_eq!(transport.calls_program_for(at), !NAMES_CALLER);
    }

    /// A link let go of while a call is out on it is its session's no more: the word is told there,
    /// once, and the call's return tells it nothing. Turned red by a return that counts the call
    /// out twice, or a release that leaves it counted in a word that goes with its session.
    #[test]
    fn a_link_let_go_of_inside_a_call_leaves_its_sessions_word() {
        let (calls, transport) = bindable();
        let (session, word) = counting(&transport);
        let held = transport.clone();
        let _ = opened_with(&calls, &session, move |link| {
            held.release(link);
            assert_eq!(word.load(Ordering::Acquire), 0, "let go of with the link");
        });
        assert_eq!(word.load(Ordering::Acquire), 0);
        assert_eq!(calls.closes.lock().len(), 1, "closed once its open ended");
        assert_eq!(transport.link_count(), 0);
    }

    /// The stage a session's close came to, what is left to do and the calls counted beside them
    /// leave each other as they are, and the stage only rises. Turned red by a raise, a leave or a
    /// take that writes over another part, or a count that moves one.
    #[test]
    fn a_sessions_stage_and_its_calls_keep_apart() {
        let (_, transport) = transport();
        let (session, word) = counting(&transport);
        let begun = || transport.with(|table| session.calls_at.begin(&table.calls_still()));
        let ended = || transport.with(|table| session.calls_at.end(&table.calls_still()));
        let raised = |stage| transport.with(|table| word.raise(stage, &table.calls_still()));
        begun();
        raised(2);
        raised(1);
        let seen = word.load(Ordering::Acquire);
        assert!(LinkCallsWord::calls(seen) && LinkCallsWord::stage(seen) == 2);
        ended();
        let seen = word.load(Ordering::Acquire);
        assert!(!LinkCallsWord::calls(seen) && LinkCallsWord::stage(seen) == 2);
        assert!(!LinkCallsWord::left(seen), "CONTROL: nothing was left");
        transport.with(|table| word.leave(&table.calls_still()));
        transport.with(|table| word.leave(&table.calls_still()));
        begun();
        raised(3);
        ended();
        let seen = word.load(Ordering::Acquire);
        assert!(LinkCallsWord::left(seen) && LinkCallsWord::stage(seen) == 3);
        assert!(!LinkCallsWord::calls(seen), "what is left is no call");
        transport.with(|table| word.take_left(&table.calls_still()));
        let seen = word.load(Ordering::Acquire);
        assert!(!LinkCallsWord::left(seen) && LinkCallsWord::stage(seen) == 3);
    }

    /// A call counted beside a stage raised at once loses neither, and a reader that finds the stage
    /// finds what was written before it, though a call was counted since, in every schedule the model
    /// checker searches. Turned red by a count stored with no release (`COUNTED`), or by a stage
    /// raised with no hold of the table.
    #[cfg(feature = "model")]
    #[test]
    fn a_stage_raised_beside_a_call_is_read_with_what_came_before_it() {
        use wz_host_sync::atomic::AtomicU32;
        use wz_host_sync::model::{check, scope};
        check(|| {
            let (_, transport) = transport();
            let word = LinkCallsWord::new();
            // SAFETY: the word stands past the scope, and no link was opened with it.
            let at = unsafe { CallsAt::of(core::ptr::NonNull::from(&word)) };
            let before = AtomicU32::new(0);
            scope(|threads| {
                let closes = threads.spawn(|| {
                    before.store(42, Ordering::Relaxed);
                    transport.with(|table| word.raise(2, &table.calls_still()));
                });
                let calls =
                    threads.spawn(|| transport.with(|table| at.begin(&table.calls_still())));
                if LinkCallsWord::stage(word.load(Ordering::Acquire)) == 2 {
                    assert_eq!(before.load(Ordering::Relaxed), 42, "what came before it");
                }
                closes.join();
                calls.join();
            });
            let seen = word.load(Ordering::Acquire);
            assert_eq!(seen, LinkCallsWord::CALL + 2, "the call and the stage");
        });
    }

    /// What was left is taken once, whole and in the order it was left. Turned red by a take that
    /// leaves some behind or turns the order round.
    #[test]
    fn what_was_left_in_a_call_is_taken_once_in_order() {
        let mut left = crate::app_link_table::LeftInCall::new();
        assert_eq!(left.take().next(), None, "CONTROL: nothing was left");
        assert!(left.leave(1_u8) && left.leave(2));
        assert_eq!(left.take().collect::<Vec<_>>(), [1, 2]);
        assert_eq!(left.take().next(), None);
    }

    /// A waker that counts its wakes.
    struct Counted(std::sync::atomic::AtomicUsize);

    impl std::task::Wake for Counted {
        fn wake(self: Arc<Self>) {
            self.0.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        }
    }

    fn counted() -> (Arc<Counted>, Waker) {
        let count = Arc::new(Counted(std::sync::atomic::AtomicUsize::new(0)));
        (Arc::clone(&count), Waker::from(count))
    }

    fn wakes(count: &Counted) -> usize {
        count.0.load(std::sync::atomic::Ordering::SeqCst)
    }

    /// A program's call that leaves wakes and closes due does all of it before it returns: a
    /// listener's end wakes the waiter of each stream accepted on it and not yet taken, and closes
    /// each on the program, whose report is heard; nothing is left owed, but, where one thread alone
    /// lets go of counts ([`ONE_THREAD_LETS_GO`]), the waiters woken, which the library's settle lets
    /// go. One that leaves a single wake makes it. Turned red by a perform that stops at the wake it took first
    /// (`AppTransport::take_due` ending on a wake while more is due), one that drops the wake it
    /// ended on, or a close whose report is not heard (`AppTransport::perform_from`).
    #[test]
    fn a_program_call_does_every_wake_and_close_it_leaves() {
        use crate::app_link_table::StreamRead;
        let (calls, transport) = transport();
        let listener = transport.begin_open(
            AppLinkKind::StreamListen,
            "tcp/192.0.2.1:7447",
            Quota::at_most(64),
        );
        let first = transport
            .accepted(listener, "tcp/198.51.100.9:40001")
            .expect("accepted");
        let second = transport
            .accepted(listener, "tcp/198.51.100.9:40002")
            .expect("accepted");
        let (on_first, first_waker) = counted();
        let (on_second, second_waker) = counted();
        let mut buf = [0u8; 8];
        let wait = |link, waker: &Waker| {
            let mut buf = [0u8; 8];
            transport.with(|table| table.read_stream(link, &mut buf, Some(waker)))
        };
        assert_eq!(wait(first, &first_waker), StreamRead::Empty);
        transport.received(first, b"abc", None).unwrap();
        assert_eq!(wakes(&on_first), 1, "a single wake is made");
        let _ = transport.with(|table| table.read_stream(first, &mut buf, None));

        assert_eq!(wait(first, &first_waker), StreamRead::Empty);
        assert_eq!(wait(second, &second_waker), StreamRead::Empty);
        transport
            .event(listener, ProgramEvent::Closed)
            .expect("taken");
        assert_eq!(wakes(&on_first), 2, "the first stream's waiter");
        assert_eq!(wakes(&on_second), 1, "the second stream's waiter");
        let closes = calls.closes.lock().clone();
        assert!(
            closes.contains(&first) && closes.contains(&second),
            "each stream is closed on the program: {closes:?}"
        );
        assert!(!transport.with(|table| table.owes_calls()), "nothing owed");
        assert_eq!(
            transport.with(|table| table.owes_letting_go()),
            ONE_THREAD_LETS_GO,
            "the waiters the call may not let go of"
        );
        transport.settle();
        assert!(
            transport.with(|table| table.next_due()).is_none(),
            "nothing left due"
        );
        for count in [&on_first, &on_second] {
            assert_eq!(Arc::strong_count(count), 2, "no row keeps a waiter");
        }
    }

    /// A program's call that wakes a waiter lets go of the waiter's count where one thread alone
    /// lets go of counts ([`ONE_THREAD_LETS_GO`]) in no call: the row keeps the waker, the next wait
    /// takes it back with no count taken, and the session's release of the link lets it go. In every
    /// other build the call lets it go once woken. CONTROL: the wake is made in both, once a call.
    /// Turned red by a program's call that hands the waker out of the table there
    /// (`Link::wake` in `app_link_table`), by a wait that takes a second count beside the one its row
    /// kept, or by a release that leaves the row's kept.
    #[test]
    fn a_program_call_wakes_with_a_count_it_does_not_let_go_of_in_one_thread() {
        use crate::app_link_table::StreamRead;
        let (_calls, transport) = transport();
        let link = open(&transport);
        let (count, waker) = counted();
        let held = || Arc::strong_count(&count);
        let alone = held();
        let mut buf = [0u8; 8];
        let mut read = |waker: Option<&Waker>| {
            transport.with(|table| table.read_stream(link, &mut buf, waker))
        };
        for turn in 1..=2 {
            assert_eq!(read(Some(&waker)), StreamRead::Empty);
            assert_eq!(held(), alone + 1, "the waiting row holds one, turn {turn}");
            transport.received(link, b"abc", None).expect("taken");
            assert_eq!(wakes(&count), turn, "CONTROL: woken once a call");
            assert_eq!(
                held(),
                alone + usize::from(ONE_THREAD_LETS_GO),
                "what the call let go of, turn {turn}"
            );
            assert_eq!(read(None), StreamRead::Bytes(3));
        }
        transport.release(link);
        assert_eq!(held(), alone, "the release lets the row's waker go");
    }

    /// The storage of a lend, which notes that it went.
    struct Told {
        _storage: TestSpan,
        went: Arc<AtomicBool>,
    }

    impl KeepsStorage for Told {
        fn into_word(self) -> Option<core::ptr::NonNull<()>> {
            Some(core::ptr::NonNull::from(Box::leak(Box::new(self))).cast())
        }

        unsafe fn let_go(word: core::ptr::NonNull<()>) {
            // SAFETY: the box `into_word` leaked, given back once.
            let told = unsafe { Box::from_raw(word.as_ptr().cast::<Told>()) };
            told.went.store(true, Ordering::Release);
        }
    }

    /// The waiter of the last link of a run its session withdrew, whose end a call of the program's
    /// brings: the call lets go of the waiter and of the run, or, where one thread alone lets go of
    /// counts ([`ONE_THREAD_LETS_GO`]), wakes the waiter and lets go of neither, and the library's
    /// next settle of both. CONTROL: the row holds the waiter until the call. Turned red by a run retired with a row that
    /// holds a waker owed (`AppLinkTable::retire_if_owed_none`), whose rows let go of it in the
    /// program's call, or one that never retires once the waker is taken.
    #[test]
    fn a_waiter_of_a_run_a_program_call_ends_goes_back_by_the_library_in_one_thread() {
        let queue = Quota::at_most(64);
        let (_calls, transport) = transport();
        let mut session = SessionTransport {
            transport: transport.clone(),
            queue,
            rows: None,
            calls_at: CallsAt::NOBODY,
            drive: 0,
        };
        let (storage, queues) = TestSpan::lend(1, 0, queue);
        let went = Arc::new(AtomicBool::new(false));
        let told = Told {
            _storage: storage,
            went: Arc::clone(&went),
        };
        // SAFETY: the hold owns the storage.
        let lease = session
            .lend_rows(unsafe { queues.kept_by(told) })
            .expect("one row lent");
        let link = session
            .begin_open(AppLinkKind::StreamDial, "tcp/192.0.2.1:7447")
            .expect("the lent row");
        drop(lease);
        let (count, waker) = counted();
        let held = || Arc::strong_count(&count);
        let alone = held();
        transport.with(|table| {
            let _ = table.opened(link, ProgramOpen::Up);
            let SendGate::Go(ticket) = table.begin_send(link, Some(&waker)) else {
                panic!("an open link takes a send");
            };
            let _ = table.send_answered(ticket, 8, ProgramSend::WouldBlock);
            let _ = table.release(link);
            assert!(
                matches!(table.next_due(), Some(Due::Close(due)) if due == link),
                "CONTROL: its close is due"
            );
        });
        assert_eq!(held(), alone + 1, "CONTROL: the blocked writer waits");
        let mut retired = None;
        let ended = transport.with(|table| {
            let _ = table.close_done(link);
            transport.take_due(table, Performer::Program(0), &mut retired)
        });
        assert!(matches!(ended, Taken::Done), "nothing is handed out");
        drop(retired);
        // Elsewhere a run gone takes the wakes its rows held with it: its session is gone.
        assert_eq!(wakes(&count), usize::from(ONE_THREAD_LETS_GO));
        assert_eq!(
            held(),
            alone + usize::from(ONE_THREAD_LETS_GO),
            "the waiter the program's call let go of"
        );
        assert_eq!(went.load(Ordering::Acquire), !ONE_THREAD_LETS_GO);
        transport.settle();
        assert_eq!(held(), alone, "the library's settle let it go");
        assert!(went.load(Ordering::Acquire), "and the run with it");
    }

    /// The run of rows a session lent goes back once its last link's close is done: by the call that
    /// made the close, or, where one thread alone lets go of counts ([`ONE_THREAD_LETS_GO`]) and the
    /// program's own call made it, by the library's next settle, which that call leaves owed.
    /// CONTROL: the storage stands while the table holds the run. Turned red by a program's call
    /// that takes the run out of the table there (`Performer::lets_go`), or by one that leaves it
    /// there with nothing owed (`AppTransport::take_due`).
    #[test]
    fn a_run_a_program_call_retires_goes_back_by_the_library_in_one_thread() {
        let queue = Quota::at_most(64);
        let (_calls, transport) = transport();
        let mut session = SessionTransport {
            transport: transport.clone(),
            queue,
            rows: None,
            calls_at: CallsAt::NOBODY,
            drive: 0,
        };
        let (storage, queues) = TestSpan::lend(1, 0, queue);
        let went = Arc::new(AtomicBool::new(false));
        let told = Told {
            _storage: storage,
            went: Arc::clone(&went),
        };
        // SAFETY: the hold owns the storage.
        let lease = session
            .lend_rows(unsafe { queues.kept_by(told) })
            .expect("one row lent");
        let link = session
            .begin_open(AppLinkKind::StreamDial, "tcp/192.0.2.1:7447")
            .expect("the lent row");
        drop(lease);
        let mut retired = None;
        let ended = transport.with(|table| {
            let _ = table.release(link);
            assert!(
                matches!(table.next_due(), Some(Due::Close(due)) if due == link),
                "CONTROL: its close is due"
            );
            let _ = table.close_done(link);
            assert_eq!(table.lent_rows(), 0, "CONTROL: the run retired");
            transport.take_due(table, Performer::Program(0), &mut retired)
        });
        assert!(matches!(ended, Taken::Done), "nothing follows the close");
        assert!(!went.load(Ordering::Acquire), "CONTROL: still held");
        drop(retired);
        assert_eq!(
            went.load(Ordering::Acquire),
            !ONE_THREAD_LETS_GO,
            "what the program's call gave back"
        );
        transport.settle();
        assert!(went.load(Ordering::Acquire), "the library's settle did");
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
        assert_eq!(calls.closes.lock().as_slice(), [link]);
        assert_eq!(transport.link_count(), 0);
    }

    /// What the program's open leaves due is done as it returns: the close of a link let go of
    /// inside the call, and the wake of a task that waited there for the link to come up. The
    /// CONTROL is each not done yet inside the call. Turned red by an open that drops what its
    /// answer left due (`AppTransport::ask_open`), whose close or wake then never comes.
    #[test]
    fn what_a_programs_open_leaves_due_is_done_as_it_returns() {
        struct Woken(AtomicUsize);
        impl alloc::task::Wake for Woken {
            fn wake(self: Arc<Self>) {
                self.0.fetch_add(1, Ordering::SeqCst);
            }
        }

        let (calls, transport) = transport();
        let (inside, hold) = (Arc::clone(&calls), transport.clone());
        *calls.on_open.lock() = Some(Box::new(move |link| {
            hold.release(link);
            assert!(inside.closes.lock().is_empty(), "CONTROL");
        }));
        let let_go = open(&transport);
        assert_eq!(calls.closes.lock().as_slice(), [let_go]);
        assert_eq!(transport.link_count(), 0);

        let woken = Arc::new(Woken(AtomicUsize::new(0)));
        let (inside, hold) = (Arc::clone(&woken), transport.clone());
        *calls.on_open.lock() = Some(Box::new(move |link| {
            let waker = Waker::from(Arc::clone(&inside));
            let progress = hold.with(|table| table.poll_open(link, Some(&waker)));
            assert_eq!(progress, crate::app_link_table::OpenProgress::Opening);
            assert_eq!(inside.0.load(Ordering::SeqCst), 0, "CONTROL");
        }));
        let _waited_on = open(&transport);
        assert_eq!(woken.0.load(Ordering::SeqCst), 1);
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
        assert!(calls.drained.lock().is_empty(), "told only by perform");
        transport.perform(link, effects);
        assert_eq!(calls.drained.lock().as_slice(), [link]);
        transport.received(link, b"e", None).unwrap();
    }

    /// A program whose send answers what the test lines up, notes whether the calling thread was
    /// marked inside a call into the program, and unwinds on `Failed` with `unwind` set.
    #[derive(Default)]
    struct Probe {
        /// The place of the transport the probe is the port of, which stands while it is called.
        transport: std::sync::OnceLock<crate::program_storage::Loose<AppTransport>>,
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
            let marked = self.0.transport.get().is_some_and(|place| {
                // SAFETY: the transport this port is called by, which stands for the call.
                unsafe { place.hold() }
                    .is_some_and(|transport| transport.in_program_call(transport.caller()))
            });
            self.0.marked.lock().push(marked);
            if self.0.unwind.load(std::sync::atomic::Ordering::Relaxed) {
                panic!("the program's send unwinds");
            }
            self.0.answers.lock().remove(0)
        }
        fn close(&self, _link: LinkHandle) {}
    }

    /// A transport over a `Probe`, given the reader of the calling thread when `bindable`.
    fn probed(bindable: bool) -> (Arc<Probe>, TransportHold) {
        let probe = Arc::new(Probe::default());
        let transport = AppTransport::over_port(
            AppLinkTable::new(),
            ProbePort(Arc::clone(&probe)),
            bindable.then_some(posed as fn() -> usize),
        );
        let _ = probe.transport.set(TransportHold::loose(&transport));
        (probe, transport)
    }

    /// One send is the gate and the program's call: what the program took, nothing now while it
    /// would block (and the program not asked again while the link is blocked), nothing on a
    /// thread that may not call it (the program not asked), and the end of a released link. In a
    /// session the program drives it is called marked as inside a call and the mark is gone after,
    /// whether the call returned or unwound; the CONTROL is a transport given no reader, whose call
    /// reads no mark. Turned red by a send that leaves the mark set, one that calls the program
    /// unmarked or from a thread that may not, or one that asks a blocked link's program again.
    #[test]
    fn a_send_is_one_gate_and_one_marked_call_of_the_program() {
        let (probe, plain) = probed(false);
        let link = open(&plain);
        probe.answers.lock().push(ProgramSend::Wrote(2));
        assert_eq!(plain.send_once(link, b"ab"), Sent::Took(2));
        assert_eq!(
            probe.marked.lock().as_slice(),
            [false],
            "CONTROL: a transport that names no thread marks nothing"
        );

        let (probe, transport) = probed(true);
        let link = open_driven(&transport);
        probe.answers.lock().push(ProgramSend::Wrote(3));
        assert_eq!(transport.send_once(link, b"abcdef"), Sent::Took(3));
        assert_eq!(probe.marked.lock().as_slice(), [true]);
        assert!(
            !transport.in_program_call(transport.caller()),
            "the mark goes with the call"
        );

        assert_eq!(elsewhere(|| transport.send_once(link, b"x")), Sent::NotHere);
        assert_eq!(probe.marked.lock().len(), 1, "the program is not asked");

        probe.answers.lock().push(ProgramSend::WouldBlock);
        assert_eq!(transport.send_once(link, b"def"), Sent::NotNow);
        assert_eq!(transport.send_once(link, b"def"), Sent::NotNow);
        assert_eq!(
            probe.marked.lock().len(),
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
            !transport.in_program_call(transport.caller()),
            "an unwound send leaves no mark"
        );

        transport.release(link);
        assert_eq!(transport.send_once(link, b"def"), Sent::Closed);
    }

    /// A send while a call of the program's is out on the link is told apart from one the program has
    /// no room for: behind another thread's call it may wait for, whose end wakes the waker it gave,
    /// or within the thread's own, which it may not. The program is asked by neither, nor by a
    /// transport given no reader, whose callers cannot be told apart. CONTROL: once the call ended
    /// the same send is taken. Turned red by a refusal that names no call (`Sent::NotNow`), by a
    /// thread told to wait for itself, or by a call's end that wakes no one.
    #[test]
    fn a_send_behind_a_call_out_is_told_whose_call_it_is() {
        let (probe, transport) = probed(true);
        let link = open(&transport);
        let (count, waker) = counted();
        let SendGate::Go(out) =
            transport.with(|table| table.begin_send_by(link, || transport.caller(), None))
        else {
            panic!("an open link takes a send");
        };
        assert_eq!(transport.send_once(link, b"own"), Sent::Within);
        let beside = elsewhere(|| transport.send_by(link, b"beside", Some(&waker)));
        assert_eq!(
            beside,
            if NAMES_CALLER {
                Sent::Behind
            } else {
                Sent::Within
            }
        );
        assert!(probe.marked.lock().is_empty(), "the program is not asked");
        let (_, due) = transport.with(|table| table.send_answered(out, 1, ProgramSend::Wrote(1)));
        transport.perform(link, due);
        assert_eq!(wakes(&count), 1, "the call's end wakes who waits behind it");
        probe.answers.lock().push(ProgramSend::Wrote(6));
        let after = elsewhere(|| transport.send_once(link, b"beside"));
        assert_eq!(after, Sent::Took(6), "CONTROL: no call is out");

        let (probe, unnamed) = probed(false);
        let link = open(&unnamed);
        let gate = unnamed.with(|table| table.begin_send(link, None));
        assert!(matches!(gate, SendGate::Go(_)));
        assert_eq!(unnamed.send_once(link, b"x"), Sent::Within);
        assert!(probe.marked.lock().is_empty(), "the program is not asked");
    }

    /// The locator the program's open reads is the locator's bytes and a NUL, held in place: one
    /// of the longest bound of any kind (`AppLinkKind::LONGEST_LOCATOR`) is read back whole (the
    /// CONTROL), and one a byte longer and one with a NUL of its own are refused.
    /// Turned red by a row a byte short or sized by one kind's bound alone (the control refused),
    /// a NUL left out (the read-back runs on) or the length check left out.
    #[test]
    fn the_locator_the_program_reads_is_held_in_place_to_the_bound() {
        let head = "udp/239.7.7.7:7447#iface=lo;pad=";
        let longest = AppLinkKind::LONGEST_LOCATOR;
        let at_bound = alloc::format!("{head}{}", "1".repeat(longest - head.len()));
        assert_eq!(at_bound.len(), longest);
        for locator in ["tcp/127.0.0.1:7447", at_bound.as_str()] {
            let mut row = CLocator::new();
            let held = row
                .write(locator)
                .expect("CONTROL: a locator within the bound is held");
            // SAFETY: the row holds a NUL within it, and lives past the read.
            let read = unsafe { CStr::from_ptr(held) };
            assert_eq!(read.to_bytes(), locator.as_bytes());
        }
        let refused = |locator: &str| CLocator::new().write(locator).is_none();
        assert!(refused(&alloc::format!("{at_bound}1")));
        assert!(refused("tcp/127.0.0.1:7447\0#iface=lo"));
    }

    #[test]
    fn an_open_answer_outside_the_four_is_a_refusal() {
        assert_eq!(open_answer(LINK_OK), ProgramOpen::Up);
        assert_eq!(open_answer(LINK_WOULD_BLOCK), ProgramOpen::Pending);
        for answer in [LINK_CLOSED, LINK_FAILED, 4, -1, i8::MIN] {
            assert_eq!(open_answer(answer), ProgramOpen::Refused, "{answer}");
        }
    }

    #[test]
    fn a_send_answer_maps_onto_what_the_session_does() {
        assert_eq!(send_answer(LINK_OK, 7), ProgramSend::Wrote(7));
        assert_eq!(send_answer(LINK_WOULD_BLOCK, 7), ProgramSend::WouldBlock);
        assert_eq!(send_answer(LINK_CLOSED, 0), ProgramSend::Closed);
        assert_eq!(send_answer(LINK_FAILED, 0), ProgramSend::Failed);
        assert_eq!(send_answer(9, 0), ProgramSend::Failed);
    }

    /// The storage a program was compiled with holds a 64-bit host's transport and the count of its
    /// holds; a smaller one does not build (`StorageHold::place`). Turned red by a transport that
    /// outgrows it, or by another size, which a program compiled before does not give.
    #[cfg(target_pointer_width = "64")]
    #[test]
    fn the_storage_is_the_room_of_the_transport() {
        assert_eq!(
            TRANSPORT_STORAGE_BYTES, 200,
            "a program is compiled with it"
        );
        assert!(
            core::mem::size_of::<usize>() + core::mem::size_of::<AppTransport>()
                <= TRANSPORT_STORAGE_BYTES
        );
    }

    /// Each kind is named by its own number and no other number names one. Turned red by a kind
    /// a number names wrongly, which a Rust port's open would then be asked to open.
    #[test]
    fn each_kind_is_named_by_its_number() {
        for kind in [
            AppLinkKind::StreamDial,
            AppLinkKind::StreamListen,
            AppLinkKind::Datagram,
            AppLinkKind::Group,
            AppLinkKind::DatagramListen,
            AppLinkKind::StreamAccepted,
            AppLinkKind::DatagramAccepted,
        ] {
            assert_eq!(AppLinkKind::of_code(kind as u8), Some(kind));
        }
        for other in [7, u8::MAX] {
            assert_eq!(AppLinkKind::of_code(other), None, "{other}");
        }
    }

    /// A Rust port answering what the test lines up, noting what it was asked and counting its
    /// own drop.
    #[derive(Default)]
    struct Scripted {
        opens: Mutex<Vec<(LinkHandle, AppLinkKind, String)>>,
        sends: Mutex<Vec<ProgramSend>>,
        drained: Mutex<Vec<LinkHandle>>,
        drops: AtomicUsize,
    }

    struct ScriptedPort(Arc<Scripted>, ProgramOpen);

    impl AppPort for ScriptedPort {
        fn open(&self, link: LinkHandle, kind: AppLinkKind, locator: &str) -> ProgramOpen {
            self.0.opens.lock().push((link, kind, locator.into()));
            self.1
        }
        fn send(&self, _link: LinkHandle, _bytes: &[u8]) -> ProgramSend {
            self.0.sends.lock().remove(0)
        }
        fn close(&self, _link: LinkHandle) {}
        fn drained(&self, link: LinkHandle) {
            self.0.drained.lock().push(link);
        }
    }

    impl Drop for ScriptedPort {
        fn drop(&mut self) {
            self.0.drops.fetch_add(1, Ordering::SeqCst);
        }
    }

    /// A Rust port is called through the calls a C program's are and answers as it did: its open
    /// is handed the link, the kind and the locator it was asked, each answer of it and of its
    /// send comes back as the port gave it, and its drained is told; the port lies with its
    /// transport and goes, once, with the last hold, a clone holding it as the first. Turned red
    /// by a call that loses an answer, a kind or a locator on the way through the calls, or by a
    /// port let go of at a hold that is not the last.
    #[test]
    fn a_rust_port_is_called_through_the_calls_and_goes_with_the_last_hold() {
        for answer in [ProgramOpen::Up, ProgramOpen::Pending, ProgramOpen::Refused] {
            let script = Arc::new(Scripted::default());
            let held = AppTransport::over_port(
                AppLinkTable::new(),
                ScriptedPort(Arc::clone(&script), answer),
                None,
            );
            let locator = "udp/192.0.2.9:7447";
            let asked = held.port.open(9, AppLinkKind::DatagramListen, locator);
            assert_eq!(asked, answer);
            assert_eq!(
                script.opens.lock().as_slice(),
                [(9, AppLinkKind::DatagramListen, String::from(locator))]
            );
            let sends = [
                ProgramSend::Wrote(2),
                ProgramSend::WouldBlock,
                ProgramSend::Closed,
                ProgramSend::Failed,
            ];
            script.sends.lock().extend(sends);
            for sent in sends {
                assert_eq!(held.port.send(9, b"ab"), sent);
            }
            held.port.drained(9);
            assert_eq!(script.drained.lock().as_slice(), [9]);
            let other = held.clone();
            assert!(
                TransportHold::ptr_eq(&held, &other),
                "a clone holds the same transport"
            );
            drop(held);
            assert_eq!(script.drops.load(Ordering::SeqCst), 0, "a hold stands");
            drop(other);
            assert_eq!(
                script.drops.load(Ordering::SeqCst),
                1,
                "the last hold let it go"
            );
        }
    }
}
