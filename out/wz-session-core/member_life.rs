// SCE-GENERATED — DO NOT EDIT
// source-hash: 094837759858f0d81811e5ef78223771e9c8739e78fdba476565697ec0477efa
// source: member_life.scxml
// SCE-MAP: member_life.scxml:35 :: _forge_body

// SCE Forge: Auto-generated from Extended SCXML (sce:kind="algorithm")
// Runtime: none
// Do not edit — regenerate from the source SCXML file.
//
// RFC §synth-5-A: pure synchronous function with bounded loops. Free
// function, no instance state. `#![no_std]`-clean when no `bytes`
// parameter (this fixture: no_std_clean = true).

use super::member_life_verdict;

/// The digest of the document this unit is generated from (docs/adr/0174): a unit
/// that names this one by its path is held to it where the two are compiled.
#[allow(dead_code)]
pub const SCE_DOCUMENT_DIGEST: u64 = 0x094837759858f0d8;

#[allow(clippy::all)]
#[allow(unused_assignments)]
pub fn member_life(sent: u32, heard: u32, stated: u32, ring: u32) -> member_life_verdict::MemberLifeVerdict {
    let mut near: u32 = ring >> 1;
    if near > 65536 {
        near = 65536;
    }
    let ahead: u32 = u32::wrapping_sub(sent, heard) & ring;
    if ahead == 1 {
        return member_life_verdict::MemberLifeVerdict::Same;
    }
    if ahead != 0 && ahead <= near {
        return member_life_verdict::MemberLifeVerdict::SameMissed;
    }
    let behind: u32 = u32::wrapping_sub(heard, sent) & ring;
    let since: u32 = u32::wrapping_sub(sent, stated) & ring;
    if behind <= near && since != 0 && since <= near {
        return member_life_verdict::MemberLifeVerdict::Same;
    }
    return member_life_verdict::MemberLifeVerdict::Unknown;
}