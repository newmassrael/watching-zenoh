// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The simulated world behind this ABI's cooperative engine: sessions opened with `z_open` over a
//! transport the program supplies (`wz_capi_c_transport_*`), whose program is this module's
//! in-memory network of streams, driven by the application (`wz_capi_c_config_drive`) and stepped
//! from the test's thread with `wz_capi_c_session_step`.
//!
//! The program's transport is the one seam a test of this ABI has: the links over it are the
//! engine's own (`wz_capi_coop::app_link`), as a program with a stack of its own runs them, so
//! nothing of the subject is replaced. Every session of the world is driven by the application:
//! its open only begins its dial and starts no thread, and the world's turns step it. A turn
//! passes over the sessions, stepping each once with nothing waited for, until what the test waits
//! for holds; a send only delivers, as no open waits on a peer. The world rests when that is a
//! fact of it ([`World::rests`]): no transport owes its sessions or the program anything (no byte
//! unread, no accepted stream untaken, no byte held for the program), and no session holds input
//! its next step takes at once. Guards are counts of passes, never time.
//!
//! With `time-base` the time is the world's too: every session opens on the world's time base
//! (`wz_capi_c_time_base_*`), which stands still while the world turns and moves only when the
//! world rests and a turn waits on something that has not come about, to the soonest deadline the
//! sessions' last steps reported (`next_due_ms`), or when a test runs it on
//! ([`World::run_ms`]). A period or a timeout therefore passes in a number of passes, never in the
//! host's time. A build without the door times its sessions by the host's clock.
//!
//! A world listens on as many locators as its sessions state, each a stream listener of the
//! session that opened it; a dial of a locator no session listens on is refused at once.

use core::ffi::{c_char, c_void, CStr};
use std::collections::BTreeMap;
use std::ffi::CString;
use std::sync::Arc;

use wz_host_sync::{Mutex, MutexGuard};
#[cfg(feature = "time-base")]
use wz_host_test_support::still_clock::StillClock;

use crate::abi::{z_moved_config_t, z_moved_session_t, z_owned_config_t, z_owned_session_t};
use crate::app_transport::{
    transport_of, wz_capi_c_config_transport, wz_capi_c_link_kind_t, wz_capi_c_link_result_t,
    wz_capi_c_link_t, wz_capi_c_loaned_transport_t, wz_capi_c_owned_transport_t,
    wz_capi_c_transport_accepted, wz_capi_c_transport_drop, wz_capi_c_transport_event,
    wz_capi_c_transport_loan, wz_capi_c_transport_move, wz_capi_c_transport_new,
    wz_capi_c_transport_received, wz_capi_c_transport_storage_t, wz_capi_c_transport_t,
    WZ_CAPI_C_LINK_CLOSED, WZ_CAPI_C_LINK_EVENT_CLOSED, WZ_CAPI_C_LINK_EVENT_WRITABLE,
    WZ_CAPI_C_LINK_OK, WZ_CAPI_C_LINK_STREAM_DIAL, WZ_CAPI_C_LINK_STREAM_LISTEN,
    WZ_CAPI_C_LINK_WOULD_BLOCK,
};
use crate::config::{z_config_default, z_config_loan_mut, zc_config_insert_json5};
use crate::drive_mode::{wz_capi_c_config_drive, WZ_CAPI_C_DRIVE_APPLICATION};
use crate::result::{ZResult, WZ_CAPI_C_E_LINK_FULL, Z_OK};
use crate::session::{
    session_handle, z_close, z_open, z_session_drop, z_session_loan, z_session_loan_mut,
};
use crate::session_step::{wz_capi_c_session_step, wz_capi_c_session_step_report_t};
#[cfg(feature = "time-base")]
use crate::time_base::{
    wz_capi_c_config_time_base, wz_capi_c_owned_time_base_t, wz_capi_c_time_base_advanced,
    wz_capi_c_time_base_drop, wz_capi_c_time_base_loan, wz_capi_c_time_base_move,
    wz_capi_c_time_base_new, wz_capi_c_time_base_storage_t, wz_capi_c_time_base_t,
};

