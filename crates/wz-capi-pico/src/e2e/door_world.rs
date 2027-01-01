// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The simulated world as the doors' tests turn it: through its C surface
//! (`zext_internal_sim_world_*`), as the doors reach the core, with the names its Rust form has.

use alloc::boxed::Box;
use alloc::ffi::CString;
use alloc::sync::Arc;
use alloc::vec::Vec;
use core::ffi::{c_char, c_void};

use crate::door_reads::TimeBaseLoan;
use crate::result::ZResult;
use crate::{z_loaned_config_t, z_owned_session_t};

// Declared as a C program that links the test build declares them: a world is a pointer only.
extern "C-unwind" {
    fn zext_internal_sim_world_new() -> *mut c_void;
    fn zext_internal_sim_world_moving(step_ms: u64) -> *mut c_void;
    fn zext_internal_sim_world_drop(world: *mut c_void);
    fn zext_internal_sim_world_time_base(world: *const c_void) -> TimeBaseLoan;
    fn zext_internal_sim_world_configure_next_open(
        world: *const c_void,
        configure: unsafe extern "C-unwind" fn(*mut c_void, *mut z_loaned_config_t),
        context: *mut c_void,
    );
    fn zext_internal_sim_world_listening(world: *const c_void) -> *mut z_owned_session_t;
    fn zext_internal_sim_world_listening_driven(world: *const c_void) -> *mut z_owned_session_t;
    fn zext_internal_sim_world_dialling(world: *const c_void) -> *mut z_owned_session_t;
    fn zext_internal_sim_world_driven(world: *const c_void) -> *mut z_owned_session_t;
    fn zext_internal_sim_world_cap_sends(world: *const c_void, most: usize);
    fn zext_internal_sim_world_take_sends_whole(world: *const c_void);
    #[cfg(all(feature = "query", feature = "queryable"))]
    fn zext_internal_sim_world_sends_of(
        world: *const c_void,
        session: *mut z_owned_session_t,
    ) -> usize;
    fn zext_internal_sim_world_stop_reading(
        world: *const c_void,
        session: *mut z_owned_session_t,
        takes: usize,
    );
    fn zext_internal_sim_world_read_again(world: *const c_void);
    #[cfg(feature = "replay-cache")]
    fn zext_internal_sim_world_reads_again(world: *const c_void, session: *mut z_owned_session_t);
    fn zext_internal_sim_world_lose_batch(world: *const c_void, before: usize);
    fn zext_internal_sim_world_reset(world: *const c_void, session: *mut z_owned_session_t);
    fn zext_internal_sim_world_turn(world: *const c_void);
    fn zext_internal_sim_world_turns_to_rest(world: *const c_void);
    fn zext_internal_sim_world_turn_until(
        world: *const c_void,
        done: unsafe extern "C-unwind" fn(*mut c_void) -> bool,
        context: *mut c_void,
    ) -> bool;
    fn zext_internal_sim_world_turns_until(
        world: *const c_void,
        what: *const c_char,
        done: unsafe extern "C-unwind" fn(*mut c_void) -> bool,
        context: *mut c_void,
    );
    fn zext_internal_sim_world_advance_ms(world: *const c_void, ms: u64);
    fn zext_internal_sim_world_now_ms(world: *const c_void) -> u64;
    fn zext_internal_sim_world_close(
        world: *const c_void,
        session: *mut z_owned_session_t,
    ) -> ZResult;
    fn zext_internal_sim_world_let_go(world: *const c_void, session: *mut z_owned_session_t);
    fn zext_internal_sim_world_end(
        world: *const c_void,
        sessions: *const *mut z_owned_session_t,
        count: usize,
    );
}

/// A world of the C surface.
pub(crate) struct World(*mut c_void);

// SAFETY: the surface's world is one its own sessions' threads share, behind a count and a lock.
unsafe impl Send for World {}
// SAFETY: as above.
unsafe impl Sync for World {}

/// A session of a [`World`], at the place the surface keeps it until the world lets go of it
/// ([`World::let_go`], [`World::end`]).
pub(crate) struct Node(*mut z_owned_session_t);

