// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! `zext/e2e` of a config's document: the deployment's message catalog and the node the program
//! runs as (`docs/design/pico-config-e2e.md`), and what a session opened from the config makes of
//! it. For each protected message the node publishes, a frame writer on one stream and the room
//! its frames are written in; for each it subscribes to, a judge; and in a build with
//! `e2e-supervision`, one reception supervisor over the streams the catalog supervises.
//!
//! The session's engine asks the table once for each sample it hands out
//! (`wz_session_core::sink::SampleJudge::judge`), so every subscriber reads one verdict, which
//! `zext_sample_get_e2e_verdict` writes; the session's puts and its publishers' ask it for the
//! frame they put (`SampleJudge::protect`). The table is the session's, so it is the core
//! library's in either form of it.
//!
//! Every frame writer, judge, room and supervisor row is made at the open; a put and a reception
//! after it allocate nothing.

use alloc::boxed::Box;
use alloc::vec::Vec;
use core::sync::atomic::{AtomicUsize, Ordering};

use wz_app_frame::e2e_receiver::{Receiver, Verdict};
use wz_app_frame::e2e_stream_sender::{Rollover, SenderOptions, StreamSender};
use wz_app_frame::message_catalog::{limits_lent, Catalog, HandleError, LentRows, Message};
use wz_host_sync::Mutex;
use wz_session_core::bounded::{
    heap_rows, insert_heap_row, push_heap_row, push_heap_text, CapacityFull,
};
use wz_session_core::byte_cells::zeroed_bytes;
use wz_session_core::frame_verdict::ProtectRefused;
use wz_session_core::json5_rows::Refused;
use wz_session_core::kept::Shared;
use wz_session_core::sample::SampleKind;
use wz_session_core::sink::{SampleJudge, SampleRef};

use crate::result::{
    ZResult, ZEXT_ERR_NOT_FOUND, ZEXT_ERR_UNSUPPORTED, Z_EINVAL, Z_ERR_CONFIG_INVALID_VALUE,
    Z_ERR_NULL, Z_ERR_SYSTEM_OUT_OF_MEMORY, Z_OK,
};

/// The most sender slots a judge keeps: what the process's runtime lends one under the build's
/// `E2E_SENDER_SLOTS`, and none in a build without `e2e-sender-demux`, whose judge keeps one
/// stream.
fn slot_limit() -> usize {
    if cfg!(feature = "e2e-sender-demux") {
        wz_session_core::process_limits::snapshot::take().e2e_sender_slots()
    } else {
        0
    }
}

/// What `zext/e2e` states, read when the document is applied: the catalog, judged against the
/// rows the process's runtime lends as `zext_message_catalog_new` judges one, and the node,
/// one the catalog names. A config keeps it and its clones share it.
pub(crate) struct E2eStatement {
    catalog: Catalog,
    node: usize,
    /// The node's name and the catalog's text, which an open table is written of.
    #[cfg(feature = "open-table-tool")]
    stated: (alloc::string::String, alloc::string::String),
}

impl E2eStatement {
    /// The statement of `node` and the catalog's text `catalog`, or the refusal of a catalog the
    /// catalog's reader refuses or a node it does not name, the member's path and the reason
    /// logged, and of a heap with no room for the catalog.
    pub(crate) fn read(node: &str, catalog: &str) -> Result<Self, Refused> {
        let rows = wz_session_core::process_limits::snapshot::take();
        #[cfg(feature = "open-table-tool")]
        let stated = {
            let kept = |text| wz_session_core::bounded::heap_text_copy(text).ok_or(Refused::NoRoom);
            (kept(node)?, kept(catalog)?)
        };
        let catalog = match Catalog::parse(catalog, limits_lent(LentRows::of(&rows))) {
            Ok(catalog) => catalog,
            Err(why) => {
                wz_session_core::diag_error!("zext/e2e/catalog: {}", why);
                return Err(match why.is_no_room() {
                    true => Refused::NoRoom,
                    false => Refused::Value,
                });
            }
        };
        let Some(node_index) = catalog.node_index(node) else {
            // The node's own text, so the log takes no `Debug` form of a string.
            wz_session_core::diag_error!("zext/e2e/node: the catalog names no node {node}");
            return Err(Refused::Value);
        };
        Ok(Self {
            catalog,
            node: node_index,
            #[cfg(feature = "open-table-tool")]
            stated,
        })
    }

    /// The node's name and the catalog's text it was read from.
    #[cfg(feature = "open-table-tool")]
    pub(crate) fn stated(&self) -> (&str, &str) {
        let (node, catalog) = &self.stated;
        (node, catalog)
    }

    /// Whether a session can be opened under the statement: its table made once and dropped, so
    /// a document applied is one every open of its config makes a table of. `Err` with what
    /// [`SessionE2e::make`] answers.
    pub(crate) fn judged(&self) -> Result<(), ZResult> {
        SessionE2e::make(self, E2eClock::Host).map(drop)
    }
}

/// Why this form of the library does not run the protection of `message`, which the node
/// publishes or subscribes to (`subscribes`): the member of the message's entry that asks for
/// what it does not take, and the reason. `max_bytes` is the `frame.max_bytes` its profile
/// states.
fn not_taken(
    message: &Message,
    subscribes: bool,
    max_bytes: Option<usize>,
) -> Option<(&'static str, &'static str)> {
    if !message.instance_key.is_empty() {
        return Some((
            "/instance_key",
            "a put states no instance, so a message of instances is not protected by the session",
        ));
    }
    if message.segment_profile.is_some() {
        return Some((
            "/segment_profile",
            "a message sent in segments is not protected by the session",
        ));
    }
    if subscribes && !message.senders.is_empty() && !cfg!(feature = "e2e-sender-demux") {
        return Some((
            "/senders",
            "a judge whose slots are bound to senders needs e2e-sender-demux",
        ));
    }
    if max_bytes.is_none() {
        return Some((
            "/protection/profile",
            "the profile states no frame.max_bytes, which sizes the room its frames are written in",
        ));
    }
    None
}

