// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The simulated world of the files that play a program: sessions the program drives
//! (`zext_config_set_drive`) on a time of its own (`zext_time_base_*`), each stepped from the
//! test's thread (`zext_session_step`) in turns, the time moved on by the turns alone.
//!
//! These are the doors a program with a clock and a scheduler of its own opens its sessions
//! through, so nothing of the subject is replaced: the links are the program's transport the file
//! supplies, the deadlines the session's own on the program's time, and no thread but the test's
//! runs a session. A wait is a count of turns, never the wall clock, so a run that never brings
//! its outcome about fails at the same turn on every host.
#![allow(dead_code)]

use std::cell::RefCell;
use std::ffi::c_void;
use std::sync::atomic::{AtomicU64, Ordering};

use wz_capi_pico::drive_mode::{zext_config_set_drive, ZEXT_DRIVE_APPLICATION};
use wz_capi_pico::session_step::{zext_session_step, zext_session_step_report_t};
use wz_capi_pico::time_base::{
    zext_config_set_time_base, zext_owned_time_base_t, zext_time_base_advanced,
    zext_time_base_drop, zext_time_base_loan, zext_time_base_move, zext_time_base_new,
    zext_time_base_t,
};
use wz_capi_pico::{
    z_close, z_config_loan_mut, z_config_move, z_internal_session_check, z_loaned_session_t,
    z_moved_config_t, z_open, z_open_options_t, z_owned_config_t, z_owned_session_t,
    z_session_drop, z_session_loan, z_session_loan_mut, z_session_move, ZResult, Z_OK,
};

/// The program's time a turn moves on: a step of a program's cycle.
pub(crate) const TURN_MS: u64 = 5;
/// The most turns a wait takes: 41 s of the program's time, past every deadline a session keeps.
pub(crate) const TURNS: usize = 8_192;

/// The program's time in nanoseconds, which the time base reads.
unsafe extern "C" fn now_ns(context: *mut c_void) -> u64 {
    // SAFETY: the world's time, leaked so it outlives every session that read it.
    unsafe { &*context.cast_const().cast::<AtomicU64>() }.load(Ordering::SeqCst)
}

/// A session of the world, its handle at a place that stays while the world steps it, however
/// the test moves the `Node`.
pub(crate) struct Node(Box<z_owned_session_t>);

impl Node {
    fn key(&self) -> usize {
        core::ptr::from_ref(&*self.0) as usize
    }
}

impl core::ops::Deref for Node {
    type Target = z_owned_session_t;

    fn deref(&self) -> &z_owned_session_t {
        &self.0
    }
}

/// For the doors that take the session mutably, such as `zp_start_admin_space`; the handle stays
/// at its place.
impl core::ops::DerefMut for Node {
    fn deref_mut(&mut self) -> &mut z_owned_session_t {
        &mut self.0
    }
}

/// The program's time, its time base and the sessions the turns step.
pub(crate) struct World {
    now: &'static AtomicU64,
    time_base: zext_owned_time_base_t,
    stepped: RefCell<Vec<usize>>,
}

impl World {
    /// A world whose time starts at one second and stands until a turn moves it.
    pub(crate) fn new() -> Self {
        let now: &'static AtomicU64 = Box::leak(Box::new(AtomicU64::new(1_000_000_000)));
        // SAFETY: a zeroed owned time base is the gravestone, which the door overwrites.
        let mut time_base: zext_owned_time_base_t = unsafe { core::mem::zeroed() };
        let calls = zext_time_base_t {
            struct_size: core::mem::size_of::<zext_time_base_t>(),
            context: core::ptr::from_ref(now).cast_mut().cast(),
            now_ns: Some(now_ns),
            drop: None,
        };
        // SAFETY: a place of this frame, and the calls, which the time base copies.
        assert_eq!(
            unsafe {
                zext_time_base_new(
                    &mut time_base,
                    Box::leak(Box::new(
                        wz_capi_pico::time_base::zext_time_base_storage_t::new(),
                    )),
                    &calls,
                )
            },
            Z_OK
        );
        Self {
            now,
            time_base,
            stepped: RefCell::new(Vec::new()),
        }
    }

    /// Open a session from `config`, driven by the program on the world's time, and step it in
    /// the turns from here on; what `z_open` answered when it refused.
    ///
    /// # Safety
    /// `config` is an owned config, which the open consumes.
    pub(crate) unsafe fn open(&self, config: &mut z_owned_config_t) -> Result<Node, ZResult> {
        // SAFETY: as the caller promises.
        unsafe { self.open_with_options(config, core::ptr::null()) }
    }

    /// [`Self::open`] with the open's `options`, as a program that sets one opens.
    ///
    /// # Safety
    /// `config` is an owned config, which the open consumes; `options` is null or options
    /// valid for the call.
    pub(crate) unsafe fn open_with_options(
        &self,
        config: &mut z_owned_config_t,
        options: *const z_open_options_t,
    ) -> Result<Node, ZResult> {
        // SAFETY: as the caller promises.
        unsafe { self.open_through(config, |session, moved| z_open(session, moved, options)) }
    }

