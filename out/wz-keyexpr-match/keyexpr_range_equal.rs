// SCE-GENERATED — DO NOT EDIT
// source-hash: 4197a45a412fd20785b51fdf846ef25d4ab650a2c830c9c950da4ef8bfba6a51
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
pub const SCE_DOCUMENT_DIGEST: u64 = 0x4197a45a412fd207;

#[allow(clippy::all)]
#[allow(unused_assignments)]
#[inline]
pub fn keyexpr_range_equal(a: &[u8], a_start: u32, a_end: u32, b: &[u8], b_start: u32, b_end: u32) -> bool {
    if a_end > a.len() as u32 {
        return false;
    }
    if b_end > b.len() as u32 {
        return false;
    }
    let mut i: u32 = a_start;
    let mut j: u32 = b_start;
    while i < a_end && j < b_end {
        if sce_forge_runtime::algorithm::proven::at(&a, i) != sce_forge_runtime::algorithm::proven::at(&b, j) {
            return false;
        }
        i = sce_forge_runtime::algorithm::proven::add::<u32>(i, 1);
        j = sce_forge_runtime::algorithm::proven::add::<u32>(j, 1);
    }
    return i == a_end && j == b_end;
}