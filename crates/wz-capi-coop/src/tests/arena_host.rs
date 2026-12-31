// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What an open over the host's links on the host's clock reserves: the arena of a session that
//! listens, at the build's limits and at the pico preset's, as the engine plans it
//! (`tests::arena::plan_over`). The host's own links and clock are the subject: the cells their
//! links take, the rooms of their waits and the runtime's span over their clock are what a program
//! on the host reserves, which an open in the simulated world, over links and a clock of the
//! world's, does not measure.

use wz_runtime_posix::host;
use wz_session_core::limit_binding::LimitValue;
use wz_session_core::limits::{SessionLimits, SESSION_LIMITS};

use super::arena::{pico_preset_limits, plan_over};
use super::{client_config, HostLinks};
use crate::arena::{ArenaPlan, ArenaRefused};
use crate::CoopConfig;

/// The arena an open of `config` over the host's links reserves, with no place of the ABI's.
fn host_plan(config: &crate::tests::Stated) -> Result<ArenaPlan, ArenaRefused> {
    plan_over::<HostLinks, host::Clock>(config)
}

/// What a listener's open reserves when it is opened at the build's own limits and at the pico
/// preset's, its links' cells included, as the engine plans it: the measure of the default each
/// ABI opens under (the pico ABI at its preset, zenoh-c and the Rust API at the build's). Read
/// with `--ignored --nocapture`.
#[test]
#[ignore = "a measurement: prints the arena a listener reserves at each default"]
fn print_the_arena_a_listener_reserves_at_each_default() {
    for (name, limits) in [
        ("build defaults", SessionLimits::defaults()),
        ("pico preset", pico_preset_limits()),
    ] {
        let config = listener_config(limits).expect("the limits admit their own faces");
        let plan = host_plan(&config).expect("the limits lay an arena out");
        std::println!(
            "{name}: {} faces, {} pending: {} B",
            config.max_faces,
            config.accept_pending,
            plan.reserved_bytes().unwrap_or(usize::MAX)
        );
        for row in plan.rows() {
            std::println!(
                "  {:<40} {:>6} x {:>7} = {:>9} B",
                row.part(),
                row.count,
                row.entry_bytes,
                row.bytes().unwrap_or(usize::MAX)
            );
        }
    }

    // What one more of each kind adds at the pico preset: its rows in the engine's tables, and in
    // the tables it is counted in with other kinds (filters, interests). The ABI's own object for
    // the entity, in its place of the arena, comes on top, as the key arena does for its key.
    let preset = pico_preset_limits();
    let at_preset = listener_bytes(preset).expect("the pico preset lays an arena out");
    std::println!("one more of each kind at the pico preset ({at_preset} B):");
    let mut each = Vec::new();
    for id in ENTITY_LIMITS {
        let Some(held) = held_count(&preset, id) else {
            std::println!("  {id:<30} not read by this build");
            continue;
        };
        match selecting(preset, id, held.saturating_add(1)).and_then(listener_bytes) {
            Some(bytes) => {
                let one = bytes.saturating_sub(at_preset);
                each.push((id, held, one));
                std::println!("  {id:<30} {held:>4} held: {one:>7} B each");
            }
            None => std::println!("  {id:<30} {held:>4} held: this build admits no more"),
        }
    }

    // The preset raised to the counts it is to hold: what the plan lays out when the build's
    // capacities admit it, and what the bytes of one of each above make of it in any build.
    let projected = RAISED_PRESET.iter().fold(at_preset, |sum, &(id, value)| {
        each.iter()
            .find(|(kind, _, _)| *kind == id)
            .map_or(sum, |&(_, held, one)| {
                sum.saturating_add(value.saturating_sub(held).saturating_mul(one))
            })
    });
    std::println!("pico preset raised to {RAISED_PRESET:?}:");
    std::println!("  by the bytes of one of each: {projected} B");
    let raised = RAISED_PRESET
        .iter()
        .try_fold(preset, |limits, &(id, value)| selecting(limits, id, value));
    match raised.and_then(listener_bytes) {
        Some(bytes) => std::println!("  as the plan lays it out: {bytes} B"),
        None => {
            std::println!("  as the plan lays it out: past this build's capacities (WZ_LIMIT_*)")
        }
    }
}

/// The arena the pico ABI's client opens under the limits of the speed matrix's arm W
/// (`deploy/zephyr-mcu-speed/arm_w.conf`): the pico preset with that image's own values, a
/// client of one router dialled on `udp/` with no face besides its dial, on the preset's batch.
/// Each row is printed with its count, entry and bytes, so the image's rest is read row by row.
/// The links' cells are the host's; the other rows do not depend on the links. Read with
/// `--ignored --nocapture`.
#[test]
#[ignore = "a measurement: prints the arena of the speed matrix's client under arm W's limits"]
fn print_the_arena_of_the_speed_client_under_arm_w_limits() {
    let path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../deploy/zephyr-mcu-speed/arm_w.conf"
    );
    let conf = std::fs::read_to_string(path).expect("arm W's configuration is in the tree");
    let mut limits = pico_preset_limits();
    for line in conf.lines() {
        let Some((id, value)) = line
            .strip_prefix("CONFIG_WZ_LIMIT_")
            .and_then(|stated| stated.split_once('='))
        else {
            continue;
        };
        let Ok(value) = value.trim().parse::<usize>() else {
            continue;
        };
        match selecting(limits, id, value) {
            Some(selected) => limits = selected,
            None => std::println!("{id}={value}: not a limit this build selects at an open"),
        }
    }
    let config = client_config()
        .with(|config| CoopConfig {
            max_faces: 0,
            batch_size: u16::try_from(limits.pico_unicast_batch_bytes()).unwrap_or(u16::MAX),
            ..config
        })
        .under(limits)
        .dial(vec!["udp/10.0.2.2:7447".to_owned()]);
    let plan = host_plan(&config).expect("arm W's limits lay an arena out");
    std::println!(
        "arm W client: batch {}, {} B reserved",
        config.batch_size,
        plan.reserved_bytes().unwrap_or(usize::MAX)
    );
    for row in plan.rows() {
        std::println!(
            "  {:<40} {:>6} x {:>7} = {:>9} B ({})",
            row.part(),
            row.count,
            row.entry_bytes,
            row.bytes().unwrap_or(usize::MAX),
            row.basis()
        );
    }
}

