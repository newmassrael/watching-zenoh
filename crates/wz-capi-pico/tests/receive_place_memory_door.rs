// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
#![cfg(all(
    feature = "app-transport-lend",
    feature = "memory-provider",
    feature = "link-tcp",
    feature = "peer",
    feature = "time-base",
    feature = "session-step",
    feature = "config-drive",
    feature = "multi-thread"
))]

//! A receive into a session's place that ends after the session, whose memory the program
//! provides (`zext_memory_provide`), was dropped: the commit gives that memory back, then calls the
//! transport's `drop`, and touches neither again. One test, in a process of its own, because the
//! memory provided for sessions is the process's.

use wz_test_panics as _;

#[path = "support/program_world.rs"]
mod world;

use std::alloc::Layout;
use std::ffi::{c_char, c_void};
use std::sync::Mutex;

use wz_capi_pico::app_transport::{
    zext_config_set_transport, zext_link_kind_t, zext_link_result_t, zext_link_t,
    zext_owned_transport_t, zext_transport_accepted, zext_transport_drop, zext_transport_loan,
    zext_transport_move, zext_transport_new, zext_transport_storage_t, zext_transport_t,
    ZEXT_LINK_OK, ZEXT_LINK_STREAM_LISTEN,
};
use wz_capi_pico::memory_provider::{zext_memory_provide, zext_memory_t, ZEXT_MEMORY_SESSION};
use wz_capi_pico::receive_place::{
    zext_receive_place_t, zext_transport_receive_commit, zext_transport_receive_lend,
};
use wz_capi_pico::result::ZEXT_ERR_LINK_UNKNOWN;
use wz_capi_pico::{
    z_config_default, z_config_loan_mut, z_owned_config_t, zp_config_insert, Z_CONFIG_LISTEN_KEY,
    Z_OK,
};

use world::World;

/// What the program writes over memory that is its own again: a word of it is no address, count
/// or function a library that still read there could go on with.
const TAKEN_BACK: u8 = 0xa5;

/// The program: the memory it gave and what was called of it, in order.
#[derive(Default)]
struct Program {
    listener: Mutex<zext_link_t>,
    /// The session's block and its bytes.
    block: Mutex<Option<(usize, usize)>>,
    /// Where the transport lies.
    storage: Mutex<usize>,
    calls: Mutex<Vec<&'static str>>,
}

unsafe fn program<'a>(context: *mut c_void) -> &'a Program {
    // SAFETY: the test's program, which stands for every call made of it.
    unsafe { &*context.cast::<Program>() }
}

/// Whether each of the `bytes` at `at` still holds what the program wrote as it took them back.
fn untouched(at: usize, bytes: usize) -> bool {
    // SAFETY: memory of the program's, which it never frees.
    let bytes = unsafe { std::slice::from_raw_parts(at as *const u8, bytes) };
    bytes.iter().all(|byte| *byte == TAKEN_BACK)
}

unsafe extern "C" fn reserve(bytes: usize, align: usize, context: *mut c_void) -> *mut c_void {
    // SAFETY: as `program`.
    let program = unsafe { program(context) };
    let layout = Layout::from_size_align(bytes, align).expect("a layout");
    // SAFETY: the library asks for no block of no bytes.
    let block = unsafe { std::alloc::alloc(layout) };
    *program.block.lock().unwrap() = Some((block as usize, bytes));
    block.cast()
}

unsafe extern "C" fn release(base: *mut c_void, bytes: usize, context: *mut c_void) {
    // SAFETY: as `program`; the block is the program's again.
    let program = unsafe {
        std::ptr::write_bytes(base.cast::<u8>(), TAKEN_BACK, bytes);
        program(context)
    };
    program.calls.lock().unwrap().push("release");
}

unsafe extern "C" fn on_open(
    context: *mut c_void,
    link: zext_link_t,
    kind: zext_link_kind_t,
    _locator: *const c_char,
) -> zext_link_result_t {
    assert_eq!(kind, ZEXT_LINK_STREAM_LISTEN);
    // SAFETY: as `program`.
    *unsafe { program(context) }.listener.lock().unwrap() = link;
    ZEXT_LINK_OK
}

unsafe extern "C" fn on_send(
    _context: *mut c_void,
    _link: zext_link_t,
    _data: *const u8,
    len: usize,
    written: *mut usize,
) -> zext_link_result_t {
    // SAFETY: the library's out-parameter.
    unsafe { *written = len };
    ZEXT_LINK_OK
}

unsafe extern "C" fn on_close(_context: *mut c_void, _link: zext_link_t) {}