/// The most passes a turn makes: a script that never brings its outcome about fails rather than
/// hangs.
const TURNS: usize = 1_024;

/// The most reads of the world's time between two turns: a wait nothing ends reads it at each look,
/// and the other calls a test makes with no turn between them read it a few times each.
#[cfg(feature = "time-base")]
const LOOKS: usize = 16 * TURNS;

/// The world's time a step of [`World::run_ms`] moves on: a step of a program's cycle.
#[cfg(feature = "time-base")]
const CYCLE_MS: u64 = 5;

/// The world's time and the program's reference to the time base that reads it, at a place of the
/// world's own; null once the world has ended.
#[cfg(feature = "time-base")]
struct WorldTime {
    clock: Arc<StillClock>,
    time_base: core::sync::atomic::AtomicPtr<wz_capi_c_owned_time_base_t>,
}

#[cfg(feature = "time-base")]
impl WorldTime {
    /// A time that stands at zero, and the time base over it.
    fn new() -> Self {
        let clock = Arc::new(StillClock::new(LOOKS));
        let calls = wz_capi_c_time_base_t {
            context: Arc::into_raw(Arc::clone(&clock)).cast_mut().cast(),
            now_ns: Some(world_now_ns),
            drop: Some(world_time_dropped),
        };
        let time_base = Box::into_raw(Box::new(wz_capi_c_owned_time_base_t {
            handle: core::ptr::null_mut(),
        }));
        // The world's time bases stand until the process ends: their storages are let be.
        let storage = Box::leak(Box::new(wz_capi_c_time_base_storage_t::new()));
        // SAFETY: a place of the world's own, a storage nothing else is given, and the calls,
        // which the time base copies.
        assert_eq!(
            unsafe { wz_capi_c_time_base_new(time_base, storage, &calls) },
            Z_OK
        );
        let told = time_base as usize;
        clock.say_by(move || {
            // SAFETY: the program's reference to the world's time base, which stands until the
            // word is silenced. A time base takes the program's word from inside its read: the
            // read holds it shared, and the word takes no more.
            let told = unsafe {
                wz_capi_c_time_base_advanced(wz_capi_c_time_base_loan(
                    told as *const wz_capi_c_owned_time_base_t,
                ))
            };
            assert_eq!(told, Z_OK, "the word to the world's time base");
        });
        Self {
            clock,
            time_base: core::sync::atomic::AtomicPtr::new(time_base),
        }
    }

    /// Have the session opened from `config` time its deadlines by the world's time.
    ///
    /// # Safety
    /// `config` is an owned config.
    unsafe fn give(&self, config: &mut z_owned_config_t) {
        let time_base = self.time_base.load(core::sync::atomic::Ordering::SeqCst);
        // SAFETY: the caller's config, and the program's reference to the world's time base.
        let given = unsafe {
            wz_capi_c_config_time_base(
                z_config_loan_mut(config),
                wz_capi_c_time_base_loan(time_base),
            )
        };
        assert_eq!(given, Z_OK, "the world has not ended");
    }

    /// Let go of the program's reference: the time base goes with the last session that holds it.
    fn end(&self) {
        self.clock.silence();
        let time_base = self
            .time_base
            .swap(core::ptr::null_mut(), core::sync::atomic::Ordering::SeqCst);
        if !time_base.is_null() {
            // SAFETY: the program's reference the world made, let go of once, then its place.
            unsafe {
                wz_capi_c_time_base_drop(wz_capi_c_time_base_move(time_base));
                drop(Box::from_raw(time_base));
            }
        }
    }
}

/// The world's time base's read of its time.
#[cfg(feature = "time-base")]
unsafe extern "C" fn world_now_ns(context: *mut c_void) -> u64 {
    // SAFETY: the context is a reference to the world's time the time base holds until its drop.
    unsafe { &*context.cast::<StillClock>() }.read_ns()
}

