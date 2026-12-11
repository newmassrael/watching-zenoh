// SCE-GENERATED — DO NOT EDIT
// source-hash: 3add2635936850d355f2af1b02664b0785b6e4c8a59233150b31b1d4171b7f5e
// source: held_sample_cell.scxml
// SCE-MAP: held_sample_cell.scxml:21 :: _forge_body

// SCE Forge: Auto-generated from Extended SCXML (sce:kind="algorithm")
// Runtime: none
// Do not edit — regenerate from the source SCXML file.
//
// RFC §synth-5-A: pure synchronous function with bounded loops. Free
// function, no instance state. `#![no_std]`-clean when no `bytes`
// parameter (this fixture: no_std_clean = true).

/// The digest of the document this unit is generated from (docs/adr/0174): a unit
/// that names this one by its path is held to it where the two are compiled.
#[allow(dead_code)]
pub const SCE_DOCUMENT_DIGEST: u64 = 0x3add2635936850d3;

#[allow(clippy::all)]
#[allow(unused_assignments)]
#[inline]
pub fn held_sample_cell(len: u64, cell_size: u64, head: u64, count: u64, cells: u64) -> Option<u64> {
    if len > cell_size || count >= cells {
        return None;
    }
    let room: u64 = u64::wrapping_sub(cells, count);
    if head >= room {
        return Some(u64::wrapping_sub(head, room));
    }
    return Some(u64::wrapping_add(head, count));
}