// SCE-GENERATED — DO NOT EDIT
// source-hash: 611296484dfe493c477dcdbb6d76bedc014df070fddc5984b26aef7afd199dd1
// source: keyexpr_relation.scxml
// SCE-MAP: keyexpr_relation.scxml:46 :: _forge_body

// SCE Forge: Auto-generated from Extended SCXML (sce:kind="algorithm")
// Runtime: sce_forge_runtime
// Do not edit — regenerate from the source SCXML file.
//
// RFC §synth-5-A: pure synchronous function with bounded loops. Free
// function, no instance state. `#![no_std]`-clean when no `bytes`
// parameter (this fixture: no_std_clean = false).

use super::keyexpr_step_schema;
use super::key_facts_schema;
use super::keyexpr_walk;
use super::key_facts;

/// The digest of the document this unit is generated from (docs/adr/0174): a unit
/// that names this one by its path is held to it where the two are compiled.
#[allow(dead_code)]
pub const SCE_DOCUMENT_DIGEST: u64 = 0x611296484dfe493c;

#[allow(clippy::all)]
#[allow(unused_assignments)]
pub fn keyexpr_relation(a: &[u8], b: &[u8], relation: u8, wild_single: bool, wild_double: bool, wild_dsl: bool, bounded: bool, chunk_bound: u32) -> bool {
    let mut at: u32 = 0;
    let mut chunk_at: u32 = 0;
    while (at as usize) < a.len() && (at as usize) < b.len() && sce_forge_runtime::algorithm::proven::at(&a, at as i128) == sce_forge_runtime::algorithm::proven::at(&b, at as i128) && sce_forge_runtime::algorithm::proven::at(&a, at as i128) != 42 {
        if sce_forge_runtime::algorithm::proven::at(&a, at as i128) == 47 {
            if chunk_at == at {
                return false;
            }
            chunk_at = sce_forge_runtime::algorithm::proven::u32::add(at, 1);
        }
        at = sce_forge_runtime::algorithm::proven::u32::add(at, 1);
    }
    let mut parts: bool = (at as usize) < a.len() || (at as usize) < b.len();
    if (at as usize) < a.len() {
        if sce_forge_runtime::algorithm::proven::at(&a, at as i128) == 42 {
            parts = false;
        }
        if (sce_forge_runtime::algorithm::proven::u32::add(at, 1) as usize) < a.len() && sce_forge_runtime::algorithm::proven::at(&a, sce_forge_runtime::algorithm::proven::u32::add(at, 1) as i128) == 42 {
            parts = false;
        }
    }
    if (at as usize) < b.len() {
        if sce_forge_runtime::algorithm::proven::at(&b, at as i128) == 42 {
            parts = false;
        }
        if (sce_forge_runtime::algorithm::proven::u32::add(at, 1) as usize) < b.len() && sce_forge_runtime::algorithm::proven::at(&b, sce_forge_runtime::algorithm::proven::u32::add(at, 1) as i128) == 42 {
            parts = false;
        }
    }
    if parts || chunk_at as usize == a.len() || chunk_at as usize == b.len() {
        return false;
    }
    if bounded {
        let fa: key_facts_schema::KeyFactsSchemaPayload = key_facts::key_facts(a, true, chunk_bound);
        let fb: key_facts_schema::KeyFactsSchemaPayload = key_facts::key_facts(b, true, chunk_bound);
        if !(fa.key && fb.key) {
            return false;
        }
    }
    let mut a_from: u32 = chunk_at;
    let mut b_from: u32 = chunk_at;
    let mut swapped: bool = false;
    let mut answer: u8 = 2;
    while answer == 2 {
        if swapped {
            let back: keyexpr_step_schema::KeyexprStepSchemaPayload = keyexpr_walk::keyexpr_walk(b, b_from, a, a_from, relation, wild_single, wild_double, wild_dsl);
            answer = back.answer;
            b_from = back.p_at;
            a_from = back.t_at;
        } else {
            let step: keyexpr_step_schema::KeyexprStepSchemaPayload = keyexpr_walk::keyexpr_walk(a, a_from, b, b_from, relation, wild_single, wild_double, wild_dsl);
            answer = step.answer;
            a_from = step.p_at;
            b_from = step.t_at;
        }
        swapped = !swapped;
    }
    return answer == 1;
}