/// The world's time base's drop: its reference to the world's time let go of.
#[cfg(feature = "time-base")]
unsafe extern "C" fn world_time_dropped(context: *mut c_void) {
    // SAFETY: the reference `WorldTime::new` made for the time base, let go of once, here.
    drop(unsafe { Arc::from_raw(context.cast::<StillClock>().cast_const()) });
}

/// One end of a stream: the transport it is a link of, by the index the world made it under, and
/// the link.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct End {
    transport: usize,
    link: wz_capi_c_link_t,
}

/// The listens asked of a locator.
#[derive(Default)]
struct Asked {
    /// How many were asked, refused ones with them.
    asks: usize,
    /// How many of those to come are refused, as a port another program holds refuses them.
    to_refuse: u32,
}

/// The far end of a stream no session dialled ([`World::stranger_dials`]).
#[derive(Clone, Copy, Debug)]
pub(crate) struct Stranger(End);

#[derive(Default)]
struct State {
    /// The program's own reference to each transport the world made, by index, at a place of its
    /// own; none once the world has ended.
    transports: Vec<usize>,
    /// Each locator a session of the world listens on, and its listener.
    listeners: Vec<(CString, End)>,
    /// What was asked of each locator a session asked to listen on, or a test refuses.
    asked: BTreeMap<CString, Asked>,
    /// The two ends of each stream the world carries.
    streams: Vec<[End; 2]>,
    /// The sessions a turn steps, by the address of their handle.
    stepped: Vec<usize>,
    /// Streams a listener accepted, which names each one's remote end.
    accepted: u8,
    /// The code of the first step a turn was refused.
    refused: Option<ZResult>,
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

/// A network of streams between sessions of this ABI, and the turns that step them.
pub(crate) struct World {
    state: Mutex<State>,
    #[cfg(feature = "time-base")]
    time: WorldTime,
}

/// What a transport's calls are made with: the world, and the transport's index in it. Let go of
/// by the transport's `drop`, once the last reference to the transport goes.
struct Side {
    world: Arc<World>,
    transport: usize,
}

/// A session of the world, its handle at a place that stays while the world steps it, however the
/// test moves the `Node`.
pub(crate) struct Node(Box<z_owned_session_t>);

impl Node {
    /// The session's handle, where it lies.
    fn place(&self) -> *const z_owned_session_t {
        core::ptr::from_ref(&*self.0)
    }

    fn key(&self) -> usize {
        self.place() as usize
    }
}

impl core::ops::Deref for Node {
    type Target = z_owned_session_t;

    fn deref(&self) -> &z_owned_session_t {
        &self.0
    }
}

impl World {
    /// A world of streams, with no listener yet.
    pub(crate) fn new() -> Arc<Self> {
        Arc::new(Self {
            state: Mutex::new(State::default()),
            #[cfg(feature = "time-base")]
            time: WorldTime::new(),
        })
    }

    /// The `n`th locator of the world: a stream listener's, as a session states it to listen on
    /// or to dial.
    pub(crate) fn locator(n: u16) -> String {
        format!("tcp/192.0.2.1:{}", 7447 + n)
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock()
    }