/// A refusal of the table: the message, the member and the reason logged, and the code.
// Out of line and cold: each refusal pays a call, and no copy of the log is made at each.
#[cold]
#[inline(never)]
fn refused(code: ZResult, message: usize, member: &str, why: &dyn core::fmt::Display) -> ZResult {
    wz_session_core::diag_error!("zext/e2e/catalog/messages/{}{}: {}", message, member, why);
    code
}

/// The catalog's refusal `why` of what the table asked it for message `message`: its frame
/// writer, its judge or its supervised rows. One body for every such ask, out of line, so each
/// ask pays a call and no copy of the log and of the refusal's drop.
#[cold]
#[inline(never)]
fn handle_refused(message: usize, why: HandleError) -> ZResult {
    let code = match why.is_no_room() {
        true => Z_ERR_SYSTEM_OUT_OF_MEMORY,
        false => Z_ERR_CONFIG_INVALID_VALUE,
    };
    refused(code, message, "", &why)
}

/// The code of a table the heap has no room for.
fn no_room<T>(_: CapacityFull<T>) -> ZResult {
    Z_ERR_SYSTEM_OUT_OF_MEMORY
}

/// `key` in a block of its own.
fn key_copy(key: &str) -> Result<Box<str>, ZResult> {
    // The room of exactly the key, so what the box keeps is the block taken here.
    let mut copy = alloc::string::String::new();
    copy.try_reserve_exact(key.len())
        .map_err(|_| Z_ERR_SYSTEM_OUT_OF_MEMORY)?;
    push_heap_text(&mut copy, key).map_err(no_room)?;
    Ok(copy.into_boxed_str())
}

/// The frame writer of a message the node publishes, and the room its frames are written in.
struct Sending {
    sender: StreamSender,
    room: Box<[u8]>,
}

/// A message the node publishes.
struct SendRow {
    key: Box<str>,
    sending: Mutex<Sending>,
    /// The thread that holds `sending`, 0 for none: a put on the message from inside the delivery
    /// of one on the same thread would wait for itself.
    holder: AtomicUsize,
}

/// The mark that the calling thread holds a send row, taken off when the row is let go of.
struct Holding<'a>(&'a AtomicUsize);

impl Drop for Holding<'_> {
    fn drop(&mut self) {
        self.0.store(0, Ordering::Relaxed);
    }
}

impl SendRow {
    /// `payload` protected on the row's stream and handed to `send`, with the row held until
    /// `send` returns.
    fn protect(&self, payload: &[u8], send: &mut dyn FnMut(&[u8])) -> Result<(), ProtectRefused> {
        let thread = wz_host_sync::current_thread();
        // Only the thread that holds the row writes its own number here, so a thread reads its
        // own number only while it holds the row.
        if self.holder.load(Ordering::Relaxed) == thread {
            return Err(ProtectRefused::Reentered);
        }
        let mut sending = self.sending.lock();
        self.holder.store(thread, Ordering::Relaxed);
        let _holding = Holding(&self.holder);
        let Sending { sender, room } = &mut *sending;
        let written = sender
            .protect_into(0, payload, room)
            .map_err(|_| ProtectRefused::Frame)?;
        send(room.get(..written.len).unwrap_or_default());
        Ok(())
    }
}

/// A message the node subscribes to.
struct ReceiveRow {
    key: Box<str>,
    receiver: Mutex<Receiver>,
    /// The supervisor's numbers of the judge's streams; none for a message the catalog does not
    /// supervise.
    #[cfg(feature = "e2e-supervision")]
    streams: Streams,
}

/// The supervisor's numbers of one message's streams, `count` numbers from `first`. The
/// supervisor numbers its streams by their place, in the order they are added
/// (`wz_session_core::stream_supervisor::StreamSupervisor::add`), and the session's is made with
/// room for exactly the streams [`Supervision::over`] adds, a message's together: so a message's
/// numbers are a run, and no list of them is kept.
#[cfg(feature = "e2e-supervision")]
#[derive(Clone, Copy, Default)]
struct Streams {
    first: usize,
    count: usize,
}

#[cfg(feature = "e2e-supervision")]
impl Streams {
    /// The supervisor's number of the judge's stream `stream`; none past the message's streams.
    fn number(self, stream: usize) -> Option<u32> {
        if stream >= self.count {
            return None;
        }
        u32::try_from(self.first.saturating_add(stream)).ok()
    }
}

/// The row of `key` among `rows`, which are sorted by key.
fn row_of<'a, R>(rows: &'a [R], key: &str, key_of: impl Fn(&R) -> &str) -> Option<&'a R> {
    rows.binary_search_by(|row| key_of(row).cmp(key))
        .ok()
        .and_then(|at| rows.get(at))
}

/// Whether a verdict marks its stream received: an intact frame that is new on its stream.
#[cfg(feature = "e2e-supervision")]
fn received(verdict: &Verdict) -> bool {
    use wz_app_frame::e2e_receiver::Status;
    verdict.failed == 0
        && matches!(
            verdict.status,
            Status::Ok | Status::First | Status::OutOfRange
        )
}

/// The session's clock, which its judges read silences on and its supervisor deadlines: the time base
/// the program gave the config, held for as long as the table lives, or the host's.
pub(crate) enum E2eClock {
    #[cfg(feature = "time-base")]
    Program(wz_node_time::time_base::TimeBaseHold),
    /// The host's monotonic clock.
    Host,
}

impl E2eClock {
    /// The clock of a session on `time_base`, the program's, or on the host's clock.
    pub(crate) fn of(
        #[cfg(feature = "time-base")] time_base: Option<&wz_node_time::time_base::TimeBaseHold>,
    ) -> Self {
        #[cfg(feature = "time-base")]
        if let Some(time_base) = time_base {
            return Self::Program(time_base.clone());
        }
        Self::Host
    }

    /// The clock's milliseconds, from an origin of its own.
    fn now_ms(&self) -> u64 {
        match self {
            #[cfg(feature = "time-base")]
            Self::Program(time_base) => time_base.now_ns() / 1_000_000,
            Self::Host => wz_host_sync::monotonic_ns() / 1_000_000,
        }
    }

