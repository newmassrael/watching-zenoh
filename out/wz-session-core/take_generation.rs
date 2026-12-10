// SCE-GENERATED — DO NOT EDIT
// source-hash: b287ce35d82bf97c72c9a70bce8b512384fbab9d808b9ad8e67b8384c9e2c84e
// source: take_generation.scxml
// SCE-MAP: take_generation.scxml:18 :: _forge_body

// SCE Forge: Auto-generated from Extended SCXML (sce:kind="algorithm")
// Runtime: sce_forge_runtime
// Do not edit — regenerate from the source SCXML file.
//
// RFC §synth-5-A: pure synchronous function with bounded loops. Free
// function, no instance state. `#![no_std]`-clean when no `bytes`
// parameter (this fixture: no_std_clean = true).

use super::reset_peer_schema;
use super::take_generation_duplicate;
use super::take_generation_result;
use super::put_outcome;

/// The digest of the document this unit is generated from (docs/adr/0174): a unit
/// that names this one by its path is held to it where the two are compiled.
#[allow(dead_code)]
pub const SCE_DOCUMENT_DIGEST: u64 = 0xb287ce35d82bf97c;

#[allow(clippy::all)]
#[allow(unused_assignments)]
#[inline]
pub fn take_generation<const N0: usize, S0: ::sce_forge_runtime::portable::MapStorage>(resets: &mut ::sce_forge_runtime::portable::BoundedMap<reset_peer_schema::ResetPeerSchemaPayload, u64, N0, S0>, peer: reset_peer_schema::ResetPeerSchemaPayload, generation: u64) -> take_generation_result::TakeGenerationResult {
    let mut sce_found_0 = resets.find(&peer);
    if ::sce_forge_runtime::portable::map::found_holds(&sce_found_0) && ::sce_forge_runtime::portable::map::found_held_cloned(&(*resets), &sce_found_0) >= generation {
        let duplicate = take_generation_result::TakeGenerationResult::Duplicate(take_generation_duplicate::TakeGenerationDuplicatePayload { last: ::sce_forge_runtime::portable::map::found_held_cloned(&(*resets), &sce_found_0) });
        return duplicate;
    }
    let mut stored: put_outcome::PutOutcome = put_outcome::PutOutcome::Inserted;
    stored = match resets.put_found(&mut sce_found_0, peer, generation) { ::sce_forge_runtime::portable::PutOutcome::Inserted => put_outcome::PutOutcome::Inserted, ::sce_forge_runtime::portable::PutOutcome::Replaced => put_outcome::PutOutcome::Replaced, ::sce_forge_runtime::portable::PutOutcome::Full => put_outcome::PutOutcome::Full };
    if stored == put_outcome::PutOutcome::Full {
        let no_room = take_generation_result::TakeGenerationResult::NoRoom;
        return no_room;
    }
    let taken = take_generation_result::TakeGenerationResult::Taken;
    return taken;
}