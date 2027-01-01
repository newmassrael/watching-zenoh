// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The simulated world (`crate::sim_world`) as a function written against the C ABI alone reaches
//! it: what a test of such a function opens its sessions and turns the world by, under the one
//! prefix `zext_internal_sim_world_*`, by symbol as a C program links it, with no Rust path to
//! it. Only a test build compiles it, and `scripts/lib/shipped_names.py` refuses the prefix in any
//! library a deployer receives. Every function unwinds (`C-unwind`), so an assertion in a callback
//! fails the test as one in a closure would.

use core::ffi::{c_char, c_void, CStr};
use core::mem::ManuallyDrop;
use std::sync::Arc;

use crate::result::ZResult;
use crate::sim_world::{Fault, Node, World};
use crate::time_base::zext_loaned_time_base_t;
use crate::{z_loaned_config_t, z_owned_session_t};

/// A world of streams, behind the pointer `zext_internal_sim_world_new` hands out.
pub struct zext_internal_sim_world_t(Arc<World>);

/// A statement of the next open, made with the caller's context.
struct Statement {
    configure: unsafe extern "C-unwind" fn(*mut c_void, *mut z_loaned_config_t),
    context: *mut c_void,
}

// SAFETY: a statement is called during the next open, which the caller's own thread makes, so its
// context is read on the thread that lent it.
unsafe impl Send for Statement {}

/// The world behind `world`.
///
/// # Safety
/// `world` is a pointer `zext_internal_sim_world_new` handed out, not yet dropped.
unsafe fn world_of<'a>(world: *const zext_internal_sim_world_t) -> &'a Arc<World> {
    // SAFETY: as the caller promises.
    unsafe { &(*world).0 }
}

/// A world of streams, let go of by `zext_internal_sim_world_drop`.
#[no_mangle]
pub extern "C-unwind" fn zext_internal_sim_world_new() -> *mut zext_internal_sim_world_t {
    Box::into_raw(Box::new(zext_internal_sim_world_t(World::new())))
}

/// A world of streams as `zext_internal_sim_world_new` hands one out, whose time moves on by
/// `step_ms` at each read the calling thread makes of it, so a call that waits on that thread for
/// room no turn brings ends its wait.
#[no_mangle]
pub extern "C-unwind" fn zext_internal_sim_world_moving(
    step_ms: u64,
) -> *mut zext_internal_sim_world_t {
    Box::into_raw(Box::new(zext_internal_sim_world_t(World::moving(step_ms))))
}

/// Let go of the caller's hold of `world`, which `zext_internal_sim_world_end` has ended.
///
/// # Safety
/// `world` is a pointer `zext_internal_sim_world_new` handed out, dropped once.
#[no_mangle]
pub unsafe extern "C-unwind" fn zext_internal_sim_world_drop(
    world: *mut zext_internal_sim_world_t,
) {
    // SAFETY: as the caller promises.
    drop(unsafe { Box::from_raw(world) });
}

/// The world's time base, lent while the world stands.
///
/// # Safety
/// `world` is a live world of this surface.
#[no_mangle]
pub unsafe extern "C-unwind" fn zext_internal_sim_world_time_base(
    world: *const zext_internal_sim_world_t,
) -> *const zext_loaned_time_base_t {
    // SAFETY: as the caller promises.
    unsafe { world_of(world) }.time_base()
}

/// Have `configure` state what the next open's config holds, called with `context` and the config
/// during that open.
///
/// # Safety
/// `world` is a live world of this surface; `context` is what `configure` reads, valid until the
/// next open returns.
#[no_mangle]
pub unsafe extern "C-unwind" fn zext_internal_sim_world_configure_next_open(
    world: *const zext_internal_sim_world_t,
    configure: unsafe extern "C-unwind" fn(*mut c_void, *mut z_loaned_config_t),
    context: *mut c_void,
) {
    let statement = Statement { configure, context };
    // SAFETY: as the caller promises.
    unsafe { world_of(world) }.configure_next_open(move |config| {
        let statement = statement;
        // SAFETY: the context the caller keeps valid until this open returns.
        unsafe { (statement.configure)(statement.context, config) }
    });
}

