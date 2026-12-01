// SCE-GENERATED — DO NOT EDIT
// source-hash: 0d69b8f2344a74c71d76cc9aacb93aa2bce6e2518fe2b50f0a89cd7a3c1c354b
// source: capacity_calibrated_emission.scxml
// SCE-MAP: capacity_calibrated_emission.scxml:17 :: _forge_body

// SCE Forge: Auto-generated from Extended SCXML (sce:kind="algorithm")
// Runtime: sce_forge_runtime
// Do not edit — regenerate from the source SCXML file.
//
// RFC §synth-5-A: pure synchronous function with bounded loops. Free
// function, no instance state. `#![no_std]`-clean when no `bytes`
// parameter (this fixture: no_std_clean = true).

/// The digest of the document this unit is generated from (docs/adr/0174): a unit
/// that names this one by its path is held to it where the two are compiled.
#[allow(dead_code)]
pub const SCE_DOCUMENT_DIGEST: u64 = 0x0d69b8f2344a74c7;

#[allow(clippy::all)]
#[allow(unused_assignments)]
#[inline]
pub fn capacity_calibrated_emission(recorded_ns: u64, measured_floor_ns: Option<u64>, headroom_percent: u64) -> u64 {
    if measured_floor_ns.is_some() {
        let with_room: u64 = sce_forge_runtime::algorithm::proven::div::<u64>(u64::saturating_mul(sce_forge_runtime::optional::proven(measured_floor_ns), headroom_percent), 100);
        return u64::max(with_room, recorded_ns);
    }
    return recorded_ns;
}