    /// A session opened by `z_open` from a config stating `entries`, each a key and its JSON5
    /// value, over a transport of its own and driven by the application on the test's thread, and
    /// the code the open answered. Its open only begins its dial, so its links come up in the
    /// turns that follow, which step it from here on once it opened. The config states the batch
    /// this build's links hold and scouts nothing, which the program's transport refuses.
    pub(crate) fn open(self: &Arc<Self>, entries: &[(&str, String)]) -> (ZResult, Node) {
        let batch = wz_session_core::limits::SessionLimits::defaults()
            .pico_unicast_batch_bytes()
            .to_string();
        let mut stated = vec![("scouting/multicast/enabled", "false".to_owned())];
        stated.extend_from_slice(entries);
        stated.push(("transport/link/tx/batch_size", batch));
        let (_, transport) = self.transport();
        // SAFETY: a zeroed handle is the null one, which the open overwrites.
        let mut node = Node(Box::new(unsafe { core::mem::zeroed() }));
        // SAFETY: every pointer is to a live value of this frame or the world's transport, and
        // the open consumes the config.
        let opened = unsafe {
            let mut config: z_owned_config_t = core::mem::zeroed();
            assert_eq!(z_config_default(&mut config), Z_OK);
            for (key, value) in &stated {
                let key = CString::new(*key).expect("a key with no NUL");
                let value = CString::new(value.as_str()).expect("a value with no NUL");
                assert_eq!(
                    zc_config_insert_json5(
                        z_config_loan_mut(&mut config),
                        key.as_ptr(),
                        value.as_ptr()
                    ),
                    Z_OK,
                    "the config takes {key:?}"
                );
            }
            assert_eq!(
                wz_capi_c_config_transport(
                    z_config_loan_mut(&mut config),
                    wz_capi_c_transport_loan(transport)
                ),
                Z_OK
            );
            assert_eq!(
                wz_capi_c_config_drive(z_config_loan_mut(&mut config), WZ_CAPI_C_DRIVE_APPLICATION),
                Z_OK
            );
            #[cfg(feature = "time-base")]
            self.time.give(&mut config);
            z_open(
                &mut *node.0,
                (&mut config as *mut z_owned_config_t).cast::<z_moved_config_t>(),
                core::ptr::null(),
            )
        };
        if opened == Z_OK {
            self.state().stepped.push(node.key());
        }
        (opened, node)
    }

    /// [`Self::open`], whose open must answer `Z_OK`: `what` names the session in the message
    /// of a failure.
    pub(crate) fn opened(self: &Arc<Self>, entries: &[(&str, String)], what: &str) -> Node {
        let (code, node) = self.open(entries);
        assert_eq!(code, Z_OK, "{what} ({})", self.reading());
        node
    }

    /// A transport whose program is the world: its index, and the program's reference to it.
    fn transport(self: &Arc<Self>) -> (usize, *mut wz_capi_c_owned_transport_t) {
        let mut state = self.state();
        let index = state.transports.len();
        let side = Box::new(Side {
            world: Arc::clone(self),
            transport: index,
        });
        let calls = wz_capi_c_transport_t {
            struct_size: core::mem::size_of::<wz_capi_c_transport_t>(),
            context: Box::into_raw(side).cast(),
            open: Some(opened),
            send: Some(sent),
            close: Some(closed),
            drained: Some(drained),
            drop: Some(dropped),
            datagram_facts: 0,
            reserved: 0,
        };
        let owned = Box::into_raw(Box::new(wz_capi_c_owned_transport_t {
            handle: core::ptr::null_mut(),
        }));
        // The world's transports stand until the process ends: their storages are let be.
        let storage = Box::leak(Box::new(wz_capi_c_transport_storage_t::new()));
        // SAFETY: a place of the world's own, a storage nothing else is given, and the calls,
        // which the transport copies.
        assert_eq!(
            unsafe { wz_capi_c_transport_new(owned, storage, &calls) },
            Z_OK
        );
        state.transports.push(owned as usize);
        (index, owned)
    }

    /// The loan of transport `index`, or null once the world has let go of it (every call on a
    /// null loan is refused by name).
    fn loan(&self, index: usize) -> *const wz_capi_c_loaned_transport_t {
        match self.state().transports.get(index) {
            // SAFETY: the program's reference, which stands until the world ends.
            Some(&owned) => unsafe {
                wz_capi_c_transport_loan(owned as *const wz_capi_c_owned_transport_t)
            },
            None => core::ptr::null(),
        }
    }