    /// Run `with` on the time base, loaned, or on null for the host's clock: what a door that
    /// holds a time base of its own is handed.
    #[cfg(feature = "e2e-supervision")]
    fn lend<R>(&self, with: impl FnOnce(crate::door_reads::TimeBaseLoan) -> R) -> R {
        match self {
            #[cfg(feature = "time-base")]
            Self::Program(time_base) => {
                use crate::time_base::{
                    zext_owned_time_base_t, zext_time_base_drop, zext_time_base_loan,
                    zext_time_base_move,
                };
                let mut held = zext_owned_time_base_t {
                    handle: time_base.clone().into_raw(),
                };
                // SAFETY: the hold `held` owns, which stands for the call of `with`.
                let done = with(unsafe { zext_time_base_loan(&held) });
                // SAFETY: that hold, let go of once.
                unsafe { zext_time_base_drop(zext_time_base_move(&mut held)) };
                done
            }
            Self::Host => with(core::ptr::null()),
        }
    }
}

/// What a session runs of `zext/e2e`: made at its open, from the config's statement.
pub(crate) struct SessionE2e {
    sends: Box<[SendRow]>,
    receives: Box<[ReceiveRow]>,
    clock: E2eClock,
    #[cfg(feature = "e2e-supervision")]
    supervision: Option<Supervision>,
}

impl SessionE2e {
    /// [`Self::make`]'s table, held by the session and by its engine, which asks it as its judge.
    pub(crate) fn shared(
        statement: &E2eStatement,
        clock: E2eClock,
    ) -> Result<Shared<Self>, ZResult> {
        Shared::try_boxed(Self::make(statement, clock)?).map_err(|_| Z_ERR_SYSTEM_OUT_OF_MEMORY)
    }

    /// The table of `statement`'s node, on `clock`. `ZEXT_ERR_UNSUPPORTED` for a protected message
    /// of the node this form does not take ([`not_taken`]); `Z_ERR_SYSTEM_OUT_OF_MEMORY` where the
    /// heap has no room for a part of it; `Z_ERR_CONFIG_INVALID_VALUE` for a frame writer, a judge
    /// or a supervisor refused for another reason. Each refusal of a message's part logs its path
    /// and the reason.
    pub(crate) fn make(statement: &E2eStatement, clock: E2eClock) -> Result<Self, ZResult> {
        let (catalog, node) = (&statement.catalog, statement.node);
        // Asked before a row is made, as each order says how many rows there will be.
        let messages = catalog.messages();
        let sent = key_order(messages, node, |message| &message.publishers).map_err(no_room)?;
        let received =
            key_order(messages, node, |message| &message.subscribers).map_err(no_room)?;
        let mut sends = heap_rows(sent.len()).map_err(no_room)?;
        let mut receives = heap_rows(received.len()).map_err(no_room)?;
        #[cfg(feature = "e2e-supervision")]
        let mut supervised = heap_rows(received.len()).map_err(no_room)?;
        #[cfg(feature = "e2e-supervision")]
        let mut value_cell = 0usize;
        for (index, message) in messages.iter().enumerate() {
            if message.protection.is_none() {
                continue;
            }
            let publishes = names(&message.publishers, node);
            let subscribes = names(&message.subscribers, node);
            if !publishes && !subscribes {
                continue;
            }
            // One reading of the profile, which the message's sender and judge share.
            let profile = catalog
                .protection_profile(index)
                .map_err(|why| handle_refused(index, why))?;
            let max_bytes = profile.frame().max_bytes;
            if let Some((member, why)) = not_taken(message, subscribes, max_bytes) {
                return Err(refused(ZEXT_ERR_UNSUPPORTED, index, member, &why));
            }
            let max_bytes = max_bytes.unwrap_or_default();
            if publishes {
                // A session runs for as long as the program does: its streams count on past the
                // largest value, which the judges read as a step of one.
                let options = SenderOptions {
                    rollover: Rollover::Wrap,
                    ..SenderOptions::default()
                };
                let sender = catalog
                    .sender_under(&profile, index, node, options)
                    .map_err(|why| handle_refused(index, why))?;
                let row = SendRow {
                    key: key_copy(&message.key_expr)?,
                    sending: Mutex::new(Sending {
                        sender,
                        room: zeroed_bytes(max_bytes)
                            .ok_or(Z_ERR_SYSTEM_OUT_OF_MEMORY)?
                            .into_boxed_slice(),
                    }),
                    holder: AtomicUsize::new(0),
                };
                push_heap_row(&mut sends, row).map_err(no_room)?;
            }
            if subscribes {
                let receiver = catalog
                    .receiver_under(&profile, index, node, slot_limit())
                    .map_err(|why| handle_refused(index, why))?;
                #[cfg(feature = "e2e-supervision")]
                {
                    let rows = match catalog.supervision_rows(index, node) {
                        Ok(rows) => rows,
                        Err(HandleError::NotSupervised) => Vec::new(),
                        Err(why) => return Err(handle_refused(index, why)),
                    };
                    if !rows.is_empty() {
                        value_cell = value_cell.max(max_bytes);
                    }
                    push_heap_row(&mut supervised, rows).map_err(no_room)?;
                }
                let row = ReceiveRow {
                    key: key_copy(&message.key_expr)?,
                    receiver: Mutex::new(receiver),
                    #[cfg(feature = "e2e-supervision")]
                    streams: Streams::default(),
                };
                push_heap_row(&mut receives, row).map_err(no_room)?;
            }
        }
        #[cfg(feature = "e2e-supervision")]
        let supervision = match Supervision::over(
            catalog.supervision_start_delay_ms(),
            &supervised,
            value_cell,
            &mut receives,
            &clock,
        ) {
            Ok(supervision) => supervision,
            Err(code) => {
                wz_session_core::diag_error!(
                    "zext/e2e/catalog: the supervisor of its streams is refused ({})",
                    code
                );
                return Err(match code {
                    Z_ERR_SYSTEM_OUT_OF_MEMORY => code,
                    _ => Z_ERR_CONFIG_INVALID_VALUE,
                });
            }
        };
        permute(&mut sends, &sent);
        permute(&mut receives, &received);
        Ok(Self {
            sends: sends.into_boxed_slice(),
            receives: receives.into_boxed_slice(),
            clock,
            #[cfg(feature = "e2e-supervision")]
            supervision,
        })
    }

