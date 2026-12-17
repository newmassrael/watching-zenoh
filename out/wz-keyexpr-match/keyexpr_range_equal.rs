// SCE-GENERATED — DO NOT EDIT
// source-hash: 5d9b35fe4f81cb23a2c2b39ad376fd72d57b39f45a9f4d74010ecb4a6c04ba49
// source: keyexpr_range_equal.scxml
// SCE-MAP: keyexpr_range_equal.scxml:11 :: _forge_body

// SCE Forge: Auto-generated from Extended SCXML (sce:kind="algorithm")
// Runtime: sce_forge_runtime
// Do not edit — regenerate from the source SCXML file.
//
// RFC §synth-5-A: pure synchronous function with bounded loops. Free
// function, no instance state. `#![no_std]`-clean when no `bytes`
// parameter (this fixture: no_std_clean = false).

/// The digest of the document this unit is generated from (docs/adr/0174): a unit
/// that names this one by its path is held to it where the two are compiled.
#[allow(dead_code)]
pub const SCE_DOCUMENT_DIGEST: u64 = 0x5d9b35fe4f81cb23;

#[allow(clippy::all)]
#[allow(unused_assignments)]
pub fn keyexpr_range_equal(a: &[u8], a_start: u32, a_end: u32, b: &[u8], b_start: u32, b_end: u32) -> bool {
    if a_end as usize > a.len() {
        return false;
    }
    if b_end as usize > b.len() {
        return false;
    }
    let mut i: u32 = a_start;
    let mut j: u32 = b_start;
    while i < a_end && j < b_end {
        if sce_forge_runtime::algorithm::proven::at(&a, i as i128) != sce_forge_runtime::algorithm::proven::at(&b, j as i128) {
            return false;
        }
        i = sce_forge_runtime::algorithm::proven::u32::add(i, 1);
        j = sce_forge_runtime::algorithm::proven::u32::add(j, 1);
    }
    return i == a_end && j == b_end;
}