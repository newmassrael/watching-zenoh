// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The simulated world behind the pico ABI: sessions of the cooperative engine opened with
//! `z_open` over a transport the program supplies (`zext_transport_*`), whose program is this
//! module's in-memory network of streams, and stepped from the test's thread with
//! `zext_session_step` in place of their read tasks.
//!
//! The engine's own simulated world (`wz-capi-coop`'s `tests::sim`) is a module of that crate's
//! tests, and the pico ABI opens its sessions over one type of links, the host's or the
//! program's transport, so the program's transport is the one seam a test of this ABI has: the
//! links over it are the engine's own (`wz_runtime_coop::app_link`), as a program with a stack of
//! its own runs them, and nothing of the subject is replaced.
//!
//! Every session opens without its read task and is stepped by the world's turns: a turn passes
//! over the sessions, stepping each once with nothing waited for, until what the test waits for
//! holds. A dial's open is the one call that waits on a peer, so a send made while an open is
//! under way turns the world until it rests before the send returns, as the read task of the peer
//! would answer meanwhile; any other send only delivers. The world rests when that is a fact of
//! it ([`World::rests`]): no transport but an opening session's owes its sessions or the program
//! anything (no byte unread, no accepted stream untaken), and no session stepped holds input its
//! next step takes at once or owes its link's stack the rest of a frame. A step may move a session on without
//! moving a byte (a listener takes the stream it accepted at the end of one step and reads it in
//! the next), so whether a pass carried anything says nothing of rest. Guards are counts of
//! passes, never time.
//!
//! Time is the world's too: every session opens on the world's time base (`zext_time_base_*`),
//! which stands still while the world turns and moves only when the world rests and a turn waits
//! on something that has not come about, to the soonest deadline the sessions' last steps reported
//! (`next_due_ms`), or when a test moves it ([`World::advance_ms`]). A lease, a keep-alive or a
//! get's timeout therefore passes in a number of passes, never in the host's time, as the time of
//! a discrete-event simulation does. A call of the program that waits, a put of congestion control
//! `BLOCK` with no room on its link, therefore waits on turns its own thread does not make, so a
//! test turns the world between the calls that need one ([`World::turn`]); one that waits all the
//! same ends the run by name and not by the runner's deadline (`StillClock::read_ns`).
//!
//! A world carries streams, or datagrams whose listener tells each source apart as a link of its
//! own; either way its program may answer the open of the listener as under way and report how it
//! went later (`World::listening_late`), as a program whose sockets finish a listen
//! asynchronously does.
//!
//! A session dialled by [`World::try_dialling_over`] may share another's transport and be stepped
//! by a thread of its own ([`Hand`]), which the test's one poses as for each call of it: every call
//! is made in the order the test states, whichever thread it is of.

use core::cell::Cell;
use core::ffi::{c_char, c_void, CStr};
use std::ffi::CString;
use std::sync::{Arc, Mutex as StdMutex, MutexGuard};

use crate::abi::z_moved_config_t;
use crate::app_transport::{
    transport_of, zext_config_set_transport, zext_link_kind_t, zext_link_result_t, zext_link_t,
    zext_loaned_transport_t, zext_owned_transport_t, zext_transport_accepted,
    zext_transport_closed, zext_transport_drop, zext_transport_event, zext_transport_loan,
    zext_transport_move, zext_transport_new_in, zext_transport_received,
    zext_transport_storage_size, zext_transport_t, ZEXT_LINK_CLOSED, ZEXT_LINK_EVENT_CONNECTED,
    ZEXT_LINK_EVENT_WRITABLE, ZEXT_LINK_OK, ZEXT_LINK_STREAM_DIAL, ZEXT_LINK_STREAM_LISTEN,
    ZEXT_LINK_WOULD_BLOCK,
};
use crate::drive_mode::{zext_config_set_drive, ZEXT_DRIVE_APPLICATION};
use crate::result::{ZResult, ZEXT_ERR_LINK_FULL, Z_OK};
use crate::session::{engine_held, session_handle};
use crate::session_step::{zext_session_step, zext_session_step_report_t};
use crate::time_base::zext_config_set_time_base;
use crate::world_time::WorldTime;
use crate::{
    z_close, z_config_default, z_config_loan_mut, z_config_move, z_open, z_open_options_default,
    z_open_options_t, z_owned_config_t, z_owned_session_t, z_session_drop, z_session_loan,
    z_session_loan_mut, z_session_move, zp_config_insert, Z_CONFIG_CONNECT_KEY,
    Z_CONFIG_LISTEN_KEY, Z_CONFIG_MODE_KEY,
};
#[cfg(feature = "entropy-source")]
use std::sync::atomic::{AtomicU64, Ordering};
use wz_host_test_support::program_storage::ProgramStorage;
use wz_host_test_support::still_clock::StillClock;

/// What a world carries: the locator its listening session listens on and every other session
/// dials (synthetic), the endpoint every session's config states for it, the kinds the program is
/// asked to open a listener and a dial of it as, and the scheme it names the remote end of each
/// link its listener accepts in. The program is asked for the locator alone: a part the endpoint
/// states beside it is the link's, which the engine reads and the program never sees.
struct Network {
    locator: &'static CStr,
    stated: &'static CStr,
    listen: zext_link_kind_t,
    dial: zext_link_kind_t,
    scheme: &'static str,
}

/// A world of streams.
const STREAMS: Network = Network {
    locator: c"tcp/192.0.2.1:7447",
    stated: c"tcp/192.0.2.1:7447",
    listen: ZEXT_LINK_STREAM_LISTEN,
    dial: ZEXT_LINK_STREAM_DIAL,
    scheme: "tcp",
};

/// A world of datagrams, whose listener tells each source apart as a link of its own.
#[cfg(feature = "udp-listen")]
const DATAGRAMS: Network = Network {
    locator: c"udp/192.0.2.1:7447",
    stated: c"udp/192.0.2.1:7447",
    listen: crate::app_transport::ZEXT_LINK_DATAGRAM_LISTEN,
    dial: crate::app_transport::ZEXT_LINK_DATAGRAM,
    scheme: "udp",
};

/// How the program's stack loses a stream (`World::fault`), the other end hearing it closed each
/// time.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Fault {
    /// The next send of the session's end would block, and the stack reports the link failed,
    /// reset, before it is writable again: a socket whose pending write failed.
    SendFails,
    /// The stack reports the link failed, reset by the network.
    Reset,
    /// The stack reports the link closed, as a socket the far end closed.
    Closed,
    /// The next send of the session's end reports the link failed, reset, inside the send, and
    /// answers it as one that would block.
    SendFailsWithin,
}

/// How many bytes a send the program answers by script (`World::answer_next_send`) says it took.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Taken {
    /// Every byte it was handed.
    All,
    /// One byte more than it was handed, which no stack can have written.
    MoreThanGiven,
}

/// The most passes a turn makes: a script that never brings its outcome about fails rather than
/// hangs.
const TURNS: usize = 1_024;

/// One end of a stream: the transport it is a link of, by the index the world made it under, and
/// the link.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct End {
    transport: usize,
    link: zext_link_t,
}

/// The program's own reference to a transport the world made, at a place of the world's own.
struct ProgramRef(*mut zext_owned_transport_t);

// SAFETY: the place is the world's, reached under the world's lock or once the world has ended.
unsafe impl Send for ProgramRef {}

/// A session the turns step, by where its handle lies.
#[derive(Clone, Copy, PartialEq, Eq)]
struct SessionRef(*const z_owned_session_t);

// SAFETY: the handle is the test's `Node`, which stands while the turns step it.
unsafe impl Send for SessionRef {}

/// A session the turns step, and where.
#[derive(Clone)]
struct Stepped {
    session: SessionRef,
    /// The thread that steps it; none for the thread that turns the world.
    by: Option<Hand>,
    /// The drive thread of a session driven by the application, on which alone it steps, by its word
    /// ([`calling_word`]).
    drives: Option<usize>,
}

std::thread_local! {
    /// The word of the thread of the program the host's one poses as, 0 while it is itself.
    static POSES: Cell<usize> = const { Cell::new(0) };
}

/// The calling thread's word as a drive thread is named by it and the program's transport reads it:
/// the host's own (`wz_platform::os::current_word`), or that of the thread it poses as ([`Hand`]).
pub(crate) fn calling_word() -> usize {
    match POSES.get() {
        0 => wz_platform::os::current_word(),
        word => word,
    }
}

/// Whether the calling thread poses as another, whose word the engine reads nowhere of the host.
pub(crate) fn poses() -> bool {
    POSES.get() != 0
}

/// A thread of the program beside the test's own: the read task of a session, or one that drives a
/// session or puts on it. The host's one thread makes its calls, posing as it, so the test says
/// which goes first.
#[derive(Clone, Copy)]
pub(crate) struct Hand(usize);

impl Hand {
    /// The `nth` of them. Its word is odd, as no thread's of the host is.
    pub(crate) const fn nth(nth: usize) -> Self {
        Self(2 * nth + 1)
    }

    /// What `call` answers, made as this thread.
    pub(crate) fn run<T>(self, call: impl FnOnce() -> T) -> T {
        /// Puts back who the thread was before, an unwound call's too.
        struct Back(usize);
        impl Drop for Back {
            fn drop(&mut self) {
                POSES.set(self.0);
            }
        }
        let _back = Back(POSES.replace(self.0));
        call()
    }
}