/// Where each row of a session's block lies, by its offset from the block's first byte and the
/// pages it spans, for a peer that dials one endpoint and one that listens on one, at the build's
/// limits and on the batch the pico ABI opens with: what a reading of the pages a process wrote of
/// its block names its rows by (`docs/size/steps/listener-face-at-open.md`, section 8). The head's
/// own parts are `engine::image_layout`'s; the plan holds no place of the ABI's. Read with
/// `--ignored --nocapture`, under the features and the limits of the build to read.
#[test]
#[ignore = "a measurement: prints where each row of a session's block lies, by page"]
fn print_where_each_row_of_a_sessions_block_lies() {
    const PAGE: usize = 4096;
    let limits = SessionLimits::defaults();
    let batch_size = u16::try_from(limits.pico_unicast_batch_bytes()).unwrap_or(u16::MAX);
    let peer = |config: CoopConfig| CoopConfig {
        whatami: wz_session_core::WhatAmI::Peer,
        batch_size,
        ..config
    };
    // The faces each role holds besides its dial, as the pico ABI counts them: none for a peer
    // that dials one endpoint and listens on none, every one its limits admit for one that
    // listens and dials none.
    let dial = client_config()
        .with(|config| CoopConfig {
            max_faces: 0,
            ..peer(config)
        })
        .under(limits)
        .dial(vec!["tcp/127.0.0.1:7447".to_owned()]);
    let listen = listener_config(limits)
        .expect("the limits admit their own faces")
        .with(peer);
    for (role, config) in [("dial", dial), ("listen", listen)] {
        let plan = host_plan(&config).expect("the limits lay an arena out");
        let reserved = plan.reserved_bytes().expect("within the address space");
        let [head, arena_at, rows_at, block] = crate::engine::image_layout::block_parts(reserved);
        std::println!(
            "block {role}: {block} B, {} pages; head {head} B; arena at {arena_at}, {reserved} B; \
             application rows from {rows_at} and the keys, {} B",
            block.div_ceil(PAGE),
            block - rows_at,
        );
        let mut at = arena_at;
        for row in plan.rows() {
            let span = row.span().expect("within the address space");
            std::println!(
                "block-row: {role} {} at {at} bytes {} pages {}-{} count {} entry {} basis {}",
                row.part(),
                row.bytes().expect("within the address space"),
                at / PAGE,
                (at + span.max(1) - 1) / PAGE,
                row.count,
                row.entry_bytes,
                row.basis(),
            );
            at += span;
        }
        let keys = config.limits.key_arena_bytes();
        std::println!(
            "block-row: {role} session keys to {block}, {keys} bytes, pages {}-{}",
            (block - keys) / PAGE,
            (block - 1) / PAGE,
        );
    }
}

/// The counts of each kind the pico preset is to be raised to, by the limit that counts it.
const RAISED_PRESET: [(&str, usize); 4] = [
    ("MAX_PUBLISHERS", 100),
    ("MAX_SUBSCRIPTIONS", 100),
    ("MAX_QUERYABLES", 100),
    ("MAX_DECLARED_KEYEXPRS", 200),
];

/// The limits that count the session's own declarations, a kind each.
const ENTITY_LIMITS: [&str; 8] = [
    "MAX_PUBLISHERS",
    "MAX_SUBSCRIPTIONS",
    "MAX_QUERYABLES",
    "MAX_LOCAL_TOKENS",
    "MAX_LIVELINESS_SUBSCRIPTIONS",
    "MAX_QUERIERS",
    "MAX_MATCHING_LISTENERS",
    "MAX_DECLARED_KEYEXPRS",
];

/// A session that listens, with the faces and handshakes `limits` admit, `None` when the build's
/// capacities admit fewer.
fn listener_config(limits: SessionLimits) -> Option<crate::tests::Stated> {
    use crate::arena::{admitted_faces, admitted_handshakes};

    let max_faces = admitted_faces(&limits).ok()?;
    let accept_pending = admitted_handshakes(&limits).ok()?;
    Some(
        client_config()
            .with(|config| CoopConfig {
                max_faces,
                accept_pending,
                ..config
            })
            .under(limits)
            .listen(vec!["tcp/127.0.0.1:0".to_owned()]),
    )
}

/// The bytes the arena of a session that listens under `limits` reserves, `None` when the build
/// lays none out for them.
fn listener_bytes(limits: SessionLimits) -> Option<usize> {
    let config = listener_config(limits)?;
    host_plan(&config).ok()?.reserved_bytes()
}

/// How many of the kind the limit `id` counts `limits` holds, `None` for a limit the build does
/// not read.
fn held_count(limits: &SessionLimits, id: &str) -> Option<usize> {
    let entry = SESSION_LIMITS.iter().find(|entry| entry.id() == id)?;
    match entry.value_in(limits) {
        LimitValue::Integer(held) => Some(held),
        LimitValue::Unbounded => None,
    }
}

/// `limits` with `value` selected for the limit `id`, `None` when the build reads no such limit or
/// refuses the value.
fn selecting(mut limits: SessionLimits, id: &str, value: usize) -> Option<SessionLimits> {
    let entry = SESSION_LIMITS.iter().find(|entry| entry.id() == id)?;
    entry
        .select(&mut limits, LimitValue::Integer(value))?
        .ok()?;
    Some(limits)
}

/// What an open over the system's fresh pages makes resident of its block, read on the hosts that
/// state it (`wz_host_sync::pages::resident_bytes`): an arena is reserved whole at the open and
/// its pages are made resident only as the session writes them.
#[cfg(all(
    feature = "listen",
    wz_links_lent,
    any(target_os = "linux", target_os = "android")
))]
mod resident {
    use core::alloc::Layout;
    use core::ptr::NonNull;
    use core::sync::atomic::{AtomicUsize, Ordering};
    use std::collections::BTreeMap;

    use wz_host_sync::pages;
    use wz_runtime_posix::host;
    use wz_session_core::limits::SessionLimits;
    use wz_session_core::WhatAmI;

    use super::super::{config_zid, host_links, Engine, LOOPBACK};
    use super::{host_plan, listener_config, pico_preset_limits};
    use crate::arena::{AnyMemory, ArenaMemory, ArenaPlan};
    use crate::{CoopConfig, OpenKeyIds};

    /// The system's fresh pages, said zero or not as `zeroed` states, keeping where the block
    /// they gave last starts and its bytes, so a test reads which of its pages the open wrote.
    struct Recorded {
        zeroed: bool,
        block: [AtomicUsize; 2],
    }

    impl Recorded {
        const fn new(zeroed: bool) -> Self {
            Self {
                zeroed,
                block: [AtomicUsize::new(0), AtomicUsize::new(0)],
            }
        }
    }

    impl ArenaMemory for Recorded {
        fn reserve(&self, layout: Layout) -> Option<NonNull<u8>> {
            if layout.align() > pages::ALIGN {
                return None;
            }
            let base = pages::reserve(layout.size())?;
            self.block[0].store(base.as_ptr() as usize, Ordering::SeqCst);
            self.block[1].store(layout.size(), Ordering::SeqCst);
            Some(base)
        }

        fn reserves_zeroed(&self) -> bool {
            self.zeroed
        }

        unsafe fn release(&self, base: NonNull<u8>, layout: Layout) {
            // SAFETY: the caller's contract: `reserve` mapped `base` for `layout.size()` bytes,
            // and it is given back once.
            unsafe { pages::release(base, layout.size()) }
        }
    }

