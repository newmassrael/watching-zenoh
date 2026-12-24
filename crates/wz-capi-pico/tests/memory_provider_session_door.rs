// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
#![cfg(all(
    feature = "memory-provider",
    feature = "app-transport",
    feature = "link-tcp",
    feature = "time-base",
    feature = "session-step",
    feature = "config-drive",
    feature = "multi-thread"
))]

//! The memory a program provides for its sessions (`zext_memory_provide`), reached through the
//! exported `z_*` and `zext_*` symbols as a C program would reach them.
//!
//! One test, in a process of its own, because the area is the process's. Each session listens in
//! the simulated world (`world`) over streams of the program's transport (`streams`), at a
//! locator of its own: the memory is the subject, and no socket of the host is opened.

#[path = "support/program_streams.rs"]
mod streams;
#[path = "support/program_world.rs"]
mod world;

use std::alloc::Layout;
use std::ffi::{c_void, CStr};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

use wz_capi_pico::memory_provider::{
    zext_memory_provide, zext_memory_t, ZEXT_MEMORY_ALIGN, ZEXT_MEMORY_SESSION,
};
use wz_capi_pico::result::{Z_EINVAL, Z_ERR_SYSTEM_OUT_OF_MEMORY};
use wz_capi_pico::{
    z_config_default, z_owned_config_t, ZResult, Z_CONFIG_CONNECT_KEY, Z_CONFIG_LISTEN_KEY,
    Z_CONFIG_MODE_KEY, Z_CONFIG_SESSION_ZID_KEY, Z_OK,
};

use streams::Streams;
use world::{Node, World};

/// Held by each test of this process while it provides the area's memory and opens sessions in it.
static AREA: Mutex<()> = Mutex::new(());

/// The blocks a program's functions gave and took back, and the last one's layout.
#[derive(Default)]
struct Given {
    asked: AtomicUsize,
    out: AtomicUsize,
    bytes: AtomicUsize,
    align: AtomicUsize,
}

impl Given {
    fn layout(&self, bytes: usize) -> Layout {
        Layout::from_size_align(bytes, self.align.load(Ordering::SeqCst)).expect("a layout")
    }
}

unsafe extern "C" fn reserve(bytes: usize, align: usize, context: *mut c_void) -> *mut c_void {
    // SAFETY: the context is the test's, live for its process.
    let given = unsafe { &*context.cast::<Given>() };
    given.asked.fetch_add(1, Ordering::SeqCst);
    given.out.fetch_add(1, Ordering::SeqCst);
    given.bytes.store(bytes, Ordering::SeqCst);
    given.align.store(align, Ordering::SeqCst);
    // SAFETY: the library asks for no block of no bytes.
    unsafe { std::alloc::alloc(given.layout(bytes)) }.cast()
}

unsafe extern "C" fn release(base: *mut c_void, bytes: usize, context: *mut c_void) {
    // SAFETY: as `reserve`'s.
    let given = unsafe { &*context.cast::<Given>() };
    given.out.fetch_sub(1, Ordering::SeqCst);
    // SAFETY: `reserve` allocated it with this layout: every session asks its block on one
    // alignment.
    unsafe { std::alloc::dealloc(base.cast(), given.layout(bytes)) };
}

const NOTHING: zext_memory_t = zext_memory_t {
    struct_size: std::mem::size_of::<zext_memory_t>(),
    base: std::ptr::null_mut(),
    len: 0,
    reserve: None,
    release: None,
    context: std::ptr::null_mut(),
};

fn provide(memory: Option<&zext_memory_t>) -> ZResult {
    let memory = memory.map_or(std::ptr::null(), std::ptr::from_ref);
    // SAFETY: the struct is null or live, and the memory it states is leaked.
    unsafe { zext_memory_provide(ZEXT_MEMORY_SESSION, memory) }
}

/// A region of `bytes` bytes on `align`, leaked so that it outlives any session laid in it.
fn region(bytes: usize, align: usize) -> zext_memory_t {
    let layout = Layout::from_size_align(bytes, align.max(ZEXT_MEMORY_ALIGN)).expect("a layout");
    zext_memory_t {
        // SAFETY: the test asks for no region of no bytes.
        base: unsafe { std::alloc::alloc(layout) }.cast(),
        len: bytes,
        ..NOTHING
    }
}

/// Open a session of `world` listening on `endpoint` of `streams`: the session, or the code
/// `z_open` answered.
fn open(world: &World, streams: &Arc<Streams>, endpoint: &CStr) -> Result<Node, ZResult> {
    open_of(world, streams, &[(Z_CONFIG_LISTEN_KEY, endpoint)])
}

/// [`open`] of the config that states `entries`.
fn open_of(
    world: &World,
    streams: &Arc<Streams>,
    entries: &[(u8, &CStr)],
) -> Result<Node, ZResult> {
    // SAFETY: the config is made by its own door and taken by the open.
    unsafe {
        let mut cfg: z_owned_config_t = std::mem::zeroed();
        assert_eq!(z_config_default(&mut cfg), Z_OK);
        streams.carry(&mut cfg);
        streams.open_with(world, &mut cfg, entries)
    }
}

