// SCE-GENERATED — DO NOT EDIT
// source-hash: c29122764d7317cd0b736ee8e9d9f70a396620de38a29ca27a10491863aee7ac
// source: judge_second_link.scxml
// SCE-MAP: judge_second_link.scxml:23 :: _forge_body

// SCE Forge: Auto-generated from Extended SCXML (sce:kind="algorithm")
// Runtime: none
// Do not edit — regenerate from the source SCXML file.
//
// RFC §synth-5-A: pure synchronous function with bounded loops. Free
// function, no instance state. `#![no_std]`-clean when no `bytes`
// parameter (this fixture: no_std_clean = true).

use super::second_link;

/// The digest of the document this unit is generated from (docs/adr/0174): a unit
/// that names this one by its path is held to it where the two are compiled.
#[allow(dead_code)]
pub const SCE_DOCUMENT_DIGEST: u64 = 0xc29122764d7317cd;

#[allow(clippy::all)]
#[allow(unused_assignments)]
#[inline]
pub fn judge_second_link(held_dialled: bool, new_dialled: bool, local_high: u64, local_low: u64, remote_high: u64, remote_low: u64) -> second_link::SecondLink {
    if held_dialled == new_dialled {
        return second_link::SecondLink::Refuse;
    }
    let dialled_wins: bool = local_high < remote_high || local_high == remote_high && local_low < remote_low;
    if new_dialled == dialled_wins {
        return second_link::SecondLink::Replace;
    }
    return second_link::SecondLink::Refuse;
}