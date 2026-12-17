// SCE-GENERATED — DO NOT EDIT
// source-hash: 88589b5f0058c5b3c3b1a0a83a3de5b4de06bb0502305304636517b9d77301fe
// source: keyexpr_has_dsl.scxml
// SCE-MAP: keyexpr_has_dsl.scxml:10 :: _forge_body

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
pub const SCE_DOCUMENT_DIGEST: u64 = 0x88589b5f0058c5b3;

#[allow(clippy::all)]
#[allow(unused_assignments)]
pub fn keyexpr_has_dsl(k: &[u8], s: u32, e: u32) -> bool {
    if e as usize > k.len() {
        return false;
    }
    let mut i: u32 = s;
    while i < e {
        if sce_forge_runtime::algorithm::proven::at(&k, i as i128) == 36 {
            let i1: u32 = sce_forge_runtime::algorithm::proven::u32::add(i, 1);
            if i1 < e {
                if sce_forge_runtime::algorithm::proven::at(&k, i1 as i128) == 42 {
                    return true;
                }
            }
        }
        i = sce_forge_runtime::algorithm::proven::u32::add(i, 1);
    }
    return false;
}