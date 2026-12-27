// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What two peers of zenoh's configuration document, one that listens and one that dials it, make
//! resident in one process on the host, opened through the zenoh-c ABI: the parity run's
//! round-trip pair reads the same two sessions as the peak resident sets of two processes. The
//! largest mappings of the process are printed beside the totals, so the session's arena, its
//! threads' stacks and the allocator's heap can be told apart, and each step's resident set is
//! read by its cells: the executable's text, data and `.bss`, the libraries, the heap, the thread
//! stacks and the anonymous blocks. Read with `--ignored --nocapture`.
//!
//! An executable of its own, since what it reads is the whole process's: a session another test
//! holds open would be read with its own.

#![cfg(all(feature = "os-host", feature = "peer", target_os = "linux"))]

use wz_test_panics as _;

use std::ffi::{c_void, CString};

use wz_capi_c::abi::{z_moved_config_t, z_moved_session_t, z_owned_config_t, z_owned_session_t};
use wz_capi_c::config::{z_config_default, z_config_loan_mut, zc_config_insert_json5};
use wz_capi_c::result::Z_OK;
use wz_capi_c::session::{
    info_locators, z_close, z_open, z_session_drop, z_session_loan, z_session_loan_mut,
};
use wz_capi_c::zid::{
    z_closure_zid, z_id_t, z_info_peers_zid, z_moved_closure_zid_t, z_owned_closure_zid_t,
};
use wz_host_test_support::stall::until;

/// A peer that scouts no multicast group, with `key` stated as `value` over zenoh's default
/// document, as the parity run's `z_pong` and `z_ping` open theirs.
fn open_peer(key: &str, value: &str) -> z_owned_session_t {
    // SAFETY: a zeroed config and session are the gravestones the default and the open overwrite;
    // the config is consumed by the open, and the session is the caller's to close.
    unsafe {
        let mut cfg: z_owned_config_t = std::mem::zeroed();
        assert_eq!(z_config_default(&mut cfg), Z_OK);
        for (key, value) in [
            ("mode", r#""peer""#),
            ("scouting/multicast/enabled", "false"),
            (key, value),
        ] {
            let (key, value) = (CString::new(key).unwrap(), CString::new(value).unwrap());
            assert_eq!(
                zc_config_insert_json5(z_config_loan_mut(&mut cfg), key.as_ptr(), value.as_ptr()),
                Z_OK
            );
        }
        let mut session: z_owned_session_t = std::mem::zeroed();
        assert_eq!(
            z_open(
                &mut session,
                (&mut cfg as *mut z_owned_config_t).cast::<z_moved_config_t>(),
                std::ptr::null(),
            ),
            Z_OK,
            "the peer opens"
        );
        session
    }
}

unsafe extern "C" fn count(_: *const z_id_t, held: *mut c_void) {
    // SAFETY: the count `peers_of` hands its closure, called within that call alone.
    unsafe { *held.cast::<usize>() += 1 };
}

/// How many peers `session` holds a link to.
fn peers_of(session: &z_owned_session_t) -> usize {
    let mut held = 0_usize;
    // SAFETY: the closure is a local handed on by move, called within the call alone, and the
    // session is live for it.
    unsafe {
        let mut closure: z_owned_closure_zid_t = std::mem::zeroed();
        z_closure_zid(&mut closure, Some(count), None, (&raw mut held).cast());
        let moved = (&raw mut closure).cast::<z_moved_closure_zid_t>();
        assert_eq!(z_info_peers_zid(z_session_loan(session), moved), Z_OK);
    }
    held
}

/// Close and drop `session`.
fn close(mut session: z_owned_session_t) {
    // SAFETY: the session was opened by `open_peer`, is closed once and dropped once, here.
    unsafe {
        let _ = z_close(z_session_loan_mut(&mut session), std::ptr::null_mut());
        z_session_drop((&mut session as *mut z_owned_session_t).cast::<z_moved_session_t>());
    }
}

/// The value of the field `name` of the process's status, as the system states it.
fn status(name: &str) -> String {
    let status =
        std::fs::read_to_string("/proc/self/status").expect("the system states the process");
    status
        .lines()
        .find_map(|line| line.strip_prefix(name))
        .map(|rest| rest.trim().to_owned())
        .unwrap_or_default()
}

/// One mapping of the process (`/proc/self/smaps`): its range, its permissions, what it maps
/// (a file's path, a bracketed name of the system's, or none for an anonymous mapping), its size
/// and what of it is resident, in KiB.
struct Mapping {
    start: u64,
    end: u64,
    perms: String,
    name: Option<String>,
    size: usize,
    rss: usize,
}

/// The process's mappings, in the order of their addresses.
fn mappings() -> Vec<Mapping> {
    let smaps = std::fs::read_to_string("/proc/self/smaps").expect("the system lists the mappings");
    let mut out: Vec<Mapping> = Vec::new();
    for line in smaps.lines() {
        let field = |name: &str| {
            line.strip_prefix(name).and_then(|rest| {
                rest.trim()
                    .trim_end_matches("kB")
                    .trim()
                    .parse::<usize>()
                    .ok()
            })
        };
        if let Some(size) = field("Size:") {
            if let Some(last) = out.last_mut() {
                last.size = size;
            }
        } else if let Some(rss) = field("Rss:") {
            if let Some(last) = out.last_mut() {
                last.rss = rss;
            }
        } else {
            let mut words = line.split_whitespace();
            let Some((start, end)) = words.next().and_then(|range| range.split_once('-')) else {
                continue;
            };
            let (Ok(start), Ok(end)) =
                (u64::from_str_radix(start, 16), u64::from_str_radix(end, 16))
            else {
                continue;
            };
            let perms = words.next().unwrap_or_default().to_owned();
            // Offset, device and inode come before the name.
            let name = words.nth(3).map(str::to_owned);
            out.push(Mapping {
                start,
                end,
                perms,
                name,
                size: 0,
                rss: 0,
            });
        }
    }
    out
}

/// The cells a process's resident set is read in, in the order they are printed.
const CELLS: [&str; 10] = [
    "exe text",
    "exe rodata",
    "exe data",
    "exe bss",
    "libraries",
    "heap",
    "thread stacks",
    "anonymous blocks",
    "system",
    "other files",
];

/// Where the allocator lays the arena of a thread other than the first: at a multiple of its
/// largest size, glibc's `HEAP_MAX_SIZE` on a 64-bit host.
const ARENA_ALIGN: u64 = 64 << 20;

/// The cell of each mapping in `maps`. The executable's mappings by their permissions, and the
/// anonymous mapping that follows its last one with no gap, its `.bss`; the heap is `[heap]` and
/// every anonymous mapping laid at a multiple of [`ARENA_ALIGN`] that a reserved tail (`---p`)
/// follows with no gap, as the allocator lays out a thread's arena; a thread stack is any other
/// anonymous mapping a guard (`---p`) precedes with no gap; every other anonymous mapping is a block of its own (a session's arena among them). The
/// system merges anonymous mappings that touch and share their permissions, so a block laid
/// beside a stack reads as one mapping of the stack's cell: the largest mappings printed beside
/// the cells tell such a mapping by its size.
fn cells(maps: &[Mapping]) -> Vec<&'static str> {
    let exe = std::fs::read_link("/proc/self/exe")
        .ok()
        .and_then(|path| path.to_str().map(str::to_owned));
    let is_exe = |map: &Mapping| map.name.is_some() && map.name == exe;
    let reserved = |map: &Mapping| map.perms.starts_with("---");
    maps.iter()
        .enumerate()
        .map(|(at, map)| {
            let before = at.checked_sub(1).and_then(|at| maps.get(at));
            let after = maps.get(at + 1);
            match map.name.as_deref() {
                Some(_) if is_exe(map) => match map.perms.get(..3) {
                    Some("r-x") => "exe text",
                    Some("rw-") => "exe data",
                    _ => "exe rodata",
                },
                Some("[heap]") => "heap",
                Some(name) if name.starts_with('[') => "system",
                Some(name) if name.starts_with('/') && name.contains(".so") => "libraries",
                Some(_) => "other files",
                None if reserved(map) => "system",
                None if before.is_some_and(|before| is_exe(before) && before.end == map.start) => {
                    "exe bss"
                }
                // An arena of the allocator's is laid at a multiple of its largest size, with its
                // unused tail reserved after it; a thread's stack has its guard before it, and the
                // guard of the next stack may lie right after it.
                None if map.start % ARENA_ALIGN == 0
                    && after.is_some_and(|after| reserved(after) && map.end == after.start) =>
                {
                    "heap"
                }
                None if before
                    .is_some_and(|before| reserved(before) && before.end == map.start) =>
                {
                    "thread stacks"
                }
                None => "anonymous blocks",
            }
        })
        .collect()
}