    /// [`Self::open`] through `open`, a door that opens a session as `z_open` does, called with
    /// the session's place and the config moved, such as an open that hands the session its
    /// declarations.
    ///
    /// # Safety
    /// `config` is an owned config, which the open consumes; `open` is safe to call with the
    /// place of an owned session and a moved config.
    pub(crate) unsafe fn open_through(
        &self,
        config: &mut z_owned_config_t,
        open: impl FnOnce(*mut z_owned_session_t, *mut z_moved_config_t) -> ZResult,
    ) -> Result<Node, ZResult> {
        // SAFETY: as the caller promises; the time base is the world's own, live.
        unsafe {
            let loaned = z_config_loan_mut(config);
            assert_eq!(zext_config_set_drive(loaned, ZEXT_DRIVE_APPLICATION), Z_OK);
            assert_eq!(
                zext_config_set_time_base(loaned, zext_time_base_loan(&self.time_base)),
                Z_OK
            );
            let mut node = Node(Box::new(core::mem::zeroed()));
            match open(&mut *node.0, z_config_move(config)) {
                Z_OK => {
                    self.stepped.borrow_mut().push(node.key());
                    Ok(node)
                }
                refused => {
                    assert!(
                        !z_internal_session_check(&*node.0),
                        "a refused open leaves its session null"
                    );
                    Err(refused)
                }
            }
        }
    }

    /// Close `node`'s session and let it go; the turns step it no more.
    pub(crate) fn close(&self, mut node: Node) {
        self.close_keeping(&mut node);
        Self::release(node);
    }

    /// Close `node`'s session and step it no more, keeping its handle for what a program asks
    /// of a closed session; [`Self::release`] lets it go. What `z_close` answered.
    pub(crate) fn close_keeping(&self, node: &mut Node) -> ZResult {
        // SAFETY: `z_close` closes a loaned session once.
        unsafe { self.close_through(node, |session| z_close(session, core::ptr::null())) }
    }

    /// [`Self::close_keeping`] through `close`, a door that closes a session as `z_close` does,
    /// such as a close that undoes the session's declarations first: what it answered.
    ///
    /// # Safety
    /// `close` is safe to call with the loan of a session of the world's, on its drive thread.
    pub(crate) unsafe fn close_through(
        &self,
        node: &mut Node,
        close: impl FnOnce(*mut z_loaned_session_t) -> ZResult,
    ) -> ZResult {
        let key = node.key();
        self.stepped.borrow_mut().retain(|&at| at != key);
        // SAFETY: as the caller promises; the loan is of the node's session, live.
        unsafe { close(z_session_loan_mut(&mut *node.0)) }
    }

    /// Let go of `node`, a session [`Self::close_keeping`] closed.
    pub(crate) fn release(mut node: Node) {
        // SAFETY: a session of the world's, closed, dropped once.
        unsafe { z_session_drop(z_session_move(&mut *node.0)) };
    }

    /// One turn: each session stepped once with nothing waited for, then the program's time moved
    /// on by [`TURN_MS`] and the time base told.
    pub(crate) fn turn(&self) {
        let stepped = self.stepped.borrow().clone();
        for session in stepped {
            // SAFETY: a session of the world's, whose handle stands while it is stepped (`Node`).
            let step = unsafe {
                zext_session_step(
                    z_session_loan(session as *const z_owned_session_t),
                    0,
                    core::ptr::null_mut(),
                )
            };
            assert_eq!(step, Z_OK, "a step of a session of the world");
        }
        self.advance_ms(TURN_MS);
    }

    /// How many links of `node`'s session are up, read off a step of its own, which waits for
    /// nothing and moves no time.
    pub(crate) fn faces_up(&self, node: &Node) -> u16 {
        let mut report = zext_session_step_report_t::default();
        // SAFETY: a session of the world's, on its drive thread, and a report of this frame.
        let step = unsafe { zext_session_step(z_session_loan(&**node), 0, &mut report) };
        assert_eq!(step, Z_OK, "a step of a session of the world");
        report.faces_up
    }

    /// Move the program's time on by `ms` and tell the time base, stepping nothing.
    pub(crate) fn advance_ms(&self, ms: u64) {
        self.now.fetch_add(ms * 1_000_000, Ordering::SeqCst);
        // SAFETY: the world's own time base, live.
        let told = unsafe { zext_time_base_advanced(zext_time_base_loan(&self.time_base)) };
        assert_eq!(told, Z_OK);
    }

    /// Turn the world until `done` holds; past [`TURNS`] turns the run stalled.
    pub(crate) fn until(&self, what: &str, done: impl Fn() -> bool) {
        for _ in 0..TURNS {
            if done() {
                return;
            }
            self.turn();
        }
        assert!(done(), "STALL: {what}, {TURNS} turns on");
    }

    /// Turn the world until `done` holds, doing `act` first and again each `every_ms` of the
    /// program's time, as a program that sends periodically until it is heard does; past
    /// [`TURNS`] turns the run stalled. The schedule is the turns', so two runs act alike.
    pub(crate) fn every_until(
        &self,
        what: &str,
        every_ms: u64,
        mut act: impl FnMut(),
        done: impl Fn() -> bool,
    ) {
        let period = usize::try_from(every_ms.div_ceil(TURN_MS).max(1)).unwrap_or(usize::MAX);
        for turn in 0..TURNS {
            if done() {
                return;
            }
            if turn % period == 0 {
                act();
            }
            self.turn();
        }
        assert!(done(), "STALL: {what}, {TURNS} turns on");
    }

    /// The program's time, in milliseconds.
    pub(crate) fn now_ms(&self) -> u64 {
        self.now.load(Ordering::SeqCst) / 1_000_000
    }

    /// Turn the world for `ms` of the program's time.
    pub(crate) fn for_ms(&self, ms: u64) {
        for _ in 0..ms.div_ceil(TURN_MS) {
            self.turn();
        }
    }
}

impl Drop for World {
    fn drop(&mut self) {
        // SAFETY: the world's reference to its time base, let go of once; a session still open
        // holds its own.
        unsafe { zext_time_base_drop(zext_time_base_move(&mut self.time_base)) };
    }
}