    /// The session's supervisor, for a node the catalog supervises a stream of.
    #[cfg(feature = "e2e-supervision")]
    pub(crate) fn supervisor(
        &self,
    ) -> Option<*mut crate::stream_supervision::zext_loaned_stream_supervisor_t> {
        self.supervision.as_ref().map(Supervision::loan)
    }

    /// Mark the stream of `row` that `verdict` judged `frame` in as received, with the frame as
    /// its last value.
    #[cfg(feature = "e2e-supervision")]
    fn mark_received(&self, row: &ReceiveRow, verdict: &Verdict, frame: &[u8]) {
        let (Some(supervision), Some(stream)) = (self.supervision.as_ref(), verdict.stream) else {
            return;
        };
        let Some(number) = row.streams.number(stream) else {
            return;
        };
        if !received(verdict) {
            return;
        }
        // A frame longer than the supervisor's value cell is still a reception, which the door
        // records before it answers `Z_ERR_OVERFLOW`.
        // SAFETY: the supervisor lives as long as the table, and `frame` is readable for its
        // length.
        let _ = unsafe {
            crate::ffi::aside(|| {
                crate::stream_supervision::zext_stream_supervisor_received(
                    supervision.loan(),
                    number,
                    frame.as_ptr(),
                    frame.len(),
                )
            })
        };
    }
}

impl SampleJudge for SessionE2e {
    fn judge(&self, sample: &SampleRef<'_>) -> Option<Verdict> {
        // A delete carries no frame.
        if sample.kind != SampleKind::Put {
            return None;
        }
        let row = row_of(&self.receives, sample.keyexpr, |row| &*row.key)?;
        let now = self.clock.now_ms();
        // A frame whose counter does not fit the judge is of no stream of the message.
        let verdict = row.receiver.lock().receive(0, sample.payload, now).ok()?;
        #[cfg(feature = "e2e-supervision")]
        self.mark_received(row, &verdict, sample.payload);
        Some(verdict)
    }

    fn protect(
        &self,
        keyexpr: &str,
        payload: &[u8],
        send: &mut dyn FnMut(&[u8]),
    ) -> Result<(), ProtectRefused> {
        match row_of(&self.sends, keyexpr, |row| &*row.key) {
            Some(row) => row.protect(payload, send),
            None => {
                send(payload);
                Ok(())
            }
        }
    }
}

/// The storage an object of this library was lent and lays its rows in: a type of its own, so that
/// whoever keeps it is read as keeping those rows (`deploy/fact_owners.json`, `primitives`), which its
/// bytes alone do not say.
///
/// Kept as the pointer its box was leaked to, given back by `Drop`: a `Box` moved with its holder
/// would claim its bytes as its own alone at each move, which leaves the object's pointer into them no
/// longer valid.
#[cfg(feature = "e2e-supervision")]
struct RowStorage(core::ptr::NonNull<[u8]>);

#[cfg(feature = "e2e-supervision")]
impl RowStorage {
    /// `len` bytes of the heap; `None` where it has no room for them.
    fn of(len: usize) -> Option<Self> {
        let bytes = zeroed_bytes(len)?.into_boxed_slice();
        Some(Self(core::ptr::NonNull::from(Box::leak(bytes))))
    }

    /// Where it lies.
    fn at(&self) -> *mut core::ffi::c_void {
        self.0.as_ptr().cast()
    }

    /// Its bytes.
    fn len(&self) -> usize {
        self.0.len()
    }
}

#[cfg(feature = "e2e-supervision")]
impl Drop for RowStorage {
    fn drop(&mut self) {
        // SAFETY: the box `of` leaked, given back once; the object laid in it was dropped before it, as
        // its holder answers for.
        unsafe { drop(Box::from_raw(self.0.as_ptr())) };
    }
}

/// The session's reception supervisor and the storage it was lent, given back once it is dropped.
#[cfg(feature = "e2e-supervision")]
struct Supervision {
    supervisor: crate::stream_supervision::zext_owned_stream_supervisor_t,
    storage: RowStorage,
}

// SAFETY: the supervisor is reached through its doors alone, each of which runs under its lock,
// from any thread.
#[cfg(feature = "e2e-supervision")]
unsafe impl Send for Supervision {}
// SAFETY: as for `Send`.
#[cfg(feature = "e2e-supervision")]
unsafe impl Sync for Supervision {}