impl Node {
    /// The session's handle, where it lies.
    pub(crate) fn place(&self) -> *const z_owned_session_t {
        self.0
    }
}

impl core::ops::Deref for Node {
    type Target = z_owned_session_t;

    fn deref(&self) -> &z_owned_session_t {
        // SAFETY: the place stands until the node is let go of, which takes it.
        unsafe { &*self.0 }
    }
}

/// Whether the closure `context` lends holds.
unsafe extern "C-unwind" fn holds<F: FnMut() -> bool>(context: *mut c_void) -> bool {
    (*context.cast::<F>())()
}

/// Run on `config` the statement `context` was given up as, once.
unsafe extern "C-unwind" fn states<F: FnOnce(*mut z_loaned_config_t)>(
    context: *mut c_void,
    config: *mut z_loaned_config_t,
) {
    Box::from_raw(context.cast::<F>())(config);
}

impl World {
    pub(crate) fn new() -> Arc<Self> {
        // SAFETY: a call of no argument, whose world `drop` lets go of.
        Arc::new(Self(unsafe { zext_internal_sim_world_new() }))
    }

    /// A world whose time moves on by `step_ms` at each read the calling thread makes of it.
    pub(crate) fn moving(step_ms: u64) -> Arc<Self> {
        // SAFETY: as [`Self::new`].
        Arc::new(Self(unsafe { zext_internal_sim_world_moving(step_ms) }))
    }

    /// The world's time base, lent while the world stands.
    pub(crate) fn time_base(&self) -> TimeBaseLoan {
        // SAFETY: a live world.
        unsafe { zext_internal_sim_world_time_base(self.0) }
    }

    /// Have the next session the world opens state what `configure` writes in its config.
    pub(crate) fn configure_next_open<F>(&self, configure: F)
    where
        F: FnOnce(*mut z_loaned_config_t) + Send + 'static,
    {
        let context = Box::into_raw(Box::new(configure)).cast();
        // SAFETY: a live world, and a statement given up to the one call the next open makes of it.
        unsafe { zext_internal_sim_world_configure_next_open(self.0, states::<F>, context) }
    }

    /// The listening session, which every dial of the world reaches.
    pub(crate) fn listening(&self) -> Node {
        // SAFETY: a live world.
        Node(unsafe { zext_internal_sim_world_listening(self.0) })
    }

    /// [`Self::listening`], driven by the application: a put a link of its has no room for waits for
    /// none.
    pub(crate) fn listening_driven(&self) -> Node {
        // SAFETY: a live world.
        Node(unsafe { zext_internal_sim_world_listening_driven(self.0) })
    }

    /// A client session dialling the listening one.
    pub(crate) fn dialling(&self) -> Node {
        // SAFETY: a live world.
        Node(unsafe { zext_internal_sim_world_dialling(self.0) })
    }

    /// [`Self::dialling`], driven by the application: a put its link has no room for waits for none.
    pub(crate) fn driven(&self) -> Node {
        // SAFETY: a live world.
        Node(unsafe { zext_internal_sim_world_driven(self.0) })
    }

    /// Have the links take at most `most` bytes a turn.
    pub(crate) fn cap_sends(&self, most: usize) {
        // SAFETY: a live world.
        unsafe { zext_internal_sim_world_cap_sends(self.0, most) }
    }

    /// Have the links take every send whole again ([`Self::cap_sends`]).
    pub(crate) fn take_sends_whole(&self) {
        // SAFETY: a live world.
        unsafe { zext_internal_sim_world_take_sends_whole(self.0) }
    }

    /// How many sends `node` made that its links took bytes of.
    #[cfg(all(feature = "query", feature = "queryable"))]
    pub(crate) fn sends_of(&self, node: &Node) -> usize {
        // SAFETY: a live world and a session of its.
        unsafe { zext_internal_sim_world_sends_of(self.0, node.0) }
    }