#[derive(Default)]
struct State {
    /// The program's own reference to each transport the world made, by index, at a place of its
    /// own; none once the world has ended.
    transports: Vec<ProgramRef>,
    /// The listening session's listener, once it listens.
    listener: Option<End>,
    /// Whether the program answers the next listener's open as under way.
    listen_late: bool,
    /// The listener whose open the program answered as under way and has not reported yet.
    late: Option<End>,
    /// Whether the program answers the next dial's open as under way.
    dial_late: bool,
    /// The dial whose open the program answered as under way and has not reported yet.
    late_dial: Option<End>,
    /// Whether the next session opened states the peer mode.
    peer_next: bool,
    /// The transport the next session opens over, one the world made; one of its own for none.
    over_next: Option<usize>,
    /// The opens of a dial the program was asked for, as a program counts its connect attempts.
    dials: usize,
    /// How many of the dials the program is asked to open from now on it refuses, as a stack
    /// whose connect the network refuses at once does: `usize::MAX` for every one
    /// (`World::refuse_dials`), a count that runs down for the next few.
    refusing: usize,
    /// The opens of a listener the program was asked for.
    #[cfg(all(feature = "config-policy", feature = "listen-in-background"))]
    listens: usize,
    /// How many of the listeners the program is asked to open from now on it refuses, as a stack
    /// whose port another program holds does.
    #[cfg(all(feature = "config-policy", feature = "listen-in-background"))]
    refusing_listens: usize,
    /// The transports whose next send the program answers as one that would block, the link
    /// failing before it is writable again (`Fault::SendFails`).
    send_fails: Vec<usize>,
    /// The ends whose send would block and whose failure the next pass reports.
    failing: Vec<End>,
    /// The transports whose next fault the other end of the stream does not hear
    /// (`World::fault_unheard`).
    unheard: Vec<usize>,
    /// How many numbers before the one its sender's frames start at each `OpenAck` carried from
    /// now on announces as its `initial_sn` (`World::renumber_open_acks`).
    renumber_acks: Option<u64>,
    /// How many `OpenAck`s were carried renumbered.
    renumbered: usize,
    /// How many batches the world carries before the one it loses (`World::lose_batch`).
    #[cfg(feature = "config-policy")]
    loses: Option<usize>,
    /// How many of the `OpenAck`s sent from now on the world loses (`World::lose_open_acks`).
    #[cfg(feature = "config-policy")]
    loses_acks: usize,
    /// The ends whose stream went with nothing told to them: what they send is taken and goes
    /// nowhere, and nothing reaches them, as a socket whose far end's program let it go while
    /// the connection stands.
    orphans: Vec<End>,
    /// The transports whose next send the program answers as one that would block after it
    /// reported the link failed inside the send (`Fault::SendFailsWithin`).
    send_fails_within: Vec<usize>,
    /// The transports whose next send the program answers by script, with what it answers and
    /// what it says it took (`World::answer_next_send`).
    scripted: Vec<(usize, zext_link_result_t, Taken)>,
    /// What the program calls once from inside the next send of a transport, and which one
    /// (`World::call_inside_next_send`).
    inside: Option<(usize, Box<dyn FnOnce() + Send>)>,
    /// The two ends of each stream the world carries.
    streams: Vec<[End; 2]>,
    /// The sessions a turn steps.
    stepped: Vec<Stepped>,
    /// The transports of the sessions whose open is under way, each waiting on an answer that only
    /// a turn brings: what they hold is the open's to read once the send it made returns.
    opening: Vec<usize>,
    /// Whether a turn runs: a send made inside one delivers and turns nothing.
    turning: bool,
    /// Streams accepted, which names each one's remote end.
    accepted: u8,
    /// The code of the first step a turn was refused.
    refused: Option<ZResult>,
    /// Whether a turn inside an open ran out of passes before the world came to rest.
    restless: bool,
    /// The most bytes the program takes in one send, after which the end that sent them would
    /// block until the next pass reports it writable, as a socket whose send buffer the network
    /// drains between the program's steps; `None` takes every send whole.
    send_cap: Option<usize>,
    /// How long an end whose send took the cap would block for, in milliseconds of the world's time:
    /// 0 until the next pass.
    send_every_ms: u64,
    /// The ends whose send took the cap, each with the world's time the first pass from which on
    /// reports it writable.
    blocked: Vec<(End, u64)>,
    /// The ends whose far end's program reads nothing more (`World::stop_reading`), and how many
    /// sends of each are still taken before every one would block.
    unread: Vec<(End, usize)>,
    /// The bytes the program took in its sends since the last take (`World::take_carried`).
    #[cfg(feature = "config-limits")]
    carried: usize,
    /// How many sends the program took bytes of, by the transport that made them
    /// (`World::sends_of`).
    #[cfg(all(feature = "query", feature = "queryable"))]
    sends: Vec<usize>,
    /// The seed of the entropy every session opened from now on draws from, the world's own and
    /// not the system's (`World::on_program_entropy`); `None` leaves them the system's.
    #[cfg(feature = "entropy-source")]
    entropy_seed: Option<u64>,
    /// What the next session opened states in its config beside the world's own keys, in the
    /// order they were made (`World::configure_next_open`).
    #[cfg(any(
        feature = "config-limits",
        feature = "config-policy",
        feature = "entropy-source",
        feature = "link-tasks",
        feature = "unstable-api"
    ))]
    statements: Vec<Configure>,
}

/// A statement a test makes in the config of the next session the world opens, which it is
/// handed loaned, mutably. Its makers: the limits (`World::limit_next_open`), the tests that
/// state a policy, each of which states limits or retries a publication, and the tests that give
/// a session an entropy source of their own.
#[cfg(any(
    feature = "config-limits",
    feature = "config-policy",
    feature = "entropy-source",
    feature = "link-tasks",
    feature = "unstable-api"
))]
type Configure = Box<dyn FnOnce(*mut crate::z_loaned_config_t) + Send>;

/// Whether `sent` is a batch that starts with an `OpenAck`: one length-prefixed batch of a stream,
/// or a datagram's.
#[cfg(feature = "config-policy")]
fn is_open_ack(sent: &[u8]) -> bool {
    use wz_codecs::wire_const::{FLAG_T_OPEN_A, T_MID_OPEN};
    let batch = match sent.split_first_chunk::<2>() {
        Some((prefix, body)) if usize::from(u16::from_le_bytes(*prefix)) == body.len() => body,
        _ => sent,
    };
    batch
        .first()
        .is_some_and(|header| header & 0x1f == T_MID_OPEN && header & FLAG_T_OPEN_A != 0)
}

/// `batch`, one length-prefixed batch of a stream, again with the `initial_sn` it announces `by`
/// numbers lower, where it is an `OpenAck`; `None` for any other batch.
fn renumbered_open_ack(batch: &[u8], by: u64) -> Option<Vec<u8>> {
    use wz_codecs::wire_const::{FLAG_T_OPEN_A, T_MID_OPEN};
    /// The LEB128 number at the front of `bytes`, and how many bytes it took.
    fn read(bytes: &[u8]) -> Option<(u64, usize)> {
        let mut value = 0u64;
        for (at, byte) in bytes.iter().enumerate().take(10) {
            value |= u64::from(byte & 0x7f) << (7 * at);
            if byte & 0x80 == 0 {
                return Some((value, at + 1));
            }
        }
        None
    }
    let (prefix, body) = batch.split_first_chunk::<2>()?;
    let header = *body.first()?;
    if usize::from(u16::from_le_bytes(*prefix)) != body.len()
        || header & 0x1f != T_MID_OPEN
        || header & FLAG_T_OPEN_A == 0
    {
        return None;
    }
    let (_, lease) = read(body.get(1..)?)?;
    let at = 1 + lease;
    let (initial, taken) = read(body.get(at..)?)?;
    // A number on the ring: the link's ring divides the widest the build runs, so `by` before
    // `initial` on the widest is the same residue on the link's. An origin below `by` wraps, as the
    // 0 zenoh-pico's `open-initial-sn` announces does.
    let ring = wz_session_core::sn::wire::mask_from_res(wz_session_core::sn::SN_RES_WIDEST);
    let mut value = initial.wrapping_sub(by) & ring;
    let mut renumbered = body.get(..at)?.to_vec();
    loop {
        let byte = (value & 0x7f) as u8;
        value >>= 7;
        if value == 0 {
            renumbered.push(byte);
            break;
        }
        renumbered.push(byte | 0x80);
    }
    renumbered.extend_from_slice(body.get(at + taken..)?);
    let length = u16::try_from(renumbered.len()).ok()?;
    Some([&length.to_le_bytes()[..], &renumbered].concat())
}

impl State {
    /// The other end of the stream `end` is an end of.
    fn peer_of(&self, end: End) -> Option<End> {
        self.streams.iter().find_map(|[one, other]| {
            if *one == end {
                Some(*other)
            } else if *other == end {
                Some(*one)
            } else {
                None
            }
        })
    }
}

/// A network of streams between sessions of the pico ABI, and the turns that step them.
pub(crate) struct World {
    network: Network,
    state: StdMutex<State>,
    /// The world's time, and the time base its sessions read it by.
    time: WorldTime,
    /// How many fills the sessions' entropy of the world's made, all sessions together.
    #[cfg(feature = "entropy-source")]
    draws: Arc<AtomicU64>,
}

/// A session's entropy of the world's (`World::on_program_entropy`): a xorshift generator, and
/// the world's count of the fills.
#[cfg(feature = "entropy-source")]
struct WorldEntropy {
    state: StdMutex<u64>,
    draws: Arc<AtomicU64>,
}

/// The fill of a session's entropy of the world's.
#[cfg(feature = "entropy-source")]
unsafe extern "C" fn world_fill(context: *mut c_void, buf: *mut u8, len: usize) -> ZResult {
    // SAFETY: the context is the source's own, which the library holds until its drop, and `buf`
    // is `len` bytes the library hands to be written.
    let (source, out) = unsafe {
        (
            &*context.cast::<WorldEntropy>(),
            core::slice::from_raw_parts_mut(buf, len),
        )
    };
    let mut state = source
        .state
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    for byte in out {
        *state ^= *state << 13;
        *state ^= *state >> 7;
        *state ^= *state << 17;
        *byte = (*state >> 24) as u8;
    }
    source.draws.fetch_add(1, Ordering::SeqCst);
    Z_OK
}