    /// Fresh pages said zero, as `crate::arena::HostPages` says them.
    static SAID_ZERO: Recorded = Recorded::new(true);
    /// The same pages said not zero, as the allocator's blocks are.
    static SAID_WRITTEN: Recorded = Recorded::new(false);

    /// The rows of tables of buffers a session lends its links, none of which a link has used
    /// while none is open: each link's transmit ring, written by nothing until a link sends, and
    /// the receive pool's buffers, each behind the head that counts its holders, which the claim
    /// that takes it writes (`CountedByteCells::claim`).
    const LINK_PARTS: [&str; 2] = ["link transmit slots", "link receive buffers"];

    /// A peer that listens with the faces and handshakes `limits` admit, on the largest batch
    /// they admit, so the tables of buffers span many pages.
    fn listening_under(limits: SessionLimits) -> crate::tests::Stated {
        listener_config(limits)
            .expect("the limits admit their own faces")
            .with(|config| CoopConfig {
                whatami: WhatAmI::Peer,
                batch_size: u16::try_from(limits.pico_unicast_batch_bytes()).unwrap_or(u16::MAX),
                ..config
            })
            .asking(|asks| crate::OpenAsks {
                zid: config_zid(0x6e),
                ..asks
            })
    }

    /// [`listening_under`] the build's own limits.
    fn listening() -> crate::tests::Stated {
        listening_under(SessionLimits::defaults())
    }

    /// The bytes of the whole pages of each of the rows `parts` names and the bytes of them that
    /// are resident, a pair for each in the order named, once [`listening`] is opened over
    /// `memory`. The arena lies in the block after the session's image (`image::arena_at`), the
    /// application's rows and its keys past it, each row at the offset the plan lays it out at, in the plan's order
    /// (`Laid`): every row ahead of a table counts, the endpoint texts the open writes among them, and
    /// the run from the engine's rows on starts where the plan moved it.
    fn pages_once_opened(memory: &'static Recorded, parts: &[&str]) -> Vec<(usize, usize)> {
        let plan = host_plan(&listening()).expect("the build's limits lay an arena out");
        let reserved = plan.reserved_bytes().expect("within the address space");
        let config = listening();
        let policy = crate::engine::resolve_policy(&config);
        let engine = Engine::open_made_in(
            host_links(LOOPBACK, host::TcpDial::DEFAULT).waited_by_owner(),
            host::Clock,
            host::Entropy,
            config,
            policy,
            OpenKeyIds::none(),
            crate::arena::OpenStorage {
                memory: AnyMemory::of(memory),
                plan: crate::arena::PlanFrom::config(),
            },
        )
        .expect("the session opens");
        assert_eq!(engine.arena_bytes(), reserved, "the open reserves its plan");
        let (base, block) = (
            memory.block[0].load(Ordering::SeqCst),
            memory.block[1].load(Ordering::SeqCst),
        );
        let page = pages::page_bytes();
        assert!(
            Engine::arena_at() + reserved <= block,
            "the arena lies in the block"
        );
        let mut at = base + Engine::arena_at();
        let mut read = std::vec![None; parts.len()];
        for row in plan.rows() {
            let span = row.span().expect("within the address space");
            if let Some(named) = parts.iter().position(|part| *part == row.part()) {
                let bytes = row.bytes().expect("within the address space");
                let (first, end) = (at.next_multiple_of(page), (at + bytes) / page * page);
                let whole = end.saturating_sub(first);
                let resident = match NonNull::new(first as *mut u8) {
                    Some(start) if whole > 0 => pages::resident_bytes(start, whole)
                        .expect("the system states the block's pages"),
                    _ => 0,
                };
                read[named] = Some((whole, resident));
            }
            at += span;
            #[cfg(wz_rows_apart)]
            if row.part() == "places before session rows" {
                let body = base + Engine::arena_at() + plan.head_bytes();
                at = body + plan.places().engine_rows_at().offset();
            }
        }
        drop(engine);
        read.into_iter()
            .map(|pair| pair.expect("the plan lays each table out"))
            .collect()
    }

    /// Fresh pages said zero, kept apart from [`SAID_ZERO`] so the record of the rows reads
    /// the block of its own opens whatever other test runs beside it.
    static RECORDING_ROWS: Recorded = Recorded::new(true);

    /// The resident bytes of a block by the row each resident page is counted in: the row whose
    /// span holds the page's first byte, `rows` each its offset from the block's start and its
    /// span, one after another in the order the open lent them. A page that starts before the
    /// first row (the session's image ahead of its arena) or past the last is counted in the
    /// first figure. A row whose bytes lie on a page that starts in the row before it is not
    /// counted for that page, so the figures sum to the block's resident bytes, none twice.
    fn resident_by_row(
        rows: &[(usize, usize)],
        resident: &[bool],
        page: usize,
    ) -> (usize, Vec<usize>) {
        let mut outside = 0_usize;
        let mut by_row = std::vec![0_usize; rows.len()];
        for (index, _) in resident.iter().enumerate().filter(|(_, held)| **held) {
            let start = index.saturating_mul(page);
            // The rows lie in ascending order: the one that holds `start` is the last that
            // starts at or before it, when `start` is inside its span.
            let after = rows.partition_point(|(from, _)| *from <= start);
            let holder = after
                .checked_sub(1)
                .and_then(|at| rows.get(at).map(|row| (at, *row)))
                .filter(|(_, (from, span))| start < from.saturating_add(*span));
            match holder.and_then(|(at, _)| by_row.get_mut(at)) {
                Some(sum) => *sum = sum.saturating_add(page),
                None => outside = outside.saturating_add(page),
            }
        }
        (outside, by_row)
    }

    /// Whether each page of the last block `memory` gave is resident, in order.
    fn resident_pages(memory: &Recorded) -> Vec<bool> {
        let (base, block) = (
            memory.block[0].load(Ordering::SeqCst),
            memory.block[1].load(Ordering::SeqCst),
        );
        let page = pages::page_bytes();
        (0..block.div_ceil(page))
            .map(|index| {
                let at = NonNull::new(base.saturating_add(index.saturating_mul(page)) as *mut u8)
                    .expect("a page of the block");
                pages::resident_bytes(at, page).expect("the system states the block's pages") > 0
            })
            .collect()
    }

