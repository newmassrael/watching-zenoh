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
//! would answer meanwhile; any other send only delivers. The world rests once
//! [`QUIET_PASSES`] passes in a row carry nothing, since a step may move a session on without
//! moving the world: a listener takes the stream it accepted at the end of one step and reads it
//! in the next. Guards are counts of passes, never time.

use core::ffi::{c_char, c_void, CStr};
use std::ffi::CString;
use std::sync::{Arc, Mutex as StdMutex, MutexGuard};

use crate::app_transport::{
    zext_config_transport, zext_link_kind_t, zext_link_result_t, zext_link_t,
    zext_loaned_transport_t, zext_owned_transport_t, zext_transport_accepted, zext_transport_drop,
    zext_transport_event, zext_transport_loan, zext_transport_move, zext_transport_new,
    zext_transport_received, zext_transport_t, ZEXT_LINK_CLOSED, ZEXT_LINK_EVENT_CLOSED,
    ZEXT_LINK_EVENT_WRITABLE, ZEXT_LINK_OK, ZEXT_LINK_STREAM_DIAL, ZEXT_LINK_STREAM_LISTEN,
    ZEXT_LINK_WOULD_BLOCK,
};
use crate::result::{ZResult, ZEXT_ERR_LINK_FULL, Z_OK};
use crate::session_step::zext_session_step;
use crate::{
    z_close, z_config_default, z_config_loan_mut, z_config_move, z_open, z_open_options_default,
    z_open_options_t, z_owned_config_t, z_owned_session_t, z_session_drop, z_session_loan,
    z_session_loan_mut, z_session_move, zp_config_insert, Z_CONFIG_CONNECT_KEY,
    Z_CONFIG_LISTEN_KEY,
};

/// The locator the listening session listens on and every other session dials. Synthetic.
const LISTEN: &CStr = c"tcp/192.0.2.1:7447";

/// The most passes a turn makes: a script that never brings its outcome about fails rather than
/// hangs.
const TURNS: usize = 1_024;

/// The passes in a row that carry nothing, after which the sessions have done what they can with
/// what they hold: the world rests. One is not enough, as a step that takes an accepted stream
/// carries nothing and the step after it reads the stream; the engine's own world waits as many
/// for its stand-ins.
const QUIET_PASSES: usize = 8;

/// One end of a stream: the transport it is a link of, by the index the world made it under, and
/// the link.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct End {
    transport: usize,
    link: zext_link_t,
}

