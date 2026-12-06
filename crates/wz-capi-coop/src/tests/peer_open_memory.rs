// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What a peer opened from zenoh's configuration document reserves and makes resident on a host:
//! its arena row by row as the engine plans it (`tests::arena::plan_over`), and the resident set
//! its open adds over the allocator, whose block the open writes zero wherever a table of buffers
//! must read empty (`Arena::cell_spans`), and over the system's fresh pages, which it writes only
//! where a row is used. The config is the one the zenoh-c ABI opens a peer with, read by this
//! engine's factory of the open plan (`PlannedOpen::of`).

use core::alloc::Layout;
use core::ptr::NonNull;

use wz_open_plan::open_plan::{dial_role, OpenPlan, StatedEndpoints};
use wz_runtime_posix::stream::PosixTcpDial;
use wz_runtime_posix::{PosixClock, PosixEntropy};
use wz_session_core::policy::Original;
use wz_session_core::reply_acceptance::ReplyKeyDialect;
use wz_session_core::session_init_params::TxQueueConf;

use super::arena::plan_over;
use super::{host_links, Engine, PosixLinks, LOOPBACK};
use crate::arena::{AllocatorMemory, ArenaMemory, HeldPlaces};
use crate::open_plan::{CoopBuild, CoopChoices, PlannedOpen};
use crate::OpenKeyIds;

/// zenoh's document as the parity run's peers state it: a peer that scouts no multicast group.
const DOCUMENT: &str = r#"{ mode: "peer", scouting: { multicast: { enabled: false } } }"#;

/// The open of a peer of [`DOCUMENT`] that dials `connect` and listens on `listen`, as the
/// zenoh-c ABI makes it: its queue and waits the plan's snapshots, its own interest ended with a
/// `Final`, its reply keys zenoh's.
fn planned(connect: &[&str], listen: &[&str]) -> PlannedOpen {
    let plan = OpenPlan::resolve::<CoopBuild>(
        dial_role::<CoopBuild>(Some("peer")),
        StatedEndpoints {
            connect: connect.iter().map(|e| String::from(*e)).collect(),
            listen: listen.iter().map(|e| String::from(*e)).collect(),
        },
        Some(DOCUMENT),
        Original::ZenohC,
    )
    .expect("zenoh's document reads for this engine");
    let choices = CoopChoices {
        tx_queue: TxQueueConf::of_snapshot(&plan.session_policy, &plan.session_limits),
        idle_wait_ms: 100,
        initial_interest: true,
        reply_keys: ReplyKeyDialect::Zenoh,
        liveliness_to_self: None,
        clock_moves: None,
        lease_beside_read: None,
    };
    PlannedOpen::of(plan, choices).expect("a plan this engine opens")
}

/// The system's fresh pages, said zero, as the pico ABI reserves a host session's arena.
struct FreshPages;

impl ArenaMemory for FreshPages {
    fn reserve(&self, layout: Layout) -> Option<NonNull<u8>> {
        if layout.align() > wz_host_sync::pages::ALIGN {
            return None;
        }
        wz_host_sync::pages::reserve(layout.size())
    }

    fn reserves_zeroed(&self) -> bool {
        true
    }

    unsafe fn release(&self, base: NonNull<u8>, layout: Layout) {
        // SAFETY: the caller's contract: `reserve` mapped `base` for `layout.size()` bytes, and
        // it is given back once.
        unsafe { wz_host_sync::pages::release(base, layout.size()) }
    }
}

/// The process's resident set in KiB, as the system states it (`VmRSS`).
fn resident_kib() -> usize {
    let status =
        std::fs::read_to_string("/proc/self/status").expect("the system states the process");
    status
        .lines()
        .find_map(|line| line.strip_prefix("VmRSS:"))
        .and_then(|rest| rest.trim().trim_end_matches("kB").trim().parse().ok())
        .expect("the status names the resident set")
}

/// What a peer of zenoh's document reserves, row by row, for the one that listens and the one
/// that dials, and the resident set an open of the listening one adds over fresh pages and over
/// the allocator: the arena's share of what the zenoh-c ABI's peers hold. Read with
/// `--ignored --nocapture`.
#[test]
#[ignore = "a measurement: prints what a peer of zenoh's document reserves and makes resident"]
fn print_what_a_peer_of_zenohs_document_reserves_and_makes_resident() {
    for (name, connect, listen) in [
        ("listens", &[][..], &["tcp/127.0.0.1:0"][..]),
        ("dials", &["tcp/127.0.0.1:7447"][..], &[][..]),
    ] {
        let opened = planned(connect, listen);
        let config = &opened.config;
        let plan = plan_over::<PosixLinks, PosixClock>(config, &HeldPlaces::NONE)
            .expect("the plan lays an arena out");
        std::println!(
            "peer that {name}: {} faces, {} pending, {} dials, {} listens, batch {}: {} B",
            config.max_faces,
            config.accept_pending,
            config.endpoints.len(),
            config.listen.len(),
            config.batch_size,
            plan.reserved_bytes().unwrap_or(usize::MAX)
        );
        for row in plan.rows() {
            std::println!(
                "  {:<40} {:>6} x {:>7} = {:>10} B",
                row.part(),
                row.count,
                row.entry_bytes,
                row.bytes().unwrap_or(usize::MAX)
            );
        }
    }
    // Fresh pages first, so the allocator's open is not handed a block the other gave back.
    let memories: [(&str, &'static dyn ArenaMemory); 2] = [
        ("fresh pages", &FreshPages),
        ("the allocator", &AllocatorMemory),
    ];
    for (name, memory) in memories {
        let PlannedOpen { config, policy, .. } = planned(&[], &["tcp/127.0.0.1:0"]);
        let before = resident_kib();
        let engine = Engine::open_in(
            host_links(LOOPBACK, PosixTcpDial).waited_by_owner(),
            PosixClock,
            PosixEntropy,
            config,
            policy,
            OpenKeyIds::none(),
            memory,
        )
        .expect("the session opens");
        let after = resident_kib();
        std::println!(
            "open over {name}: arena {} B, resident set {} KiB more",
            engine.arena_bytes(),
            after.saturating_sub(before)
        );
        drop(engine);
    }
}
