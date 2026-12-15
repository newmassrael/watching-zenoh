// SCE-GENERATED — DO NOT EDIT
// source-hash: d0abec69ba9dd6e9af9cf9c53e7ccb5fba1fa8cdc6d36a8bcf2c1d7d7e3353ef
// source: keyexpr_chunk_end.scxml
// SCE-MAP: keyexpr_chunk_end.scxml:10 :: _forge_body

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
pub const SCE_DOCUMENT_DIGEST: u64 = 0xd0abec69ba9dd6e9;

#[allow(clippy::all)]
#[allow(unused_assignments)]
pub fn keyexpr_chunk_end(k: &[u8], s: u32) -> u32 {
    let n: u32 = k.len() as u32;
    if s as usize > k.len() {
        return n;
    }
    let mut i: u32 = s;
    while (i as usize) < k.len() && sce_forge_runtime::algorithm::proven::at(&k, i as i128) != 47 {
        i = sce_forge_runtime::algorithm::proven::u32::add(i, 1);
    }
    return i;
}