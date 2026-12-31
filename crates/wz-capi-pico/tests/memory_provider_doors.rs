// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The memory a program provides for an area of the library (`zext_memory_provide`), reached
//! through the exported `z_*` and `zext_*` symbols as a C program would reach them.
//!
//! One test, in a process of its own, because the areas are the process's: the arms run in order,
//! each ending with the pools given up.

#![cfg(all(feature = "memory-provider", feature = "object-pool"))]

use wz_test_panics as _;

use std::ffi::c_void;
use std::sync::atomic::{AtomicUsize, Ordering};

use wz_capi_pico::memory_provider::{
    zext_memory_provide, zext_memory_t, ZEXT_MEMORY_ALIGN, ZEXT_MEMORY_OBJECT_POOLS,
};
use wz_capi_pico::object_pool::{
    zext_object_pool_counts_t, zext_object_pool_release, zext_object_pool_reserve,
    zext_object_pool_storage_size,
};
use wz_capi_pico::result::{Z_EINVAL, Z_ERR_SYSTEM_OUT_OF_MEMORY};
use wz_capi_pico::{
    z_config_default, z_config_drop, z_config_move, z_owned_config_t, ZResult, Z_OK,
};
use wz_session_core::caps;

/// A piece of memory on a block's alignment.
#[derive(Clone, Copy)]
#[repr(C, align(16))]
struct Block([u8; 16]);

const _: () = assert!(std::mem::align_of::<Block>() == ZEXT_MEMORY_ALIGN);

/// At least `bytes` bytes, leaked so that they outlive what lies in them.
fn memory(bytes: usize) -> *mut u8 {
    vec![Block([0; 16]); bytes.div_ceil(16)]
        .leak()
        .as_mut_ptr()
        .cast()
}

/// The blocks a program's functions gave and took back.
struct Given {
    out: AtomicUsize,
    bytes: AtomicUsize,
}

unsafe extern "C" fn reserve(bytes: usize, align: usize, context: *mut c_void) -> *mut c_void {
    assert!(align <= ZEXT_MEMORY_ALIGN);
    // SAFETY: the context is the test's, live for its process.
    let given = unsafe { &*context.cast::<Given>() };
    given.out.fetch_add(1, Ordering::SeqCst);
    given.bytes.store(bytes, Ordering::SeqCst);
    memory(bytes).cast()
}

unsafe extern "C" fn release(base: *mut c_void, bytes: usize, context: *mut c_void) {
    assert!(!base.is_null());
    // SAFETY: as `reserve`'s.
    let given = unsafe { &*context.cast::<Given>() };
    assert_eq!(bytes, given.bytes.load(Ordering::SeqCst), "the block whole");
    given.out.fetch_sub(1, Ordering::SeqCst);
}

const NOTHING: zext_memory_t = zext_memory_t {
    struct_size: std::mem::size_of::<zext_memory_t>(),
    base: std::ptr::null_mut(),
    len: 0,
    reserve: None,
    release: None,
    context: std::ptr::null_mut(),
};

fn functions(given: &'static Given) -> zext_memory_t {
    zext_memory_t {
        reserve: Some(reserve),
        release: Some(release),
        context: std::ptr::from_ref(given).cast_mut().cast(),
        ..NOTHING
    }
}

fn given() -> &'static Given {
    Box::leak(Box::new(Given {
        out: AtomicUsize::new(0),
        bytes: AtomicUsize::new(0),
    }))
}

fn region(bytes: usize) -> zext_memory_t {
    zext_memory_t {
        base: memory(bytes).cast(),
        len: bytes,
        ..NOTHING
    }
}

fn provide(area: u8, memory: Option<&zext_memory_t>) -> ZResult {
    let memory = memory.map_or(std::ptr::null(), std::ptr::from_ref);
    // SAFETY: the struct is null or live, and the memory it states is leaked.
    unsafe { zext_memory_provide(area, memory) }
}

