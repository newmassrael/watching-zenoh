// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
//
//! The build's region of the object pools read where it lies: the system's pages, mapped by the
//! first object a program makes and given back to the system when the program gives the pools up
//! with `zext_object_pool_release`, the one door that gives the region back. A checker of the heap
//! reads none of it (valgrind's memcheck reports the allocator's blocks and no mapping), so the
//! region is read from the process's own list of its mappings (`/proc/self/maps`), as the system
//! states it.
//!
//! The program is one of zenoh-pico's examples that publishes (`z_pub -n 1`), a peer here, as no
//! router is dialled, with the call it lacks at its end: a config, a session, a publisher and one
//! put, everything let go, then the pools given up. A process of its own, as the pools are the
//! process's: an object another test made would be taken from them. Linux only: the mappings are
//! read from `/proc`.

#![cfg(target_os = "linux")]

use wz_test_panics as _;

use std::ffi::CString;

use wz_capi_pico::object_pool::{
    zext_object_pool_class_t, zext_object_pool_get_class, zext_object_pool_release,
    ZEXT_OBJECT_POOL_CLASSES,
};
use wz_capi_pico::{
    z_bytes_copy_from_str, z_bytes_move, z_close, z_config_default, z_config_loan_mut,
    z_config_move, z_declare_publisher, z_open, z_owned_bytes_t, z_owned_config_t,
    z_owned_publisher_t, z_owned_session_t, z_publisher_loan, z_publisher_move, z_publisher_put,
    z_session_drop, z_session_loan, z_session_loan_mut, z_session_move, z_undeclare_publisher,
    z_view_keyexpr_from_str, z_view_keyexpr_loan, z_view_keyexpr_t, zp_config_insert,
    Z_CONFIG_LISTEN_KEY, Z_CONFIG_MODE_KEY, Z_OK,
};
use wz_host_test_support::free_port;

/// The ranges the process maps now, one `(start, end)` each, from `/proc/self/maps`.
fn mapped() -> Vec<(usize, usize)> {
    let maps = std::fs::read_to_string("/proc/self/maps").expect("the process's mappings");
    maps.lines()
        .filter_map(|line| {
            let (start, end) = line.split_whitespace().next()?.split_once('-')?;
            Some((
                usize::from_str_radix(start, 16).ok()?,
                usize::from_str_radix(end, 16).ok()?,
            ))
        })
        .collect()
}

/// The parts of the ranges of `after` that no range of `before` covers: what was mapped between
/// the two reads, each part a range of its own. A mapping the system joined to one beside it
/// counts by its own addresses alone.
fn added(before: &[(usize, usize)], after: &[(usize, usize)]) -> Vec<(usize, usize)> {
    let mut parts = Vec::new();
    for &(start, end) in after {
        let mut at = start;
        let mut covering: Vec<(usize, usize)> = before
            .iter()
            .copied()
            .filter(|&(s, e)| s < end && e > start)
            .collect();
        covering.sort_unstable();
        for (s, e) in covering {
            if s > at {
                parts.push((at, s.min(end)));
            }
            at = at.max(e);
        }
        if at < end {
            parts.push((at, end));
        }
    }
    parts
}

/// The bytes of `[start, end)` some range of `ranges` maps.
fn covered(ranges: &[(usize, usize)], (start, end): (usize, usize)) -> usize {
    ranges
        .iter()
        .map(|&(s, e)| e.min(end).saturating_sub(s.max(start)))
        .sum()
}

/// The bytes the slots of every pool a size class reports take, together.
fn pool_bytes() -> usize {
    (0..ZEXT_OBJECT_POOL_CLASSES)
        .map(|class| {
            let mut out = zext_object_pool_class_t::default();
            // SAFETY: `out` is a live struct.
            assert_eq!(unsafe { zext_object_pool_get_class(class, &mut out) }, Z_OK);
            out.bytes
        })
        .sum()
}

/// The region of the build's pools is mapped by the program's first object, stays mapped while
/// the program runs and after its session closed, and is given back to the system by
/// `zext_object_pool_release`: none of its bytes is mapped after. The CONTROL is the same reading
/// before the release, which finds the whole region mapped, so the reading sees the region where a
/// checker of the heap does not. Turned red by a release that keeps the region's pages
/// (`process_pool`'s `Origin::free` of the build's memory not given back to it), and by a region
/// taken from anywhere the first object does not map it.
#[test]
fn the_build_region_of_the_pools_is_unmapped_once_the_program_gives_the_pools_up() {
    // SAFETY: every owned value below is made and let go through the library's own doors, once.
    unsafe {
        assert_eq!(
            pool_bytes(),
            0,
            "CONTROL: nothing is reserved before the first object"
        );
        let before = mapped();
        let mut cfg: z_owned_config_t = std::mem::zeroed();
        assert_eq!(z_config_default(&mut cfg), Z_OK);
        let pools = pool_bytes();
        assert!(pools > 0, "the first object reserved the build's pools");
        let region: Vec<(usize, usize)> = added(&before, &mapped())
            .into_iter()
            .filter(|&(start, end)| end - start >= pools)
            .collect();
        assert_eq!(
            region.len(),
            1,
            "the first object mapped one block that holds the pools' {pools} bytes: {region:x?}"
        );
        let region = region[0];

        let endpoint = CString::new(format!("tcp/127.0.0.1:{}", free_port())).expect("a locator");
        assert_eq!(
            zp_config_insert(
                z_config_loan_mut(&mut cfg),
                Z_CONFIG_MODE_KEY,
                c"peer".as_ptr()
            ),
            Z_OK
        );
        assert_eq!(
            zp_config_insert(
                z_config_loan_mut(&mut cfg),
                Z_CONFIG_LISTEN_KEY,
                endpoint.as_ptr()
            ),
            Z_OK
        );
        let mut session: z_owned_session_t = std::mem::zeroed();
        assert_eq!(
            z_open(&mut session, z_config_move(&mut cfg), std::ptr::null()),
            Z_OK
        );
        let mut key: z_view_keyexpr_t = std::mem::zeroed();
        assert_eq!(
            z_view_keyexpr_from_str(&mut key, c"demo/example/zenoh-pico-pub".as_ptr()),
            Z_OK
        );
        let mut publisher: z_owned_publisher_t = std::mem::zeroed();
        assert_eq!(
            z_declare_publisher(
                z_session_loan(&session),
                &mut publisher,
                z_view_keyexpr_loan(&key),
                std::ptr::null()
            ),
            Z_OK
        );
        let mut payload: z_owned_bytes_t = std::mem::zeroed();
        assert_eq!(
            z_bytes_copy_from_str(&mut payload, c"[   0] Pub from Pico!".as_ptr()),
            Z_OK
        );
        assert_eq!(
            z_publisher_put(
                z_publisher_loan(&publisher),
                z_bytes_move(&mut payload),
                std::ptr::null()
            ),
            Z_OK
        );
        assert_eq!(
            z_undeclare_publisher(z_publisher_move(&mut publisher)),
            Z_OK
        );
        assert_eq!(
            z_close(z_session_loan_mut(&mut session), std::ptr::null()),
            Z_OK
        );
        z_session_drop(z_session_move(&mut session));

        assert_eq!(
            covered(&mapped(), region),
            region.1 - region.0,
            "CONTROL: the region is held whole until the program gives the pools up"
        );
        assert_eq!(zext_object_pool_release(), Z_OK);
        assert_eq!(
            covered(&mapped(), region),
            0,
            "the region's pages are the system's again once the pools are given up"
        );
    }
}