    /// Have the program of `node` read nothing of its link from here on, which takes `takes` more
    /// sends of the far end's.
    pub(crate) fn stop_reading(&self, node: &Node, takes: usize) {
        // SAFETY: a live world and a session of its.
        unsafe { zext_internal_sim_world_stop_reading(self.0, node.0, takes) }
    }

    /// Have every program read its links again.
    pub(crate) fn read_again(&self) {
        // SAFETY: a live world.
        unsafe { zext_internal_sim_world_read_again(self.0) }
    }

    /// Have the program of `node` read its link again, the others read by none still.
    #[cfg(feature = "replay-cache")]
    pub(crate) fn reads_again(&self, node: &Node) {
        // SAFETY: a live world and a session of its.
        unsafe { zext_internal_sim_world_reads_again(self.0, node.0) }
    }

    /// Lose the batch a link is handed after `before` more of them, neither end told.
    pub(crate) fn lose_batch(&self, before: usize) {
        // SAFETY: a live world.
        unsafe { zext_internal_sim_world_lose_batch(self.0, before) }
    }

    /// Reset the stream `node` holds.
    pub(crate) fn reset(&self, node: &Node) {
        // SAFETY: a live world and a session of its.
        unsafe { zext_internal_sim_world_reset(self.0, node.0) }
    }

    /// Turn the world once, its time standing still.
    pub(crate) fn turn(&self) {
        // SAFETY: a live world.
        unsafe { zext_internal_sim_world_turn(self.0) }
    }

    /// Turn the world until it rests, failing the test past the world's turns.
    pub(crate) fn turns_to_rest(&self) {
        // SAFETY: a live world.
        unsafe { zext_internal_sim_world_turns_to_rest(self.0) }
    }

    /// Turn the world until `done` holds or its turns are over: whether it holds.
    pub(crate) fn turn_until<F: FnMut() -> bool>(&self, mut done: F) -> bool {
        let context = core::ptr::from_mut(&mut done).cast();
        // SAFETY: a live world, and the closure lent for the call.
        unsafe { zext_internal_sim_world_turn_until(self.0, holds::<F>, context) }
    }

    /// Turn the world until `done` holds, failing the test as the world's turns do.
    pub(crate) fn turns_until<F: FnMut() -> bool>(&self, what: &str, mut done: F) {
        let what = CString::new(what).expect("no NUL in what is waited for");
        let context = core::ptr::from_mut(&mut done).cast();
        // SAFETY: a live world, a C string and the closure, lent for the call.
        unsafe { zext_internal_sim_world_turns_until(self.0, what.as_ptr(), holds::<F>, context) }
    }

    pub(crate) fn advance_ms(&self, ms: u64) {
        // SAFETY: a live world.
        unsafe { zext_internal_sim_world_advance_ms(self.0, ms) }
    }

    pub(crate) fn now_ms(&self) -> u64 {
        // SAFETY: a live world.
        unsafe { zext_internal_sim_world_now_ms(self.0) }
    }

    /// Close `node`'s session, which the turns step no more.
    pub(crate) fn close(&self, node: &Node) -> ZResult {
        // SAFETY: a live world and a session of its.
        unsafe { zext_internal_sim_world_close(self.0, node.0) }
    }

    /// Let go of `node`'s session while the world goes on.
    pub(crate) fn let_go(&self, node: Node) {
        // SAFETY: a live world and a session of its, let go of once, as the node is taken.
        unsafe { zext_internal_sim_world_let_go(self.0, node.0) }
    }

    /// Let go of `nodes`, in order, then of the world's transports and time base.
    pub(crate) fn end(&self, nodes: impl IntoIterator<Item = Node>) {
        let places: Vec<_> = nodes.into_iter().map(|node| node.0).collect();
        // SAFETY: a live world and sessions of its, each let go of once, as the nodes are taken.
        unsafe { zext_internal_sim_world_end(self.0, places.as_ptr(), places.len()) }
    }
}

impl Drop for World {
    fn drop(&mut self) {
        // SAFETY: the world `new` or `moving` made, let go of once.
        unsafe { zext_internal_sim_world_drop(self.0) }
    }
}