    /// The listener of `locator` takes a stream for `dial`, which is up at once; a locator no
    /// session listens on refuses it.
    fn dial(&self, dial: End, locator: &CStr) -> wz_capi_c_link_result_t {
        let (listener, accepted) = {
            let mut state = self.state();
            let Some(listener) = state
                .listeners
                .iter()
                .find_map(|(at, end)| (at.as_c_str() == locator).then_some(*end))
            else {
                return WZ_CAPI_C_LINK_CLOSED;
            };
            state.accepted += 1;
            (listener, state.accepted)
        };
        let remote = CString::new(format!("tcp/192.0.2.{}:7447", 10 + u16::from(accepted)))
            .expect("a locator");
        let mut link: wz_capi_c_link_t = 0;
        // SAFETY: a loan of the listening transport, a C string and a local out-parameter.
        let taken = unsafe {
            wz_capi_c_transport_accepted(
                self.loan(listener.transport),
                listener.link,
                remote.as_ptr(),
                &mut link,
            )
        };
        if taken != Z_OK {
            return WZ_CAPI_C_LINK_CLOSED;
        }
        self.state().streams.push([
            dial,
            End {
                transport: listener.transport,
                link,
            },
        ]);
        WZ_CAPI_C_LINK_OK
    }

    /// Refuse the next `times` listens on the world's `n`th locator.
    // The tests of what a session listens on are compiled in with features of their own.
    #[allow(dead_code)]
    pub(crate) fn refuse_listens(&self, n: u16, times: u32) {
        let locator = CString::new(Self::locator(n)).expect("a locator");
        self.state().asked.entry(locator).or_default().to_refuse = times;
    }

    /// How many listens the world's `n`th locator was asked for, refused ones with them.
    // As `Self::refuse_listens`.
    #[allow(dead_code)]
    pub(crate) fn asks(&self, n: u16) -> usize {
        let locator = CString::new(Self::locator(n)).expect("a locator");
        self.state()
            .asked
            .get(&locator)
            .map_or(0, |asked| asked.asks)
    }

    /// A stream dialled to the world's `n`th locator by no session: its far end says nothing and
    /// reads nothing, and the listener's session takes it as it takes any other.
    // As `Self::refuse_listens`.
    #[allow(dead_code)]
    pub(crate) fn stranger_dials(&self, n: u16) -> Stranger {
        let end = End {
            transport: usize::MAX,
            link: wz_capi_c_link_t::from(self.state().accepted) + 1,
        };
        let locator = CString::new(Self::locator(n)).expect("a locator");
        assert_eq!(self.dial(end, &locator), WZ_CAPI_C_LINK_OK);
        Stranger(end)
    }

    /// Whether the stream of `stranger` stands: no session has closed it.
    // As `Self::refuse_listens`.
    #[allow(dead_code)]
    pub(crate) fn is_up(&self, stranger: Stranger) -> bool {
        self.state().peer_of(stranger.0).is_some()
    }

    /// Carry `bytes` from `from` to the other end of its stream: `None` for an end with no
    /// stream, or one the other end's transport refused.
    fn carry(&self, from: End, bytes: &[u8]) -> Option<wz_capi_c_link_result_t> {
        let to = self.state().peer_of(from)?;
        // SAFETY: a loan of the world's transport, and bytes valid for the call.
        let taken = unsafe {
            wz_capi_c_transport_received(
                self.loan(to.transport),
                to.link,
                bytes.as_ptr(),
                bytes.len(),
                core::ptr::null(),
            )
        };
        match taken {
            Z_OK => Some(WZ_CAPI_C_LINK_OK),
            // Nothing was taken: the sender waits until the other end is read down (`drained`).
            WZ_CAPI_C_E_LINK_FULL => Some(WZ_CAPI_C_LINK_WOULD_BLOCK),
            _ => None,
        }
    }

    /// The link `end` is closed: its stream ends, and the other end is told.
    fn close_end(&self, end: End) {
        let peer = {
            let mut state = self.state();
            state.listeners.retain(|(_, listener)| *listener != end);
            let peer = state.peer_of(end);
            state.streams.retain(|stream| !stream.contains(&end));
            peer
        };
        if let Some(peer) = peer {
            // SAFETY: a loan of the world's transport; a link it no longer holds is refused.
            let _ = unsafe {
                wz_capi_c_transport_event(
                    self.loan(peer.transport),
                    peer.link,
                    WZ_CAPI_C_LINK_EVENT_CLOSED,
                )
            };
        }
    }