/// The drop of a session's entropy of the world's, once its last hold goes.
#[cfg(feature = "entropy-source")]
unsafe extern "C" fn world_entropy_dropped(context: *mut c_void) {
    // SAFETY: the context is the box `World::try_open` made for the source, dropped once.
    drop(unsafe { Box::from_raw(context.cast::<WorldEntropy>()) });
}

/// The longest batch of a stream whose session states none, the one it opens at
/// (`PICO_UNICAST_BATCH_BYTES` where nothing is stated, under the build's bound where the build
/// holds more).
pub(crate) const OPENED_BATCH: usize =
    wz_session_core::limits::SessionLimits::BUILD.pico_unicast_batch_bytes();

/// One whole frame of such a stream, its longest batch and its two-byte length: a frame of the
/// link's send ring.
pub(crate) const OPENED_FRAME: usize = OPENED_BATCH + 2;

/// One whole frame of the longest batch the build holds and its two-byte length: the least a link
/// of a program's transport queues of what the program hands in (`APP_LINK_QUEUE_BYTES`).
#[cfg(feature = "config-limits")]
pub(crate) const FRAME: usize = {
    let unicast = wz_session_core::caps::PICO_UNICAST_BATCH_BYTES;
    let multicast = wz_session_core::caps::PICO_MULTICAST_BATCH_BYTES;
    (if unicast > multicast {
        unicast
    } else {
        multicast
    }) + 2
};

/// The most reads of the world's time between two turns: a wait nothing ends reads it at each look,
/// and the other calls a test makes with no turn between them read it a few times each.
const LOOKS: usize = 16 * TURNS;

/// What a transport's calls are made with: the world, and the transport's index in it. Let go of
/// by the transport's `drop`, once the last reference to the transport goes.
struct Side {
    world: Arc<World>,
    transport: usize,
}

/// A session of the world, its handle at a place that stays while the world steps it, however the
/// test moves the `Node`, and the index of the transport it opened over. Kept by a pointer, not a
/// `Box`: a box moved with the `Node` would claim the place as its alone, ending the pointer the
/// world steps the session by.
pub(crate) struct Node(core::ptr::NonNull<Placed>);

impl Drop for Node {
    fn drop(&mut self) {
        // SAFETY: the place `Self::new` leaked or `Self::from_place` took back, given back once.
        drop(unsafe { Box::from_raw(self.0.as_ptr()) });
    }
}

/// What a `Node` keeps at its place: the session first, so the place of the one is the place of
/// the other, and a caller handed the session's place ([`Node::into_place`]) hands back the
/// transport with it ([`Node::from_place`]).
#[repr(C)]
struct Placed {
    session: z_owned_session_t,
    transport: usize,
}

impl Node {
    /// The session's handle, given up to a caller that keeps its place until it hands it back
    /// ([`Self::from_place`]).
    #[cfg(all(
        not(wz_additional_apart),
        feature = "config-policy",
        any(
            all(
                feature = "transfer-endpoint",
                feature = "publication-fallback",
                feature = "face-send-places",
                feature = "link-peer"
            ),
            all(
                feature = "segment-sender",
                feature = "transfer-sender",
                feature = "replay-cache",
                feature = "link-facts",
                feature = "config-limits"
            )
        )
    ))]
    pub(crate) fn into_place(self) -> *mut z_owned_session_t {
        core::mem::ManuallyDrop::new(self)
            .0
            .as_ptr()
            .cast::<z_owned_session_t>()
    }

    /// The session whose place [`Self::into_place`] gave up.
    ///
    /// # Safety
    /// `place` is what `into_place` gave up, taken back once for each time it was given up.
    #[cfg(all(
        not(wz_additional_apart),
        feature = "config-policy",
        any(
            all(
                feature = "transfer-endpoint",
                feature = "publication-fallback",
                feature = "face-send-places",
                feature = "link-peer"
            ),
            all(
                feature = "segment-sender",
                feature = "transfer-sender",
                feature = "replay-cache",
                feature = "link-facts",
                feature = "config-limits"
            )
        )
    ))]
    pub(crate) unsafe fn from_place(place: *mut z_owned_session_t) -> Self {
        // SAFETY: as the caller promises.
        Self(unsafe { core::ptr::NonNull::new_unchecked(place.cast::<Placed>()) })
    }

    /// The session's handle, where it lies.
    pub(crate) fn place(&self) -> *const z_owned_session_t {
        self.0.as_ptr().cast_const().cast::<z_owned_session_t>()
    }

    fn new(placed: Placed) -> Self {
        Self(core::ptr::NonNull::from(Box::leak(Box::new(placed))))
    }

    fn session_mut(&mut self) -> *mut z_owned_session_t {
        self.0.as_ptr().cast::<z_owned_session_t>()
    }

    fn transport(&self) -> usize {
        // SAFETY: the place is the node's while it stands.
        unsafe { (*self.0.as_ptr()).transport }
    }

    fn key(&self) -> SessionRef {
        SessionRef(self.place())
    }
}

impl core::ops::Deref for Node {
    type Target = z_owned_session_t;

    fn deref(&self) -> &z_owned_session_t {
        // SAFETY: the place is the node's while it stands.
        unsafe { &(*self.0.as_ptr()).session }
    }
}

impl World {
    /// A world of streams.
    pub(crate) fn new() -> Arc<Self> {
        Self::carrying(STREAMS)
    }

    /// A world of streams whose sessions' configs state `stated`: the world's locator with parts
    /// of its own, which the program is not asked about.
    pub(crate) fn streams_stating(stated: &'static CStr) -> Arc<Self> {
        Self::carrying(Network { stated, ..STREAMS })
    }

    /// A world of datagrams.
    #[cfg(feature = "udp-listen")]
    pub(crate) fn datagram() -> Arc<Self> {
        Self::carrying(DATAGRAMS)
    }

    /// A world of streams whose time moves on by `step_ms` at each read this thread makes of it, so a
    /// call that waits on this thread for room no turn brings, or for a time, ends its wait.
    #[cfg(feature = "config-policy")]
    pub(crate) fn moving(step_ms: u64) -> Arc<Self> {
        Self::carrying_on(STREAMS, StillClock::of_this_thread(LOOKS, step_ms))
    }

    /// [`Self::moving`], of a world of datagrams.
    #[cfg(all(feature = "config-policy", feature = "udp-listen"))]
    pub(crate) fn moving_datagrams(step_ms: u64) -> Arc<Self> {
        Self::carrying_on(DATAGRAMS, StillClock::of_this_thread(LOOKS, step_ms))
    }

    fn carrying(network: Network) -> Arc<Self> {
        Self::carrying_on(network, StillClock::new(LOOKS))
    }

    fn carrying_on(network: Network, clock: StillClock) -> Arc<Self> {
        Arc::new(Self {
            network,
            state: StdMutex::new(State::default()),
            time: WorldTime::of(clock),
            #[cfg(feature = "entropy-source")]
            draws: Arc::new(AtomicU64::new(0)),
        })
    }

    /// Move the world's time on by `ms` and tell every session over its time base, each of which
    /// acts on a deadline passed at its next step.
    pub(crate) fn advance_ms(&self, ms: u64) {
        self.time.advance_ms(ms);
    }