/// Print the process's resident set, its peak and its threads after `step`, and what each cell
/// of it holds resident.
fn report(step: &str) {
    std::println!(
        "{step}: resident {}, peak {}, threads {}",
        status("VmRSS:"),
        status("VmHWM:"),
        status("Threads:")
    );
    let maps = mappings();
    let kinds = cells(&maps);
    for cell in CELLS {
        let (count, rss) = maps
            .iter()
            .zip(&kinds)
            .filter(|(_, kind)| **kind == cell)
            .fold((0, 0), |(count, rss), (map, _)| (count + 1, rss + map.rss));
        if count > 0 {
            std::println!("  {cell:<16} {count:>4} mapping(s), {rss:>8} KiB resident");
        }
    }
}

/// Print each mapping that is no file's with at least 64 KiB resident, the largest first, by its
/// cell, its range, its size and what of it is resident.
fn print_mappings() {
    let maps = mappings();
    let kinds = cells(&maps);
    let mut large: Vec<(&Mapping, &str)> = maps
        .iter()
        .zip(kinds)
        .filter(|(map, _)| map.name.is_none() && map.rss >= 64)
        .collect();
    large.sort_by_key(|(map, _)| std::cmp::Reverse(map.rss));
    for (map, cell) in large {
        std::println!(
            "  {:>8} KiB resident of {:>8} KiB  {cell:<16} {:x}-{:x} {}",
            map.rss,
            map.size,
            map.start,
            map.end,
            map.perms
        );
    }
}

/// What a peer that listens and a peer that dials it make resident, step by step, and the
/// mappings that hold it once both are open and linked: the zenoh-c ABI's share of the parity
/// run's round-trip resident set, beside the arena alone (`wz-capi-coop`'s
/// `print_what_a_peer_of_zenohs_document_reserves_and_makes_resident`).
#[test]
#[ignore = "a measurement: prints what a listening and a dialling peer make resident"]
fn print_what_a_listening_and_a_dialling_peer_make_resident() {
    report("before any open");
    let listener = open_peer("listen/endpoints", r#"["tcp/127.0.0.1:0"]"#);
    let bound = until("the listener's port", || {
        // SAFETY: the session is live for the call.
        let listens = unsafe { info_locators(z_session_loan(&listener)) };
        listens.expect("a live session").into_iter().next()
    });
    report("the listener open");
    let dialer = open_peer("connect/endpoints", &format!("[{bound:?}]"));
    until("the link at both of its ends", || {
        peers_of(&listener) == 1 && peers_of(&dialer) == 1
    });
    report("the dialer open and linked");
    print_mappings();
    close(dialer);
    close(listener);
    report("both closed");
}
