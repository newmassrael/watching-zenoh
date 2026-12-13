// SCE-GENERATED — DO NOT EDIT
// source-hash: 5b7188df17121b87f1adf60116466fb92a79f74abaeabfaaacb3354b526edc67
// source: keyexpr_relation.scxml
// SCE-MAP: keyexpr_relation.scxml:51 :: _forge_body

// SCE Forge: Auto-generated from Extended SCXML (sce:kind="algorithm")
// Runtime: sce_forge_runtime
// Do not edit — regenerate from the source SCXML file.
//
// RFC §synth-5-A: pure synchronous function with bounded loops. Free
// function, no instance state. `#![no_std]`-clean when no `bytes`
// parameter (this fixture: no_std_clean = false).

use super::keyexpr_shape;
use super::keyexpr_shape_schema;
use super::keyexpr_walk;
use super::keyexpr_relation_dp;

/// The digest of the document this unit is generated from (docs/adr/0174): a unit
/// that names this one by its path is held to it where the two are compiled.
#[allow(dead_code)]
pub const SCE_DOCUMENT_DIGEST: u64 = 0x5b7188df17121b87;

#[allow(clippy::all)]
#[allow(unused_assignments)]
pub fn keyexpr_relation(a: &[u8], b: &[u8], relation: u8, wild_single: bool, wild_double: bool, wild_dsl: bool, bounded: bool, chunk_bound: u32) -> bool {
    let mut at: u32 = 0;
    while (at as usize) < a.len() && (at as usize) < b.len() && sce_forge_runtime::algorithm::proven::at(&a, at) == sce_forge_runtime::algorithm::proven::at(&b, at) && sce_forge_runtime::algorithm::proven::at(&a, at) != 42 {
        at = sce_forge_runtime::algorithm::proven::add::<u32>(at, 1);
    }
    let mut parts: bool = (at as usize) < a.len() || (at as usize) < b.len();
    if (at as usize) < a.len() {
        if sce_forge_runtime::algorithm::proven::at(&a, at) == 42 || sce_forge_runtime::algorithm::proven::at(&a, at) == 36 {
            parts = false;
        }
        if sce_forge_runtime::algorithm::proven::at(&a, at) == 47 && (sce_forge_runtime::algorithm::proven::add::<u32>(at, 1) as usize) < a.len() && sce_forge_runtime::algorithm::proven::at(&a, sce_forge_runtime::algorithm::proven::add::<u32>(at, 1)) == 42 {
            parts = false;
        }
    }
    if (at as usize) < b.len() {
        if sce_forge_runtime::algorithm::proven::at(&b, at) == 42 || sce_forge_runtime::algorithm::proven::at(&b, at) == 36 {
            parts = false;
        }
        if sce_forge_runtime::algorithm::proven::at(&b, at) == 47 && (sce_forge_runtime::algorithm::proven::add::<u32>(at, 1) as usize) < b.len() && sce_forge_runtime::algorithm::proven::at(&b, sce_forge_runtime::algorithm::proven::add::<u32>(at, 1)) == 42 {
            parts = false;
        }
    }
    if parts {
        return false;
    }
    if !bounded {
        let quick: u8 = keyexpr_walk::keyexpr_walk(a, b, relation, wild_single, wild_double, wild_dsl);
        if quick != 2 {
            return quick == 1;
        }
    }
    let sa: keyexpr_shape_schema::KeyexprShapeSchemaPayload = keyexpr_shape::keyexpr_shape(a);
    let sb: keyexpr_shape_schema::KeyexprShapeSchemaPayload = keyexpr_shape::keyexpr_shape(b);
    let dsl: bool = wild_dsl && (sa.dollar || sb.dollar);
    if sa.chunks == 0 || sb.chunks == 0 {
        return false;
    }
    if bounded && (sa.chunks > chunk_bound || sb.chunks > chunk_bound) {
        return false;
    }
    if !sa.star && !sb.star {
        return at as usize == a.len() && at as usize == b.len();
    }
    if !bounded {
        if !(wild_double && sa.double_star) {
            return relation == 1 && keyexpr_walk::keyexpr_walk(b, a, 1, wild_single, wild_double, dsl) == 1;
        }
    }
    if sb.chunks <= 63 {
        return keyexpr_relation_dp::keyexpr_relation_dp(a, b, true, relation, wild_single, wild_double, dsl);
    }
    if sa.chunks <= 63 {
        return keyexpr_relation_dp::keyexpr_relation_dp(b, a, false, relation, wild_single, wild_double, dsl);
    }
    return false;
}