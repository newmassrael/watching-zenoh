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
//! its next step takes at once, and a pass made then leaves it so: a session can owe itself a turn
//! no other look tells. Guards are counts of passes, never time.
//!
//! With `time-base` the time is the world's too: every session opens on the world's time base
//! (`wz_capi_c_time_base_*`), which stands still while the world turns and moves only when the
//! world rests and a turn waits on something that has not come about, to the soonest deadline the
//! sessions' last steps reported (`next_due_ms`), or when a test runs it on
//! ([`World::run_ms`]). A period or a timeout therefore passes in a number of passes, never in the
//! host's time. A build without the door times its sessions by the host's clock.
//!
//! What the world allocates to carry the streams is its own and left out of a count of its sessions'
//! (`wz_host_test_support::heap_count`).
//!
//! A world listens on as many locators as its sessions state, each a stream listener of the
//! session that opened it; a dial of a locator no session listens on is refused at once.

use core::ffi::{c_char, c_void, CStr};
use std::collections::BTreeMap;
use std::ffi::CString;
use std::sync::Arc;

use wz_host_sync::{Mutex, MutexGuard};
use wz_host_test_support::heap_count::uncounted;
use wz_host_test_support::program_storage::ProgramStorage;
#[cfg(feature = "time-base")]
use wz_host_test_support::still_clock::StillClock;

