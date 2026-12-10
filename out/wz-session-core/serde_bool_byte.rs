// SCE-GENERATED — DO NOT EDIT
// source-hash: bbafcb7614b9d1df73a90ec5acaba8f1c2aebd7913aa2dfd3719cf28923d3b67
// source: serde_bool_byte.scxml
// SCE-MAP: serde_bool_byte.scxml:10 :: _forge_body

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
pub const SCE_DOCUMENT_DIGEST: u64 = 0xbbafcb7614b9d1df;

#[allow(clippy::all)]
#[allow(unused_assignments)]
#[inline]
pub fn serde_bool_byte(value: bool) -> u8 {
    if value {
        return 1;
    }
    return 0;
}