#[derive(Default)]
struct State {
    /// The program's own reference to each transport the world made, by index, at a place of its
    /// own; none once the world has ended.
    transports: Vec<usize>,
    /// The listening session's listener, once it listens.
    listener: Option<End>,
    /// The two ends of each stream the world carries.
    streams: Vec<[End; 2]>,
    /// The sessions a turn steps, by the address of their handle.
    stepped: Vec<usize>,
    /// Opens under way, each waiting on an answer that only a turn brings.
    opening: usize,
    /// Whether a turn runs: a send made inside one delivers and turns nothing.
    turning: bool,
    /// Every stream made, delivery and close the world carried: a pass that adds none moved
    /// nothing.
    moves: u64,
    /// Streams accepted, which names each one's remote end.
    accepted: u8,
    /// The code of the first step a turn was refused.
    refused: Option<ZResult>,
    /// Whether a turn inside an open ran out of passes before the world came to rest.
    restless: bool,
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
    state: StdMutex<State>,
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
    pub(crate) fn place(&self) -> *const z_owned_session_t {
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
    pub(crate) fn new() -> Arc<Self> {
        Arc::new(Self {
            state: StdMutex::new(State::default()),
        })
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().expect("an unpoisoned lock")
    }

    /// The listening session, which every dial of the world reaches.
    pub(crate) fn listening(self: &Arc<Self>) -> Node {
        self.open(Z_CONFIG_LISTEN_KEY)
    }

    /// A client session dialling the listening session; its face stands on the listener once the
    /// open returns.
    pub(crate) fn dialling(self: &Arc<Self>) -> Node {
        self.open(Z_CONFIG_CONNECT_KEY)
    }

    /// A session opened from a config whose `key` names the world's locator, over a transport of
    /// its own, without its read task, and stepped by the turns from here on.
    fn open(self: &Arc<Self>, key: u8) -> Node {
        let transport = self.transport();
        // SAFETY: a zeroed handle is the null one, which the open overwrites.
        let mut node = Node(Box::new(unsafe { core::mem::zeroed() }));
        let dials = key == Z_CONFIG_CONNECT_KEY;
        // SAFETY: every pointer is to a live value of this frame or the world's transport, and
        // the open consumes the config.
        let opened = unsafe {
            let mut config: z_owned_config_t = core::mem::zeroed();
            assert_eq!(z_config_default(&mut config), Z_OK);
            assert_eq!(
                zp_config_insert(z_config_loan_mut(&mut config), key, LISTEN.as_ptr()),
                Z_OK
            );
            assert_eq!(
                zext_config_transport(
                    z_config_loan_mut(&mut config),
                    zext_transport_loan(transport)
                ),
                Z_OK
            );
            let mut options: z_open_options_t = core::mem::zeroed();
            z_open_options_default(&mut options);
            options.auto_start_read_task = false;
            if dials {
                self.state().opening += 1;
            }
            let opened = z_open(&mut *node.0, z_config_move(&mut config), &options);
            if dials {
                self.state().opening -= 1;
            }
            opened
        };
        assert_eq!(
            opened,
            Z_OK,
            "a session of the world opens ({})",
            self.reading()
        );
        self.state().stepped.push(node.key());
        node
    }

    /// A transport whose program is the world, and the program's reference to it.
    fn transport(self: &Arc<Self>) -> *mut zext_owned_transport_t {
        let mut state = self.state();
        let side = Box::new(Side {
            world: Arc::clone(self),
            transport: state.transports.len(),
        });
        let calls = zext_transport_t {
            context: Box::into_raw(side).cast(),
            open: Some(opened),
            send: Some(sent),
            close: Some(closed),
            drained: Some(drained),
            drop: Some(dropped),
        };
        let owned = Box::into_raw(Box::new(zext_owned_transport_t {
            handle: core::ptr::null_mut(),
        }));
        // SAFETY: a place of the world's own, and the calls, which the transport copies.
        assert_eq!(unsafe { zext_transport_new(owned, &calls) }, Z_OK);
        state.transports.push(owned as usize);
        owned
    }

    /// The loan of transport `index`, or null once the world has let go of it (every call on a
    /// null loan is refused by name).
    fn loan(&self, index: usize) -> *const zext_loaned_transport_t {
        match self.state().transports.get(index) {
            // SAFETY: the program's reference, which stands until the world ends.
            Some(&owned) => unsafe { zext_transport_loan(owned as *const zext_owned_transport_t) },
            None => core::ptr::null(),
        }
    }

    /// The listener takes a stream for `dial`, which is up at once.
    fn dial(&self, dial: End) -> zext_link_result_t {
        let (listener, accepted) = {
            let mut state = self.state();
            let Some(listener) = state.listener else {
                return ZEXT_LINK_CLOSED;
            };
            state.accepted += 1;
            (listener, state.accepted)
        };
        let remote = CString::new(format!("tcp/192.0.2.{}:7447", 10 + u16::from(accepted)))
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
        state.moves += 1;
        ZEXT_LINK_OK
    }

    /// Carry `bytes` from `from` to the other end of its stream, and turn the world when an open
    /// waits on the answer.
    fn carry(&self, from: End, bytes: &[u8]) -> Option<zext_link_result_t> {
        let peer = self.state().peer_of(from);
        let to = peer?;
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
            let mut state = self.state();
            state.moves += 1;
            state.opening > 0 && !state.turning
        };
        if turns && !self.turning(|| self.rests()) {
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
            let peer = state.peer_of(end);
            state.streams.retain(|stream| !stream.contains(&end));
            state.moves += 1;
            peer
        };
        if let Some(peer) = peer {
            // SAFETY: a loan of the world's transport; a link it no longer holds is refused.
            let _ = unsafe {
                zext_transport_event(self.loan(peer.transport), peer.link, ZEXT_LINK_EVENT_CLOSED)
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

    /// One pass: each session of the world stepped once, waiting for nothing. Whether the world
    /// moved in it.
    fn pass(&self) -> bool {
        let (moves, stepped) = {
            let state = self.state();
            (state.moves, state.stepped.clone())
        };
        for session in stepped {
            // SAFETY: a session of the world's, whose handle stands while it is stepped (`Node`).
            let step = unsafe {
                zext_session_step(z_session_loan(session as *const z_owned_session_t), 0)
            };
            if step != Z_OK {
                let mut state = self.state();
                if state.refused.is_none() {
                    state.refused = Some(step);
                }
            }
        }
        self.state().moves != moves
    }

    /// Pass over the sessions until [`QUIET_PASSES`] passes in a row carry nothing, at most
    /// [`TURNS`] passes: whether the world came to rest.
    fn rests(&self) -> bool {
        let mut quiet = 0;
        for _ in 0..TURNS {
            quiet = if self.pass() { 0 } else { quiet + 1 };
            if quiet == QUIET_PASSES {
                return true;
            }
        }
        false
    }

    /// Turn the world until `done` holds, at most [`TURNS`] passes; whether it holds. Asserts
    /// nothing, so a callback of the ABI, whose panic the call catches, may wait by it.
    pub(crate) fn turn_until(&self, done: impl Fn() -> bool) -> bool {
        self.turning(|| {
            for _ in 0..TURNS {
                if done() {
                    return true;
                }
                self.pass();
            }
            done()
        })
    }

    /// What the world holds, for the message of a failure: an open refused with no stream made
    /// is a dial the world did not take, one with its stream made a handshake the turns did not
    /// carry through.
    fn reading(&self) -> String {
        let state = self.state();
        format!(
            "{} streams, {} moves, a step refused {:?}, an open's turn restless {}",
            state.streams.len(),
            state.moves,
            state.refused,
            state.restless
        )
    }

    /// Turn the world until `what` holds; past [`TURNS`] passes the run stalled. A step of the
    /// world refused, or an open's turn that never came to rest, fails the test here too.
    pub(crate) fn turns_until(&self, what: &str, done: impl Fn() -> bool) {
        let reached = self.turn_until(done);
        let (refused, restless) = {
            let state = self.state();
            (state.refused, state.restless)
        };
        assert_eq!(
            refused, None,
            "a step of a session of the world was refused"
        );
        assert!(!restless, "an open's turn never came to rest");
        assert!(reached, "STALL: {what} after {TURNS} turns");
    }

    /// Close `node`'s session, which the turns step no more.
    pub(crate) fn close(&self, node: &mut Node) -> ZResult {
        let key = node.key();
        self.state().stepped.retain(|&session| session != key);
        // SAFETY: a session of the world's, open or closed.
        unsafe { z_close(z_session_loan_mut(&mut *node.0), core::ptr::null()) }
    }

    /// Let go of `nodes`, in order, then of the program's reference to every transport: each
    /// transport goes, and its call's context with it, once the sessions over it are gone.
    pub(crate) fn end(&self, nodes: impl IntoIterator<Item = Node>) {
        for mut node in nodes {
            let key = node.key();
            self.state().stepped.retain(|&session| session != key);
            // SAFETY: the session the open wrote, let go of once, here.
            unsafe { z_session_drop(z_session_move(&mut *node.0)) };
        }
        let transports = core::mem::take(&mut self.state().transports);
        for owned in transports {
            let owned = owned as *mut zext_owned_transport_t;
            // SAFETY: the program's reference the world made, let go of once, then its place.
            unsafe {
                zext_transport_drop(zext_transport_move(owned));
                drop(Box::from_raw(owned));
            }
        }
    }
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
    if locator != LISTEN {
        return ZEXT_LINK_CLOSED;
    }
    let end = End {
        transport: side.transport,
        link,
    };
    match kind {
        ZEXT_LINK_STREAM_LISTEN => {
            side.world.state().listener = Some(end);
            ZEXT_LINK_OK
        }
        ZEXT_LINK_STREAM_DIAL => side.world.dial(end),
        _ => ZEXT_LINK_CLOSED,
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
    match side.world.carry(from, bytes) {
        Some(ZEXT_LINK_OK) => {
            // SAFETY: the session's out-parameter for the call.
            unsafe { *written = len };
            ZEXT_LINK_OK
        }
        Some(answer) => answer,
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