/// The listening session, which every dial of the world reaches, at a place that stands until
/// `zext_internal_sim_world_end` lets go of it.
///
/// # Safety
/// `world` is a live world of this surface.
#[no_mangle]
pub unsafe extern "C-unwind" fn zext_internal_sim_world_listening(
    world: *const zext_internal_sim_world_t,
) -> *mut z_owned_session_t {
    // SAFETY: as the caller promises.
    unsafe { world_of(world) }.listening().into_place()
}

/// [`zext_internal_sim_world_listening`]'s session, driven by the application: a put a link of its
/// has no room for waits for none.
///
/// # Safety
/// `world` is a live world of this surface.
#[no_mangle]
pub unsafe extern "C-unwind" fn zext_internal_sim_world_listening_driven(
    world: *const zext_internal_sim_world_t,
) -> *mut z_owned_session_t {
    // SAFETY: as the caller promises.
    unsafe { world_of(world) }.listening_driven().into_place()
}

/// A client session dialling the listening session, handed out as
/// `zext_internal_sim_world_listening` hands one out.
///
/// # Safety
/// `world` is a live world of this surface.
#[no_mangle]
pub unsafe extern "C-unwind" fn zext_internal_sim_world_dialling(
    world: *const zext_internal_sim_world_t,
) -> *mut z_owned_session_t {
    // SAFETY: as the caller promises.
    unsafe { world_of(world) }.dialling().into_place()
}

/// [`zext_internal_sim_world_dialling`]'s session, driven by the application: a put its link has
/// no room for waits for none, and its link comes up in the turns that follow its open.
///
/// # Safety
/// `world` is a live world of this surface.
#[no_mangle]
pub unsafe extern "C-unwind" fn zext_internal_sim_world_driven(
    world: *const zext_internal_sim_world_t,
) -> *mut z_owned_session_t {
    // SAFETY: as the caller promises.
    unsafe { world_of(world) }.driven().into_place()
}

/// Have the program take at most `most` bytes in one send of any link from here on, the link
/// writable again in the next turn.
///
/// # Safety
/// `world` is a live world of this surface.
#[no_mangle]
pub unsafe extern "C-unwind" fn zext_internal_sim_world_cap_sends(
    world: *const zext_internal_sim_world_t,
    most: usize,
) {
    // SAFETY: as the caller promises.
    unsafe { world_of(world) }.cap_sends(most);
}

/// Have the program take every send of every link whole again
/// (`zext_internal_sim_world_cap_sends`).
///
/// # Safety
/// `world` is a live world of this surface.
#[no_mangle]
pub unsafe extern "C-unwind" fn zext_internal_sim_world_take_sends_whole(
    world: *const zext_internal_sim_world_t,
) {
    // SAFETY: as the caller promises.
    unsafe { world_of(world) }.take_sends_whole();
}

/// How many sends `session` made that the program took bytes of.
///
/// # Safety
/// `world` is a live world of this surface; `session` is a session it handed out, not let go of.
#[cfg(all(feature = "query", feature = "queryable"))]
#[no_mangle]
pub unsafe extern "C-unwind" fn zext_internal_sim_world_sends_of(
    world: *const zext_internal_sim_world_t,
    session: *mut z_owned_session_t,
) -> usize {
    // SAFETY: the place the world handed out, which stays the caller's: not let go of here.
    let node = ManuallyDrop::new(unsafe { Node::from_place(session) });
    // SAFETY: as the caller promises.
    unsafe { world_of(world) }.sends_of(&node)
}

