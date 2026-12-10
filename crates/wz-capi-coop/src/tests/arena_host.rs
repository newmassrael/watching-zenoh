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
use crate::arena::{ArenaPlan, ArenaRefused, HeldPlaces};
use crate::CoopConfig;

/// The arena an open of `config` over the host's links reserves, with no place of the ABI's.
fn host_plan(config: &CoopConfig) -> Result<ArenaPlan, ArenaRefused> {
    plan_over::<HostLinks, host::Clock>(config, &HeldPlaces::NONE)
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
    let config = CoopConfig {
        endpoints: vec!["udp/10.0.2.2:7447".to_owned()],
        max_faces: 0,
        batch_size: u16::try_from(limits.pico_unicast_batch_bytes()).unwrap_or(u16::MAX),
        limits,
        ..client_config()
    };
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
fn listener_config(limits: SessionLimits) -> Option<CoopConfig> {
    use crate::arena::{admitted_faces, admitted_handshakes};

    Some(CoopConfig {
        listen: vec!["tcp/127.0.0.1:0".to_owned()],
        max_faces: admitted_faces(&limits).ok()?,
        accept_pending: admitted_handshakes(&limits).ok()?,
        limits,
        ..client_config()
    })
}

/// The bytes the arena of a session that listens under `limits` reserves, `None` when the build
/// lays none out for them.
fn listener_bytes(limits: SessionLimits) -> Option<usize> {
    host_plan(&listener_config(limits)?).ok()?.reserved_bytes()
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
    not(wz_on_use),
    any(target_os = "linux", target_os = "android")
))]
mod resident {
    use core::alloc::Layout;
    use core::ptr::NonNull;
    use core::sync::atomic::{AtomicUsize, Ordering};

    use wz_host_sync::pages;
    use wz_runtime_posix::host;
    use wz_session_core::limits::SessionLimits;
    use wz_session_core::WhatAmI;

    use super::super::{config_zid, host_links, Engine, LOOPBACK};
    use super::{host_plan, listener_config};
    use crate::arena::ArenaMemory;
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
    /// while none is open: each link's transmit ring, written by nothing until a link sends.
    const SLOT_PARTS: [&str; 1] = ["link transmit slots"];

    /// The row of the receive pool's buffers, each behind the head that counts its holders: the
    /// open writes every head (`CountedByteCells::within`), so a page of a buffer is resident
    /// for each head it holds and no other.
    const RECEIVE_PART: &str = "link receive buffers";

    /// A peer that listens with the faces and handshakes the build admits, on the largest batch
    /// it admits, so the tables of buffers span many pages.
    fn listening() -> CoopConfig {
        let limits = SessionLimits::defaults();
        CoopConfig {
            whatami: WhatAmI::Peer,
            zid: config_zid(0x6e),
            batch_size: u16::try_from(limits.pico_unicast_batch_bytes()).unwrap_or(u16::MAX),
            ..listener_config(limits).expect("the build admits its own faces")
        }
    }

    /// The bytes of the whole pages of each of the rows `parts` names and the bytes of them that
    /// are resident, a pair for each in the order named, and the count of the receive pool's
    /// buffers, once [`listening`] is opened over `memory`. The arena is the block's last bytes,
    /// after the session's image (`image::take_block`), its rows in the plan's order.
    fn pages_once_opened(
        memory: &'static Recorded,
        parts: &[&str],
    ) -> (Vec<(usize, usize)>, usize) {
        let plan = host_plan(&listening()).expect("the build's limits lay an arena out");
        let reserved = plan.reserved_bytes().expect("within the address space");
        let config = listening();
        let policy = crate::engine::resolve_policy(&config);
        let engine = Engine::open_in(
            host_links(LOOPBACK, host::TcpDial::DEFAULT).waited_by_owner(),
            host::Clock,
            host::Entropy,
            config,
            policy,
            OpenKeyIds::none(),
            memory,
        )
        .expect("the session opens");
        assert_eq!(engine.arena_bytes(), reserved, "the open reserves its plan");
        let (base, block) = (
            memory.block[0].load(Ordering::SeqCst),
            memory.block[1].load(Ordering::SeqCst),
        );
        let page = pages::page_bytes();
        let mut at = base + block - reserved;
        let mut read = std::vec![None; parts.len()];
        let mut receive_cells = 0;
        for row in plan.rows() {
            let span = row.span().expect("within the address space");
            if row.part() == RECEIVE_PART {
                receive_cells = row.count;
            }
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
        }
        drop(engine);
        let read = read
            .into_iter()
            .map(|pair| pair.expect("the plan lays each table out"))
            .collect();
        (read, receive_cells)
    }

    /// An open of a listener over the system's fresh pages said zero makes no page of its links'
    /// slots resident and, of the receive pool's buffers, only the page each buffer's head lies
    /// in: it lays its arena over the block as it lies and writes no table whose empty rows are
    /// zero bytes, so of the arena only what the session uses is resident. The CONTROL is the
    /// same open over the same pages said not zero, which writes each of those tables zero, so
    /// every page of them is resident. Turned red by an open that writes its tables over memory
    /// said zero (`Arena::cell_spans`'s `self.zeroed`, the `zeroed` of the image's tail),
    /// or by a block whose first write makes a huge page resident (`pages`'s
    /// `MADV_NOHUGEPAGE`).
    #[test]
    fn an_open_over_fresh_pages_leaves_its_links_buffers_unwritten() {
        let page = pages::page_bytes();
        let (slots, _) = pages_once_opened(&SAID_ZERO, &SLOT_PARTS);
        assert!(
            slots.iter().any(|(whole, _)| *whole > 0),
            "the slots span whole pages: {slots:?}"
        );
        assert!(
            slots.iter().all(|(_, resident)| *resident == 0),
            "no page of the links' slots is resident: {slots:?}"
        );
        let (receive, cells) = pages_once_opened(&SAID_ZERO, &[RECEIVE_PART]);
        assert!(cells > 0, "the plan lays a receive pool out");
        assert!(
            receive[0].1 <= cells * page,
            "a page of the receive pool for each head at most: {receive:?}, {cells} cells"
        );
        let (written, _) = pages_once_opened(&SAID_WRITTEN, &[SLOT_PARTS[0], RECEIVE_PART]);
        assert!(
            written.iter().all(|(whole, resident)| resident == whole),
            "CONTROL: an open over memory said not zero writes them: {written:?}"
        );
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
    use crate::arena::{links_open_streams, PlanShape};

    type Datagrams = wz_runtime_coop::ip_stack::IpLinks<
        host::UdpSocket,
        wz_runtime_coop::stream_link::NoDial,
        wz_runtime_coop::stream_link::NoDial,
        wz_runtime_coop::group_transport::NoGroups,
        crate::LinkCount,
    >;
    assert!(
        links_open_streams::<HostLinks>(),
        "CONTROL: the host's links dial tcp/"
    );
    assert!(!links_open_streams::<Datagrams>());
    let tcp = CoopConfig {
        endpoints: vec!["tcp/127.0.0.1:7447".to_owned()],
        batch_size: 2_048,
        max_faces: 0,
        ..client_config()
    };
    let shape = PlanShape::of(&tcp);
    assert!(shape.streams, "CONTROL: the config names a stream");
    assert_eq!(shape.over::<HostLinks>(), shape, "CONTROL");
    assert_eq!(shape.over::<Datagrams>(), shape.datagrams_only());
}