/// A config made and dropped, its object the process's first where no pools are reserved: the code
/// that makes it answers.
fn an_object() -> ZResult {
    // SAFETY: the config is a live local, made and dropped through its own doors.
    unsafe {
        let mut config: z_owned_config_t = std::mem::zeroed();
        let made = z_config_default(&mut config);
        z_config_drop(z_config_move(&mut config));
        made
    }
}

/// The pools of the process, the build's and those of a program's counts, lie in the memory the
/// program provides for them, functions or a region, until they are given up, and nothing is
/// provided while they do. Turned red by pools reserved of the library's own memory beside a
/// provided one, or by a provide that takes a region from under them.
#[test]
fn the_pools_lie_in_the_memory_a_program_provides() {
    let pools = ZEXT_MEMORY_OBJECT_POOLS;
    let blocks = given();
    let asked = functions(blocks);
    assert_eq!(provide(pools, Some(&asked)), Z_OK);
    assert_eq!(blocks.out.load(Ordering::SeqCst), 0, "nothing reserved yet");
    assert_eq!(an_object(), Z_OK);
    assert_eq!(blocks.out.load(Ordering::SeqCst), 1, "the first object's");
    let bytes = blocks.bytes.load(Ordering::SeqCst);
    // The build's bytes at a host's default are more than a program is asked for: what it provides is
    // taken whole.
    assert!(
        caps::HELD_PAYLOAD_BYTES < 64 << 20 || bytes < caps::HELD_PAYLOAD_BYTES,
        "{bytes} B asked"
    );
    assert_eq!(an_object(), Z_OK);
    assert_eq!(blocks.out.load(Ordering::SeqCst), 1, "one block");
    assert_eq!(provide(pools, Some(&asked)), Z_EINVAL, "the pools are held");
    assert_eq!(provide(pools, None), Z_EINVAL, "the pools are held");
    assert_eq!(zext_object_pool_release(), Z_OK);
    assert_eq!(blocks.out.load(Ordering::SeqCst), 0, "given back");

    let short = region(bytes - 16);
    assert_eq!(provide(pools, Some(&short)), Z_OK);
    assert_eq!(an_object(), Z_ERR_SYSTEM_OUT_OF_MEMORY);
    let whole = region(bytes);
    assert_eq!(provide(pools, Some(&whole)), Z_OK, "no block is out");
    assert_eq!(an_object(), Z_OK, "in the region whole");
    assert_eq!(zext_object_pool_release(), Z_OK);

    let counts = zext_object_pool_counts_t {
        struct_size: std::mem::size_of::<zext_object_pool_counts_t>(),
        sessions: 1,
        configs: 1,
        ..Default::default()
    };
    let mut stated = 0;
    // SAFETY: both structs are live locals.
    unsafe {
        assert_eq!(zext_object_pool_storage_size(&counts, &mut stated), Z_OK);
        assert_eq!(provide(pools, Some(&asked)), Z_OK);
        assert_eq!(zext_object_pool_reserve(&counts), Z_OK);
        assert_eq!(blocks.out.load(Ordering::SeqCst), 1);
        let skipped = ZEXT_MEMORY_ALIGN - 1;
        assert_eq!(
            blocks.bytes.load(Ordering::SeqCst) + skipped,
            stated,
            "a block comes aligned, where a program's storage may start anywhere"
        );
        assert_eq!(zext_object_pool_reserve(&counts), Z_EINVAL, "held already");
        assert_eq!(blocks.out.load(Ordering::SeqCst), 1, "nothing more asked");
    }
    assert_eq!(zext_object_pool_release(), Z_OK);

    assert_eq!(provide(pools, None), Z_OK);
    assert_eq!(an_object(), Z_OK);
    assert_eq!(blocks.out.load(Ordering::SeqCst), 0, "the library's own");
    assert_eq!(provide(pools, Some(&asked)), Z_EINVAL, "which is held too");
    assert_eq!(zext_object_pool_release(), Z_OK);
}