/// Have the program of `session`, which dialled its one stream, read nothing of it from here on: the
/// stream takes `takes` more sends of the far end's and every one after them would block, until
/// `zext_internal_sim_world_read_again`.
///
/// # Safety
/// `world` is a live world of this surface; `session` is a session it handed out, not let go of.
#[no_mangle]
pub unsafe extern "C-unwind" fn zext_internal_sim_world_stop_reading(
    world: *const zext_internal_sim_world_t,
    session: *mut z_owned_session_t,
    takes: usize,
) {
    // SAFETY: the place the world handed out, which stays the caller's: not let go of here.
    let node = ManuallyDrop::new(unsafe { Node::from_place(session) });
    // SAFETY: as the caller promises.
    unsafe { world_of(world) }.stop_reading(&node, takes);
}

/// Have every program read its streams again (`zext_internal_sim_world_stop_reading`).
///
/// # Safety
/// `world` is a live world of this surface.
#[no_mangle]
pub unsafe extern "C-unwind" fn zext_internal_sim_world_read_again(
    world: *const zext_internal_sim_world_t,
) {
    // SAFETY: as the caller promises.
    unsafe { world_of(world) }.read_again();
}

/// Have the program of `session`, which dialled its one stream, read it again, the others read by none
/// still.
///
/// # Safety
/// `world` is a live world of this surface; `session` is a session it handed out, not let go of.
#[cfg(feature = "replay-cache")]
#[no_mangle]
pub unsafe extern "C-unwind" fn zext_internal_sim_world_reads_again(
    world: *const zext_internal_sim_world_t,
    session: *mut z_owned_session_t,
) {
    // SAFETY: the place the world handed out, which stays the caller's: not let go of here.
    let node = ManuallyDrop::new(unsafe { Node::from_place(session) });
    // SAFETY: as the caller promises.
    unsafe { world_of(world) }.reads_again(&node);
}

/// Lose the batch the world is handed after `before` more of them, neither end told.
///
/// # Safety
/// `world` is a live world of this surface.
#[no_mangle]
pub unsafe extern "C-unwind" fn zext_internal_sim_world_lose_batch(
    world: *const zext_internal_sim_world_t,
    before: usize,
) {
    // SAFETY: as the caller promises.
    unsafe { world_of(world) }.lose_batch(before);
}

/// Reset the one stream `session` holds.
///
/// # Safety
/// `world` is a live world of this surface; `session` is a session it handed out, not let go of.
#[no_mangle]
pub unsafe extern "C-unwind" fn zext_internal_sim_world_reset(
    world: *const zext_internal_sim_world_t,
    session: *mut z_owned_session_t,
) {
    // SAFETY: the place the world handed out, which stays the caller's: not let go of here.
    let node = ManuallyDrop::new(unsafe { Node::from_place(session) });
    // SAFETY: as the caller promises.
    unsafe { world_of(world) }.fault(&node, Fault::Reset);
}

/// Turn the world once, its time standing still.
///
/// # Safety
/// `world` is a live world of this surface.
#[no_mangle]
pub unsafe extern "C-unwind" fn zext_internal_sim_world_turn(
    world: *const zext_internal_sim_world_t,
) {
    // SAFETY: as the caller promises.
    unsafe { world_of(world) }.turn();
}

/// Turn the world until it rests, failing the test past the world's turns.
///
/// # Safety
/// `world` is a live world of this surface.
#[no_mangle]
pub unsafe extern "C-unwind" fn zext_internal_sim_world_turns_to_rest(
    world: *const zext_internal_sim_world_t,
) {
    // SAFETY: as the caller promises.
    unsafe { world_of(world) }.turns_to_rest();
}

/// Move the world's time on by `ms`.
///
/// # Safety
/// `world` is a live world of this surface.
#[no_mangle]
pub unsafe extern "C-unwind" fn zext_internal_sim_world_advance_ms(
    world: *const zext_internal_sim_world_t,
    ms: u64,
) {
    // SAFETY: as the caller promises.
    unsafe { world_of(world) }.advance_ms(ms);
}