use crate::abi::{z_moved_config_t, z_moved_session_t, z_owned_config_t, z_owned_session_t};
use crate::app_transport::{
    transport_of, wz_capi_c_config_transport, wz_capi_c_link_kind_t, wz_capi_c_link_result_t,
    wz_capi_c_link_t, wz_capi_c_loaned_transport_t, wz_capi_c_owned_transport_t,
    wz_capi_c_transport_accepted, wz_capi_c_transport_drop, wz_capi_c_transport_event,
    wz_capi_c_transport_loan, wz_capi_c_transport_move, wz_capi_c_transport_new_in,
    wz_capi_c_transport_received, wz_capi_c_transport_storage_size, wz_capi_c_transport_t,
    WZ_CAPI_C_LINK_CLOSED, WZ_CAPI_C_LINK_EVENT_CLOSED, WZ_CAPI_C_LINK_EVENT_WRITABLE,
    WZ_CAPI_C_LINK_OK, WZ_CAPI_C_LINK_STREAM_DIAL, WZ_CAPI_C_LINK_STREAM_LISTEN,
    WZ_CAPI_C_LINK_WOULD_BLOCK,
};
use crate::config::{z_config_default, z_config_loan_mut, zc_config_insert_json5};
use crate::drive_mode::{
    wz_capi_c_config_drive, wz_capi_c_drive_t, WZ_CAPI_C_DRIVE_APPLICATION, WZ_CAPI_C_DRIVE_LIBRARY,
};
use crate::result::{ZResult, WZ_CAPI_C_E_LINK_FULL, Z_OK};
use crate::session::{
    session_handle, z_close, z_open, z_session_drop, z_session_loan, z_session_loan_mut,
};
use crate::session_step::{wz_capi_c_session_step, wz_capi_c_session_step_report_t};
#[cfg(feature = "time-base")]
use crate::time_base::{
    wz_capi_c_config_time_base, wz_capi_c_loaned_time_base_t, wz_capi_c_owned_time_base_t,
    wz_capi_c_time_base_advanced, wz_capi_c_time_base_drop, wz_capi_c_time_base_loan,
    wz_capi_c_time_base_move, wz_capi_c_time_base_new_in, wz_capi_c_time_base_storage_size,
    wz_capi_c_time_base_t,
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
    /// The time `clock` tells, and the time base over it.
    fn of(clock: StillClock) -> Self {
        let clock = Arc::new(clock);
        let calls = wz_capi_c_time_base_t {
            struct_size: core::mem::size_of::<wz_capi_c_time_base_t>(),
            context: Arc::into_raw(Arc::clone(&clock)).cast_mut().cast(),
            now_ns: Some(world_now_ns),
            drop: Some(world_time_dropped),
        };
        let time_base = Box::into_raw(Box::new(wz_capi_c_owned_time_base_t {
            handle: core::ptr::null_mut(),
        }));
        // The world's time bases stand until the process ends: their storages are let be.
        let storage = ProgramStorage::leaked(wz_capi_c_time_base_storage_size);
        // SAFETY: a place of the world's own, a storage nothing else is given, and the calls,
        // which the time base copies.
        assert_eq!(
            unsafe { wz_capi_c_time_base_new_in(time_base, storage.at(), storage.bytes(), &calls) },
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
        // SAFETY: the caller's config, and the program's reference to the world's time base.
        let given = unsafe { wz_capi_c_config_time_base(z_config_loan_mut(config), self.loan()) };
        assert_eq!(given, Z_OK, "the world has not ended");
    }

    /// The time base, on loan until the world ends.
    fn loan(&self) -> *const wz_capi_c_loaned_time_base_t {
        let time_base = self.time_base.load(core::sync::atomic::Ordering::SeqCst);
        // SAFETY: the program's reference to the world's time base, or null once the world ended.
        unsafe { wz_capi_c_time_base_loan(time_base) }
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
    // SAFETY: the reference `WorldTime::of` made for the time base, let go of once, here.
    drop(unsafe { Arc::from_raw(context.cast::<StillClock>().cast_const()) });
}

/// One end of a stream: the transport it is a link of, by the index the world made it under, and
/// the link.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct End {
    transport: usize,
    link: wz_capi_c_link_t,
}

/// The listens, or the dials, asked of a locator.
#[derive(Default)]
struct Asked {
    /// How many were asked, refused ones with them.
    asks: usize,
    /// How many of those to come are refused: a listen as by a port another program holds, a dial
    /// as by a host that is not up yet.
    to_refuse: u32,
    /// The world's time at each, in milliseconds.
    #[cfg(feature = "time-base")]
    at_ms: Vec<u64>,
}

impl Asked {
    /// Count one ask, and whether it is refused.
    fn refuses(&mut self) -> bool {
        self.asks += 1;
        let refuses = self.to_refuse > 0;
        self.to_refuse = self.to_refuse.saturating_sub(1);
        refuses
    }
}

/// The far end of a stream that is no session's: one that dialled ([`World::stranger_dials`]) or one
/// that listens ([`World::stranger_listens`]).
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
    /// As `asked`, of the dials.
    dialled: BTreeMap<CString, Asked>,
    /// The two ends of each stream the world carries.
    streams: Vec<[End; 2]>,
    /// The sessions a turn steps, by the address of their handle.
    stepped: Vec<usize>,
    /// Streams a listener accepted, which names each one's remote end.
    accepted: u8,
    /// The first step a turn was refused: the session, as in `stepped`, and the code.
    refused: Option<(usize, ZResult)>,
    /// Whether the streams hold what the end it is sent to has no room for ([`World::carries_all`]).
    wide: bool,
    /// The bytes such streams hold, each write's with the end it goes to, in the order they were
    /// sent.
    in_flight: Vec<(End, Vec<u8>)>,
    /// Whether a thread hands on what the streams hold ([`World::hand_on`]), and whether more came
    /// to be handed on since it last looked.
    handing: bool,
    hands_again: bool,
    /// What the program calls once from inside the next write of a session, and that session's
    /// transport ([`World::calls_inside`]).
    inside: Option<(usize, Box<dyn FnOnce() + Send>)>,
    /// The transport whose writes are read on their way, and what it wrote ([`World::tap`]).
    tap: Option<(usize, Vec<u8>)>,
    /// The transport whose writes go nowhere ([`World::silence`]).
    silent: Option<usize>,
    /// The transport whose program reads nothing sent to it ([`World::stop_reading`]).
    unread: Option<usize>,
    /// What was written to each listener that is no session's, by its link, since the test last read
    /// it ([`World::stranger_listens`]).
    heard: BTreeMap<wz_capi_c_link_t, Vec<u8>>,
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
pub(crate) struct Node {
    session: Box<z_owned_session_t>,
    /// The transport it was opened over, by its index in the world.
    transport: usize,
}

impl Node {
    /// The session's handle, where it lies.
    fn place(&self) -> *const z_owned_session_t {
        core::ptr::from_ref(&*self.session)
    }

    fn key(&self) -> usize {
        self.place() as usize
    }
}

impl core::ops::Deref for Node {
    type Target = z_owned_session_t;

    fn deref(&self) -> &z_owned_session_t {
        &self.session
    }
}

impl World {
    /// A world of streams, with no listener yet.
    pub(crate) fn new() -> Arc<Self> {
        Arc::new(Self {
            state: Mutex::new(State::default()),
            #[cfg(feature = "time-base")]
            time: WorldTime::of(StillClock::new(LOOKS)),
        })
    }

    /// A world whose time each look of this thread moves on by `step_ms`, 0 for a time that stands
    /// still, and no other's: for the calls of a session the library drives ([`Self::open_threaded`]).
    // As `Self::refuse_listens`.
    #[cfg(feature = "time-base")]
    #[allow(dead_code)]
    pub(crate) fn timed_by_looks(step_ms: u64) -> Arc<Self> {
        Arc::new(Self {
            state: Mutex::new(State::default()),
            time: WorldTime::of(StillClock::of_this_thread(LOOKS, step_ms)),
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
    /// turns that follow, which step it from here on once it opened. The config scouts nothing,
    /// which the program's transport refuses, and states the batch this build's links hold where
    /// `entries` state none.
    pub(crate) fn open(self: &Arc<Self>, entries: &[(&str, String)]) -> (ZResult, Node) {
        self.open_by(entries, by_z_open)
    }

    /// As [`Self::open`], by the door `by` calls, which is handed the session's place and the config
    /// it consumes.
    pub(crate) fn open_by(
        self: &Arc<Self>,
        entries: &[(&str, String)],
        by: impl FnOnce(*mut z_owned_session_t, *mut z_moved_config_t) -> ZResult,
    ) -> (ZResult, Node) {
        let (opened, node) = self.open_driven(WZ_CAPI_C_DRIVE_APPLICATION, true, entries, by);
        if opened == Z_OK {
            self.state().stepped.push(node.key());
        }
        (opened, node)
    }

    /// As [`Self::open`], of a session the library drives on threads of its own: its open ends as
    /// one of a program that gave no drive does, once what it waits for has come about, and no
    /// turn steps it.
    // As `Self::refuse_listens`.
    #[allow(dead_code)]
    pub(crate) fn open_threaded(self: &Arc<Self>, entries: &[(&str, String)]) -> (ZResult, Node) {
        self.open_driven(WZ_CAPI_C_DRIVE_LIBRARY, true, entries, by_z_open)
    }

    /// As [`Self::open_threaded`], over no transport, which refuses a config that scouts or names no
    /// locator: for such a config alone, and one that keeps the session off the host's network, since
    /// the links and the groups of this session would be the host's.
    // As `Self::refuse_listens`.
    #[allow(dead_code)]
    pub(crate) fn open_apart(self: &Arc<Self>, entries: &[(&str, String)]) -> (ZResult, Node) {
        self.open_driven(WZ_CAPI_C_DRIVE_LIBRARY, false, entries, by_z_open)
    }

    fn open_driven(
        self: &Arc<Self>,
        drive: wz_capi_c_drive_t,
        over_transport: bool,
        entries: &[(&str, String)],
        by: impl FnOnce(*mut z_owned_session_t, *mut z_moved_config_t) -> ZResult,
    ) -> (ZResult, Node) {
        const BATCH: &str = "transport/link/tx/batch_size";
        let batch = wz_session_core::limits::SessionLimits::defaults()
            .pico_unicast_batch_bytes()
            .to_string();
        let mut stated = vec![
            ("scouting/multicast/enabled", "false".to_owned()),
            (BATCH, batch),
        ];
        stated.extend_from_slice(entries);
        let (index, transport) = self.transport();
        let mut node = Node {
            // SAFETY: a zeroed handle is the null one, which the open overwrites.
            session: Box::new(unsafe { core::mem::zeroed() }),
            transport: index,
        };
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
            if over_transport {
                assert_eq!(
                    wz_capi_c_config_transport(
                        z_config_loan_mut(&mut config),
                        wz_capi_c_transport_loan(transport)
                    ),
                    Z_OK
                );
            }
            assert_eq!(
                wz_capi_c_config_drive(z_config_loan_mut(&mut config), drive),
                Z_OK
            );
            #[cfg(feature = "time-base")]
            self.time.give(&mut config);
            by(
                &mut *node.session,
                (&mut config as *mut z_owned_config_t).cast::<z_moved_config_t>(),
            )
        };
        (opened, node)
    }

    /// [`Self::open`], whose open must answer `Z_OK`: `what` names the session in the message
    /// of a failure.
    pub(crate) fn opened(self: &Arc<Self>, entries: &[(&str, String)], what: &str) -> Node {
        let (code, node) = self.open(entries);
        assert_eq!(code, Z_OK, "{what} ({})", self.reading());
        node
    }

    /// Have what is made from `config` read the world's time, as a session of the world does.
    // As `Self::refuse_listens`.
    #[cfg(feature = "time-base")]
    #[allow(dead_code)]
    pub(crate) fn times(&self, config: &mut z_owned_config_t) {
        // SAFETY: an owned config, borrowed for the call.
        unsafe { self.time.give(config) };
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
        let storage = ProgramStorage::leaked(wz_capi_c_transport_storage_size);
        // SAFETY: a place of the world's own, a storage nothing else is given, and the calls,
        // which the transport copies.
        assert_eq!(
            unsafe { wz_capi_c_transport_new_in(owned, storage.at(), storage.bytes(), &calls) },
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
            if listener.transport == usize::MAX {
                state.streams.push([dial, listener]);
                return WZ_CAPI_C_LINK_OK;
            }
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

    /// Refuse the next `times` dials of the world's `n`th locator, a listener on it or none.
    // As `Self::refuse_listens`.
    #[allow(dead_code)]
    pub(crate) fn refuse_dials(&self, n: u16, times: u32) {
        let locator = CString::new(Self::locator(n)).expect("a locator");
        self.state().dialled.entry(locator).or_default().to_refuse = times;
    }

    /// How many dials of the world's `n`th locator its sessions made, refused ones with them.
    // As `Self::refuse_listens`.
    #[allow(dead_code)]
    pub(crate) fn dials(&self, n: u16) -> usize {
        let locator = CString::new(Self::locator(n)).expect("a locator");
        self.state()
            .dialled
            .get(&locator)
            .map_or(0, |asked| asked.asks)
    }

    /// How many dials the world's sessions made of any locator, refused ones with them.
    // As `Self::refuse_listens`.
    #[allow(dead_code)]
    pub(crate) fn dials_in_all(&self) -> usize {
        self.state().dialled.values().map(|asked| asked.asks).sum()
    }

    /// The world's time at each dial of its `n`th locator, in milliseconds.
    // As `Self::refuse_listens`.
    #[cfg(feature = "time-base")]
    #[allow(dead_code)]
    pub(crate) fn dialled_at(&self, n: u16) -> Vec<u64> {
        let locator = CString::new(Self::locator(n)).expect("a locator");
        self.state()
            .dialled
            .get(&locator)
            .map_or_else(Vec::new, |asked| asked.at_ms.clone())
    }

    /// A stream dialled to the world's `n`th locator by no session, which the listener's session takes
    /// as it takes any other: its far end takes what it is written, which the test reads
    /// ([`Self::heard`]), and says what the test has it say ([`Self::says`]).
    // As `Self::refuse_listens`.
    #[allow(dead_code)]
    pub(crate) fn stranger_dials(&self, n: u16) -> Stranger {
        let end = End {
            transport: usize::MAX,
            link: wz_capi_c_link_t::from(self.state().accepted) + 1,
        };
        let locator = CString::new(Self::locator(n)).expect("a locator");
        self.state().heard.insert(end.link, Vec::new());
        assert_eq!(self.dial(end, &locator), WZ_CAPI_C_LINK_OK);
        Stranger(end)
    }

    /// A listener on the world's `n`th locator that is no session's: the stream a session dials there
    /// ends at the test, which reads what the session writes ([`Self::heard`]) and writes what the
    /// node at the far end would ([`Self::says`]).
    // As `Self::refuse_listens`.
    #[allow(dead_code)]
    pub(crate) fn stranger_listens(&self, n: u16) -> Stranger {
        let end = End {
            transport: usize::MAX,
            link: wz_capi_c_link_t::MAX - wz_capi_c_link_t::from(n),
        };
        let locator = CString::new(Self::locator(n)).expect("a locator");
        let mut state = self.state();
        state.heard.insert(end.link, Vec::new());
        state.listeners.push((locator, end));
        Stranger(end)
    }

    /// What was written to `stranger` since it was last asked.
    // As `Self::refuse_listens`.
    #[allow(dead_code)]
    pub(crate) fn heard(&self, stranger: Stranger) -> Vec<u8> {
        let mut state = self.state();
        let heard = state.heard.get_mut(&stranger.0.link);
        core::mem::take(heard.expect("a stranger of this world"))
    }

    /// Have `stranger` write `batch` to the session at the other end of its stream, under its length
    /// as a stream carries one.
    // As `Self::refuse_listens`.
    #[allow(dead_code)]
    pub(crate) fn says(&self, stranger: Stranger, batch: &[u8]) {
        let len = u16::try_from(batch.len()).expect("a batch");
        let framed = [&len.to_le_bytes()[..], batch].concat();
        assert_eq!(self.carry(stranger.0, &framed), Some(WZ_CAPI_C_LINK_OK));
    }

    /// Whether the stream of `stranger` stands: no session has closed it.
    // As `Self::refuse_listens`.
    #[allow(dead_code)]
    pub(crate) fn is_up(&self, stranger: Stranger) -> bool {
        self.state().peer_of(stranger.0).is_some()
    }

    /// Have the streams hold what the end it is sent to has no room for, as a network with buffers
    /// of its own does, and hand it on as that end is read down: a send of any length is taken
    /// whole, so the one thread of the world's turns sends more than a link's queue at once.
    // As `Self::refuse_listens`.
    #[allow(dead_code)]
    pub(crate) fn carries_all(&self) {
        self.state().wide = true;
    }

    /// Have what `node` writes to its links from here on taken and go nowhere, as a network that lost
    /// one way of it: the node is told nothing, and what is sent to it still arrives.
    // As `Self::refuse_listens`.
    #[allow(dead_code)]
    pub(crate) fn silence(&self, node: &Node) {
        self.state().silent = Some(node.transport);
    }

    /// Have `node`'s program read nothing sent to it from here on: every write to it would block.
    // As `Self::refuse_listens`.
    #[allow(dead_code)]
    pub(crate) fn stop_reading(&self, node: &Node) {
        self.state().unread = Some(node.transport);
    }

    /// Have that program read what is sent to it again: those that write to it may.
    // As `Self::refuse_listens`.
    #[allow(dead_code)]
    pub(crate) fn read_again(&self) {
        let ends: Vec<End> = {
            let mut state = self.state();
            let unread = state.unread.take();
            let sent_to = |end: &&End| Some(end.transport) == unread;
            state
                .streams
                .iter()
                .flatten()
                .filter(sent_to)
                .copied()
                .collect()
        };
        for end in ends {
            self.drain(end);
        }
    }

    /// Read on its way what `node` writes to its links from here on ([`Self::tapped`]).
    // As `Self::refuse_listens`.
    #[allow(dead_code)]
    pub(crate) fn tap(&self, node: &Node) {
        self.state().tap = Some((node.transport, Vec::new()));
    }

    /// Call `run` once from inside the next write of `node`'s, as a program that calls the session
    /// back from its own transport does.
    // As `Self::refuse_listens`.
    #[allow(dead_code)]
    pub(crate) fn calls_inside(&self, node: &Node, run: impl FnOnce() + Send + 'static) {
        self.state().inside = Some((node.transport, Box::new(run)));
    }

    /// The bytes [`Self::tap`] read since it was last asked.
    // As `Self::refuse_listens`.
    #[allow(dead_code)]
    pub(crate) fn tapped(&self) -> Vec<u8> {
        let mut state = self.state();
        let (_, wrote) = state.tap.as_mut().expect("a tap was set");
        core::mem::take(wrote)
    }

    /// Carry `bytes` from `from` to the other end of its stream: `None` for an end with no
    /// stream, or one the other end's transport refused.
    fn carry(&self, from: End, bytes: &[u8]) -> Option<wz_capi_c_link_result_t> {
        let (to, wide, lost) = {
            let state = self.state();
            let to = state.peer_of(from)?;
            if state.unread == Some(to.transport) {
                return Some(WZ_CAPI_C_LINK_WOULD_BLOCK);
            }
            let lost = state.silent == Some(from.transport);
            (to, state.wide, lost)
        };
        let taken = if lost {
            Z_OK
        } else if wide {
            // Behind what the stream holds already, which another thread may be handing on.
            uncounted(|| self.state().in_flight.push((to, bytes.to_vec())));
            self.hand_on();
            Z_OK
        } else {
            self.hand(to, bytes)
        };
        match taken {
            Z_OK => {}
            // Nothing was taken: the sender waits until the other end is read down (`drained`).
            WZ_CAPI_C_E_LINK_FULL => return Some(WZ_CAPI_C_LINK_WOULD_BLOCK),
            _ => return None,
        }
        if let Some((transport, wrote)) = self.state().tap.as_mut() {
            if *transport == from.transport {
                uncounted(|| wrote.extend_from_slice(bytes));
            }
        }
        Some(WZ_CAPI_C_LINK_OK)
    }

    /// Hand `bytes` to the link `to`: all of them, or none and why.
    fn hand(&self, to: End, bytes: &[u8]) -> ZResult {
        if to.transport == usize::MAX {
            if let Some(heard) = self.state().heard.get_mut(&to.link) {
                heard.extend_from_slice(bytes);
                return Z_OK;
            }
        }
        // SAFETY: a loan of the world's transport, and bytes valid for the call.
        unsafe {
            wz_capi_c_transport_received(
                self.loan(to.transport),
                to.link,
                bytes.as_ptr(),
                bytes.len(),
                core::ptr::null(),
            )
        }
    }

    /// Hand on what the streams hold, in order, as far as the end each write goes to takes it. What
    /// an end that is gone was sent goes with it. One thread hands on at a time, as two would hand
    /// one end's writes out of their order; another leaves it to that one, which looks again.
    fn hand_on(&self) {
        {
            let mut state = self.state();
            state.hands_again = true;
            if core::mem::replace(&mut state.handing, true) {
                return;
            }
        }
        loop {
            let held = {
                let mut state = self.state();
                state.hands_again = false;
                core::mem::take(&mut state.in_flight)
            };
            let mut kept: Vec<(End, Vec<u8>)> = Vec::new();
            for (to, bytes) in held {
                let behind = kept.iter().any(|(end, _)| *end == to);
                if behind || self.hand(to, &bytes) == WZ_CAPI_C_E_LINK_FULL {
                    uncounted(|| kept.push((to, bytes)));
                }
            }
            let mut state = self.state();
            uncounted(|| kept.append(&mut state.in_flight));
            state.in_flight = kept;
            if !state.hands_again {
                state.handing = false;
                return;
            }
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

    /// The link `end`, which refused bytes for being full, was read down: what its stream holds goes
    /// on, whichever thread reads it, and its sender may write.
    fn drain(&self, end: End) {
        self.hand_on();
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
        self.hand_on();
        let mut soonest = u32::MAX;
        let stepped = uncounted(|| self.state().stepped.clone());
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
                    state.refused = Some((session, step));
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
            if state.handing || !state.in_flight.is_empty() {
                return false;
            }
            (state.transports.len(), uncounted(|| state.stepped.clone()))
        };
        (0..count).all(|index| self.transport_rests(index))
            && stepped.into_iter().all(|session| !holds_input(session))
    }

    /// One pass ([`Self::pass`]), and whether the world rested before it and rests after it: a pass
    /// made at rest carries out what a session owes itself without input (a turn of its router), so
    /// what a test finds absent after such a pass was never coming.
    fn pass_at_rest(&self) -> (u32, bool) {
        let at_rest = self.rests();
        let due = self.pass();
        (due, at_rest && self.rests())
    }

    /// Turn the world until `done` holds, at most [`TURNS`] passes; whether it holds. A pass made at
    /// rest that leaves the world so with `done` not holding moves the world's time to the soonest
    /// deadline of its sessions, as nothing but time can then bring `done` about.
    fn turn_until(&self, done: impl Fn() -> bool) -> bool {
        for _ in 0..TURNS {
            if done() {
                return true;
            }
            let (due, rested) = self.pass_at_rest();
            #[cfg(feature = "time-base")]
            if due != u32::MAX && !done() && rested {
                self.time.clock.advance_ms(u64::from(due.max(1)));
            }
            #[cfg(not(feature = "time-base"))]
            let _ = (due, rested);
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

    /// The time base that tells the world's time, on loan until the world ends.
    // As `Self::refuse_listens`.
    #[cfg(feature = "time-base")]
    #[allow(dead_code)]
    pub(crate) fn time_base(&self) -> *const wz_capi_c_loaned_time_base_t {
        self.time.loan()
    }

    /// Move the world's time on by `ms`, with no turn made.
    // As `Self::refuse_listens`.
    #[cfg(feature = "time-base")]
    #[allow(dead_code)]
    pub(crate) fn advance_ms(&self, ms: u64) {
        self.time.clock.advance_ms(ms);
    }

    /// The world's time, in whole milliseconds.
    #[cfg(feature = "time-base")]
    pub(crate) fn now_ms(&self) -> u64 {
        self.time.clock.now_ms()
    }

    /// Turn the world `passes` times over, its time standing still: for a world that cannot rest, a
    /// session of it leaving what it was sent unread.
    // As `Self::refuse_listens`.
    #[allow(dead_code)]
    pub(crate) fn turns(&self, passes: usize) {
        for _ in 0..passes {
            let _ = self.pass();
        }
        self.none_refused();
    }

    /// Turn the world, its time standing still, until a pass made at rest leaves it resting
    /// ([`Self::pass_at_rest`]); past [`TURNS`] passes the run stalled, and a step of the world
    /// refused fails the test here too.
    pub(crate) fn turns_to_rest(&self) {
        let rested = (0..TURNS).any(|_| self.pass_at_rest().1);
        self.none_refused();
        assert!(
            rested,
            "STALL: the world rests after {TURNS} turns ({})",
            self.reading()
        );
    }

    /// Fails the test for a step of the world that was refused.
    fn none_refused(&self) {
        assert_eq!(
            self.state().refused.map(|(_, code)| code),
            None,
            "a step of a session of the world was refused"
        );
    }

    /// Turn the world until `what` holds; past [`TURNS`] passes the run stalled. A step of the
    /// world refused fails the test here too.
    // As `Self::refuse_listens`.
    #[allow(dead_code)]
    pub(crate) fn turns_until(&self, what: &str, done: impl Fn() -> bool) {
        let reached = self.turn_until(done);
        self.none_refused();
        assert!(
            reached,
            "STALL: {what} after {TURNS} turns ({})",
            self.reading()
        );
    }

    /// Turn the world until `node` ended by itself, which its step answers and nothing else of the
    /// world may, and let go of it; the code of that step.
    // As `Self::refuse_listens`.
    #[allow(dead_code)]
    pub(crate) fn turns_until_ended(&self, node: Node) -> ZResult {
        let ended = self.turn_until(|| self.state().refused.is_some());
        assert!(ended, "STALL: a session that ends ({})", self.reading());
        let (session, code) = self.state().refused.take().expect("the step refused");
        assert_eq!(session, node.key(), "the session that ended");
        self.let_go([node]);
        code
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
                state.refused.map(|(_, code)| code),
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
        unsafe {
            z_close(
                z_session_loan_mut(&mut *node.session),
                core::ptr::null_mut(),
            )
        }
    }

    /// Let go of `nodes`, in order: each session's links close, and the turns step it no more.
    pub(crate) fn let_go(&self, nodes: impl IntoIterator<Item = Node>) {
        for mut node in nodes {
            let key = node.key();
            self.state().stepped.retain(|&session| session != key);
            // SAFETY: the session the open wrote, let go of once, here.
            unsafe {
                z_session_drop(
                    (&mut *node.session as *mut z_owned_session_t).cast::<z_moved_session_t>(),
                )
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

/// The door a session of the world is opened by where a test names no other.
fn by_z_open(session: *mut z_owned_session_t, config: *mut z_moved_config_t) -> ZResult {
    // SAFETY: the place of a session and a config of the world's, both live for the call, and no
    // options.
    unsafe { z_open(session, config, core::ptr::null()) }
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
            if state.asked.entry(locator.to_owned()).or_default().refuses() {
                return WZ_CAPI_C_LINK_CLOSED;
            }
            // A locator is listened on once, as a port is bound once; port 0 is another port at
            // each listen.
            if !locator.to_bytes().ends_with(b":0")
                && state
                    .listeners
                    .iter()
                    .any(|(at, _)| at.as_c_str() == locator)
            {
                return WZ_CAPI_C_LINK_CLOSED;
            }
            state.listeners.push((locator.to_owned(), end));
            WZ_CAPI_C_LINK_OK
        }
        WZ_CAPI_C_LINK_STREAM_DIAL => {
            let refused = {
                let mut state = side.world.state();
                let asked = state.dialled.entry(locator.to_owned()).or_default();
                #[cfg(feature = "time-base")]
                asked.at_ms.push(side.world.now_ms());
                asked.refuses()
            };
            if refused {
                return WZ_CAPI_C_LINK_CLOSED;
            }
            side.world.dial(end, locator)
        }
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
    let inside = {
        let mut state = side.world.state();
        if state
            .inside
            .as_ref()
            .is_some_and(|(of, _)| *of == side.transport)
        {
            state.inside.take()
        } else {
            None
        }
    };
    if let Some((_, run)) = inside {
        run();
    }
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
    #[cfg(feature = "peer")]
    use crate::result::Z_ENETWORK;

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

    /// A locator is listened on by one session at a time, and port 0 by any number, as a host gives
    /// each its own: the second listener of the one is refused its open, and of the other is not.
    /// Turned red by a world that hands port 0 out once, where the second session of a test that
    /// states no listener is refused for the first, whatever it was opened to show.
    #[cfg(feature = "peer")]
    #[test]
    fn port_0_is_a_port_of_its_own_at_each_listen() {
        let world = World::new();
        let listens = |at: &str| {
            world.open(&[
                ("mode", "\"peer\"".to_owned()),
                ("listen/endpoints", format!("[\"{at}\"]")),
            ])
        };
        let mut nodes = Vec::new();
        for (at, second) in [
            ("tcp/192.0.2.1:0", Z_OK),
            (World::locator(0).as_str(), Z_ENETWORK),
        ] {
            for code in [Z_OK, second] {
                let (opened, node) = listens(at);
                assert_eq!(opened, code, "{at}");
                nodes.push(node);
            }
        }
        world.end(nodes);
    }

    /// A stream that holds what the end it is sent to has no room for takes a send past that end's
    /// queue whole, and hands it on as that end is read down, in the order it was sent: a send that
    /// would fit waits for the one before it that does not. The world does not rest with one of
    /// them on its way. What a value sent so arrives as is `tests::fragmentation`'s. CONTROL: a
    /// stream of a world that holds nothing refuses the same send. Turned red by a send handed on
    /// past one before it, or a rest with bytes in flight.
    #[cfg(feature = "peer")]
    #[test]
    fn a_stream_that_holds_what_is_sent_hands_it_on_in_order() {
        const HELD: [usize; 2] = [4, 2];
        let world = World::new();
        let listening = world.opened(
            &[
                ("mode", "\"peer\"".to_owned()),
                ("listen/endpoints", format!("[\"{}\"]", World::locator(0))),
            ],
            "the listener opens",
        );
        world.turns_to_rest();
        let stranger = world.stranger_dials(0);
        let Stranger(dialling) = stranger;
        let queue = wz_session_core::caps::APP_LINK_QUEUE_BYTES;
        // Batches of no message: the listener refuses the first, and reads on two bytes at a time
        // until its close is over, which the world's time standing still keeps from coming.
        let sent = vec![0; queue - queue % 2];
        assert_eq!(world.carry(dialling, &sent), Some(WZ_CAPI_C_LINK_OK));
        assert_eq!(
            world.carry(dialling, &[0; HELD[0]]),
            Some(WZ_CAPI_C_LINK_WOULD_BLOCK),
            "CONTROL: the queue is full"
        );
        world.carries_all();
        for len in HELD {
            assert_eq!(
                world.carry(dialling, &vec![0; len]),
                Some(WZ_CAPI_C_LINK_OK)
            );
        }
        let holds = || -> Vec<usize> {
            let state = world.state();
            state
                .in_flight
                .iter()
                .map(|(_, bytes)| bytes.len())
                .collect()
        };
        world.hand_on();
        assert_eq!(holds(), HELD, "the queue is full yet");
        world.turns_until("the stream hands on what it holds", || {
            let held = holds();
            assert!(HELD.ends_with(&held), "handed on past one before: {held:?}");
            assert!(held.is_empty() || !world.rests(), "a rest with {held:?}");
            held.is_empty()
        });
        #[cfg(feature = "time-base")]
        assert!(world.is_up(stranger), "taken by the end it was sent to");
        world.end([listening]);
    }

    /// What a stream holds goes on once its end is told read down, as a session that reads on a thread
    /// of its own has it told, and waits for no turn of the world: the listener's session steps itself
    /// here. CONTROL: the queue is full, so the stream holds the send, and room in it hands on none by
    /// itself.
    #[cfg(feature = "peer")]
    #[test]
    fn a_stream_hands_on_what_it_holds_with_no_turn_of_the_world() {
        let world = World::new();
        let listening = world.opened(
            &[
                ("mode", "\"peer\"".to_owned()),
                ("listen/endpoints", format!("[\"{}\"]", World::locator(0))),
            ],
            "the listener opens",
        );
        world.turns_to_rest();
        world.carries_all();
        let Stranger(dialling) = world.stranger_dials(0);
        let queue = wz_session_core::caps::APP_LINK_QUEUE_BYTES;
        for len in [queue - queue % 2, 4] {
            let sent = world.carry(dialling, &vec![0; len]);
            assert_eq!(sent, Some(WZ_CAPI_C_LINK_OK));
        }
        let holds = || world.state().in_flight.len();
        assert_eq!(holds(), 1, "CONTROL");
        let end = world.state().peer_of(dialling).expect("the stream stands");
        let handed_on = (0..TURNS).any(|_| {
            let mut report = wz_capi_c_session_step_report_t::default();
            // SAFETY: the session the open wrote, which stands until the world ends, and a report of
            // this frame.
            let step =
                unsafe { wz_capi_c_session_step(z_session_loan(&*listening), 0, &mut report) };
            assert_eq!(step, Z_OK);
            assert_eq!(holds(), 1, "CONTROL");
            world.drain(end);
            holds() == 0
        });
        assert!(handed_on, "held though its end was read down");
        world.end([listening]);
    }

    /// The looks of a thread that did not make the clock neither move its time nor count, in every
    /// order beside the maker's own. Turned red by a clock that counts every thread's.
    #[cfg(feature = "time-base")]
    #[test]
    fn a_clock_of_one_thread_is_moved_by_no_other() {
        wz_host_sync::model::check(|| {
            let clock = StillClock::of_this_thread(1, 1);
            wz_host_sync::model::scope(|scope| {
                scope.spawn(|| {
                    for _ in 0..3 {
                        assert!(clock.read_ns() <= 1_000_000);
                    }
                });
                wz_host_sync::model::switch_point();
                assert_eq!(clock.read_ns(), 1_000_000);
            });
            assert_eq!(clock.now_ms(), 1);
        });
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