    /// Pages are counted in the row whose span holds their first byte; a page before the first row
    /// or past the last is counted beside the rows, and a page not resident in none. The CONTROL is
    /// the first row, whose bytes lie on the resident first page and which is counted none of it,
    /// since that page starts before it. Turned red by a page counted in a row that does not hold
    /// its first byte, counted twice, or not counted at all.
    #[test]
    fn a_resident_page_is_counted_in_the_row_that_holds_its_first_byte() {
        const PAGE: usize = 4096;
        let rows = [(100, 50), (150, 8_000), (8_150, 8_000)];
        // Pages 0 (before the first row), 1 (in the second), 3 (in the third) and 4 (past the
        // last) are resident; page 2 is not.
        let resident = [true, true, false, true, true];
        let (outside, by_row) = resident_by_row(&rows, &resident, PAGE);
        assert_eq!(by_row, std::vec![0, PAGE, PAGE]);
        assert_eq!(
            outside,
            2 * PAGE,
            "the page before the rows and the one past them"
        );
        assert_eq!(
            outside + by_row.iter().sum::<usize>(),
            resident.iter().filter(|held| **held).count() * PAGE,
            "every resident page is counted once"
        );
        let (none, empty) = resident_by_row(&[], &resident, PAGE);
        assert!(empty.is_empty());
        assert_eq!(
            none,
            4 * PAGE,
            "with no row every resident page is beside the rows"
        );
        let (still, unread) = resident_by_row(&rows, &[false; 5], PAGE);
        assert_eq!(
            (still, unread),
            (0, std::vec![0, 0, 0]),
            "no page resident, none counted"
        );
    }

    /// What an open of a listener over the system's fresh pages makes resident of its block, row
    /// by row and by the limit that sizes each row, at the build's own limits and at the pico
    /// preset's: the rows the open writes before any of them is used, which a row written when it
    /// is first taken would leave unwritten (`docs/c-abi-migration/base-rss.md`, L3), and the
    /// share each limit has of what the arena reserves and of what it holds resident. Run under the
    /// limits and the features of the build to read, with `--ignored --nocapture`.
    #[test]
    #[ignore = "a measurement: prints the rows an open writes, by row and by limit"]
    fn print_the_rows_an_open_writes_by_row_and_by_limit() {
        for (name, limits) in [
            ("the build's limits", SessionLimits::defaults()),
            ("the pico preset's limits", pico_preset_limits()),
        ] {
            let config = listening_under(limits);
            let plan = host_plan(&config).expect("the limits lay an arena out");
            let policy = crate::engine::resolve_policy(&config);
            let engine = Engine::open_made_in(
                host_links(LOOPBACK, host::TcpDial::DEFAULT).waited_by_owner(),
                host::Clock,
                host::Entropy,
                config,
                policy,
                OpenKeyIds::none(),
                crate::arena::OpenStorage {
                    memory: AnyMemory::of(&RECORDING_ROWS),
                    plan: crate::arena::PlanFrom::config(),
                },
            )
            .expect("the session opens");
            assert_eq!(
                Some(engine.arena_bytes()),
                plan.reserved_bytes(),
                "the open reserves its plan"
            );
            print_resident(name, &plan, &RECORDING_ROWS);
            drop(engine);
        }
    }

    /// What of the last block `memory` gave is resident, by the rows of `plan`, the arena that
    /// block's open laid out, and by the limit that sizes each row, headed `phase`.
    fn print_resident(phase: &str, plan: &ArenaPlan, memory: &Recorded) {
        let reserved = plan.reserved_bytes().expect("within the address space");
        let block = memory.block[1].load(Ordering::SeqCst);
        // The arena lies past the image, its rows lent one after another in the plan's order.
        let mut at = Engine::arena_at();
        let rows: Vec<(usize, usize)> = plan
            .rows()
            .map(|row| {
                let span = row.span().expect("within the address space");
                let from = at;
                at = at.saturating_add(span);
                (from, span)
            })
            .collect();
        let (outside, by_row) =
            resident_by_row(&rows, &resident_pages(memory), pages::page_bytes());
        std::println!(
            "{phase}: an arena of {reserved} B in a block of {block} B; resident {} KiB of the \
             arena's rows and {} KiB beside them (the session's image ahead of the arena)",
            by_row.iter().sum::<usize>() / 1024,
            outside / 1024
        );
        let mut by_limit: BTreeMap<&str, (usize, usize)> = BTreeMap::new();
        for (row, resident) in plan.rows().zip(&by_row) {
            let bytes = row.bytes().unwrap_or(usize::MAX);
            std::println!(
                "  {:<40} {:<48} {:>10} B reserved {:>6} KiB resident",
                row.part(),
                row.basis(),
                bytes,
                resident / 1024
            );
            let sum = by_limit.entry(row.basis()).or_default();
            *sum = (sum.0.saturating_add(bytes), sum.1.saturating_add(*resident));
        }
        std::println!("  by the limit that sizes the row:");
        for (basis, (bytes, resident)) in &by_limit {
            std::println!(
                "  {basis:<48} {bytes:>10} B reserved {:>6} KiB resident",
                resident / 1024
            );
        }
    }

    /// What a listener's block holds resident once it is used, not only opened: a peer dials it
    /// and puts to its subscriber, small puts, one of half a batch and one fragmented across two
    /// batches, each phase read as [`print_resident`] reads an open. The rows a phase makes
    /// resident are what the session writes as it is first used, which no open-time measure
    /// shows (`docs/c-abi-migration/base-rss.md`, L3).
    #[cfg(all(feature = "push", feature = "threads"))]
    mod first_use {
        use core::sync::atomic::{AtomicUsize, Ordering};
        use std::sync::Arc;
        use std::time::{Duration, Instant};

        use wz_capi_port::{ListenerAsk, SessionDrive, SubscriberSink, WireKey};
        use wz_runtime_posix::host;
        use wz_session_core::limits::SessionLimits;
        use wz_session_core::locality::Locality;
        use wz_session_core::publish_options::PublishOptions;
        use wz_session_core::sink::SampleRef;

        use super::super::super::LOOPBACK;
        use super::super::super::{
            client_config, config_zid, host_links, open_with, Engine, EngineHold,
        };
        use super::{host_plan, listening_under, pico_preset_limits, print_resident, Recorded};
        use crate::arena::{AnyMemory, ArenaPlan};
        use crate::{CoopConfig, OpenKeyIds};

        /// Fresh pages said zero, kept apart from the other records' so this one reads the
        /// block of its own listener's open whatever other test runs beside it.
        static RECORDING_USE: Recorded = Recorded::new(true);

        /// How long a wait for a put to be heard may take before the run is called stalled: a
        /// guard against a hang, never a verdict.
        const STALL: Duration = Duration::from_secs(20);

        /// What a fragmented put leaves of the listener's reassembly limit for its message's own
        /// headers and key: under a limit of 4096 B a put of 4050 B is rejoined and one of 4080 B
        /// is dropped whole.
        const HEADER_ROOM: usize = 128;

        /// The key the listener's subscriber hears and the peer puts on.
        const KEY: &str = "demo/arena/first-use";

