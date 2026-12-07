// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What two peers of zenoh's configuration document, one that listens and one that dials it, make
//! resident in one process on the host, opened through the zenoh-c ABI: the parity run's
//! round-trip pair reads the same two sessions as the peak resident sets of two processes. The
//! largest mappings of the process are printed beside the totals, so the session's arena, its
//! threads' stacks and the allocator's heap can be told apart. Read with `--ignored --nocapture`.

#![cfg(all(feature = "os-host", feature = "peer", target_os = "linux"))]

use std::ffi::CString;
use std::time::Duration;

use wz_capi_c::abi::{z_moved_config_t, z_moved_session_t, z_owned_config_t, z_owned_session_t};
use wz_capi_c::config::{z_config_default, z_config_loan_mut, zc_config_insert_json5};
use wz_capi_c::result::Z_OK;
use wz_capi_c::session::{z_close, z_open, z_session_drop, z_session_loan_mut};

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

/// Print the process's resident set, its peak and its threads after `step`.
fn report(step: &str) {
    std::println!(
        "{step}: resident {}, peak {}, threads {}",
        status("VmRSS:"),
        status("VmHWM:"),
        status("Threads:")
    );
}

/// Print what the process's mappings hold resident (`/proc/self/smaps`): the sum of each kind
/// (the files mapped, the heap, the stacks, the anonymous mappings), and each mapping that is no
/// file's with at least 64 KiB resident, the largest first, by its range, its size and what of it
/// is resident.
fn print_mappings() {
    let smaps = std::fs::read_to_string("/proc/self/smaps").expect("the system lists the mappings");
    let mut mappings: Vec<(String, usize, usize)> = Vec::new();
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
            if let Some(last) = mappings.last_mut() {
                last.1 = size;
            }
        } else if let Some(rss) = field("Rss:") {
            if let Some(last) = mappings.last_mut() {
                last.2 = rss;
            }
        } else if line
            .split_whitespace()
            .next()
            .is_some_and(|range| range.contains('-'))
        {
            mappings.push((line.to_owned(), 0, 0));
        }
    }
    // The sixth field of a mapping's line names what it maps: a file's path, a bracketed name of
    // the system's, or nothing for an anonymous mapping.
    let kind = |head: &str| match head.split_whitespace().nth(5) {
        None => "anonymous",
        Some("[heap]") => "heap",
        Some(name) if name.starts_with("[stack") => "stack",
        Some(name) if name.starts_with('[') => "system",
        Some(_) => "file",
    };
    for wanted in ["file", "heap", "stack", "system", "anonymous"] {
        let (count, rss) = mappings
            .iter()
            .filter(|(head, _, _)| kind(head) == wanted)
            .fold((0, 0), |(count, rss), (_, _, each)| (count + 1, rss + each));
        std::println!("  {wanted:<10} {count:>4} mapping(s), {rss:>8} KiB resident");
    }
    mappings.retain(|(head, _, rss)| kind(head) != "file" && *rss >= 64);
    mappings.sort_by_key(|(_, _, rss)| std::cmp::Reverse(*rss));
    for (head, size, rss) in mappings {
        std::println!("  {rss:>8} KiB resident of {size:>8} KiB  {head}");
    }
}

/// What a peer that listens and a peer that dials it make resident, step by step, and the
/// mappings that hold it once both are open and linked: the zenoh-c ABI's share of the parity
/// run's round-trip resident set, beside the arena alone (`wz-capi-coop`'s
/// `print_what_a_peer_of_zenohs_document_reserves_and_makes_resident`).
#[test]
#[ignore = "a measurement: prints what a listening and a dialling peer make resident"]
fn print_what_a_listening_and_a_dialling_peer_make_resident() {
    let port = std::net::TcpListener::bind("127.0.0.1:0")
        .and_then(|free| free.local_addr())
        .expect("the host has a free port")
        .port();
    let endpoint = format!(r#"["tcp/127.0.0.1:{port}"]"#);
    report("before any open");
    let listener = open_peer("listen/endpoints", &endpoint);
    report("the listener open");
    let dialer = open_peer("connect/endpoints", &endpoint);
    std::thread::sleep(Duration::from_secs(1));
    report("the dialer open and a second on");
    print_mappings();
    close(dialer);
    close(listener);
    report("both closed");
}