#[cfg(feature = "e2e-supervision")]
impl Supervision {
    /// A supervisor over `rows`, each the rows of one message, on `clock`, started `start_delay_ms`
    /// after its first poll and keeping last values of `value_cell` bytes where the build keeps
    /// them, each message's streams written to the receive row of the same place in `receives`; `None` for
    /// no row. `Err` with a code of the supervisor's doors, `Z_ERR_SYSTEM_OUT_OF_MEMORY` among them
    /// for a storage the heap has no room for.
    fn over(
        start_delay_ms: u32,
        rows: &[Vec<wz_app_frame::message_catalog::StreamRow>],
        value_cell: usize,
        receives: &mut [ReceiveRow],
        clock: &E2eClock,
    ) -> Result<Option<Self>, ZResult> {
        use crate::stream_supervision::{
            zext_owned_stream_supervisor_t, zext_stream_supervisor_add,
            zext_stream_supervisor_new_in, zext_stream_supervisor_storage_size,
        };
        let count = rows.iter().map(Vec::len).sum::<usize>();
        if count == 0 {
            return Ok(None);
        }
        let mut len = 0usize;
        // SAFETY: a writable count.
        let sized = crate::ffi::step(|| unsafe {
            zext_stream_supervisor_storage_size(count, value_cell, &mut len)
        });
        if sized != Z_OK {
            return Err(sized);
        }
        let storage = RowStorage::of(len).ok_or(Z_ERR_SYSTEM_OUT_OF_MEMORY)?;
        // Held before the supervisor is made, so a refusal of its door gives the storage back with
        // the gravestone, whose drop does nothing.
        let mut held = Self {
            supervisor: zext_owned_stream_supervisor_t {
                handle: core::ptr::null_mut(),
            },
            storage,
        };
        // SAFETY: `len` bytes lent to the supervisor, which the returned value drops before them;
        // `time_base` is null or a loan that stands for the call.
        let code = clock.lend(|time_base| unsafe {
            crate::ffi::step(|| {
                zext_stream_supervisor_new_in(
                    &mut held.supervisor,
                    held.storage.at(),
                    held.storage.len(),
                    count,
                    value_cell,
                    start_delay_ms,
                    time_base,
                )
            })
        });
        if code != Z_OK {
            return Err(code);
        }
        let mut first = 0usize;
        for (streams, receive) in rows.iter().zip(receives) {
            for row in streams {
                // SAFETY: the supervisor `held` holds; its number is not asked for, as it is the
                // stream's place (`Streams`).
                let code = unsafe {
                    crate::ffi::step(|| {
                        zext_stream_supervisor_add(
                            held.loan(),
                            row.period_ms,
                            row.factor,
                            row.sender,
                            row.awaited,
                            core::ptr::null_mut(),
                        )
                    })
                };
                if code != Z_OK {
                    return Err(code);
                }
            }
            receive.streams = Streams {
                first,
                count: streams.len(),
            };
            first = first.saturating_add(streams.len());
        }
        Ok(Some(held))
    }

    /// The supervisor, loaned: a pointer cast, as its doors' loans are. Its doors that change it
    /// write behind its handle, under its lock, and never the handle itself.
    fn loan(&self) -> *mut crate::stream_supervision::zext_loaned_stream_supervisor_t {
        core::ptr::addr_of!(self.supervisor)
            .cast_mut()
            .cast::<crate::stream_supervision::zext_loaned_stream_supervisor_t>()
    }
}

#[cfg(feature = "e2e-supervision")]
impl Drop for Supervision {
    fn drop(&mut self) {
        use crate::stream_supervision::{zext_stream_supervisor_drop, zext_stream_supervisor_move};
        // SAFETY: the supervisor this value made, dropped once, before the storage it was lent, which
        // the fields' own drops give back after this.
        unsafe { zext_stream_supervisor_drop(zext_stream_supervisor_move(&mut self.supervisor)) };
    }
}

/// A put of `payload` on `keyexpr` through the session's judge `judge`: `put` is handed the frame
/// that protects it, or the payload on a key the judge does not protect, and its code answered.
/// `Z_EINVAL` for a frame the judge refused and `ZEXT_ERR_UNSUPPORTED` for a put made inside the
/// delivery of one on the same message, nothing put.
pub(crate) fn put_protected(
    judge: &wz_capi_coop::SessionSampleJudge,
    keyexpr: &str,
    payload: &[u8],
    put: impl FnOnce(&[u8]) -> ZResult,
) -> ZResult {
    let mut put = Some(put);
    let mut code = Z_OK;
    let protected = judge.0.protect(keyexpr, payload, &mut |frame| {
        if let Some(put) = put.take() {
            code = put(frame);
        }
    });
    match protected {
        Ok(()) => code,
        Err(ProtectRefused::Frame) => Z_EINVAL,
        Err(ProtectRefused::Reentered) => ZEXT_ERR_UNSUPPORTED,
    }
}

/// The verdict the session's judge gave `sample`, written to `out`: `Z_OK`;
/// `ZEXT_ERR_NOT_FOUND` for a sample of a key no protected message of the node names, a delete,
/// a frame of no stream of its message, a sample of a session whose config states no `zext/e2e`
/// and a sample kept past its callback, `out` zeroed; `Z_EINVAL` for a `struct_size` of `out`
/// short of the base, nothing written; `Z_ERR_NULL` for a null `sample` or `out`.
///
/// # Safety
/// `sample` is null or a loaned sample of this library; `out` is null or a struct of
/// `struct_size` writable bytes.
#[no_mangle]
pub unsafe extern "C" fn zext_sample_get_e2e_verdict(
    sample: *const crate::pubsub::z_loaned_sample_t,
    out: *mut crate::e2e_verdict::zext_e2e_verdict_t,
) -> ZResult {
    use crate::e2e_verdict::{to_c, zext_e2e_verdict_t};
    crate::ffi::guarded(|| {
        let out = match crate::sized::Out::of(out) {
            Ok(out) => out,
            Err(code) => return code,
        };
        out.put(&zext_e2e_verdict_t::default());
        let Some(marshal) = crate::pubsub::sample_marshal(sample) else {
            return Z_ERR_NULL;
        };
        match marshal.verdict() {
            Some(verdict) => {
                out.put(&to_c(verdict));
                Z_OK
            }
            None => ZEXT_ERR_NOT_FOUND,
        }
    })
}

/// The reception supervisor of the session `session` was opened with, which supervises the
/// streams the catalog of its config's `zext/e2e` supervises for the node: the program sets its
/// loss callback, its condition and the senders present, and polls it, with the supervisor's own
/// doors, as it would one it made. The session keeps it until it is dropped. NULL for a null
/// session and one whose node receives no supervised stream.
///
/// # Safety
/// `session` is null or a loaned session of this library.
#[cfg(feature = "e2e-supervision")]
#[no_mangle]
pub unsafe extern "C" fn zext_session_get_stream_supervisor(
    session: *const crate::session::z_loaned_session_t,
) -> *mut crate::stream_supervision::zext_loaned_stream_supervisor_t {
    crate::ffi::guard_val(|| {
        crate::session::session_handle(session)
            .and_then(|handle| handle.ext.e2e.as_deref())
            .and_then(SessionE2e::supervisor)
            .unwrap_or(core::ptr::null_mut())
    })
}