        /// A listener, and a session that dials it whose block `dials` recorded, with the arena
        /// that block's open laid out. The listener alone has a read task.
        fn dialled(
            dials: &'static Recorded,
        ) -> (EngineHold<Engine>, EngineHold<Engine>, ArenaPlan) {
            let listens = super::listening();
            let batch_size = listens.batch_size;
            let listener = open_with(listens);
            let endpoint = crate::tests::listened(&listener)
                .pop()
                .expect("one port is bound");
            SessionDrive::start_read_task(&*listener).expect("the read task starts");
            let config = client_config()
                .with(|config| CoopConfig {
                    whatami: super::WhatAmI::Peer,
                    max_faces: 0,
                    batch_size,
                    ..config
                })
                .asking(|asks| crate::OpenAsks {
                    zid: config_zid(0xd3),
                    ..asks
                })
                .dial(std::vec![endpoint]);
            let plan = host_plan(&config).expect("the dialler's limits lay an arena out");
            let policy = crate::engine::resolve_policy(&config);
            let dialler = Engine::open_made_in(
                host_links(LOOPBACK, host::TcpDial::DEFAULT).waited_by_owner(),
                host::Clock,
                host::Entropy,
                config,
                policy,
                OpenKeyIds::none(),
                crate::arena::OpenStorage {
                    memory: AnyMemory::of(dials),
                    plan: crate::arena::PlanFrom::config(),
                },
            )
            .expect("the session opens");
            (listener, dialler, plan)
        }

        /// Declare on `dialler`, and tell its peer of, a subscriber of the plain kind on [`KEY`].
        fn subscribes(dialler: &Engine) {
            dialler
                .declare_entity_on_wire(
                    KEY,
                    WireKey::literal(),
                    None,
                    ListenerAsk::subscriber(
                        Locality::Any,
                        SubscriberSink::shared(|_sample: &SampleRef<'_>| {}),
                    ),
                )
                .expect("the dialler declares the subscriber");
        }

        /// The first subscriber a dialling session declares, told to its peer, touches no page of
        /// the session's state the open did not write: what a face was told of a row lies in the
        /// row's slot, and the state keeps the rows' places alone, among its words. The CONTROL is
        /// the state's words, of which the declaration leaves more than the open did. Turned red by
        /// a told set of a row kept among the state's fields (`ToldRows`) and not in the row's slot.
        #[test]
        fn a_first_subscriber_told_touches_no_page_of_the_state_of_its_own() {
            use super::{words_of, written_pages};
            static DIALS: Recorded = Recorded::new(true);
            let (listener, dialler, _) = dialled(&DIALS);
            let state = crate::engine::image_layout::parts_of_the_image()
                .into_iter()
                .find(|part| part.level == "image" && part.name == "state")
                .expect("the image holds the state");
            let page = wz_host_sync::pages::page_bytes();
            // The state's last page is the engine's first too, and no word of it is a table's.
            let pages = || -> std::vec::Vec<usize> {
                written_pages(&DIALS)
                    .into_iter()
                    .filter(|at| (state.from / page..state.to / page).contains(at))
                    .collect()
            };
            let words = || {
                let words = words_of(&DIALS);
                words[state.from / 8..state.to / 8]
                    .iter()
                    .filter(|word| **word != 0)
                    .count()
            };
            let (opened, held) = (pages(), words());
            subscribes(&dialler);
            assert!(words() > held, "CONTROL: the state keeps the declaration");
            assert_eq!(pages(), opened, "a page of the state written for it");
            SessionDrive::close(&*dialler);
            SessionDrive::close(&*listener);
        }

        /// The first subscriber a session declares writes no word of the rows of the engine's own
        /// tables, which no open writes: what a read that holds nothing of the session finds the
        /// subscriber by lies among the words an open writes, and its row in the session's tables.
        /// The CONTROL is the rest of the arena, which the declaration writes. Turned red by a list
        /// of the subscribers kept in those rows, whose page a session of one subscriber then holds
        /// for it.
        #[cfg(all(wz_rows_apart, wz_pushes_apart))]
        #[test]
        fn a_first_subscriber_writes_none_of_the_rows_of_the_engines_own_tables() {
            use super::words_of;
            static DIALS: Recorded = Recorded::new(true);
            let (listener, dialler, plan) = dialled(&DIALS);
            let mut at = Engine::arena_at();
            let mut rows = None;
            for row in plan.rows() {
                let span = row.span().expect("within the address space");
                if row.part() == "session rows" {
                    rows = Some(at / 8..(at + span) / 8);
                }
                at += span;
            }
            let rows = rows.expect("the plan lays the engine's own tables' rows out");
            let arena = Engine::arena_at() / 8..at / 8;
            let words = |part: &core::ops::Range<usize>| words_of(&DIALS)[part.clone()].to_vec();
            let (rows_before, arena_before) = (words(&rows), words(&arena));
            subscribes(&dialler);
            assert_ne!(
                words(&arena),
                arena_before,
                "CONTROL: a row of the tables is written"
            );
            assert_eq!(words(&rows), rows_before, "the engine's own rows written");
            SessionDrive::close(&*dialler);
            SessionDrive::close(&*listener);
        }

        /// Put `payload` from `peer` until `heard` counts past `before`, at most until
        /// `within`: whether it was heard. A put made before the peer knows the subscriber is
        /// not sent, so the first is put again until one is heard.
        fn put_until_heard(
            peer: &Engine,
            payload: &[u8],
            heard: &AtomicUsize,
            within: Duration,
        ) -> bool {
            let before = heard.load(Ordering::SeqCst);
            let remote = PublishOptions::put().with_locality(Locality::Remote);
            let ends = Instant::now() + within;
            while Instant::now() < ends {
                peer.publish_on_wire_all(KEY, &WireKey::literal(), payload, &remote)
                    .expect("a put the link carries");
                let looked = Instant::now() + Duration::from_millis(50);
                while Instant::now() < looked {
                    if heard.load(Ordering::SeqCst) > before {
                        return true;
                    }
                    std::thread::sleep(Duration::from_millis(1));
                }
            }
            false
        }

        /// Run with `--ignored --nocapture` under the limits and the features of the build to
        /// read.
        #[test]
        #[ignore = "a measurement: prints the rows a listener writes as a peer puts to it"]
        fn print_the_rows_a_listener_writes_once_a_peer_puts_to_it() {
            for (name, limits) in [
                ("the build's limits", SessionLimits::defaults()),
                ("the pico preset's limits", pico_preset_limits()),
            ] {
                let config = listening_under(limits).with(|config| CoopConfig {
                    lease_ms: 60_000,
                    ..config
                });
                let batch_size = config.batch_size;
                let batch = usize::from(batch_size);
                let plan = host_plan(&config).expect("the limits lay an arena out");
                let policy = crate::engine::resolve_policy(&config);
                let listener = Engine::open_made_in(
                    host_links(LOOPBACK, host::TcpDial::DEFAULT).waited_by_owner(),
                    host::Clock,
                    host::Entropy,
                    config,
                    policy,
                    OpenKeyIds::none(),
                    crate::arena::OpenStorage {
                        memory: AnyMemory::of(&RECORDING_USE),
                        plan: crate::arena::PlanFrom::config(),
                    },
                )
                .expect("the session opens");
                let endpoint = crate::tests::listened(&listener)
                    .pop()
                    .expect("one port is bound");
                SessionDrive::start_read_task(&*listener).expect("the read task starts");
                print_resident(&std::format!("{name}, opened"), &plan, &RECORDING_USE);
                let heard = Arc::new(AtomicUsize::new(0));
                let count = heard.clone();
                listener
                    .declare_entity_on_wire(
                        KEY,
                        WireKey::literal(),
                        None,
                        ListenerAsk::subscriber(
                            Locality::Any,
                            SubscriberSink::shared(move |_sample: &SampleRef<'_>| {
                                count.fetch_add(1, Ordering::SeqCst);
                            }),
                        ),
                    )
                    .expect("the listener declares the subscriber");
                // The peer opens at the build's limits, whose faces the preset's ceilings refuse, on
                // the listener's batch.
                let peer = open_with(
                    client_config()
                        .with(|config| CoopConfig {
                            lease_ms: 60_000,
                            batch_size,
                            ..config
                        })
                        .asking(|asks| crate::OpenAsks {
                            zid: config_zid(0xc1),
                            ..asks
                        })
                        .dial(std::vec![endpoint]),
                );
                SessionDrive::start_read_task(&*peer).expect("the read task starts");
                for _ in 0..100 {
                    assert!(
                        put_until_heard(&peer, b"small", &heard, STALL),
                        "STALL: a small put was not heard"
                    );
                }
                print_resident(
                    &std::format!("{name}, a peer joined and 100 small puts heard"),
                    &plan,
                    &RECORDING_USE,
                );
                let half = std::vec![0x5a_u8; batch / 2];
                assert!(
                    put_until_heard(&peer, &half, &heard, STALL),
                    "STALL: a put of half a batch was not heard"
                );
                print_resident(
                    &std::format!("{name}, a put of {} B heard", half.len()),
                    &plan,
                    &RECORDING_USE,
                );
                // A put past one batch is fragmented, and the listener rejoins a message only up to
                // its reassembly limit (`PICO_FRAG_MAX_BYTES`, headers included): the put is sized
                // under it, so a put not heard is a stall and not the limit.
                let rejoined = limits.pico_frag_max_bytes().most().unwrap_or(usize::MAX);
                let fragmented = std::vec![0xa5_u8; batch.saturating_mul(2).min(rejoined.saturating_sub(HEADER_ROOM))];
                if fragmented.len() > batch {
                    assert!(
                        put_until_heard(&peer, &fragmented, &heard, STALL),
                        "STALL: a fragmented put of {} B was not heard",
                        fragmented.len()
                    );
                    print_resident(
                        &std::format!("{name}, a fragmented put of {} B heard", fragmented.len()),
                        &plan,
                        &RECORDING_USE,
                    );
                } else {
                    std::println!(
                        "{name}: no put past one batch of {batch} B fits the reassembly limit of {rejoined} B"
                    );
                }
                SessionDrive::close(&*peer);
                SessionDrive::close(&*listener);
            }
        }
    }