/// The program's functions over `given`.
fn functions(given: &'static Given) -> zext_memory_t {
    zext_memory_t {
        reserve: Some(reserve),
        release: Some(release),
        context: std::ptr::from_ref(given).cast_mut().cast(),
        ..NOTHING
    }
}

/// The code an open that was to be refused answered.
fn refusal(opened: Result<Node, ZResult>) -> ZResult {
    match opened {
        Ok(_) => panic!("the open was to be refused"),
        Err(code) => code,
    }
}

/// Each session lies in a block of its own of the memory its program provides, given back when
/// the session is dropped, and nothing is provided while one is open; a region holds one session.
/// Turned red by a session opened in the library's own memory beside a provided one, or by a
/// region that lays a second session over the first.
#[test]
fn a_session_lies_in_the_memory_a_program_provides() {
    let _area = AREA.lock().unwrap_or_else(PoisonError::into_inner);
    let world = World::new();
    let streams = Streams::new();
    let (one, other) = (Streams::at(7447), Streams::at(7448));
    let given: &'static Given = Box::leak(Box::default());
    let asked = functions(given);

    assert_eq!(provide(Some(&asked)), Z_OK);
    let first = open(&world, &streams, &one).expect("the program has the memory");
    assert_eq!(given.out.load(Ordering::SeqCst), 1);
    assert_eq!(given.asked.load(Ordering::SeqCst), 1, "asked once");
    let second = open(&world, &streams, &other).expect("and for another session");
    assert_eq!(given.out.load(Ordering::SeqCst), 2, "a block each");
    assert_eq!(provide(None), Z_EINVAL, "two sessions are open");
    world.close(first);
    assert_eq!(given.out.load(Ordering::SeqCst), 1, "given back");
    assert_eq!(provide(None), Z_EINVAL, "one session is open");
    world.close(second);
    assert_eq!(given.out.load(Ordering::SeqCst), 0);

    let bytes = given.bytes.load(Ordering::SeqCst);
    let align = given.align.load(Ordering::SeqCst);
    let short = region(bytes - 1, align);
    assert_eq!(provide(Some(&short)), Z_OK);
    let code = refusal(open(&world, &streams, &other));
    assert_eq!(code, Z_ERR_SYSTEM_OUT_OF_MEMORY, "a byte short");
    let whole = region(bytes, align);
    assert_eq!(provide(Some(&whole)), Z_OK, "no session is open");
    let session = open(&world, &streams, &other).expect("the region holds one");
    let code = refusal(open(&world, &streams, &one));
    assert_eq!(code, Z_ERR_SYSTEM_OUT_OF_MEMORY, "and one alone");
    world.close(session);
    let session = open(&world, &streams, &other).expect("the region holds one again");
    world.close(session);

    assert_eq!(provide(None), Z_OK);
    let session = open(&world, &streams, &one).expect("in the library's own memory");
    assert_eq!(provide(Some(&asked)), Z_EINVAL, "which is held too");
    world.close(session);
    assert_eq!(given.out.load(Ordering::SeqCst), 0);
}

/// An open refused at any step answers the same code in the library's own memory, where it takes the
/// session's block before it reads the config, as in a program's, which it asks once the config is
/// read, and leaves no block out in either: the next provide is taken. The steps are the config's
/// reading (a mode, a zid and a locator that are none), what its drive refuses (a config that names
/// no link), the bind (a locator another session listens on) and the dial (a locator nobody listens
/// on). Turned red by a refusal that keeps the block taken ahead, or whose code moves with it.
#[test]
fn a_refused_open_answers_the_same_code_and_leaves_no_block_out_in_either_memory() {
    let _area = AREA.lock().unwrap_or_else(PoisonError::into_inner);
    let given: &'static Given = Box::leak(Box::default());
    let program = functions(given);
    let (held, free) = (Streams::at(7447), Streams::at(7448));
    let refused: [&[(u8, &CStr)]; 6] = [
        &[
            (Z_CONFIG_MODE_KEY, c"neither"),
            (Z_CONFIG_LISTEN_KEY, &free),
        ],
        &[
            (Z_CONFIG_SESSION_ZID_KEY, c"no zid"),
            (Z_CONFIG_LISTEN_KEY, &free),
        ],
        &[(Z_CONFIG_CONNECT_KEY, c"no locator")],
        &[(Z_CONFIG_MODE_KEY, c"client")],
        &[(Z_CONFIG_MODE_KEY, c"peer"), (Z_CONFIG_LISTEN_KEY, &held)],
        &[
            (Z_CONFIG_MODE_KEY, c"client"),
            (Z_CONFIG_CONNECT_KEY, &free),
        ],
    ];
    for entries in refused {
        let [in_a_program, in_its_own] = [Some(&program), None].map(|memory| {
            let world = World::new();
            let streams = Streams::new();
            assert_eq!(provide(memory), Z_OK, "{entries:?}: a block was left out");
            let listening = open(&world, &streams, &held).expect("the locator is free");
            let code = refusal(open_of(&world, &streams, entries));
            world.close(listening);
            code
        });
        assert_eq!(in_a_program, in_its_own, "{entries:?}");
        assert_eq!(given.out.load(Ordering::SeqCst), 0, "{entries:?}");
    }
    assert_eq!(provide(None), Z_OK);
}
