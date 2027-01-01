// SCE-GENERATED — DO NOT EDIT
// source-hash: f1743fa59414ab8c5a09127ce9163eb0ef80062a39a4661c25999b5c9935eea1
// source: member_join.scxml
// SCE-MAP: member_join.scxml:36 :: _forge_body

// SCE Forge: Auto-generated from Extended SCXML (sce:kind="algorithm")
// Runtime: none
// Do not edit — regenerate from the source SCXML file.
//
// RFC §synth-5-A: pure synchronous function with bounded loops. Free
// function, no instance state. `#![no_std]`-clean when no `bytes`
// parameter (this fixture: no_std_clean = true).

use super::member_life_verdict;
use super::member_numbers_schema;
use super::member_life;

/// The digest of the document this unit is generated from (docs/adr/0174): a unit
/// that names this one by its path is held to it where the two are compiled.
#[allow(dead_code)]
pub const SCE_DOCUMENT_DIGEST: u64 = 0xf1743fa59414ab8c;

#[allow(clippy::all)]
#[allow(unused_assignments)]
pub fn member_join(life: u32, count: u32, held: u32, counted: u32, last: u32, here: bool, at: member_numbers_schema::MemberNumbersSchemaPayload, sent: u32, ring: u32) -> member_life_verdict::MemberLifeVerdict {
    if life != 0 && held == 0 {
        return member_life_verdict::MemberLifeVerdict::UnknownNamed;
    }
    if life == 0 {
        if held != 0 || !here || !at.held {
            return member_life_verdict::MemberLifeVerdict::Unknown;
        }
        return member_life::member_life(sent, at.heard, at.stated, ring);
    }
    if life != held {
        if life == last {
            return member_life_verdict::MemberLifeVerdict::Before;
        }
        return member_life_verdict::MemberLifeVerdict::Other;
    }
    let changed: u32 = u32::wrapping_sub(count, counted) & 2147483647;
    if changed != 0 && changed <= 1073741823 {
        return member_life_verdict::MemberLifeVerdict::SameMissed;
    }
    if at.held {
        let ahead: u32 = u32::wrapping_sub(sent, at.heard) & ring;
        if ahead > 1 && ahead <= ring >> 1 {
            return member_life_verdict::MemberLifeVerdict::SameSkipped;
        }
    }
    return member_life_verdict::MemberLifeVerdict::Same;
}