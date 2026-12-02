// SCE-GENERATED — DO NOT EDIT
// source-hash: c876e586ed0337c1452d2f85c5b825b6af13a61625fd27c0a160aa6371e67dc4
// source: capacity_lateness_limit.scxml
// SCE-MAP: capacity_lateness_limit.scxml:17 :: _forge_body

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
pub const SCE_DOCUMENT_DIGEST: u64 = 0xc876e586ed0337c1;

#[allow(clippy::all)]
#[allow(unused_assignments)]
pub fn capacity_lateness_limit(lease_ms: u64, expire_factor: u64) -> u64 {
    let interval: u64 = capacity_quotient::capacity_quotient(lease_ms, expire_factor);
    return u64::saturating_sub(lease_ms, interval);
}