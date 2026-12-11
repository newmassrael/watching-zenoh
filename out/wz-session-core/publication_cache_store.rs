// SCE-GENERATED — DO NOT EDIT
// source-hash: 57933e933438afb38b73b1d8bcd912527f88cf0f8535c64598c6866e77bdd7cd
// source: publication_cache_store.scxml
// SCE-MAP: publication_cache_store.scxml:26 :: _forge_body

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
pub const SCE_DOCUMENT_DIGEST: u64 = 0x57933e933438afb3;

#[allow(clippy::all)]
#[allow(unused_assignments)]
#[inline]
pub fn publication_cache_store(key_held: bool, held: u64, history: u64, rings: u64, limit: u64) -> u8 {
    if key_held && held >= history {
        return 1;
    }
    if key_held {
        return 0;
    }
    if rings >= limit {
        return 3;
    }
    return 2;
}