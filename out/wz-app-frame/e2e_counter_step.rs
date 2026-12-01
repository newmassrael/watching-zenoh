// SCE-GENERATED — DO NOT EDIT
// source-hash: 89bb97d9bf551351cab11b1aa8d7a074de38c2690776584fd1b2bb3158c432c7
// source: e2e_counter_step.scxml
// SCE-MAP: e2e_counter_step.scxml:19 :: _forge_body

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
pub const SCE_DOCUMENT_DIGEST: u64 = 0x89bb97d9bf551351;

#[allow(clippy::all)]
#[allow(unused_assignments)]
#[inline]
pub fn e2e_counter_step(counter: u64, baseline: u64, mask: u64) -> u64 {
    return u64::wrapping_sub(counter, baseline) & mask;
}