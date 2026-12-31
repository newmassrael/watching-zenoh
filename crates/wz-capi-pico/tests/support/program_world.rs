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

use wz_capi_pico::drive_mode::{zext_config_set_drive, ZEXT_DRIVE_APPLICATION};
use wz_capi_pico::session_step::{zext_session_step, zext_session_step_report_t};
use wz_capi_pico::{
    z_close, z_config_loan_mut, z_config_move, z_internal_session_check, z_loaned_session_t,
    z_moved_config_t, z_open, z_open_options_t, z_owned_config_t, z_owned_session_t,
    z_session_drop, z_session_loan, z_session_loan_mut, z_session_move, ZResult, Z_OK,
};

#[path = "program_time.rs"]
pub(crate) mod program_time;
use program_time::ProgramTime;

/// The program's time a turn moves on: a step of a program's cycle.
pub(crate) const TURN_MS: u64 = 5;
/// The most turns a wait takes: 41 s of the program's time, past every deadline a session keeps.
pub(crate) const TURNS: usize = 8_192;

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

/// The program's time and the sessions the turns step.
pub(crate) struct World {
    time: ProgramTime,
    stepped: RefCell<Vec<usize>>,
}

impl World {
    /// A world whose time starts at one second and stands until a turn moves it.
    pub(crate) fn new() -> Self {
        Self {
            time: ProgramTime::new(),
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
        self.time.rule(config);
        // SAFETY: as the caller promises.
        unsafe {
            let loaned = z_config_loan_mut(config);
            assert_eq!(zext_config_set_drive(loaned, ZEXT_DRIVE_APPLICATION), Z_OK);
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

    /// The turns step `node`'s session no more, though it stands: a program that stopped, or whose one
    /// thread is in a callback, whose own calls go on.
    pub(crate) fn stands(&self, node: &Node) {
        let key = node.key();
        self.stepped.borrow_mut().retain(|&at| at != key);
    }

    /// The turns step `node`'s session again, which [`Self::stands`] had them leave out.
    pub(crate) fn goes_on(&self, node: &Node) {
        self.stepped.borrow_mut().push(node.key());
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
        self.time.advance_ms(ms);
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

    /// Step each session, the program's time standing, until none has anything due now
    /// (`next_due_ms`), as a program that steps a session again at once while its report says so
    /// does: what a session does over several steps is then done at one time. Past [`TURNS`] steps
    /// a session never rests.
    pub(crate) fn settle(&self) {
        let stepped = self.stepped.borrow().clone();
        for _ in 0..TURNS {
            let mut rests = true;
            for &session in &stepped {
                let mut report = zext_session_step_report_t::default();
                // SAFETY: a session of the world's, whose handle stands while it is stepped
                // (`Node`), and a report of this frame.
                let step = unsafe {
                    zext_session_step(
                        z_session_loan(session as *const z_owned_session_t),
                        0,
                        &mut report,
                    )
                };
                assert_eq!(step, Z_OK, "a step of a session of the world");
                rests &= report.next_due_ms > 0;
            }
            if rests {
                return;
            }
        }
        panic!("STALL: a session of the world has something due after {TURNS} steps");
    }

    /// [`Self::until`] with the world settled at each time it reaches ([`Self::settle`]): what the
    /// test measures is the time a session kept and not how many steps it took.
    pub(crate) fn until_settled(&self, what: &str, done: impl Fn() -> bool) {
        for _ in 0..TURNS {
            self.settle();
            if done() {
                return;
            }
            self.advance_ms(TURN_MS);
        }
        panic!("STALL: {what}, {TURNS} turns on");
    }

    /// The time base of the world, for a door that is handed one beside its config.
    pub(crate) fn time_base(&self) -> *const wz_capi_pico::time_base::zext_loaned_time_base_t {
        self.time.loan()
    }

    /// The program's time, in milliseconds.
    pub(crate) fn now_ms(&self) -> u64 {
        self.time.now_ms()
    }

    /// Turn the world for `ms` of the program's time.
    pub(crate) fn for_ms(&self, ms: u64) {
        for _ in 0..ms.div_ceil(TURN_MS) {
            self.turn();
        }
    }
}