    /// The world's time base, lent for as long as the world stands: the clock a door that keeps
    /// its own times reads, as the sessions do.
    #[cfg(all(
        not(wz_additional_apart),
        any(
            feature = "replay-cache",
            all(
                feature = "transfer-endpoint",
                feature = "publication-fallback",
                feature = "face-send-places",
                feature = "link-peer",
                feature = "config-policy"
            )
        )
    ))]
    pub(crate) fn time_base(&self) -> *const crate::time_base::zext_loaned_time_base_t {
        self.time.loan()
    }

    /// Every session opened from now on draws its random bytes from a generator of the world's,
    /// seeded with `seed` and the session's place in the world, as a program that supplies its
    /// own entropy (`zext_config_set_entropy`) does; each draw is counted
    /// (`World::program_draws`).
    #[cfg(feature = "entropy-source")]
    pub(crate) fn on_program_entropy(&self, seed: u64) {
        self.state().entropy_seed = Some(seed);
    }

    /// State in `config` an entropy of the world's for the session at `index`, seeded with `seed`
    /// and `index`, so no two sessions of the world draw alike.
    #[cfg(feature = "entropy-source")]
    fn give_entropy(&self, config: *mut crate::z_loaned_config_t, seed: u64, index: usize) {
        use crate::entropy::{
            zext_config_set_entropy, zext_entropy_drop, zext_entropy_loan, zext_entropy_move,
            zext_entropy_new_in, zext_entropy_storage_size, zext_entropy_t, zext_owned_entropy_t,
        };
        let source = Box::new(WorldEntropy {
            // A xorshift state is never zero.
            state: StdMutex::new((seed ^ (index as u64).wrapping_mul(0x9e37_79b9_7f4a_7c15)) | 1),
            draws: Arc::clone(&self.draws),
        });
        let calls = zext_entropy_t {
            struct_size: core::mem::size_of::<zext_entropy_t>(),
            context: Box::into_raw(source).cast(),
            fill: Some(world_fill),
            drop: Some(world_entropy_dropped),
        };
        // The source lies past every session that draws from it, in a storage the world never
        // takes back.
        let storage = ProgramStorage::leaked(zext_entropy_storage_size);
        // SAFETY: a null handle of this frame, which the source is made in; the calls, which the
        // library copies; and the config the caller holds loaned.
        unsafe {
            let mut owned: zext_owned_entropy_t = core::mem::zeroed();
            let made = zext_entropy_new_in(&mut owned, storage.at(), storage.bytes(), &calls);
            assert_eq!(made, Z_OK);
            assert_eq!(
                zext_config_set_entropy(config, zext_entropy_loan(&owned)),
                Z_OK,
                "the session draws from the world's entropy"
            );
            zext_entropy_drop(zext_entropy_move(&mut owned));
        }
    }

    /// How many fills the sessions' entropy of the world's made ([`Self::on_program_entropy`]).
    #[cfg(feature = "entropy-source")]
    pub(crate) fn program_draws(&self) -> usize {
        self.draws.load(Ordering::SeqCst) as usize
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().expect("an unpoisoned lock")
    }

    /// The listening session, which every dial of the world reaches.
    pub(crate) fn listening(self: &Arc<Self>) -> Node {
        self.try_listening().unwrap_or_else(|code| {
            panic!(
                "the listening session of the world opens: refused {code} ({})",
                self.reading()
            )
        })
    }

    /// The listening session, driven by the application (`zext_config_set_drive`): a put a link of
    /// its has no room for waits for none.
    #[cfg(all(
        not(wz_additional_apart),
        any(
            all(feature = "replay-cache", feature = "advanced", feature = "query"),
            all(
                feature = "multi-thread",
                feature = "transfer-endpoint",
                feature = "publication-fallback",
                feature = "face-send-places",
                feature = "link-peer"
            )
        ),
        feature = "config-policy"
    ))]
    pub(crate) fn listening_driven(self: &Arc<Self>) -> Node {
        self.open(Z_CONFIG_LISTEN_KEY, true)
    }

    /// The listening session, driven by the application, whose listener's open the program answers
    /// as under way: the open returns without it listening, and it listens from the step after
    /// [`Self::report_listen`] reports it up.
    pub(crate) fn listening_late(self: &Arc<Self>) -> Node {
        self.state().listen_late = true;
        let node = self.open(Z_CONFIG_LISTEN_KEY, true);
        assert!(
            self.state().late.is_some(),
            "the program answered the listener's open as under way"
        );
        node
    }

    /// The program reports how the open of the listener it answered as under way went: up, from
    /// when on every dial of the world reaches it, or failed.
    pub(crate) fn report_listen(&self, up: bool) {
        let late = self.state().late.take().expect("a listener under way");
        let loan = self.loan(late.transport);
        // SAFETY: a loan of the world's transport, made with the world's lock let go, as a report
        // may run the session's own code.
        let told = unsafe {
            if up {
                zext_transport_event(loan, late.link, ZEXT_LINK_EVENT_CONNECTED)
            } else {
                zext_transport_closed(loan, late.link, core::ptr::null())
            }
        };
        assert_eq!(told, Z_OK, "the transport takes the report");
        if up {
            self.state().listener = Some(late);
        }
    }

    /// Have the next session the world opens state `limits`, `NAME=count` items
    /// (`ZEXT_CONFIG_LIMITS_KEY`).
    #[cfg(feature = "config-limits")]
    pub(crate) fn limit_next_open(&self, limits: &str) {
        let limits = CString::new(limits).expect("the statement has no NUL");
        self.configure_next_open(move |config| {
            // SAFETY: the config the open is about to consume, loaned, and a C string.
            let stated = unsafe {
                zp_config_insert(
                    config,
                    crate::config_limits::ZEXT_CONFIG_LIMITS_KEY,
                    limits.as_ptr(),
                )
            };
            assert_eq!(stated, Z_OK, "the session states its limits");
        });
    }

    /// Have the next session the world opens state what `configure` writes in its config, after the
    /// world's locator, transport and drive and after the statements made before it, and before
    /// the open: a policy, limits, or a key of the session's own. `configure` asserts what it
    /// writes.
    #[cfg(any(
        feature = "config-limits",
        feature = "config-policy",
        feature = "entropy-source",
        feature = "link-tasks",
        feature = "unstable-api"
    ))]
    pub(crate) fn configure_next_open(
        &self,
        configure: impl FnOnce(*mut crate::z_loaned_config_t) + Send + 'static,
    ) {
        self.state().statements.push(Box::new(configure));
    }

    /// The bytes the program took in the sends of every link since the last take.
    #[cfg(feature = "config-limits")]
    pub(crate) fn take_carried(&self) -> usize {
        core::mem::take(&mut self.state().carried)
    }

    /// How many sends `node` made that the program took bytes of, over every link of its
    /// transport: each a write of the session's on the wire.
    #[cfg(all(feature = "query", feature = "queryable"))]
    pub(crate) fn sends_of(&self, node: &Node) -> usize {
        self.state()
            .sends
            .get(node.transport())
            .copied()
            .unwrap_or(0)
    }

    /// Have the program take at most `most` bytes in one send of any link from here on, the link
    /// then answered as one that would block until the next pass reports it writable
    /// (`ZEXT_LINK_EVENT_WRITABLE`).
    pub(crate) fn cap_sends(&self, most: usize) {
        let mut state = self.state();
        (state.send_cap, state.send_every_ms) = (Some(most), 0);
    }

    /// [`Self::cap_sends`] of a link that takes `most` bytes every `every_ms` of the world's time,
    /// however many passes the world makes meanwhile and however often the sessions read the clock in
    /// each: how long the link takes over a message is then a fact of the link.
    #[cfg(all(
        not(wz_additional_apart),
        feature = "config-policy",
        feature = "advanced",
        feature = "query",
        feature = "replay-cache"
    ))]
    pub(crate) fn pace_sends(&self, most: usize, every_ms: u64) {
        let mut state = self.state();
        (state.send_cap, state.send_every_ms) = (Some(most), every_ms);
    }

    /// Have the program take every send whole again and block after none, from the next pass on
    /// for an end one blocked ([`Self::cap_sends`]).
    pub(crate) fn take_sends_whole(&self) {
        self.state().send_cap = None;
    }

    /// A client session dialling the listening session; its face stands on the listener once the
    /// open returns.
    pub(crate) fn dialling(self: &Arc<Self>) -> Node {
        self.open(Z_CONFIG_CONNECT_KEY, false)
    }

    /// A client session dialling the listening session, driven by the application
    /// (`zext_config_set_drive`) on the test's thread: its open turns nothing and only begins the
    /// dial, so its link comes up in the turns that follow.
    pub(crate) fn driven(self: &Arc<Self>) -> Node {
        self.open(Z_CONFIG_CONNECT_KEY, true)
    }

    /// [`Self::driven`], or the code the library refused the open with.
    #[cfg(any(
        all(feature = "config-policy", feature = "listen-in-background"),
        feature = "link-tasks"
    ))]
    pub(crate) fn try_driven(self: &Arc<Self>) -> Result<Node, ZResult> {
        self.try_open(Z_CONFIG_CONNECT_KEY, true)
    }

    /// A client session driven by the application whose dial's open the program answers as under
    /// way: the open returns with the dial unanswered, which [`Self::report_dial_refused`]
    /// reports refused.
    pub(crate) fn driven_dial_late(self: &Arc<Self>) -> Node {
        self.state().dial_late = true;
        let node = self.open(Z_CONFIG_CONNECT_KEY, true);
        assert!(
            self.state().late_dial.is_some(),
            "the program answered the dial's open as under way"
        );
        node
    }

    /// The program reports the dial it answered as under way refused, as a program whose connect
    /// the network refused does (`zext_transport_closed`).
    pub(crate) fn report_dial_refused(&self) {
        use crate::link_cause::{zext_link_cause_t, ZEXT_LINK_CAUSE_REFUSED};
        let late = self.state().late_dial.take().expect("a dial under way");
        let cause = zext_link_cause_t {
            struct_size: core::mem::size_of::<zext_link_cause_t>(),
            kind: ZEXT_LINK_CAUSE_REFUSED,
            reserved: [0; 3],
            native: 111,
        };
        // SAFETY: a loan of the world's transport, made with the world's lock let go, and a whole
        // cause of this frame.
        let told = unsafe { zext_transport_closed(self.loan(late.transport), late.link, &cause) };
        assert_eq!(told, Z_OK, "the transport takes the report");
    }

    /// Have the next session the world opens state the peer mode (`Z_CONFIG_MODE_KEY`): a dialling
    /// session that is a peer, where the world's own dials are clients'.
    pub(crate) fn peer_next_open(&self) {
        self.state().peer_next = true;
    }

    /// How many dials the program was asked to open, every session's: a dial again after a loss
    /// counts one more.
    pub(crate) fn dials(&self) -> usize {
        self.state().dials
    }

    /// Have the program refuse every dial it is asked to open from now on, each counted
    /// ([`Self::dials`]) and answered closed at once, while the listening session goes on.
    pub(crate) fn refuse_dials(&self) {
        self.state().refusing = usize::MAX;
    }

    /// Have the program refuse the next `count` dials it is asked to open, each counted
    /// ([`Self::dials`]) and answered closed at once, and take the ones after them.
    #[cfg(feature = "config-policy")]
    pub(crate) fn refuse_next_dials(&self, count: usize) {
        self.state().refusing = count;
    }

    /// Have the program refuse the next `count` listeners it is asked to open, each counted
    /// ([`Self::listens`]) and answered closed at once, and take the ones after them.
    #[cfg(all(feature = "config-policy", feature = "listen-in-background"))]
    pub(crate) fn refuse_next_listens(&self, count: usize) {
        self.state().refusing_listens = count;
    }

    /// How many listeners the program was asked to open, every session's.
    #[cfg(all(feature = "config-policy", feature = "listen-in-background"))]
    pub(crate) fn listens(&self) -> usize {
        self.state().listens
    }

    /// The world's time, in whole milliseconds, which only a rest that waits or
    /// [`Self::advance_ms`] moves.
    pub(crate) fn now_ms(&self) -> u64 {
        self.time.now_ms()
    }

    /// Have the program of `node` read nothing from here on of the stream it dialled, or of the first
    /// its listener accepted: the stream takes `takes` more sends of the far end's and every one after them would block, until
    /// [`Self::read_again`].
    #[cfg(all(
        not(wz_additional_apart),
        any(
            all(
                feature = "segment-sender",
                feature = "transfer-sender",
                feature = "replay-cache",
                feature = "link-facts",
                feature = "config-limits"
            ),
            all(feature = "replay-cache", feature = "advanced"),
            feature = "call-cause",
            all(
                feature = "multi-thread",
                feature = "transfer-endpoint",
                feature = "publication-fallback",
                feature = "face-send-places",
                feature = "link-peer"
            )
        ),
        feature = "config-policy"
    ))]
    pub(crate) fn stop_reading(&self, node: &Node, takes: usize) {
        let mut state = self.state();
        let far = state
            .streams
            .iter()
            .find_map(|&[dial, accepted]| {
                let of_node = |near: End| near.transport == node.transport();
                (of_node(dial).then_some(accepted)).or(of_node(accepted).then_some(dial))
            })
            .expect("the session holds a stream");
        state.unread.push((far, takes));
    }

    /// Have every program read its streams again ([`Self::stop_reading`]): the next pass reports the
    /// ends that send to it writable.
    #[cfg(all(
        not(wz_additional_apart),
        any(
            all(
                feature = "segment-sender",
                feature = "transfer-sender",
                feature = "replay-cache",
                feature = "link-facts",
                feature = "config-limits"
            ),
            all(feature = "replay-cache", feature = "advanced"),
            feature = "call-cause",
            all(
                feature = "multi-thread",
                feature = "transfer-endpoint",
                feature = "publication-fallback",
                feature = "face-send-places",
                feature = "link-peer"
            )
        ),
        feature = "config-policy"
    ))]
    pub(crate) fn read_again(&self) {
        let mut state = self.state();
        let unread = core::mem::take(&mut state.unread);
        state
            .blocked
            .extend(unread.into_iter().map(|(end, _)| (end, 0)));
    }

    /// Whether all `from` sent lies read at each of `to`, and `from` owes the program no write: that
    /// link's part of the world's rest ([`Self::rests`]), which one whose sessions have periodic jobs
    /// due at every pass comes to while the whole never does.
    #[cfg(all(
        test,
        not(wz_additional_apart),
        feature = "advanced",
        feature = "query",
        feature = "replay-cache",
        feature = "config-policy"
    ))]
    pub(crate) fn has_reached<'a>(
        &self,
        from: &Node,
        to: impl IntoIterator<Item = &'a Node>,
    ) -> bool {
        !owes_write(from.key())
            && (to.into_iter()).all(|node| self.transport_rests(node.transport()))
    }

    /// [`Self::read_again`] of the one stream `node` dialled, the others read by none still.
    #[cfg(all(
        test,
        not(wz_additional_apart),
        feature = "advanced",
        feature = "query",
        feature = "replay-cache",
        feature = "config-policy"
    ))]
    pub(crate) fn reads_again(&self, node: &Node) {
        let mut state = self.state();
        let far = state
            .streams
            .iter()
            .find_map(|[dial, accepted]| (dial.transport == node.transport()).then_some(*accepted));
        let far = far.expect("the session dialled a stream");
        state.unread.retain(|(end, _)| *end != far);
        state.blocked.push((far, 0));
    }

    /// Make `call` once, from inside the next send of `node`'s session, as a program that calls the
    /// library from inside its own transport's send does.
    pub(crate) fn call_inside_next_send(&self, node: &Node, call: impl FnOnce() + Send + 'static) {
        self.state().inside = Some((node.transport(), Box::new(call)));
    }

    /// The program answers the next send of `node`'s transport `answer`, saying it took
    /// `taken` of the bytes, whatever its stream can carry, as a stack whose send failed, or one
    /// that answers what its contract does not name, does.
    pub(crate) fn answer_next_send(&self, node: &Node, answer: zext_link_result_t, taken: Taken) {
        self.state()
            .scripted
            .push((node.transport(), answer, taken));
    }

    /// Lose the batch the world is handed after `before` more of them, whichever end sends it: taken
    /// whole by the program's stack and carried nowhere, as a network loses a datagram, with
    /// neither end told.
    #[cfg(feature = "config-policy")]
    pub(crate) fn lose_batch(&self, before: usize) {
        self.state().loses = Some(before);
    }

    /// Lose no batch: what [`Self::lose_batch`] was to lose was never sent.
    #[cfg(all(
        not(wz_additional_apart),
        feature = "config-policy",
        feature = "advanced",
        feature = "query",
        feature = "replay-cache",
        feature = "local-queryable",
        feature = "local-subscriber"
    ))]
    pub(crate) fn loses_none(&self) {
        self.state().loses = None;
    }

    /// Lose the next `count` `OpenAck`s sent, as [`Self::lose_batch`] loses a batch.
    #[cfg(feature = "config-policy")]
    pub(crate) fn lose_open_acks(&self, count: usize) {
        self.state().loses_acks = count;
    }

    /// The program's stack loses the stream `node`'s session holds, as `fault` says: `node`'s
    /// end of the one stream of its transport, a dial's or the stream its listener accepted.
    pub(crate) fn fault(&self, node: &Node, fault: Fault) {
        let end = self
            .state()
            .streams
            .iter()
            .flatten()
            .copied()
            .find(|end| end.transport == node.transport())
            .expect("the session holds a stream");
        match fault {
            Fault::SendFails => self.state().send_fails.push(end.transport),
            Fault::SendFailsWithin => self.state().send_fails_within.push(end.transport),
            Fault::Reset | Fault::Closed => self.sever(end, fault),
        }
    }

    /// Have every `OpenAck` carried from now on announce an `initial_sn` `by` numbers before the
    /// one its sender numbers its first frame with, as a listener does that announces a new origin
    /// in the `OpenAck` of each link and numbers its frames on from where its sending stood.
    pub(crate) fn renumber_open_acks(&self, by: u64) {
        self.state().renumber_acks = Some(by);
    }

    /// How many `OpenAck`s were carried renumbered (`Self::renumber_open_acks`).
    pub(crate) fn renumbered(&self) -> usize {
        self.state().renumbered
    }

    /// [`Self::fault`], with the other end of the stream told nothing: the program under the
    /// faulted session lost the stream, and the connection under the other session stands and
    /// carries nothing more, as a program whose own layer failed its link without closing the
    /// socket under it.
    pub(crate) fn fault_unheard(&self, node: &Node, fault: Fault) {
        self.state().unheard.push(node.transport());
        self.fault(node, fault);
    }

    /// The stream `end` is an end of goes: `end` hears it as `fault` says, the other end as
    /// closed, the stream taken out of the world first, so a close either session makes of its
    /// link meanwhile finds nothing to tell.
    fn sever(&self, end: End, fault: Fault) {
        use crate::link_cause::{zext_link_cause_t, ZEXT_LINK_CAUSE_RESET};
        let peer = {
            let mut state = self.state();
            let peer = state.peer_of(end);
            state.streams.retain(|stream| !stream.contains(&end));
            state.blocked.retain(|(blocked, _)| *blocked != end);
            match state.unheard.iter().position(|&t| t == end.transport) {
                Some(at) => {
                    state.unheard.swap_remove(at);
                    state.orphans.extend(peer);
                    None
                }
                None => peer,
            }
        };
        // SAFETY: loans of the world's transports, made with the world's lock let go, as a report
        // may run the session's own code; a whole cause of this frame. A link a transport holds
        // no more is refused, which the world reads as the end it is.
        unsafe {
            let _ = match fault {
                Fault::SendFails | Fault::SendFailsWithin | Fault::Reset => {
                    let cause = zext_link_cause_t {
                        struct_size: core::mem::size_of::<zext_link_cause_t>(),
                        kind: ZEXT_LINK_CAUSE_RESET,
                        reserved: [0; 3],
                        native: 104,
                    };
                    zext_transport_closed(self.loan(end.transport), end.link, &cause)
                }
                Fault::Closed => {
                    zext_transport_closed(self.loan(end.transport), end.link, core::ptr::null())
                }
            };
            if let Some(peer) = peer {
                let _ =
                    zext_transport_closed(self.loan(peer.transport), peer.link, core::ptr::null());
            }
        }
    }

    /// The listening session's open, which the library may refuse: the code it refused it with,
    /// and no session then. Nothing of a refused open is stepped.
    pub(crate) fn try_listening(self: &Arc<Self>) -> Result<Node, ZResult> {
        self.try_open(Z_CONFIG_LISTEN_KEY, false)
    }

    /// [`Self::try_listening`], the session driven by the application where `driven`.
    #[cfg(all(feature = "config-policy", feature = "listen-in-background"))]
    pub(crate) fn try_listening_driven(self: &Arc<Self>, driven: bool) -> Result<Node, ZResult> {
        self.try_open(Z_CONFIG_LISTEN_KEY, driven)
    }

    /// A session opened from a config whose `key` names the world's locator, over a transport of
    /// its own, without its read task, and stepped by the turns from here on; driven by the
    /// application when `driven`, whose open waits on nothing, so no send of it turns the world.
    fn open(self: &Arc<Self>, key: u8, driven: bool) -> Node {
        let opened = self.try_open(key, driven);
        match opened {
            Ok(node) => node,
            Err(code) => panic!(
                "a session of the world opens: refused {code} ({})",
                self.reading()
            ),
        }
    }

    /// A client session dialling the world's locator, opened by `open` of the place, the world's
    /// config and its options in place of `z_open`, for a test whose subject is the open itself;
    /// the code it refused the open with, and no session then. A world with no listening session
    /// answers the dial closed at once, as a stack whose connect nothing answers does.
    pub(crate) fn try_dialling_by(
        self: &Arc<Self>,
        open: impl FnOnce(
            *mut z_owned_session_t,
            *mut z_moved_config_t,
            *const z_open_options_t,
        ) -> ZResult,
    ) -> Result<Node, ZResult> {
        self.try_open_by(Z_CONFIG_CONNECT_KEY, false, open)
    }

    /// [`Self::open`], or the code the library refused the open with.
    fn try_open(self: &Arc<Self>, key: u8, driven: bool) -> Result<Node, ZResult> {
        self.try_open_by(key, driven, |session, config, options| {
            // SAFETY: the open's own arguments, handed on whole.
            unsafe { z_open(session, config, options) }
        })
    }

    /// A client session dialling the world's locator over the transport of `over`, or one of its
    /// own for none, driven by the application where `driven`: opened on the thread of `opener`
    /// and stepped on `stepper`'s, or on the calling thread for none. What the library refused the
    /// open with, and no session then.
    pub(crate) fn try_dialling_over(
        self: &Arc<Self>,
        over: Option<&Node>,
        driven: bool,
        opener: Option<Hand>,
        stepper: Option<Hand>,
    ) -> Result<Node, ZResult> {
        self.state().over_next = over.map(Node::transport);
        let node = match opener {
            None => self.try_open(Z_CONFIG_CONNECT_KEY, driven),
            Some(hand) => hand.run(|| self.try_open(Z_CONFIG_CONNECT_KEY, driven)),
        }?;
        let key = node.key();
        for stepped in &mut self.state().stepped {
            if stepped.session == key {
                stepped.by = stepper;
            }
        }
        Ok(node)
    }

    /// [`Self::try_open`], the session opened by `open`.
    fn try_open_by(
        self: &Arc<Self>,
        key: u8,
        driven: bool,
        open: impl FnOnce(
            *mut z_owned_session_t,
            *mut z_moved_config_t,
            *const z_open_options_t,
        ) -> ZResult,
    ) -> Result<Node, ZResult> {
        let over = self.state().over_next.take();
        let (index, transport) = match over {
            Some(index) => (index, self.state().transports[index].0),
            None => self.transport(),
        };
        // SAFETY: a zeroed handle is the null one, which the open overwrites.
        let mut node = Node::new(Placed {
            session: unsafe { core::mem::zeroed() },
            transport: index,
        });
        let peer = core::mem::take(&mut self.state().peer_next);
        // SAFETY: every pointer is to a live value of this frame or the world's transport, and
        // the open consumes the config.
        let opened = unsafe {
            let mut config: z_owned_config_t = core::mem::zeroed();
            assert_eq!(z_config_default(&mut config), Z_OK);
            assert_eq!(
                zp_config_insert(
                    z_config_loan_mut(&mut config),
                    key,
                    self.network.stated.as_ptr()
                ),
                Z_OK
            );
            assert_eq!(
                zext_config_set_transport(
                    z_config_loan_mut(&mut config),
                    zext_transport_loan(transport)
                ),
                Z_OK
            );
            assert_eq!(
                zext_config_set_time_base(z_config_loan_mut(&mut config), self.time.loan()),
                Z_OK,
                "the session runs on the world's time"
            );

            if driven {
                assert_eq!(
                    zext_config_set_drive(z_config_loan_mut(&mut config), ZEXT_DRIVE_APPLICATION),
                    Z_OK
                );
            }
            if peer {
                assert_eq!(
                    zp_config_insert(
                        z_config_loan_mut(&mut config),
                        Z_CONFIG_MODE_KEY,
                        c"peer".as_ptr()
                    ),
                    Z_OK
                );
            }
            #[cfg(feature = "entropy-source")]
            {
                let seed = self.state().entropy_seed;
                if let Some(seed) = seed {
                    self.give_entropy(z_config_loan_mut(&mut config), seed, index);
                }
            }
            #[cfg(any(
                feature = "config-limits",
                feature = "config-policy",
                feature = "entropy-source",
                feature = "link-tasks",
                feature = "unstable-api"
            ))]
            {
                let statements = core::mem::take(&mut self.state().statements);
                for statement in statements {
                    statement(z_config_loan_mut(&mut config));
                }
            }
            let mut options: z_open_options_t = core::mem::zeroed();
            z_open_options_default(&mut options);
            // The single-threaded arm's options have no read task to leave off.
            #[cfg(feature = "multi-thread")]
            {
                options.auto_start_read_task = false;
            }
            if !driven {
                self.state().opening.push(index);
            }
            let opened = open(node.session_mut(), z_config_move(&mut config), &options);
            self.state().opening.retain(|&at| at != index);
            opened
        };
        if opened != Z_OK {
            return Err(opened);
        }
        self.state().stepped.push(Stepped {
            session: node.key(),
            by: None,
            drives: driven.then(calling_word),
        });
        Ok(node)
    }

    /// A transport whose program is the world: its index, and the program's reference to it.
    fn transport(self: &Arc<Self>) -> (usize, *mut zext_owned_transport_t) {
        let mut state = self.state();
        let index = state.transports.len();
        let side = Box::new(Side {
            world: Arc::clone(self),
            transport: index,
        });
        let calls = zext_transport_t {
            struct_size: core::mem::size_of::<zext_transport_t>(),
            context: Box::into_raw(side).cast(),
            open: Some(opened),
            send: Some(sent),
            close: Some(closed),
            drained: Some(drained),
            drop: Some(dropped),
            datagram_facts: 0,
            reserved: [0; core::mem::size_of::<usize>() - 4],
        };
        let owned = Box::into_raw(Box::new(zext_owned_transport_t {
            handle: core::ptr::null_mut(),
        }));
        // The world's transports stand until the process ends: their storages are let be.
        let storage = ProgramStorage::leaked(zext_transport_storage_size);
        // SAFETY: a place of the world's own, a storage nothing else is given, and the calls,
        // which the transport copies.
        let made = unsafe { zext_transport_new_in(owned, storage.at(), storage.bytes(), &calls) };
        assert_eq!(made, Z_OK);
        state.transports.push(ProgramRef(owned));
        (index, owned)
    }

    /// The loan of transport `index`, or null once the world has let go of it (every call on a
    /// null loan is refused by name).
    fn loan(&self, index: usize) -> *const zext_loaned_transport_t {
        match self.state().transports.get(index) {
            // SAFETY: the program's reference, which stands until the world ends.
            Some(&ProgramRef(owned)) => unsafe { zext_transport_loan(owned.cast_const()) },
            None => core::ptr::null(),
        }
    }

    /// The listener takes a stream for `dial`, which is up at once.
    fn dial(&self, dial: End) -> zext_link_result_t {
        let (listener, accepted) = {
            let mut state = self.state();
            if state.refusing > 0 {
                // Every dial from now on stays refused; a count of them runs down.
                if state.refusing != usize::MAX {
                    state.refusing -= 1;
                }
                return ZEXT_LINK_CLOSED;
            }
            let Some(listener) = state.listener else {
                return ZEXT_LINK_CLOSED;
            };
            state.accepted += 1;
            (listener, state.accepted)
        };
        let remote = CString::new(format!(
            "{}/192.0.2.{}:7447",
            self.network.scheme,
            10 + u16::from(accepted)
        ))
        .expect("a locator");
        let mut link: zext_link_t = 0;
        // SAFETY: a loan of the listening transport, a C string and a local out-parameter.
        let taken = unsafe {
            zext_transport_accepted(
                self.loan(listener.transport),
                listener.link,
                remote.as_ptr(),
                &mut link,
            )
        };
        if taken != Z_OK {
            return ZEXT_LINK_CLOSED;
        }
        let mut state = self.state();
        state.streams.push([
            dial,
            End {
                transport: listener.transport,
                link,
            },
        ]);
        ZEXT_LINK_OK
    }

    /// The program's send of `bytes` on `from`: what it answers, and how many of the bytes it
    /// took. An end that took the cap would block until the next pass (`Self::cap_sends`);
    /// otherwise as much as the cap leaves is carried (`Self::carry`). `None` for an end with no
    /// stream.
    fn send(&self, from: End, bytes: &[u8]) -> Option<(zext_link_result_t, usize)> {
        let inside = {
            let mut state = self.state();
            let made_here = state
                .inside
                .as_ref()
                .is_some_and(|&(transport, _)| transport == from.transport);
            if made_here {
                state.inside.take()
            } else {
                None
            }
        };
        if let Some((_, call)) = inside {
            call();
        }
        let most = {
            let mut state = self.state();
            if state.blocked.iter().any(|(end, _)| *end == from)
                || state.failing.contains(&from)
                || state.unread.contains(&(from, 0))
            {
                return Some((ZEXT_LINK_WOULD_BLOCK, 0));
            }
            if let Some((_, taken)) = state.unread.iter_mut().find(|(end, _)| *end == from) {
                *taken -= 1;
            }
            if state.orphans.contains(&from) {
                return Some((ZEXT_LINK_OK, bytes.len()));
            }
            #[cfg(feature = "config-policy")]
            if !bytes.is_empty() {
                match state.loses {
                    Some(0) => {
                        state.loses = None;
                        return Some((ZEXT_LINK_OK, bytes.len()));
                    }
                    Some(before) => state.loses = Some(before - 1),
                    None => {}
                }
                if state.loses_acks > 0 && is_open_ack(bytes) {
                    state.loses_acks -= 1;
                    return Some((ZEXT_LINK_OK, bytes.len()));
                }
            }
            if let Some(at) = state
                .scripted
                .iter()
                .position(|&(transport, ..)| transport == from.transport)
            {
                let (_, answer, taken) = state.scripted.swap_remove(at);
                let taken = match taken {
                    Taken::All => bytes.len(),
                    Taken::MoreThanGiven => bytes.len() + 1,
                };
                return Some((answer, taken));
            }
            if let Some(at) = state.send_fails.iter().position(|&t| t == from.transport) {
                state.send_fails.swap_remove(at);
                state.failing.push(from);
                return Some((ZEXT_LINK_WOULD_BLOCK, 0));
            }
            if let Some(at) = state
                .send_fails_within
                .iter()
                .position(|&t| t == from.transport)
            {
                state.send_fails_within.swap_remove(at);
                drop(state);
                self.sever(from, Fault::Reset);
                return Some((ZEXT_LINK_WOULD_BLOCK, 0));
            }
            state
                .send_cap
                .map_or(bytes.len(), |cap| cap.min(bytes.len()))
        };
        let taken = bytes.get(..most).unwrap_or(bytes);
        match self.carry(from, taken)? {
            ZEXT_LINK_OK => {
                let now_ms = self.now_ms();
                let mut state = self.state();
                if state.send_cap.is_some() {
                    let until_ms = match state.send_every_ms {
                        0 => 0,
                        every_ms => now_ms.saturating_add(every_ms),
                    };
                    state.blocked.push((from, until_ms));
                }
                #[cfg(feature = "config-limits")]
                {
                    state.carried = state.carried.saturating_add(taken.len());
                }
                #[cfg(all(feature = "query", feature = "queryable"))]
                if !taken.is_empty() {
                    if state.sends.len() <= from.transport {
                        state.sends.resize(from.transport + 1, 0);
                    }
                    state.sends[from.transport] += 1;
                }
                Some((ZEXT_LINK_OK, taken.len()))
            }
            answer => Some((answer, 0)),
        }
    }

    /// Carry `bytes` from `from` to the other end of its stream, and turn the world when an open
    /// waits on the answer.
    fn carry(&self, from: End, bytes: &[u8]) -> Option<zext_link_result_t> {
        let (peer, renumber) = {
            let state = self.state();
            (state.peer_of(from), state.renumber_acks)
        };
        let to = peer?;
        let renumbered = renumber.and_then(|by| renumbered_open_ack(bytes, by));
        if renumbered.is_some() {
            self.state().renumbered += 1;
        }
        let bytes = renumbered.as_deref().unwrap_or(bytes);
        // SAFETY: a loan of the world's transport, and bytes valid for the call.
        let taken = unsafe {
            zext_transport_received(
                self.loan(to.transport),
                to.link,
                bytes.as_ptr(),
                bytes.len(),
                core::ptr::null(),
            )
        };
        if taken == ZEXT_ERR_LINK_FULL {
            // Nothing was taken: the sender waits until the other end is read down (`drained`).
            return Some(ZEXT_LINK_WOULD_BLOCK);
        }
        if taken != Z_OK {
            return None;
        }
        let turns = {
            let state = self.state();
            !state.opening.is_empty() && !state.turning
        };
        if turns && !self.turning(|| self.settles()) {
            self.state().restless = true;
        }
        Some(ZEXT_LINK_OK)
    }

    /// The link `end` is closed: its stream ends, and the other end is told.
    fn close_end(&self, end: End) {
        let peer = {
            let mut state = self.state();
            if state.listener == Some(end) {
                state.listener = None;
            }
            if state.late == Some(end) {
                state.late = None;
            }
            if state.late_dial == Some(end) {
                state.late_dial = None;
            }
            state.orphans.retain(|orphan| *orphan != end);
            state.unread.retain(|(unread, _)| *unread != end);
            let peer = state.peer_of(end);
            state.streams.retain(|stream| !stream.contains(&end));
            peer
        };
        if let Some(peer) = peer {
            // SAFETY: a loan of the world's transport; a link it no longer holds is refused.
            let _ = unsafe {
                zext_transport_closed(self.loan(peer.transport), peer.link, core::ptr::null())
            };
        }
    }

    /// The link `end`, which refused bytes for being full, was read down: its sender may write.
    fn drain(&self, end: End) {
        let peer = self.state().peer_of(end);
        if let Some(sender) = peer {
            // SAFETY: a loan of the world's transport; a link it no longer holds is refused.
            let _ = unsafe {
                zext_transport_event(
                    self.loan(sender.transport),
                    sender.link,
                    ZEXT_LINK_EVENT_WRITABLE,
                )
            };
        }
    }

    /// `run` as a turn: a send made meanwhile turns nothing more.
    fn turning<T>(&self, run: impl FnOnce() -> T) -> T {
        let was = core::mem::replace(&mut self.state().turning, true);
        let ran = run();
        self.state().turning = was;
        ran
    }

    /// One pass: each end whose send took the cap and whose time to block is over reported writable
    /// (`Self::cap_sends`), then each session of the world stepped once, waiting for nothing. The soonest a session stepped is
    /// next due, in milliseconds of the world's time: `u32::MAX` with nothing due.
    fn pass(&self) -> u32 {
        self.time.turned();
        let failing = core::mem::take(&mut self.state().failing);
        for end in failing {
            self.sever(end, Fault::Reset);
        }
        let now_ms = self.now_ms();
        let writable = {
            let mut state = self.state();
            let (writable, blocked): (Vec<_>, Vec<_>) = core::mem::take(&mut state.blocked)
                .into_iter()
                .partition(|(_, until_ms)| *until_ms <= now_ms);
            state.blocked = blocked;
            writable
        };
        for (end, _) in writable {
            // SAFETY: a loan of the world's transport, made with the world's lock let go, as a
            // report may run the session's own code; a link it no longer holds is refused.
            let _ = unsafe {
                zext_transport_event(self.loan(end.transport), end.link, ZEXT_LINK_EVENT_WRITABLE)
            };
        }
        let stepped = self.state().stepped.clone();
        let mut soonest = u32::MAX;
        for Stepped {
            session,
            by,
            drives,
        } in stepped
        {
            let (step, next_due_ms) = match by {
                Some(hand) => hand.run(|| step_once(session)),
                // The open under way on this thread turns the world; the session steps once its own
                // thread does.
                None if drives.is_some_and(|word| word != calling_word()) => continue,
                None => step_once(session),
            };
            if step == Z_OK {
                soonest = soonest.min(next_due_ms);
            } else {
                let mut state = self.state();
                if state.refused.is_none() {
                    state.refused = Some(step);
                }
            }
        }
        soonest
    }

    /// Whether transport `index` owes nothing to the sessions over it (`AppLinkTable::rests`);
    /// one the world let go of owes nothing.
    fn transport_rests(&self, index: usize) -> bool {
        // SAFETY: a loan of the world's transport, or null once the world let go of it.
        unsafe { transport_of(self.loan(index)) }
            .is_none_or(|transport| transport.with(|table| table.rests()))
    }

    /// Whether the world rests: no transport but those of the opens under way owes anything, and
    /// no session the turns step holds input its next step takes at once or owes its link's stack
    /// a write (`Session::owes_write`): the program not taking bytes now is no rest of the
    /// world, as the next pass tells it writable, also to a link that keeps nothing to write and
    /// drops what it finds no room for. What an opening
    /// session's transport holds is its open's to read, which no turn reaches.
    pub(crate) fn rests(&self) -> bool {
        let (count, opening, stepped) = {
            let state = self.state();
            if !state.blocked.is_empty() {
                return false;
            }
            (
                state.transports.len(),
                state.opening.clone(),
                state.stepped.clone(),
            )
        };
        (0..count)
            .filter(|index| !opening.contains(index))
            .all(|index| self.transport_rests(index))
            && stepped
                .into_iter()
                .all(|Stepped { session, .. }| !holds_input(session) && !owes_write(session))
    }

    /// Turn the world once, its time standing still: what the program's stack reports and the
    /// sessions' read tasks do between two calls of a program.
    pub(crate) fn turn(&self) {
        let _ = self.turning(|| self.pass());
    }

    /// Pass over the sessions until the world rests ([`Self::rests`]), at most [`TURNS`] passes:
    /// whether it came to rest.
    fn settles(&self) -> bool {
        for _ in 0..TURNS {
            if self.rests() {
                return true;
            }
            let _ = self.pass();
        }
        self.rests()
    }

    /// Turn the world until it rests ([`Self::rests`]); past [`TURNS`] passes the run stalled.
    pub(crate) fn turns_to_rest(&self) {
        assert!(
            self.turning(|| self.settles()),
            "STALL: the world never rested ({})",
            self.reading()
        );
    }

    /// Turn the world until `done` holds, at most [`TURNS`] passes; whether it holds. A pass that
    /// leaves the world at rest with `done` not holding moves the world's time to the soonest
    /// deadline of its sessions, as nothing but time can then bring `done` about. Asserts nothing,
    /// so a callback of the ABI, whose panic the call catches, may wait by it.
    pub(crate) fn turn_until(&self, mut done: impl FnMut() -> bool) -> bool {
        self.turning(|| {
            for _ in 0..TURNS {
                if done() {
                    return true;
                }
                let due = self.pass();
                if due != u32::MAX && !done() && self.rests() {
                    self.advance_ms(u64::from(due.max(1)));
                }
            }
            done()
        })
    }

    /// What the world holds, for the message of a failure: an open refused with no stream made
    /// is a dial the world did not take, one with its stream made a handshake the turns did not
    /// carry through, and what still owes says where it stopped.
    fn reading(&self) -> String {
        let (streams, count, stepped, refused, restless) = {
            let state = self.state();
            (
                state.streams.len(),
                state.transports.len(),
                state.stepped.clone(),
                state.refused,
                state.restless,
            )
        };
        let owing = (0..count)
            .filter(|&index| !self.transport_rests(index))
            .count();
        let holding = stepped
            .iter()
            .filter(|stepped| holds_input(stepped.session))
            .count();
        let writing = stepped
            .into_iter()
            .filter(|stepped| owes_write(stepped.session))
            .count();
        format!(
            "{streams} streams, {owing} of {count} transports owing, {holding} sessions holding \
             input, {writing} owing a write, a step refused {refused:?}, an open's turn restless \
             {restless}"
        )
    }

    /// Turn the world until `what` holds; past [`TURNS`] passes the run stalled. A step of the
    /// world refused, or an open's turn that never came to rest, fails the test here too.
    pub(crate) fn turns_until(&self, what: &str, done: impl FnMut() -> bool) {
        let reached = self.turn_until(done);
        let (refused, restless) = {
            let state = self.state();
            (state.refused, state.restless)
        };
        assert_eq!(
            refused, None,
            "{what}: a step of a session of the world was refused"
        );
        assert!(!restless, "{what}: an open's turn never came to rest");
        assert!(reached, "STALL: {what} after {TURNS} turns");
    }

    /// Close `node`'s session, which the turns step no more.
    pub(crate) fn close(&self, node: &mut Node) -> ZResult {
        let _ = self.steps_no_more(node);
        // SAFETY: a session of the world's, open or closed.
        unsafe { z_close(z_session_loan_mut(node.session_mut()), core::ptr::null()) }
    }

    /// Stop the program of `node`: its session is stepped no more and its links stand, so its peers hear
    /// nothing of it until their leases end.
    #[cfg(all(
        not(wz_additional_apart),
        feature = "config-policy",
        feature = "advanced",
        feature = "query",
        feature = "replay-cache"
    ))]
    pub(crate) fn stops(&self, node: &Node) {
        let _ = self.steps_no_more(node);
    }

    /// Step `node`'s session, one [`Self::stops`] stopped, in the turns again: a program whose callback
    /// stood and returned.
    #[cfg(all(
        not(wz_additional_apart),
        feature = "config-policy",
        feature = "advanced",
        feature = "query",
        feature = "replay-cache",
        feature = "local-queryable",
        feature = "local-subscriber"
    ))]
    pub(crate) fn steps_again(&self, node: &Node) {
        self.state().stepped.push(Stepped {
            session: node.key(),
            by: None,
            drives: None,
        });
    }

    /// Take `node`'s session out of what the turns step: the thread that stepped it.
    fn steps_no_more(&self, node: &Node) -> Option<Hand> {
        let key = node.key();
        let stepped = &mut self.state().stepped;
        let at = stepped.iter().position(|stepped| stepped.session == key)?;
        stepped.remove(at).by
    }

    /// Let go of `node`'s session, which the turns step no more, on the thread that stepped it,
    /// while the world goes on.
    pub(crate) fn let_go(&self, mut node: Node) {
        let by = self.steps_no_more(&node);
        // SAFETY: the session the open wrote, let go of once, here.
        let mut drops = || unsafe { z_session_drop(z_session_move(node.session_mut())) };
        match by {
            Some(hand) => hand.run(drops),
            None => drops(),
        }
    }

    /// Let go of `nodes`, in order, then of the program's reference to every transport: each
    /// transport goes, and its call's context with it, once the sessions over it are gone.
    pub(crate) fn end(&self, nodes: impl IntoIterator<Item = Node>) {
        for node in nodes {
            self.let_go(node);
        }
        let transports = core::mem::take(&mut self.state().transports);
        for ProgramRef(owned) in transports {
            // SAFETY: the program's reference the world made, let go of once, then its place.
            unsafe {
                zext_transport_drop(zext_transport_move(owned));
                drop(Box::from_raw(owned));
            }
        }
        self.time.end();
    }
}

