// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What a peer opened from zenoh's configuration document reserves and makes resident on a host:
//! its arena row by row as the engine plans it (`tests::arena::plan_over`), and the resident set
//! its open adds over the allocator, whose block the open writes zero wherever a table of buffers
//! must read empty (`Arena::lend_zeroed_span`), and over the system's fresh pages, which it writes only
//! where a row is used. The config is the one the zenoh-c ABI opens a peer with, read by this
//! engine's factory of the open plan (`PlannedOpen::of`).

use core::alloc::Layout;
use core::ptr::NonNull;
use core::sync::atomic::{AtomicUsize, Ordering};

use wz_open_plan::open_plan::{dial_role, OpenPlan, StatedEndpoints};
use wz_runtime_posix::host;
use wz_session_core::policy::Original;
use wz_session_core::reply_acceptance::ReplyKeyDialect;
use wz_session_core::session_init_params::TxQueueConf;

use super::arena::plan_over;
use super::{host_links, Engine, HostLinks, LOOPBACK};
use crate::arena::{AllocatorMemory, AnyMemory, ArenaMemory, OpenStorage, PlanFrom};
use crate::open_plan::{CoopBuild, CoopChoices, PlannedOpen};
use crate::open_source::{OpenInput, RowText};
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
        initial_final: crate::InitialFinal::EVERY_PEER_LINK,
        reply_keys: ReplyKeyDialect::Zenoh,
        wire_dialect: wz_session_core::wire_dialect::WireDialect::Zenoh,
        liveliness_to_self: None,
        clock_moves: None,
        lease_beside_read: None,
    };
    PlannedOpen::of(plan, choices).expect("a plan this engine opens")
}

/// The system's fresh pages, said zero, as the pico ABI reserves a host session's arena; the
/// block it gave last is kept by its start and bytes, so a test reads which of its pages the open
/// wrote ([`print_written_pages`]).
struct FreshPages;

/// Where the last block [`FreshPages`] gave starts, and its bytes.
static LAST_BLOCK: [AtomicUsize; 2] = [AtomicUsize::new(0), AtomicUsize::new(0)];

impl ArenaMemory for FreshPages {
    fn reserve(&self, layout: Layout) -> Option<NonNull<u8>> {
        if layout.align() > wz_host_sync::pages::ALIGN {
            return None;
        }
        let base = wz_host_sync::pages::reserve(layout.size())?;
        LAST_BLOCK[0].store(base.as_ptr() as usize, Ordering::SeqCst);
        LAST_BLOCK[1].store(layout.size(), Ordering::SeqCst);
        Some(base)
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

/// Print the runs of pages of the last block [`FreshPages`] gave that are resident, by their
/// offsets from the arena's start, the block's last `arena` bytes: a page is resident once it is
/// written, so the runs are the rows the open wrote, and those before the arena the image's head.
fn print_written_pages(arena: usize) {
    // SAFETY: `sysconf` reads a value of the system and writes nothing.
    let page = usize::try_from(unsafe { libc::sysconf(libc::_SC_PAGESIZE) }).unwrap_or(4096);
    let (base, bytes) = (
        LAST_BLOCK[0].load(Ordering::SeqCst),
        LAST_BLOCK[1].load(Ordering::SeqCst),
    );
    let mut pages = std::vec![0_u8; bytes.div_ceil(page)];
    // SAFETY: `base` starts a mapping of this process `bytes` long, still held by the open
    // session, and `pages` holds a byte for each of its pages, which is what the call writes.
    let read = unsafe { libc::mincore(base as *mut libc::c_void, bytes, pages.as_mut_ptr()) };
    assert_eq!(read, 0, "mincore reads the block");
    let arena_at = bytes.saturating_sub(arena) as isize;
    let mut run: Option<usize> = None;
    let mut total = 0;
    for (at, resident) in pages
        .iter()
        .map(|page| page & 1 == 1)
        .chain([false])
        .enumerate()
    {
        match (resident, run) {
            (true, None) => run = Some(at),
            (false, Some(start)) => {
                let (from, to) = (start * page, at * page);
                total += to - from;
                std::println!(
                    "  written {:>10} .. {:>10} of the arena: {:>6} KiB",
                    from as isize - arena_at,
                    to as isize - arena_at,
                    (to - from) / 1024
                );
                run = None;
            }
            _ => {}
        }
    }
    std::println!(
        "  {} KiB written of a block of {} KiB",
        total / 1024,
        bytes / 1024
    );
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
        let config = &super::Stated::of(opened.config, opened.asks)
            .dial(connect.iter().map(|at| (*at).to_owned()))
            .listen(listen.iter().map(|at| (*at).to_owned()));
        let plan = plan_over::<HostLinks, host::Clock>(config).expect("the plan lays an arena out");
        std::println!(
            "peer that {name}: {} faces, {} pending, {} dials, {} listens, batch {}: {} B",
            config.max_faces,
            config.accept_pending,
            connect.len(),
            listen.len(),
            config.batch_size,
            plan.reserved_bytes().unwrap_or(usize::MAX)
        );
        let mut at = 0_usize;
        for row in plan.rows() {
            std::println!(
                "  {:>10}  {:<40} {:>6} x {:>7} = {:>10} B",
                at,
                row.part(),
                row.count,
                row.entry_bytes,
                row.bytes().unwrap_or(usize::MAX)
            );
            at = at.saturating_add(row.span().unwrap_or(0));
        }
    }
    // Fresh pages first, so the allocator's open is not handed a block the other gave back.
    let memories: [(&str, AnyMemory); 2] = [
        ("fresh pages", AnyMemory::of(&FreshPages)),
        ("the allocator", AnyMemory::of(&AllocatorMemory)),
    ];
    for (name, memory) in memories {
        let listen = ["tcp/127.0.0.1:0"];
        let PlannedOpen {
            config,
            asks,
            limits,
            policy,
            ..
        } = planned(&[], &listen);
        let before = resident_kib();
        let engine = Engine::assemble(
            host_links(LOOPBACK, host::TcpDial::DEFAULT).waited_by_owner(),
            host::Clock,
            host::Entropy,
            OpenInput::of(
                config,
                asks,
                &mut core::mem::MaybeUninit::uninit(),
                &limits,
                &[],
                &listen.map(RowText::of),
            ),
            policy,
            OpenKeyIds::none(),
            OpenStorage {
                memory,
                plan: PlanFrom::config(),
            },
        )
        .and_then(Engine::open_assembled)
        .expect("the session opens");
        let after = resident_kib();
        std::println!(
            "open over {name}: arena {} B, resident set {} KiB more",
            engine.arena_bytes(),
            after.saturating_sub(before)
        );
        if memory.reserves_zeroed() {
            print_written_pages(engine.arena_bytes());
        }
        drop(engine);
    }
}
