// SCE-GENERATED — DO NOT EDIT
// source-hash: 9d01022080eae99dc38178484c0827e872fa62c5222407bfeb7d6f622e4d106a
// source: member_near.scxml
// SCE-MAP: member_near.scxml:12 :: _forge_body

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
pub const SCE_DOCUMENT_DIGEST: u64 = 0x9d01022080eae99d;

#[allow(clippy::all)]
#[allow(unused_assignments)]
pub fn member_near(ring: u32) -> u32 {
    let half: u32 = ring >> 1;
    if half > 65536 {
        return 65536;
    }
    return half;
}