    /// An open of a listener over the system's fresh pages said zero makes no page of its links'
    /// slots or of their receive pool resident: it lays its arena over the block as it lies and
    /// writes no table whose empty rows are zero bytes, so of the arena only what the session uses is resident. The CONTROL is the
    /// same open over the same pages said not zero, which writes each of those tables zero, so
    /// every page of them is resident. Turned red by an open that writes its tables over memory
    /// said zero (`Arena::lend_zeroed_span`'s `self.zeroed`, the `zeroed` of the image's tail),
    /// by a pool whose making writes its heads (`CountedByteCells::within`), or by a block whose
    /// first write makes a huge page resident (`pages`'s `MADV_NOHUGEPAGE`).
    #[test]
    fn an_open_over_fresh_pages_leaves_its_links_buffers_unwritten() {
        let unwritten = pages_once_opened(&SAID_ZERO, &LINK_PARTS);
        assert!(
            unwritten.iter().all(|(whole, _)| *whole > 0),
            "each table spans whole pages: {unwritten:?}"
        );
        assert!(
            unwritten.iter().all(|(_, resident)| *resident == 0),
            "no page of the links' buffers is resident: {unwritten:?}"
        );
        let written = pages_once_opened(&SAID_WRITTEN, &LINK_PARTS);
        assert!(
            written.iter().all(|(whole, resident)| resident == whole),
            "CONTROL: an open over memory said not zero writes them: {written:?}"
        );
    }

