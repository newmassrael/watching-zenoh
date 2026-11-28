// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What an open over the host's links on the host's clock reserves: the arena of a session that
//! listens, at the build's limits and at the pico preset's, as the engine plans it
//! (`tests::arena::plan_over`). The host's own links and clock are the subject: the cells their
//! links take, the rooms of their waits and the runtime's span over their clock are what a program
//! on the host reserves, which an open in the simulated world, over links and a clock of the
//! world's, does not measure.

use wz_runtime_posix::PosixClock;
use wz_session_core::limit_binding::LimitValue;
use wz_session_core::limits::{SessionLimits, SESSION_LIMITS};

use super::arena::{pico_preset_limits, plan_over};
use super::{client_config, PosixLinks};
use crate::arena::{ArenaPlan, ArenaRefused, HeldPlaces};
use crate::CoopConfig;

/// The arena an open of `config` over the host's links reserves, with no place of the ABI's.
fn host_plan(config: &CoopConfig) -> Result<ArenaPlan, ArenaRefused> {
    plan_over::<PosixLinks, PosixClock>(config, &HeldPlaces::NONE)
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
