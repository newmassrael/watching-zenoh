// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
//! The plan of the build, stated by the compiler for the target it builds for: the pools the first
//! object reserves and the block an open by each of the build's regions asks, in a section of the
//! library's archive no image loads (`.wz_plan_record`). A host that cannot run the library reads it
//! there (`scripts/lib/wz_node.py`), where one that can asks `zext_config_get_plan`.
//!
//! The numbers are the open's own: the block is the layout it asks its memory for
//! (`Engine::image_block_layout`), a region's bytes are what its claim is held to
//! (`crate::session_region::region_for`) and the pools are the plan the first object reserves.
//!
//! The section is written by the assembler, with no flags: one an attribute names
//! (`#[link_section]`) is allocated, and every image would load it.

use core::mem::size_of;

#[cfg(all(wz_preset_regions, not(wz_config_lays_out)))]
use core::alloc::Layout;
#[cfg(all(wz_preset_regions, not(wz_config_lays_out)))]
use wz_capi_coop::arena::{ArenaRefused, PlanShape, ShapeRegion};

/// The record's layout, which its reader checks first.
const VERSION: u64 = 1;
/// The words of its head, and of each entry after it.
const ROW: usize = 8;
/// Its head, and the entries it has room for: each shape of session a build opens, over each stack
/// of links.
const ROWS: usize = 1 + 24;

/// The record: its head, then its entries in the order an open asks their regions under the policy
/// the build opens by. The head is the version, the bytes of a pointer, the pools' bytes and
/// alignment, the sessions the build holds at once, the entries written and two words of zero. An
/// entry is:
///
/// - the stack of links, 0 the host's, 1 the program's transport and 2 both;
/// - the endpoints its sessions dial at most, 0 for sessions that dial none, which another that
///   dials some does not hold, as they admit one face more;
/// - the endpoints they listen on, how many of those are `udp/`, and the groups they join;
/// - the block's bytes and the alignment of a region's base for it, 0 for a shape the build lays
///   out no region for;
/// - the bytes of a region that holds it, 0 where the build takes none.
const RECORD: [[u64; ROW]; ROWS] = record();

const fn record() -> [[u64; ROW]; ROWS] {
    let mut rows = [[0; ROW]; ROWS];
    let [head, entries @ ..] = &mut rows;
    *head = [
        VERSION,
        size_of::<usize>() as u64,
        crate::process_pool::BUILT_BYTES as u64,
        crate::process_pool::SLOT_ALIGN as u64,
        wz_session_core::caps::HELD_SESSIONS as u64,
        written(entries),
        0,
        0,
    ];
    rows
}

/// Write the entries of the build's regions at the front of `rows`: how many.
#[cfg(all(wz_preset_regions, not(wz_config_lays_out)))]
const fn written(rows: &mut [[u64; ROW]]) -> u64 {
    let mut free = rows;
    let mut count: u64 = 0;
    let mut stack: u64 = 0;
    let mut stacks = crate::session::PLANNED_STACKS;
    // Each stack's regions are laid out for the same shapes, in this order.
    let laid_for = crate::session::preset_layouts(&crate::session::opening_limits());
    while let [regions, others @ ..] = stacks {
        let (mut left, _) = regions.regions().split_at(crate::session::PLANNED_SHAPES);
        let mut shapes: &[Result<PlanShape, ArenaRefused>] = &laid_for;
        while let ([region, rest @ ..], [shape, after @ ..]) = (left, shapes) {
            assert!(!free.is_empty(), "the plan record has no room for a region");
            let held = free;
            free = match held.split_first_mut() {
                Some((place, others)) => {
                    *place = entry(stack, shape, region);
                    others
                }
                None => &mut [],
            };
            count = count.saturating_add(1);
            left = rest;
            shapes = after;
        }
        stack = stack.saturating_add(1);
        stacks = others;
    }
    count
}

/// None in a build whose config may lay its session out: the door plans those.
#[cfg(not(all(wz_preset_regions, not(wz_config_lays_out))))]
const fn written(_: &mut [[u64; ROW]]) -> u64 {
    0
}

#[cfg(all(wz_preset_regions, not(wz_config_lays_out)))]
const fn entry(
    stack: u64,
    shape: &Result<PlanShape, ArenaRefused>,
    region: &Result<ShapeRegion, ArenaRefused>,
) -> [u64; ROW] {
    let (Ok(shape), Ok(region)) = (shape, region) else {
        return [stack, 0, 0, 0, 0, 0, 0, 0];
    };
    #[cfg(feature = "udp-listen")]
    let udp_listens = shape.udp_listens;
    #[cfg(not(feature = "udp-listen"))]
    let udp_listens = 0;
    let block =
        crate::session::Engine::image_block_layout(region, &crate::session::opening_limits());
    let (bytes, align, region_bytes) = match block {
        Some(block) => placed(block),
        None => (0, 0, 0),
    };
    [
        stack,
        shape.dials as u64,
        shape.listens as u64,
        udp_listens as u64,
        shape.groups as u64,
        bytes as u64,
        align as u64,
        region_bytes as u64,
    ]
}