    /// The link `end`, which refused bytes for being full, was read down: its sender may write.
    fn drain(&self, end: End) {
        let peer = self.state().peer_of(end);
        if let Some(sender) = peer {
            // SAFETY: a loan of the world's transport; a link it no longer holds is refused.
            let _ = unsafe {
                wz_capi_c_transport_event(
                    self.loan(sender.transport),
                    sender.link,
                    WZ_CAPI_C_LINK_EVENT_WRITABLE,
                )
            };
        }
    }

    /// One pass: each session of the world stepped once, waiting for nothing. The soonest a
    /// session stepped is next due, in milliseconds of the time it reads: `u32::MAX` with nothing
    /// due.
    fn pass(&self) -> u32 {
        #[cfg(feature = "time-base")]
        self.time.clock.turned();
        let mut soonest = u32::MAX;
        let stepped = self.state().stepped.clone();
        for session in stepped {
            let mut report = wz_capi_c_session_step_report_t::default();
            // SAFETY: a session of the world's, whose handle stands while it is stepped (`Node`),
            // and a report of this frame.
            let step = unsafe {
                wz_capi_c_session_step(
                    z_session_loan(session as *const z_owned_session_t),
                    0,
                    &mut report,
                )
            };
            if step == Z_OK {
                soonest = soonest.min(report.next_due_ms);
            } else {
                let mut state = self.state();
                if state.refused.is_none() {
                    state.refused = Some(step);
                }
            }
        }
        soonest
    }

    /// Whether transport `index` owes nothing to the sessions over it or to the program
    /// (`AppLinkTable::rests`); one the world let go of owes nothing.
    fn transport_rests(&self, index: usize) -> bool {
        // SAFETY: a loan of the world's transport, or null once the world let go of it.
        unsafe { transport_of(self.loan(index)) }
            .is_none_or(|transport| transport.with(|table| table.rests()))
    }

    /// Whether the world rests: no transport owes anything, and no session the turns step holds
    /// input its next step takes at once.
    fn rests(&self) -> bool {
        let (count, stepped) = {
            let state = self.state();
            (state.transports.len(), state.stepped.clone())
        };
        (0..count).all(|index| self.transport_rests(index))
            && stepped.into_iter().all(|session| !holds_input(session))
    }

    /// Turn the world until `done` holds, at most [`TURNS`] passes; whether it holds. A pass that
    /// leaves the world at rest with `done` not holding moves the world's time to the soonest
    /// deadline of its sessions, as nothing but time can then bring `done` about.
    fn turn_until(&self, done: impl Fn() -> bool) -> bool {
        for _ in 0..TURNS {
            if done() {
                return true;
            }
            let due = self.pass();
            #[cfg(feature = "time-base")]
            if due != u32::MAX && !done() && self.rests() {
                self.time.clock.advance_ms(u64::from(due.max(1)));
            }
            #[cfg(not(feature = "time-base"))]
            let _ = due;
        }
        done()
    }

    /// Run the world for `ms` of its time, a pass each [`CYCLE_MS`] as a program's cycle steps its
    /// sessions, and until it rests after: what a test that asserts an absence, or that nothing
    /// more came, lets pass first.
    #[cfg(feature = "time-base")]
    pub(crate) fn run_ms(&self, ms: u64) {
        for _ in 0..ms.div_ceil(CYCLE_MS) {
            let _ = self.pass();
            self.time.clock.advance_ms(CYCLE_MS);
        }
        self.turns_to_rest();
    }

    /// The world's time, in whole milliseconds.
    #[cfg(feature = "time-base")]
    pub(crate) fn now_ms(&self) -> u64 {
        self.time.clock.now_ms()
    }

    /// Turn the world until it rests ([`Self::rests`]); past [`TURNS`] passes the run stalled, and
    /// a step of the world refused fails the test here too.
    pub(crate) fn turns_to_rest(&self) {
        self.turns_until("the world rests", || self.rests());
    }