/// One step of the session whose handle lies at `session`, waiting for nothing: what it answered,
/// and how long the session can go unstepped.
fn step_once(session: SessionRef) -> (ZResult, u32) {
    let mut report = zext_session_step_report_t::default();
    // SAFETY: a session of the world's, whose handle stands while it is stepped (`Node`), and a
    // report of this frame.
    let step = unsafe { zext_session_step(z_session_loan(session.0), 0, &mut report) };
    (step, report.next_due_ms)
}

/// Whether the session whose handle lies at `session` holds input its next step takes at once
/// (`Session::holds_input`).
fn holds_input(session: SessionRef) -> bool {
    // SAFETY: a session of the world's, whose handle stands while it is stepped (`Node`).
    let handle = unsafe { session_handle(z_session_loan(session.0)) };
    handle.is_some_and(|handle| engine_held(handle).holds_input())
}

/// Whether the session whose handle lies at `session` owes its link's stack the rest of a frame
/// (`Session::owes_write`).
fn owes_write(session: SessionRef) -> bool {
    // SAFETY: a session of the world's, whose handle stands while it is stepped (`Node`).
    let handle = unsafe { session_handle(z_session_loan(session.0)) };
    handle.is_some_and(|handle| engine_held(handle).owes_write())
}

/// The side a transport's call is made for.
///
/// # Safety
/// `context` is a `Side` the world made, standing until the transport's `drop`.
unsafe fn side<'a>(context: *mut c_void) -> &'a Side {
    // SAFETY: as the caller promises.
    unsafe { &*context.cast::<Side>() }
}