/// The bytes of `block`, the alignment of a region's base for it and the bytes of that region.
#[cfg(all(
    wz_preset_regions,
    not(wz_config_lays_out),
    feature = "object-pool-region"
))]
const fn placed(block: Layout) -> (usize, usize, usize) {
    match crate::session_region::region_for(block) {
        Some((bytes, align)) => (block.size(), align, bytes),
        None => (block.size(), block.align(), 0),
    }
}

/// See the twin of a build that takes a region.
#[cfg(all(
    wz_preset_regions,
    not(wz_config_lays_out),
    not(feature = "object-pool-region")
))]
const fn placed(block: Layout) -> (usize, usize, usize) {
    (block.size(), block.align(), 0)
}

// Objects of ELF alone have the section: a host runs the libraries of the others it builds for.
#[cfg(wz_plan_record)]
macro_rules! rows {
    ($($row:literal)*) => {
        core::arch::global_asm!(
            ".pushsection .wz_plan_record,\"\",%progbits",
            ".balign 8",
            ".ascii \"WZPLAN\\0\\0\"",
            $(rows!(@words $row),)*
            ".popsection",
            $(
                const RECORD[$row][0],
                const RECORD[$row][1],
                const RECORD[$row][2],
                const RECORD[$row][3],
                const RECORD[$row][4],
                const RECORD[$row][5],
                const RECORD[$row][6],
                const RECORD[$row][7],
            )*
        );
    };
    (@words $row:literal) => {
        ".8byte {}, {}, {}, {}, {}, {}, {}, {}"
    };
}

#[cfg(wz_plan_record)]
rows!(0 1 2 3 4 5 6 7 8 9 10 11 12 13 14 15 16 17 18 19 20 21 22 23 24);

#[cfg(test)]
mod tests {
    use super::*;

    /// The head of the record: what a reader checks, and the pools of the build's counts. Turned
    /// red by a word out of its place, or an entry counted that is not written.
    #[test]
    fn the_records_head_states_the_build() {
        let [[version, pointer, pools, align, sessions, entries, rest @ ..], rows @ ..] = RECORD;
        assert_eq!((version, pointer), (VERSION, size_of::<usize>() as u64));
        assert!(pools > 0, "the build's counts make pools");
        assert_eq!(align, crate::process_pool::SLOT_ALIGN as u64);
        assert_eq!(sessions, wz_session_core::caps::HELD_SESSIONS as u64);
        assert_eq!(
            entries > 0,
            cfg!(all(wz_preset_regions, not(wz_config_lays_out))),
            "{entries}"
        );
        let past = rows.iter().skip(entries as usize).chain([&[0; ROW]]);
        assert!(past.flatten().chain(&rest).all(|word| *word == 0));
    }

    /// The first entry over the host's links that admits a config's session states what the door
    /// plans of it, and the test says the block, which is what the build's open takes. Turned red by
    /// a record of another block than the open asks.
    #[cfg(all(wz_preset_regions, not(wz_config_lays_out), feature = "link-tcp"))]
    #[test]
    fn the_record_states_the_block_the_door_plans() {
        use super::super::tests::{asked, loaned};
        use crate::result::Z_OK;

        let mut dialling = crate::config::ConfigState::default();
        let to = "tcp/192.0.2.1:7447";
        assert_eq!(dialling.insert(crate::Z_CONFIG_CONNECT_KEY, to), Z_OK);
        let mut configs = std::vec![(dialling, 1, 0)];
        if cfg!(feature = "peer") {
            let mut listening = crate::config::ConfigState::default();
            let at = "tcp/127.0.0.1:7447";
            assert_eq!(listening.insert(crate::Z_CONFIG_LISTEN_KEY, at), Z_OK);
            configs.push((listening, 0, 1));
        }
        for (cfg, dials, listens) in &configs {
            let (code, plan) = asked(&loaned(cfg));
            assert_eq!(code, Z_OK);
            let entry = RECORD
                .iter()
                .skip(1)
                .find(|[stack, dialled, listened, ..]| {
                    let dials_as = (*dialled > 0) == (*dials > 0) && dialled >= dials;
                    *stack == 0 && dials_as && listened == listens
                })
                .expect("a region of the build admits it");
            let mut stated = [plan.session_bytes, plan.session_align, 0];
            if cfg!(feature = "object-pool-region") {
                stated = [plan.session_bytes, plan.region_align, plan.region_bytes];
            }
            assert_eq!(entry[5..], stated.map(|bytes| bytes as u64), "{entry:?}");
            std::println!(
                "session block: dials={dials} listens={listens} bytes={}",
                plan.session_bytes
            );
        }
    }
}