/// The world's time, in milliseconds.
///
/// # Safety
/// `world` is a live world of this surface.
#[no_mangle]
pub unsafe extern "C-unwind" fn zext_internal_sim_world_now_ms(
    world: *const zext_internal_sim_world_t,
) -> u64 {
    // SAFETY: as the caller promises.
    unsafe { world_of(world) }.now_ms()
}

/// Turn the world until `done(context)` holds or its turns are over: whether it holds.
///
/// # Safety
/// `world` is a live world of this surface; `context` is what `done` reads.
#[no_mangle]
pub unsafe extern "C-unwind" fn zext_internal_sim_world_turn_until(
    world: *const zext_internal_sim_world_t,
    done: unsafe extern "C-unwind" fn(*mut c_void) -> bool,
    context: *mut c_void,
) -> bool {
    // SAFETY: as the caller promises, and the context it lends `done` for the call.
    unsafe { world_of(world) }.turn_until(|| unsafe { done(context) })
}

/// Turn the world until `done(context)` holds, failing the test past the world's turns, or on a
/// step refused, with `what` saying what was waited for.
///
/// # Safety
/// `world` is a live world of this surface; `what` is a C string; `context` is what `done`
/// reads.
#[no_mangle]
pub unsafe extern "C-unwind" fn zext_internal_sim_world_turns_until(
    world: *const zext_internal_sim_world_t,
    what: *const c_char,
    done: unsafe extern "C-unwind" fn(*mut c_void) -> bool,
    context: *mut c_void,
) {
    // SAFETY: as the caller promises.
    let (world, what) = unsafe { (world_of(world), CStr::from_ptr(what).to_string_lossy()) };
    // SAFETY: the context the caller lends `done` for the call.
    world.turns_until(&what, || unsafe { done(context) });
}

/// Close `session`, which the turns step no more; its place stands until the end.
///
/// # Safety
/// `world` is a live world of this surface; `session` is a session it handed out, not let go of.
#[no_mangle]
pub unsafe extern "C-unwind" fn zext_internal_sim_world_close(
    world: *const zext_internal_sim_world_t,
    session: *mut z_owned_session_t,
) -> ZResult {
    crate::ffi::guarded(|| {
        // SAFETY: the place the world handed out, which stays the caller's: not let go of here.
        let mut node = ManuallyDrop::new(unsafe { Node::from_place(session) });
        // SAFETY: as the caller promises.
        unsafe { world_of(world) }.close(&mut node)
    })
}

/// Let go of `session`, which the turns step no more, while the world goes on.
///
/// # Safety
/// `world` is a live world of this surface; `session` is a session it handed out, let go of once.
#[no_mangle]
pub unsafe extern "C-unwind" fn zext_internal_sim_world_let_go(
    world: *const zext_internal_sim_world_t,
    session: *mut z_owned_session_t,
) {
    // SAFETY: the place is one the world handed out, let go of once, here.
    let node = unsafe { Node::from_place(session) };
    // SAFETY: as the caller promises.
    unsafe { world_of(world) }.let_go(node);
}

/// Let go of `count` sessions at `sessions`, in order, then of the world's transports and time
/// base, as `World::end` does.
///
/// # Safety
/// `world` is a live world of this surface; `sessions` is readable for `count` sessions it
/// handed out, each let go of once.
#[no_mangle]
pub unsafe extern "C-unwind" fn zext_internal_sim_world_end(
    world: *const zext_internal_sim_world_t,
    sessions: *const *mut z_owned_session_t,
    count: usize,
) {
    let sessions = if count == 0 {
        &[][..]
    } else {
        // SAFETY: as the caller promises.
        unsafe { core::slice::from_raw_parts(sessions, count) }
    };
    // SAFETY: as the caller promises.
    let world = unsafe { world_of(world) };
    // SAFETY: each place is one the world handed out, let go of once, here.
    world.end(
        sessions
            .iter()
            .map(|&session| unsafe { Node::from_place(session) }),
    );
}