    /// Turn the world until `what` holds; past [`TURNS`] passes the run stalled. A step of the
    /// world refused fails the test here too.
    pub(crate) fn turns_until(&self, what: &str, done: impl Fn() -> bool) {
        let reached = self.turn_until(done);
        let refused = self.state().refused;
        assert_eq!(
            refused, None,
            "a step of a session of the world was refused"
        );
        assert!(
            reached,
            "STALL: {what} after {TURNS} turns ({})",
            self.reading()
        );
    }

    /// How many streams the world's listeners accepted, and how many of them are still up.
    pub(crate) fn streams(&self) -> (u8, usize) {
        let state = self.state();
        (state.accepted, state.streams.len())
    }

    /// What the world holds, for the message of a failure.
    fn reading(&self) -> String {
        let (listeners, streams, count, stepped, refused) = {
            let state = self.state();
            (
                state.listeners.len(),
                state.streams.len(),
                state.transports.len(),
                state.stepped.clone(),
                state.refused,
            )
        };
        let owing = (0..count)
            .filter(|&index| !self.transport_rests(index))
            .count();
        let holding = stepped
            .into_iter()
            .filter(|&session| holds_input(session))
            .count();
        format!(
            "{listeners} listeners, {streams} streams, {owing} of {count} transports owing, \
             {holding} sessions holding input, a step refused {refused:?}"
        )
    }

    /// Close `node` (`z_close`), on the test's thread, which steps it: its links close, and the
    /// other end of each is told. The turns step it no more; the code the close answered.
    pub(crate) fn close(&self, node: &mut Node) -> ZResult {
        let key = node.key();
        self.state().stepped.retain(|&session| session != key);
        // SAFETY: a session the open wrote, which stands until `end` lets go of it.
        unsafe { z_close(z_session_loan_mut(&mut *node.0), core::ptr::null_mut()) }
    }

    /// Let go of `nodes`, in order: each session's links close, and the turns step it no more.
    pub(crate) fn let_go(&self, nodes: impl IntoIterator<Item = Node>) {
        for mut node in nodes {
            let key = node.key();
            self.state().stepped.retain(|&session| session != key);
            // SAFETY: the session the open wrote, let go of once, here.
            unsafe {
                z_session_drop((&mut *node.0 as *mut z_owned_session_t).cast::<z_moved_session_t>())
            };
        }
    }