unsafe extern "C" fn on_drop(context: *mut c_void) {
    // SAFETY: as `program`; the storage is the program's again from this call on.
    let program = unsafe { program(context) };
    let storage = *program.storage.lock().unwrap();
    // SAFETY: a storage the test leaked.
    unsafe {
        std::ptr::write_bytes(
            storage as *mut u8,
            TAKEN_BACK,
            size_of::<zext_transport_storage_t>(),
        );
    }
    program.calls.lock().unwrap().push("drop");
}

/// A session of the program's memory is closed and dropped, and the program's own reference to
/// the transport let go of, with a receive still out: neither the memory nor the transport is
/// given back before the commit, and the commit gives back both, the memory first, each once. It
/// answers what a commit after any close does, and what the program wrote over both as it took them
/// back stands: nothing was written there after. Turned red by a session that takes its memory
/// from under a loan, a commit that lets the transport go before the memory, a second call of
/// either, and a commit that goes on with what lies in either once it is the program's.
#[test]
fn the_last_commit_gives_back_the_sessions_memory_and_then_the_transport() {
    let world = World::new();
    for (received, answer) in [(0, Z_OK), (4, ZEXT_ERR_LINK_UNKNOWN)] {
        let program: &'static Program = Box::leak(Box::default());
        let context = std::ptr::from_ref(program).cast_mut().cast::<c_void>();
        let memory = zext_memory_t {
            struct_size: size_of::<zext_memory_t>(),
            base: std::ptr::null_mut(),
            len: 0,
            reserve: Some(reserve),
            release: Some(release),
            context,
        };
        let calls = zext_transport_t {
            struct_size: size_of::<zext_transport_t>(),
            context,
            open: Some(on_open),
            send: Some(on_send),
            close: Some(on_close),
            drained: None,
            drop: Some(on_drop),
            datagram_facts: 0,
            reserved: 0,
        };
        let storage: *mut zext_transport_storage_t =
            Box::into_raw(Box::new(zext_transport_storage_t::new()));
        *program.storage.lock().unwrap() = storage as usize;

        // SAFETY: each slot is this test's and each call is made with live ones.
        let (mut place, node) = unsafe {
            assert_eq!(zext_memory_provide(ZEXT_MEMORY_SESSION, &memory), Z_OK);
            let mut transport: zext_owned_transport_t = std::mem::zeroed();
            assert_eq!(zext_transport_new(&mut transport, storage, &calls), Z_OK);
            let mut config: z_owned_config_t = std::mem::zeroed();
            assert_eq!(z_config_default(&mut config), Z_OK);
            let loaned = z_config_loan_mut(&mut config);
            let locator = c"tcp/192.0.2.1:7447";
            assert_eq!(
                zp_config_insert(loaned, Z_CONFIG_LISTEN_KEY, locator.as_ptr()),
                Z_OK
            );
            assert_eq!(
                zext_config_set_transport(loaned, zext_transport_loan(&transport)),
                Z_OK
            );
            let node = world.open(&mut config).expect("a session that listens");
            let listener = *program.listener.lock().unwrap();
            let mut link: zext_link_t = 0;
            assert_eq!(
                zext_transport_accepted(
                    zext_transport_loan(&transport),
                    listener,
                    c"tcp/192.0.2.2:41000".as_ptr(),
                    &mut link,
                ),
                Z_OK
            );
            let mut place: zext_receive_place_t = std::mem::zeroed();
            place.struct_size = size_of::<zext_receive_place_t>();
            assert_eq!(
                zext_transport_receive_lend(zext_transport_loan(&transport), link, &mut place),
                Z_OK
            );
            zext_transport_drop(zext_transport_move(&mut transport));
            (place, node)
        };
        let (block, bytes) = program.block.lock().unwrap().expect("the session's memory");
        assert!(
            (block..block + bytes).contains(&(place.data as usize)),
            "the place lies in the memory the program provided"
        );
        world.close(node);
        assert!(program.calls.lock().unwrap().is_empty(), "the loan is out");
        // SAFETY: the place is lent for its length until the commit.
        let code = unsafe {
            std::ptr::write_bytes(place.data, 0xee, place.len);
            zext_transport_receive_commit(&mut place, received)
        };
        assert_eq!(code, answer);
        assert!(place.data.is_null() && place._transport.is_null());
        assert_eq!(*program.calls.lock().unwrap(), ["release", "drop"]);
        assert!(untouched(block, bytes), "the session's memory");
        assert!(
            untouched(storage as usize, size_of::<zext_transport_storage_t>()),
            "the transport's"
        );
        // SAFETY: no memory stated, no session open.
        let none = unsafe { zext_memory_provide(ZEXT_MEMORY_SESSION, std::ptr::null()) };
        assert_eq!(none, Z_OK, "no block is out");
    }
}