unsafe extern "C" fn opened(
    context: *mut c_void,
    link: zext_link_t,
    kind: zext_link_kind_t,
    locator: *const c_char,
) -> zext_link_result_t {
    // SAFETY: the transport's context, and a C string valid for the call.
    let (side, locator) = unsafe { (side(context), CStr::from_ptr(locator)) };
    let network = &side.world.network;
    if locator != network.locator {
        return ZEXT_LINK_CLOSED;
    }
    let end = End {
        transport: side.transport,
        link,
    };
    if kind == network.listen {
        let mut state = side.world.state();
        #[cfg(all(feature = "config-policy", feature = "listen-in-background"))]
        {
            state.listens += 1;
            if state.refusing_listens > 0 {
                state.refusing_listens -= 1;
                return ZEXT_LINK_CLOSED;
            }
        }
        if core::mem::take(&mut state.listen_late) {
            state.late = Some(end);
            ZEXT_LINK_WOULD_BLOCK
        } else {
            state.listener = Some(end);
            ZEXT_LINK_OK
        }
    } else if kind == network.dial {
        let mut state = side.world.state();
        state.dials += 1;
        if core::mem::take(&mut state.dial_late) {
            state.late_dial = Some(end);
            return ZEXT_LINK_WOULD_BLOCK;
        }
        drop(state);
        side.world.dial(end)
    } else {
        ZEXT_LINK_CLOSED
    }
}