    /// Let go of `nodes` ([`Self::let_go`]), then of the program's reference to every transport:
    /// each transport goes, and its call's context with it, once the sessions over it are gone.
    pub(crate) fn end(&self, nodes: impl IntoIterator<Item = Node>) {
        self.let_go(nodes);
        let transports = core::mem::take(&mut self.state().transports);
        for owned in transports {
            let owned = owned as *mut wz_capi_c_owned_transport_t;
            // SAFETY: the program's reference the world made, let go of once, then its place.
            unsafe {
                wz_capi_c_transport_drop(wz_capi_c_transport_move(owned));
                drop(Box::from_raw(owned));
            }
        }
        #[cfg(feature = "time-base")]
        self.time.end();
    }
}

/// Whether the session whose handle lies at `session` holds input its next step takes at once
/// (`Session::holds_input`).
fn holds_input(session: usize) -> bool {
    // SAFETY: a session of the world's, whose handle stands while it is stepped (`Node`).
    let handle = unsafe { session_handle(z_session_loan(session as *const z_owned_session_t)) };
    handle.is_some_and(|handle| handle.engine_ref().holds_input())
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
    link: wz_capi_c_link_t,
    kind: wz_capi_c_link_kind_t,
    locator: *const c_char,
) -> wz_capi_c_link_result_t {
    // SAFETY: the transport's context, and a C string valid for the call.
    let (side, locator) = unsafe { (side(context), CStr::from_ptr(locator)) };
    let end = End {
        transport: side.transport,
        link,
    };
    match kind {
        WZ_CAPI_C_LINK_STREAM_LISTEN => {
            let mut state = side.world.state();
            let asked = state.asked.entry(locator.to_owned()).or_default();
            asked.asks += 1;
            if asked.to_refuse > 0 {
                asked.to_refuse -= 1;
                return WZ_CAPI_C_LINK_CLOSED;
            }
            if state
                .listeners
                .iter()
                .any(|(at, _)| at.as_c_str() == locator)
            {
                // A locator is listened on once, as a port is bound once.
                return WZ_CAPI_C_LINK_CLOSED;
            }
            state.listeners.push((locator.to_owned(), end));
            WZ_CAPI_C_LINK_OK
        }
        WZ_CAPI_C_LINK_STREAM_DIAL => side.world.dial(end, locator),
        _ => WZ_CAPI_C_LINK_CLOSED,
    }
}

unsafe extern "C" fn sent(
    context: *mut c_void,
    link: wz_capi_c_link_t,
    data: *const u8,
    len: usize,
    written: *mut usize,
) -> wz_capi_c_link_result_t {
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
    match side.world.carry(from, bytes) {
        Some(WZ_CAPI_C_LINK_OK) => {
            // SAFETY: the session's out-parameter for the call.
            unsafe { *written = bytes.len() };
            WZ_CAPI_C_LINK_OK
        }
        Some(answer) => answer,
        None => WZ_CAPI_C_LINK_CLOSED,
    }
}

unsafe extern "C" fn closed(context: *mut c_void, link: wz_capi_c_link_t) {
    // SAFETY: the transport's context.
    let side = unsafe { side(context) };
    side.world.close_end(End {
        transport: side.transport,
        link,
    });
}

unsafe extern "C" fn drained(context: *mut c_void, link: wz_capi_c_link_t) {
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
    /// and not taken or bytes unread (`AppLinkTable::rests`).
    #[cfg(feature = "peer")]
    #[test]
    fn a_stream_accepted_and_not_read_is_no_rest() {
        let world = World::new();
        let at = World::locator(0);
        let listening = world.opened(
            &[
                ("mode", "\"peer\"".to_owned()),
                ("listen/endpoints", format!("[\"{at}\"]")),
            ],
            "the listener opens",
        );
        world.turns_to_rest();
        assert!(world.rests(), "CONTROL: the listener alone rests");
        let Stranger(dialling) = world.stranger_dials(0);
        assert_eq!(world.streams(), (1, 1));
        assert!(!world.rests(), "a stream accepted and not taken");
        assert!(
            world.turn_until(|| world.rests()),
            "taken, with nothing to read, the world rests"
        );
        assert_eq!(world.carry(dialling, b"\x00\x01"), Some(WZ_CAPI_C_LINK_OK));
        assert!(!world.rests(), "a stream taken with bytes unread");
        world.end([listening]);
    }

    /// The world's time stands still while its sessions are stepped, and is run on by exactly what
    /// the test says. Turned red by a pass that moves the time, or by a run whose rest moves it
    /// further.
    #[cfg(all(feature = "peer", feature = "time-base"))]
    #[test]
    fn the_worlds_time_moves_as_far_as_it_is_run() {
        let world = World::new();
        let listening = world.opened(
            &[
                ("mode", "\"peer\"".to_owned()),
                ("listen/endpoints", format!("[\"{}\"]", World::locator(0))),
            ],
            "the listener opens",
        );
        world.turns_to_rest();
        let before = world.now_ms();
        world.pass();
        assert_eq!(world.now_ms(), before, "a pass takes no time");
        world.run_ms(1_000);
        assert_eq!(world.now_ms(), before + 1_000);
        world.end([listening]);
    }

    /// A dial of a locator no session of the world listens on is refused at once, with no stream
    /// made. Turned red by a world that pairs a dial with a listener of another locator, which
    /// would carry a test's dial to a port it did not name.
    #[test]
    fn a_dial_reaches_the_listener_of_its_locator_alone() {
        let world = World::new();
        let dialling = End {
            transport: usize::MAX,
            link: 1,
        };
        let nowhere = CString::new(World::locator(9)).expect("a locator");
        assert_eq!(world.dial(dialling, &nowhere), WZ_CAPI_C_LINK_CLOSED);
        assert_eq!(world.streams(), (0, 0));
    }
}
