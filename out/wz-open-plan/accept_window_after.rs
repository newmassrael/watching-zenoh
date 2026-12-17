// SCE-GENERATED — DO NOT EDIT
// source-hash: 019336dd9842f5479b3eb983354cc01a6e312fffc7c0d7d369cf1e9572a8bdb6
// source: accept_window_after.scxml
// SCE-MAP: accept_window_after.scxml:21 :: _forge_body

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
pub const SCE_DOCUMENT_DIGEST: u64 = 0x019336dd9842f547;

#[allow(clippy::all)]
#[allow(unused_assignments)]
#[inline]
pub fn accept_window_after(timeout_ms: u64, spent_ms: u64) -> u64 {
    return u64::max(u64::saturating_sub(timeout_ms, spent_ms), 1);
}