// SCE-GENERATED — DO NOT EDIT
// source-hash: ebdf1babfc02e05f73a04f3a196f37c023f64c3975eeb77023ebd15db11c27f2
// source: keyexpr_chunk_kind.scxml
// SCE-MAP: keyexpr_chunk_kind.scxml:12 :: _forge_body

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
pub const SCE_DOCUMENT_DIGEST: u64 = 0xebdf1babfc02e05f;

#[allow(clippy::all)]
#[allow(unused_assignments)]
pub fn keyexpr_chunk_kind(k: &[u8], s: u32, e: u32) -> u8 {
    if e as usize > k.len() {
        return 0;
    }
    if s >= e {
        return 0;
    }
    if sce_forge_runtime::algorithm::proven::at(&k, s as i128) == 64 {
        return 3;
    }
    if sce_forge_runtime::algorithm::proven::at(&k, s as i128) != 42 {
        return 0;
    }
    let s1: u32 = sce_forge_runtime::algorithm::proven::u32::add(s, 1);
    if s1 >= e {
        return 1;
    }
    if sce_forge_runtime::algorithm::proven::at(&k, s1 as i128) != 42 {
        return 0;
    }
    let s2: u32 = sce_forge_runtime::algorithm::proven::u32::add(s1, 1);
    if s2 >= e {
        return 2;
    }
    return 0;
}