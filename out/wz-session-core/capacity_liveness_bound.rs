// SCE-GENERATED — DO NOT EDIT
// source-hash: 8286e271ba991ff6ac4f7860d2f3a9b4936509338ef410c899ff1876755a1cef
// source: capacity_liveness_bound.scxml
// SCE-MAP: capacity_liveness_bound.scxml:19 :: _forge_body

// SCE Forge: Auto-generated from Extended SCXML (sce:kind="algorithm")
// Runtime: none
// Do not edit — regenerate from the source SCXML file.
//
// RFC §synth-5-A: pure synchronous function with bounded loops. Free
// function, no instance state. `#![no_std]`-clean when no `bytes`
// parameter (this fixture: no_std_clean = true).

use super::capacity_quotient;

/// The digest of the document this unit is generated from (docs/adr/0174): a unit
/// that names this one by its path is held to it where the two are compiled.
#[allow(dead_code)]
pub const SCE_DOCUMENT_DIGEST: u64 = 0x8286e271ba991ff6;

#[allow(clippy::all)]
#[allow(unused_assignments)]
pub fn capacity_liveness_bound(share_ppm: u32, lease_ms: u64, expire_factor: u64, busy_threads: u32, emission_ns: u64) -> u64 {
    let share: u64 = share_ppm as u64;
    let threads: u64 = busy_threads as u64;
    let work: u64 = u64::saturating_mul(share, lease_ms);
    let burst: u64 = u64::saturating_mul(expire_factor, u64::max(threads, 1));
    let cost: u64 = u64::saturating_mul(burst, emission_ns);
    return capacity_quotient::capacity_quotient(work, cost);
}