/// A synthetic catalog of two nodes and three messages, each published by `src` and received by
/// `dst`: two protected under a profile of a three-byte header whose frames hold at most 16
/// bytes, the first supervised, and one not protected. Every name and value is made up.
#[cfg(test)]
pub(crate) const SYNTHETIC_CATALOG: &str = r#"{
  nodes: [{name: 'src'}, {name: 'dst'}],
  e2e_profiles: {
    ev: {name: 'ev',
         fields: [{name: 'crc', bytes: 1}, {name: 'counter', bytes: 1},
                  {name: 'length', bytes: 1}],
         crc: {field: 'crc', width: 8, poly: '0x2F', init: '0xFF', refin: false, refout: false,
               xorout: '0x00', cover: ['counter', 'length', '@payload']},
         length: {field: 'length', counts: 'frame'},
         counter: {field: 'counter', max_gap: 2, timeout_ms: 50},
         frame: {max_bytes: 16}},
  },
  messages: [
    {key_expr: 'demo/e2e/a', id: 1, publishers: ['src'], subscribers: ['dst'], period_ms: 10,
     protection: {profile: 'ev', values: {}}, supervision: {factor: 3}},
    {key_expr: 'demo/e2e/b', id: 2, publishers: ['src'], subscribers: ['dst'],
     protection: {profile: 'ev', values: {}}},
    {key_expr: 'demo/plain', id: 3, publishers: ['src'], subscribers: ['dst']},
  ],
}"#;

/// Whether `nodes`, a list of a message's, names `node`.
// Out of line: a table asks it four times over, and each inlined the search.
#[inline(never)]
fn names(nodes: &[usize], node: usize) -> bool {
    nodes.contains(&node)
}

/// A row's key, and its position among the rows of its kind as they are made.
type Placed<'a> = (&'a str, usize);

/// The rows a table makes of the protected ones of `messages` that name `node` in the list `listed`
/// picks, one each, in the order of their keys, where the table looks a row up. Each is placed by
/// a binary search among those placed before it: one body for the two kinds of rows, which are made
/// in the messages' order and moved into this one ([`permute`]).
// Not the library's sort: over so few it compiles to more than they are worth.
#[inline(never)]
fn key_order<'a>(
    messages: &'a [Message],
    node: usize,
    listed: fn(&Message) -> &[usize],
) -> Result<Vec<Placed<'a>>, CapacityFull<()>> {
    let made = messages
        .iter()
        .filter(|message| message.protection.is_some() && names(listed(message), node));
    let mut order: Vec<Placed<'a>> = heap_rows(made.clone().count())?;
    for (at, message) in made.enumerate() {
        let key = message.key_expr.as_str();
        let place = order.partition_point(|(placed, _)| *placed <= key);
        insert_heap_row(&mut order, place, (key, at)).map_err(|_| CapacityFull(()))?;
    }
    Ok(order)
}