unsafe extern "C" fn sent(
    context: *mut c_void,
    link: zext_link_t,
    data: *const u8,
    len: usize,
    written: *mut usize,
) -> zext_link_result_t {
    // SAFETY: the transport's context, and `len` bytes at `data` valid for the call.
    let (side, bytes) = unsafe {
        (
            side(context),
            if len == 0 {
                &[][..]
            } else {
                core::slice::from_raw_parts(data, len)
            },
        )
    };
    let from = End {
        transport: side.transport,
        link,
    };
    match side.world.send(from, bytes) {
        // What a send that did not answer `ZEXT_LINK_OK` says it took is written too: a stack may
        // write it whatever it answers, and the session reads it only by the answer.
        Some((answer, taken)) => {
            // SAFETY: the session's out-parameter for the call.
            unsafe { *written = taken };
            answer
        }
        None => ZEXT_LINK_CLOSED,
    }
}

unsafe extern "C" fn closed(context: *mut c_void, link: zext_link_t) {
    // SAFETY: the transport's context.
    let side = unsafe { side(context) };
    side.world.close_end(End {
        transport: side.transport,
        link,
    });
}

unsafe extern "C" fn drained(context: *mut c_void, link: zext_link_t) {
    // SAFETY: the transport's context.
    let side = unsafe { side(context) };
    side.world.drain(End {
        transport: side.transport,
        link,
    });
}

