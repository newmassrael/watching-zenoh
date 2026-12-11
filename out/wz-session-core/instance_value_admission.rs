// SCE-GENERATED — DO NOT EDIT
// source-hash: 484f0ea9591df92dcb69911de92081e2edcf3f0d4efa851f767579ed0758542e
// source: instance_value_admission.scxml
// SCE-MAP: instance_value_admission.scxml:23 :: _forge_body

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
pub const SCE_DOCUMENT_DIGEST: u64 = 0x484f0ea9591df92d;

#[allow(clippy::all)]
#[allow(unused_assignments)]
#[inline]
pub fn instance_value_admission(instance: u64, instances: u64, len: u64, room: u64) -> u8 {
    if instance >= instances {
        return 1;
    }
    if len > room {
        return 2;
    }
    return 0;
}