/// `rows` rearranged so that the row at each place is the one that stood at `order`'s position
/// for it, by swaps: the row that stood at a place already passed was swapped away along
/// `order`, so it is followed there.
fn permute<R>(rows: &mut [R], order: &[Placed<'_>]) {
    let stood_at = |place: usize| order.get(place).map(|(_, position)| *position);
    for at in 0..rows.len() {
        let mut from = stood_at(at).unwrap_or(at);
        while from < at {
            from = stood_at(from).unwrap_or(at);
        }
        if let Some((head, tail)) = rows.split_at_mut_checked(from) {
            if let (Some(here), Some(there)) = (head.get_mut(at), tail.first_mut()) {
                core::mem::swap(here, there);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::vec;
    use wz_app_frame::e2e_receiver::Status;
    use wz_session_core::reliability::Reliability;

    /// Rows come out in the order of their keys whatever order they were made in, each with its
    /// own payload, and a message that is unprotected or names the node in the other list alone has
    /// none. Turned red by `permute` following the wrong chain, or by `key_order` comparing
    /// anything but the keys or counting a message that makes no row.
    #[test]
    fn rows_are_laid_out_in_the_order_of_their_keys() {
        let message = |key: &str, more: &str| {
            alloc::format!(
                "{{key_expr: '{key}', id: {}, publishers: ['src'], subscribers: ['dst']{more}}},",
                key.bytes().map(usize::from).sum::<usize>()
            )
        };
        let protected = |key| message(key, ", protection: {profile: 'ev', values: {}}");
        let made = ["m/c", "m/a", "m/d", "m/b", "a"];
        let mut messages: alloc::string::String = made.map(protected).concat();
        messages.insert_str(0, &message("m/0", ""));
        let (before, _) = SYNTHETIC_CATALOG
            .split_once("messages: [")
            .expect("the catalog's messages");
        let catalog = alloc::format!("{before}messages: [{messages}]}}");
        let statement = E2eStatement::read("src", &catalog).expect("the catalog is read");
        let messages = statement.catalog.messages();
        let order = key_order(messages, statement.node, |message| &message.publishers)
            .expect("room for the order");
        assert_eq!(
            order,
            [("a", 4), ("m/a", 1), ("m/b", 3), ("m/c", 0), ("m/d", 2)]
        );
        let mut rows = made;
        permute(&mut rows, &order);
        assert_eq!(rows, ["a", "m/a", "m/b", "m/c", "m/d"]);
        let none = key_order(messages, statement.node, |message| &message.subscribers)
            .expect("nothing is asked for");
        assert!(none.is_empty());
        let mut cycle = ['a', 'b', 'c', 'd'];
        permute(&mut cycle, &[2, 0, 3, 1].map(|from| ("", from)));
        assert_eq!(cycle, ['c', 'a', 'd', 'b']);
    }

    fn statement(node: &str) -> E2eStatement {
        E2eStatement::read(node, SYNTHETIC_CATALOG).expect("the catalog and the node are read")
    }

    fn table(node: &str) -> SessionE2e {
        table_on(node, E2eClock::Host)
    }

    fn table_on(node: &str, clock: E2eClock) -> SessionE2e {
        SessionE2e::make(&statement(node), clock).expect("the table is made")
    }

    /// A session on a time base of the program's tells the silence a frame ends by the program's
    /// time, however little the host's clock moved, and its supervisor's deadline passes with that
    /// time too. Turned red by a
    /// judge, or a supervisor, made on the host's clock.
    #[cfg(all(feature = "time-base", feature = "e2e-supervision"))]
    #[test]
    fn a_sessions_judges_and_its_supervisor_keep_the_programs_time() {
        use core::sync::atomic::AtomicU64;
        use wz_node_time::time_base::{ProgramTime, TimeBaseHold, TimeBaseStorage};

        /// The program's time, in milliseconds.
        struct Tells(alloc::sync::Arc<AtomicU64>);

        impl ProgramTime for Tells {
            fn now_ns(&self) -> u64 {
                self.0.load(Ordering::SeqCst) * 1_000_000
            }
        }

        let now_ms = alloc::sync::Arc::new(AtomicU64::new(1_000));
        let time_base = TimeBaseHold::new(
            Box::leak(Box::new(TimeBaseStorage::new())),
            Box::new(Tells(now_ms.clone())),
        )
        .expect("a storage of its own");
        let (src, dst) = (table("src"), table_on("dst", E2eClock::Program(time_base)));
        let losses = || {
            let mut told = usize::MAX;
            let supervisor = dst.supervisor().expect("a supervised stream");
            // SAFETY: the table's own supervisor, which it keeps.
            let code = unsafe {
                crate::stream_supervision::zext_stream_supervisor_poll(supervisor, &mut told)
            };
            assert_eq!(code, Z_OK);
            told
        };
        let judged = |payload: &[u8]| {
            let frame = put(&src, "demo/e2e/a", payload).expect("protected");
            let verdict = dst.judge(&received("demo/e2e/a", &frame)).expect("judged");
            verdict.silence_ms
        };
        assert_eq!(losses(), 0, "CONTROL: the first poll activates");
        assert_eq!(judged(b"v"), None, "CONTROL: a first frame ends no silence");
        now_ms.fetch_add(30, Ordering::SeqCst);
        assert_eq!(losses(), 0, "at the deadline of three periods");
        now_ms.fetch_add(30, Ordering::SeqCst);
        assert_eq!(losses(), 1, "past it");
        assert_eq!(judged(b"w"), Some(60), "the silence the next frame ends");
    }

    /// What the table hands a put of `payload` on `key` to send, or its refusal.
    fn put(table: &SessionE2e, key: &str, payload: &[u8]) -> Result<Vec<u8>, ProtectRefused> {
        let mut sent = Vec::new();
        table
            .protect(key, payload, &mut |frame| sent.extend_from_slice(frame))
            .map(|()| sent)
    }

    fn received<'a>(key: &'a str, frame: &'a [u8]) -> SampleRef<'a> {
        SampleRef::new(key, frame, SampleKind::Put, Reliability::Reliable)
    }

    /// A put of the publishing node on a protected key is the frame that protects it, which the
    /// receiving node's table judges, the first frame as the baseline and the next as the next of
    /// its stream; a key the catalog does not protect is put and handed out as it is, with no
    /// verdict, and so is a delete. Turned red by a put that sends the payload bare
    /// (`SessionE2e::protect`), a judge of the wrong message (`row_of`) or one that judges a
    /// delete.
    #[test]
    fn a_put_on_a_protected_key_is_the_frame_the_receiving_node_judges() {
        let (src, dst) = (table("src"), table("dst"));
        let first = put(&src, "demo/e2e/a", b"v").expect("protected");
        assert_eq!(first.len(), 4, "the header and the payload");
        let verdict = dst.judge(&received("demo/e2e/a", &first)).expect("judged");
        assert_eq!(
            (
                verdict.status,
                verdict.counter,
                verdict.payload_offset,
                verdict.payload_bytes
            ),
            (Status::First, Some(0), 3, 1)
        );
        let next = put(&src, "demo/e2e/a", b"w").expect("protected");
        let verdict = dst.judge(&received("demo/e2e/a", &next)).expect("judged");
        assert_eq!((verdict.status, verdict.counter), (Status::Ok, Some(1)));
        let other = put(&src, "demo/e2e/b", b"x").expect("protected");
        assert_eq!(
            dst.judge(&received("demo/e2e/b", &other)).map(|v| v.status),
            Some(Status::First),
            "each message has a stream of its own"
        );

        assert_eq!(put(&src, "demo/plain", b"p"), Ok(vec![b'p']));
        assert_eq!(dst.judge(&received("demo/plain", b"p")), None);
        let delete = SampleRef::new("demo/e2e/a", b"", SampleKind::Del, Reliability::Reliable);
        assert_eq!(dst.judge(&delete), None, "a delete carries no frame");
        assert_eq!(
            src.judge(&received("demo/e2e/a", &first)),
            None,
            "a node that only publishes the message judges none of it"
        );
    }

    /// A payload whose frame the profile's `frame.max_bytes` does not admit is refused, nothing
    /// is sent and no counter value is taken: the next put carries the first. Turned red by a
    /// refusal that sends, or a room sized past the profile's bound.
    #[test]
    fn a_payload_past_the_frame_bound_is_refused_and_takes_no_counter() {
        let (src, dst) = (table("src"), table("dst"));
        let mut sent = false;
        assert_eq!(
            src.protect("demo/e2e/a", &[0u8; 14], &mut |_| sent = true),
            Err(ProtectRefused::Frame)
        );
        assert!(!sent, "nothing is sent");
        let frame = put(&src, "demo/e2e/a", &[0u8; 13]).expect("16 bytes is the bound");
        assert_eq!(frame.len(), 16);
        assert_eq!(
            dst.judge(&received("demo/e2e/a", &frame))
                .and_then(|v| v.counter),
            Some(0)
        );
    }

    /// A put on a message made from inside the sending of one on the same message, on the same
    /// thread, is refused rather than wait for itself; one on another message is sent, and the
    /// message is put again once the first send returned. Turned red by a row whose holder is not
    /// marked, which deadlocks here, or not cleared, which refuses the last put.
    #[test]
    fn a_put_inside_the_sending_of_one_on_the_same_message_is_refused() {
        let src = table("src");
        let mut inner = None;
        let mut other = None;
        src.protect("demo/e2e/a", b"v", &mut |_| {
            inner = Some(src.protect("demo/e2e/a", b"w", &mut |_| {}));
            other = Some(put(&src, "demo/e2e/b", b"x").map(|_| ()));
        })
        .expect("protected");
        assert_eq!(inner, Some(Err(ProtectRefused::Reentered)));
        assert_eq!(other, Some(Ok(())));
        assert!(put(&src, "demo/e2e/a", b"y").is_ok());
    }

    /// Each shape of a protected message this form does not take is named by the member that
    /// asks for it, and one that asks for none is taken. Turned red by a shape `not_taken` lets
    /// through.
    #[test]
    fn the_shapes_this_form_does_not_take_are_named() {
        let catalog = statement("src").catalog;
        let protected = catalog.messages()[0].clone();
        assert_eq!(not_taken(&protected, true, Some(16)), None);
        assert_eq!(
            not_taken(&protected, true, None).map(|(member, _)| member),
            Some("/protection/profile")
        );

        let keyed = Catalog::parse(
            "{nodes: [{name: 'a'}], messages: [{key_expr: 'k/one', id: 1, publishers: ['a'], \
             subscribers: [], instance_key: [{field: 'zone', values: [1, 2]}]}]}",
            limits_lent(LentRows {
                messages: 4,
                ..LentRows::of(&wz_session_core::process_limits::ProcessRows::BUILD)
            }),
        )
        .expect("a catalog of an instance key");
        let mut instances = protected.clone();
        instances.instance_key = keyed.messages()[0].instance_key.clone();
        assert_eq!(
            not_taken(&instances, false, Some(16)).map(|(member, _)| member),
            Some("/instance_key")
        );

        let mut segmented = protected.clone();
        segmented.segment_profile = Some(0);
        assert_eq!(
            not_taken(&segmented, false, Some(16)).map(|(member, _)| member),
            Some("/segment_profile")
        );

        let mut bound = protected.clone();
        bound.senders = vec![wz_app_frame::message_catalog::Sender { node: 0, id: 1 }];
        assert_eq!(
            not_taken(&bound, false, Some(16)),
            None,
            "a node that only publishes keeps no slot"
        );
        #[cfg(not(feature = "e2e-sender-demux"))]
        assert_eq!(
            not_taken(&bound, true, Some(16)).map(|(member, _)| member),
            Some("/senders")
        );
        #[cfg(feature = "e2e-sender-demux")]
        assert_eq!(not_taken(&bound, true, Some(16)), None);
    }

    /// A node the catalog does not name, and a catalog its reader refuses, are no statement.
    #[test]
    fn a_node_not_named_and_a_refused_catalog_are_not_read() {
        for (node, catalog) in [("nowhere", SYNTHETIC_CATALOG), ("src", "{nodes: 1}")] {
            let refused = E2eStatement::read(node, catalog).err();
            assert!(matches!(refused, Some(Refused::Value)), "{node}");
        }
        assert!(statement("dst").judged().is_ok());
    }

    /// The receiving node's table holds one supervisor, with a stream for the supervised message
    /// alone; a node that receives no supervised stream holds none. Turned red by a supervisor
    /// made for a message the catalog does not supervise, or numbers given to the wrong row.
    #[cfg(feature = "e2e-supervision")]
    #[test]
    fn the_receiving_node_supervises_the_streams_the_catalog_supervises() {
        let (src, dst) = (table("src"), table("dst"));
        assert!(src.supervisor().is_none());
        assert!(dst.supervisor().is_some());
        let streams = |key: &str| {
            row_of(&dst.receives, key, |row| &*row.key)
                .map(|row| row.streams.count)
                .expect("a row")
        };
        assert_eq!((streams("demo/e2e/a"), streams("demo/e2e/b")), (1, 0));
    }

    /// Each supervised message's streams are numbered on from where the message before it in
    /// the catalog left off, and a judge's stream past its message's streams has no number.
    /// Turned red by a run that restarts at each message, or a number given past its count.
    #[cfg(feature = "e2e-supervision")]
    #[test]
    fn a_messages_streams_are_numbered_on_from_the_message_before_it() {
        let run = Streams { first: 3, count: 2 };
        assert_eq!(
            (run.number(0), run.number(1), run.number(2)),
            (Some(3), Some(4), None)
        );
        assert_eq!(Streams::default().number(0), None);

        let both = SYNTHETIC_CATALOG.replace(
            "subscribers: ['dst'],\n     protection: {profile: 'ev', values: {}}},",
            "subscribers: ['dst'], period_ms: 20,\n     protection: {profile: 'ev', values: {}}, \
             supervision: {factor: 2}},",
        );
        assert_ne!(
            both, SYNTHETIC_CATALOG,
            "the second message is supervised too"
        );
        let statement = E2eStatement::read("dst", &both).expect("the catalog is read");
        let dst = SessionE2e::make(&statement, E2eClock::Host).expect("the table is made");
        let run = |key: &str| {
            row_of(&dst.receives, key, |row| &*row.key)
                .map(|row| (row.streams.first, row.streams.count))
                .expect("a row")
        };
        assert_eq!((run("demo/e2e/a"), run("demo/e2e/b")), ((0, 1), (1, 1)));
    }

    /// Each allocation of the table a session is opened with refused alone, at the node that
    /// publishes and at the one that is supervised: no table is made and the open is answered that
    /// memory ran out. Turned red by a row, a room, a supervisor's storage or an order of the rows
    /// whose place ends the program, and by a full heap answered as a catalog refused.
    #[test]
    fn a_full_heap_is_answered_by_the_making_of_a_sessions_table() {
        for node in ["src", "dst"] {
            let statement = statement(node);
            let taken = crate::test_heap::each_refused(|given| {
                let (made, reached) = crate::test_heap::refused_at(given, || {
                    SessionE2e::shared(&statement, E2eClock::Host)
                });
                (made.err().unwrap_or(Z_OK), reached)
            });
            assert!(taken > 4, "{node}: rows, keys and rooms: {taken}");
        }
    }
}