unsafe extern "C" fn dropped(context: *mut c_void) {
    // SAFETY: the context the world made with `Box::into_raw`, let go of once, by the
    // transport's last reference.
    drop(unsafe { Box::from_raw(context.cast::<Side>()) });
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A stream the listener's transport accepted is no rest while its session has not taken it,
    /// nor once taken while bytes on it are unread; taken with nothing to read, the world rests.
    /// CONTROL: the listener alone rests. Turned red by a rest that leaves out a stream accepted
    /// and not taken or bytes unread (`AppLinkTable::rests`), or a rest read off whether a pass
    /// carried anything, which the accept that carries nothing ends.
    #[test]
    fn a_stream_accepted_and_not_read_is_no_rest() {
        let world = World::new();
        let listening = world.listening();
        assert!(world.rests(), "CONTROL: the listener alone rests");
        // A dial from an end of no session's: the world pairs it with the stream the listener's
        // transport accepts, and nothing steps the dialling end.
        let dialling = End {
            transport: usize::MAX,
            link: 1,
        };
        assert_eq!(world.dial(dialling), ZEXT_LINK_OK);
        assert!(!world.rests(), "a stream accepted and not taken");
        assert!(
            world.turn_until(|| world.rests()),
            "taken, with nothing to read, the world rests"
        );
        assert_eq!(world.carry(dialling, b"\x00\x01"), Some(ZEXT_LINK_OK));
        assert!(!world.rests(), "a stream taken with bytes unread");
        world.end([listening]);
    }
}