    /// What the opens of a peer that listens and of one that dials it leave of their two blocks that
    /// is not zero, by part: the words of the parts of the image and of the arena's rows, and where
    /// in the block they lie. A part an open writes with the zeros its page came with is not among
    /// them, though its page is among the resident ones, printed first: what one run of the block
    /// would have to hold is the words, what the block holds today is the pages
    /// (`docs/size/steps/listener-face-at-open.md`, section 8.18). Run with
    /// `--ignored --nocapture` under the features of the build to read.
    #[cfg(feature = "threads")]
    #[test]
    #[ignore = "a measurement: prints the words two opens leave of their blocks, by part"]
    fn print_the_words_the_opens_of_two_sessions_leave_by_part() {
        static LISTENS: Recorded = Recorded::new(true);
        static DIALS: Recorded = Recorded::new(true);
        static DIALS_AGAIN: Recorded = Recorded::new(true);
        let opened = |memory: &'static Recorded, config: crate::tests::Stated| {
            let policy = crate::engine::resolve_policy(&config);
            wz_host_test_support::stack::paint();
            Engine::open_made_in(
                host_links(LOOPBACK, host::TcpDial::DEFAULT).waited_by_owner(),
                host::Clock,
                host::Entropy,
                config,
                policy,
                OpenKeyIds::none(),
                crate::arena::OpenStorage {
                    memory: AnyMemory::of(memory),
                    plan: crate::arena::PlanFrom::config(),
                },
            )
            .expect("the session opens")
        };
        let listens = listening();
        let batch_size = listens.batch_size;
        let listens_plan = host_plan(&listens).expect("the limits lay an arena out");
        let listener = opened(&LISTENS, listens);
        let endpoint = crate::tests::listened(&listener)
            .pop()
            .expect("one port is bound");
        wz_capi_port::SessionDrive::start_read_task(&*listener).expect("the read task starts");
        let dialling = |zid: u8| {
            super::super::client_config()
                .with(|config| CoopConfig {
                    whatami: WhatAmI::Peer,
                    max_faces: 0,
                    batch_size,
                    ..config
                })
                .asking(|asks| crate::OpenAsks {
                    zid: config_zid(zid),
                    ..asks
                })
                .dial(std::vec![endpoint.clone()])
        };
        let (dials, again) = (dialling(0xd1), dialling(0xd2));
        let dials_plan = host_plan(&dials).expect("the limits lay an arena out");
        let dialler = opened(&DIALS, dials);
        let second = opened(&DIALS_AGAIN, again);
        for (role, memory, plan) in [
            ("listens", &LISTENS, &listens_plan),
            ("dials", &DIALS, &dials_plan),
        ] {
            print_words(role, memory, plan);
        }
        print_kinds(&DIALS, &DIALS_AGAIN);
        wz_capi_port::SessionDrive::close(&*second);
        wz_capi_port::SessionDrive::close(&*dialler);
        wz_capi_port::SessionDrive::close(&*listener);
    }

    /// Print the resident pages of the last block `memory` gave, laid out by `plan`, and the words of
    /// each of its parts that are not zero.
    #[cfg(feature = "threads")]
    fn print_words(role: &str, memory: &Recorded, plan: &ArenaPlan) {
        use crate::engine::image_layout::{block_parts, parts_of_the_image};

        const WORD: usize = core::mem::size_of::<u64>();
        let words = words_of(memory);
        let resident = resident_pages(memory).iter().filter(|held| **held).count();
        let pages = written_pages(memory);
        std::println!(
            "open-pages: {role} {} pages written {pages:?}, {} read alone",
            pages.len(),
            resident.saturating_sub(pages.len()),
        );
        let image = parts_of_the_image();
        // A field whose own fields are listed is left to them.
        let whole = |level: &str| image.iter().any(|part| part.level == level);
        let mut parts: Vec<(std::string::String, usize, usize)> = image
            .iter()
            .map(|part| {
                let name = match part.level {
                    "image" => std::string::String::from(part.name),
                    level => std::format!("{level}.{}", part.name),
                };
                (name, part.from, part.to)
            })
            .filter(|(name, ..)| !whole(name))
            .collect();
        let reserved = plan.reserved_bytes().expect("within the address space");
        let [_, mut at, rows_at, block] = block_parts(reserved);
        for row in plan.rows() {
            let span = row.span().expect("within the address space");
            parts.push((std::format!("arena: {}", row.part()), at, at + span));
            at += span;
        }
        parts.push(("past the arena: rows and keys".into(), rows_at, block));
        let mut all = 0_usize;
        for (name, from, to) in parts {
            let held: Vec<usize> = (from / WORD..to.div_ceil(WORD))
                .filter(|at| words.get(*at).is_some_and(|word| *word != 0))
                .collect();
            let (Some(first), Some(last)) = (held.first(), held.last()) else {
                continue;
            };
            all += held.len();
            // Words beside one another are one run.
            let mut runs = std::vec![(*first, *first)];
            for at in &held {
                match runs.last_mut() {
                    Some(run) if at - run.1 <= 1 => run.1 = *at,
                    _ => runs.push((*at, *at)),
                }
            }
            let shown: Vec<std::string::String> = runs
                .iter()
                .map(|(start, end)| std::format!("{}+{}", start * WORD, (end + 1 - start) * WORD))
                .collect();
            std::println!(
                "open-words: {role} {name} at {from} bytes {} words {} pages {}-{} runs {}",
                to - from,
                held.len(),
                first * WORD / pages::page_bytes(),
                last * WORD / pages::page_bytes(),
                shown.join(","),
            );
        }
        std::println!("open-words: {role} all {all} words, {} B", all * WORD);
    }

    /// Print each word the last block `one` gave holds that is not zero, by what it is against the word
    /// at the same place of `other`'s, the block of a session opened alike: what a frame left there
    /// (`wz_host_test_support::stack::PAINT` at one byte in both); a place in its own block,
    /// which where the block starts gives again; the same value in both, which one place of the
    /// process could hold; or the session's own.
    #[cfg(feature = "threads")]
    fn print_kinds(one: &Recorded, other: &Recorded) {
        use wz_host_test_support::stack::PAINT;
        let bounds = |memory: &Recorded| {
            let base = memory.block[0].load(Ordering::SeqCst) as u64;
            base..base + memory.block[1].load(Ordering::SeqCst) as u64
        };
        let (here, there) = (bounds(one), bounds(other));
        for (at, (word, twin)) in words_of(one).into_iter().zip(words_of(other)).enumerate() {
            let kind = match word {
                0 => continue,
                word if word
                    .to_ne_bytes()
                    .iter()
                    .zip(twin.to_ne_bytes())
                    .any(|(byte, of_twin)| *byte == PAINT && of_twin == PAINT) =>
                {
                    std::format!("frame {word:#x} {twin:#x}")
                }
                word if here.contains(&word) => {
                    std::format!("place {}", word - here.start)
                }
                word if word == twin => std::format!("same {word:#x}"),
                word => std::format!("own {word:#x} {twin:#x}"),
            };
            let apart = here.contains(&word) && twin.wrapping_sub(there.start) != word - here.start;
            std::println!(
                "open-word: {} {kind}{}",
                at * core::mem::size_of::<u64>(),
                if apart { " apart" } else { "" },
            );
        }
    }

    /// The pages of the last block `memory` gave that the process wrote, by index: present and its own
    /// (bits 63 and 56 of a page's entry of `/proc/self/pagemap`), where a page only read is the
    /// system's shared page of zeros, which `resident_pages` counts too.
    #[cfg(feature = "threads")]
    fn written_pages(memory: &Recorded) -> Vec<usize> {
        use std::os::unix::fs::FileExt;

        let (first, page) = (memory.block[0].load(Ordering::SeqCst), pages::page_bytes());
        let map = std::fs::File::open("/proc/self/pagemap").expect("the process's page map");
        let mut entry = [0_u8; 8];
        (0..memory.block[1].load(Ordering::SeqCst).div_ceil(page))
            .filter(|index| {
                map.read_exact_at(&mut entry, ((first / page + index) * 8) as u64)
                    .expect("the page's entry");
                let word = u64::from_ne_bytes(entry);
                word >> 63 == 1 && (word >> 56) & 1 == 1
            })
            .collect()
    }

    /// The words of the last block `memory` gave, a page never written read as zeros. They are the
    /// system's copy (`/proc/self/mem`), so a session at work is read with no reference to its bytes.
    #[cfg(feature = "threads")]
    fn words_of(memory: &Recorded) -> Vec<u64> {
        use std::os::unix::fs::FileExt;

        let (base, page) = (memory.block[0].load(Ordering::SeqCst), pages::page_bytes());
        let copy = std::fs::File::open("/proc/self/mem").expect("the process's memory");
        let mut bytes = std::vec![0_u8; page];
        let mut words = Vec::new();
        for (index, held) in resident_pages(memory).into_iter().enumerate() {
            bytes.fill(0);
            if held {
                copy.read_exact_at(&mut bytes, (base + index * page) as u64)
                    .expect("the page is read");
            }
            words.extend(
                bytes
                    .as_chunks::<8>()
                    .0
                    .iter()
                    .map(|word| u64::from_ne_bytes(*word)),
            );
        }
        words
    }

    /// The gets, publishers and keys a host's session may hold are address alone at its open: over the
    /// system's fresh pages it makes the same pages of its block resident as one that states the few of
    /// a microcontroller's image. Turned red by an open that writes a row, or by a table that lies
    /// among what an open writes.
    #[cfg(feature = "host-pages")]
    #[test]
    fn the_rows_a_session_may_declare_are_address_alone_at_the_open() {
        use wz_session_core::limit_binding::Quota;
        static FEW: Recorded = Recorded::new(true);
        static MANY: Recorded = Recorded::new(true);
        let mut few = SessionLimits::defaults();
        few.select_max_pending_queries(Quota::at_most(24))
            .and_then(|()| few.select_max_publishers(Quota::at_most(100)))
            .and_then(|()| few.select_max_declared_keyexprs(Quota::at_most(332)))
            .expect("the build's domain holds it");
        let opened = |memory: &'static Recorded, limits| {
            let config = listening_under(limits);
            let policy = crate::engine::resolve_policy(&config);
            let engine = Engine::open_made_in(
                host_links(LOOPBACK, host::TcpDial::DEFAULT).waited_by_owner(),
                host::Clock,
                host::Entropy,
                config,
                policy,
                OpenKeyIds::none(),
                crate::arena::OpenStorage {
                    memory: AnyMemory::of(memory),
                    plan: crate::arena::PlanFrom::config(),
                },
            )
            .expect("the session opens");
            let pages: Vec<usize> = resident_pages(memory)
                .into_iter()
                .enumerate()
                .filter_map(|(at, resident)| resident.then_some(at))
                .collect();
            drop(engine);
            pages
        };
        let keys = |limits| {
            crate::arena::entity_rows(limits)
                .expect("under the build's")
                .keyexprs
        };
        assert!(
            keys(&SessionLimits::defaults()) > keys(&few),
            "CONTROL: the session holds more"
        );
        let few = opened(&FEW, few);
        let many = opened(&MANY, SessionLimits::defaults());
        assert_eq!(many, few, "the pages resident");
    }

    /// The rows the peers of a session may declare, or ask it to remember, are address alone at its
    /// open: none of their pages is resident, and every other row of the arena is as long as in a
    /// session that bounds a peer by 256 declarations and 16 Interests. The CONTROL is that the rows of the bound are the larger. Turned red
    /// by an open that writes the rows, or by a table beside them sized by the same limit.
    #[cfg(feature = "host-pages")]
    #[test]
    fn the_rows_the_peers_may_declare_are_address_alone_at_the_open() {
        use wz_session_core::limit_binding::Quota;
        static ZERO: Recorded = Recorded::new(true);
        const POOLS: [&str; 2] = ["peer declaration pools", "peer interest pool"];
        let kinds = if wz_session_core::peer_tables::KEEPS_INTEREST_ROWS {
            &POOLS[..]
        } else {
            &POOLS[..1]
        };
        for (whole, resident) in pages_once_opened(&ZERO, kinds) {
            assert!(whole > 0, "CONTROL: the rows span whole pages");
            assert_eq!(resident, 0, "a page of {whole} bytes of rows is resident");
        }
        let mut few = SessionLimits::defaults();
        few.select_max_remote_decls(Quota::at_most(256))
            .and_then(|()| few.select_max_inbound_sub_interests(Quota::at_most(16)))
            .expect("the build's domain holds it");
        let rows_of = |limits: SessionLimits| -> Vec<(&str, Option<usize>)> {
            let plan = host_plan(&listening_under(limits)).expect("the limits lay an arena out");
            plan.rows().map(|row| (row.part(), row.span())).collect()
        };
        let of = |rows: &[(&str, Option<usize>)], pools: bool| -> Vec<Option<usize>> {
            rows.iter()
                .filter(|(part, _)| POOLS.contains(part) == pools)
                .map(|(_, span)| *span)
                .collect()
        };
        let (every, few) = (rows_of(SessionLimits::defaults()), rows_of(few));
        assert_eq!(of(&every, false), of(&few, false), "the other rows");
        assert!(of(&every, true) >= of(&few, true), "CONTROL: {every:?}");
    }

    /// An open makes no page of the rows of the engine's own tables resident, whole pages of which
    /// lie in the arena: the operations' plans among them, and the queries held past them.
    /// The CONTROL is the same open over pages said not zero, which writes the arena zero. Turned
    /// red by a table's maker that writes its rows, or by a field the open writes laid among them.
    #[cfg(all(wz_rows_apart, wz_plans))]
    #[test]
    fn an_open_leaves_the_rows_of_the_engines_own_tables_unwritten() {
        static ZERO: Recorded = Recorded::new(true);
        static WRITTEN: Recorded = Recorded::new(false);
        const ROWS: &[&str] = &[
            "session rows",
            #[cfg(feature = "queryable")]
            "queries held",
        ];
        for (whole, resident) in pages_once_opened(&ZERO, ROWS) {
            assert!(whole > 0, "CONTROL: whole pages");
            assert_eq!(resident, 0, "a page of the rows is resident");
        }
        for (whole, resident) in pages_once_opened(&WRITTEN, ROWS) {
            assert_eq!(whole, resident, "CONTROL: written whole");
        }
    }
}

