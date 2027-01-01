// SCE-GENERATED — DO NOT EDIT
// source-hash: b88000e9c511771937fc78da6eff2d2e47050f0160637c3cc5f9a8f31d824f2a
// source: member_join_was.scxml
// SCE-MAP: member_join_was.scxml:39 :: _forge_body

// SCE Forge: Auto-generated from Extended SCXML (sce:kind="algorithm")
// Runtime: none
// Do not edit — regenerate from the source SCXML file.
//
// RFC §synth-5-A: pure synchronous function with bounded loops. Free
// function, no instance state. `#![no_std]`-clean when no `bytes`
// parameter (this fixture: no_std_clean = true).

use super::member_life_verdict;
use super::member_numbers_schema;
use super::member_near;
use super::member_life;

/// The digest of the document this unit is generated from (docs/adr/0174): a unit
/// that names this one by its path is held to it where the two are compiled.
#[allow(dead_code)]
pub const SCE_DOCUMENT_DIGEST: u64 = 0xb88000e9c5117719;

#[allow(clippy::all)]
#[allow(unused_assignments)]
pub fn member_join_was(life: u32, held: u32, here: bool, at: member_numbers_schema::MemberNumbersSchemaPayload, before: member_numbers_schema::MemberNumbersSchemaPayload, last: member_numbers_schema::MemberNumbersSchemaPayload, sent: u32, ring: u32) -> member_life_verdict::MemberLifeVerdict {
    if life != 0 || held != 0 {
        return member_life_verdict::MemberLifeVerdict::Unknown;
    }
    if here {
        if !before.held {
            return member_life_verdict::MemberLifeVerdict::Unknown;
        }
        return member_life::member_life(sent, before.heard, before.stated, ring);
    }
    if !at.held {
        return member_life_verdict::MemberLifeVerdict::Unknown;
    }
    let near: u32 = member_near::member_near(ring);
    let on: u32 = u32::wrapping_sub(sent, at.heard) & ring;
    if last.held && (sent == at.stated || on == 0 || on > near) {
        let ahead: u32 = u32::wrapping_sub(last.heard, at.heard) & ring;
        let behind: u32 = u32::wrapping_sub(at.heard, last.heard) & ring;
        if ahead <= near || behind <= near {
            if member_life::member_life(sent, last.heard, last.stated, ring) == member_life_verdict::MemberLifeVerdict::Unknown {
                return member_life_verdict::MemberLifeVerdict::Unknown;
            }
        }
    }
    return member_life::member_life(sent, at.heard, at.stated, ring);
}