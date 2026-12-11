// SCE-GENERATED — DO NOT EDIT
// source-hash: 5c0804bfbe73ea08e4644603e4c17a5fb2168b77f650a39419cf86854658a5bb
// source: link_rival.scxml
// SCE-MAP: link_rival.scxml:24 :: _forge_body

// SCE Forge: Auto-generated from Extended SCXML (sce:kind="algorithm")
// Runtime: none
// Do not edit — regenerate from the source SCXML file.
//
// RFC §synth-5-A: pure synchronous function with bounded loops. Free
// function, no instance state. `#![no_std]`-clean when no `bytes`
// parameter (this fixture: no_std_clean = true).

use super::link_state;
use super::link_rival_verdict;
use super::second_link;
use super::judge_second_link;

/// The digest of the document this unit is generated from (docs/adr/0174): a unit
/// that names this one by its path is held to it where the two are compiled.
#[allow(dead_code)]
pub const SCE_DOCUMENT_DIGEST: u64 = 0x5c0804bfbe73ea08;

#[allow(clippy::all)]
#[allow(unused_assignments)]
pub fn link_rival(same_link: bool, same_node: bool, both_join: bool, rival_state: link_state::LinkState, rival_dialled: bool, dialled: bool, local_high: u64, local_low: u64, remote_high: u64, remote_low: u64) -> link_rival_verdict::LinkRivalVerdict {
    if same_link || !same_node || both_join {
        return link_rival_verdict::LinkRivalVerdict::None;
    }
    if rival_state == link_state::LinkState::Superseded {
        return link_rival_verdict::LinkRivalVerdict::None;
    }
    if rival_state == link_state::LinkState::Established {
        return link_rival_verdict::LinkRivalVerdict::Refuse;
    }
    if rival_dialled == dialled {
        return link_rival_verdict::LinkRivalVerdict::Refuse;
    }
    if judge_second_link::judge_second_link(rival_dialled, dialled, local_high, local_low, remote_high, remote_low) == second_link::SecondLink::Replace {
        return link_rival_verdict::LinkRivalVerdict::Replace;
    }
    return link_rival_verdict::LinkRivalVerdict::Refuse;
}