/// A session's shape over the host's links that open no stream (its UDP socket alone) is one of datagrams alone whatever its config
/// names, as an open reads it, so the region a build of such links lays out admits a config that
/// dials a stream (which those links refuse before any buffer is claimed) and holds its slots at
/// UDP's link MTU; over links that open streams the shape is the config's (CONTROL). Turned red by
/// `PlanShape::over` keeping the config's streams, or by `links_open_streams` reading another
/// constant than the stack's.
#[test]
fn a_shape_over_links_of_datagrams_alone_opens_no_stream() {
    use crate::arena::links_open_streams;

    type Datagrams = <wz_runtime_coop::ip_stack::IpLinks<
        host::UdpSocket,
        wz_runtime_coop::stream_link::NoDial,
        wz_runtime_coop::stream_link::NoDial,
        wz_runtime_coop::group_transport::NoGroups,
        crate::LinkCount,
    > as crate::ComposedLinks>::Drawing<host::Entropy>;
    assert!(
        links_open_streams::<HostLinks>(),
        "CONTROL: the host's links dial tcp/"
    );
    assert!(!links_open_streams::<Datagrams>());
    let tcp = client_config()
        .with(|config| CoopConfig {
            batch_size: 2_048,
            max_faces: 0,
            ..config
        })
        .dial(vec!["tcp/127.0.0.1:7447".to_owned()]);
    let shape = tcp.shape();
    assert!(shape.streams, "CONTROL: the config names a stream");
    assert_eq!(shape.over::<HostLinks>(), shape, "CONTROL");
    assert_eq!(shape.over::<Datagrams>(), shape.datagrams_only());
}
