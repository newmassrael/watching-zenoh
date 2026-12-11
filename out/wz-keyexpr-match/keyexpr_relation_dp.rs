// SCE-GENERATED — DO NOT EDIT
// source-hash: d79ab84fffff74a0a3af5c195d65e71961458cccd161406cfe31e1b73e736a96
// source: keyexpr_relation_dp.scxml
// SCE-MAP: keyexpr_relation_dp.scxml:40 :: _forge_body

// SCE Forge: Auto-generated from Extended SCXML (sce:kind="algorithm")
// Runtime: sce_forge_runtime
// Do not edit — regenerate from the source SCXML file.
//
// RFC §synth-5-A: pure synchronous function with bounded loops. Free
// function, no instance state. `#![no_std]`-clean when no `bytes`
// parameter (this fixture: no_std_clean = false).

use super::keyexpr_chunk_end;
use super::keyexpr_chunk_kind;
use super::keyexpr_chunk_relate;

/// The digest of the document this unit is generated from (docs/adr/0174): a unit
/// that names this one by its path is held to it where the two are compiled.
#[allow(dead_code)]
pub const SCE_DOCUMENT_DIGEST: u64 = 0xd79ab84fffff74a0;

#[allow(clippy::all)]
#[allow(unused_assignments)]
pub fn keyexpr_relation_dp(r: &[u8], c: &[u8], r_first: bool, relation: u8, wild_single: bool, wild_double: bool, wild_dsl: bool) -> bool {
    let rn: u32 = r.len() as u32;
    let _ = &rn;
    let cn: u32 = c.len() as u32;
    let _ = &cn;
    let row_star: bool = wild_double && (relation == 1 || r_first);
    let col_star: bool = wild_double && (relation == 1 || !r_first);
    let dead_star: bool = wild_double && relation != 0;
    let mut prev: u64 = 1;
    let mut m: u32 = 0;
    let mut cs0: u32 = 0;
    let mut more0: bool = true;
    while more0 {
        let ce0: u32 = keyexpr_chunk_end::keyexpr_chunk_end(c, cs0);
        if m >= 63 {
            return false;
        }
        m = sce_forge_runtime::algorithm::proven::add::<u32>(m, 1);
        if col_star && keyexpr_chunk_kind::keyexpr_chunk_kind(c, cs0, ce0) == 2 {
            let below0: u32 = sce_forge_runtime::algorithm::proven::sub::<u32>(m, 1);
            if sce_forge_runtime::algorithm::proven::shr::<u64, _>(prev, below0) & 1 == 1 {
                prev = prev | sce_forge_runtime::algorithm::proven::shl::<u64, _>(1u64, m);
            }
        }
        if (ce0 as usize) < c.len() {
            cs0 = sce_forge_runtime::algorithm::proven::add::<u32>(ce0, 1);
        } else {
            more0 = false;
        }
    }
    let mut rs: u32 = 0;
    let mut rmore: bool = true;
    while rmore {
        let re: u32 = keyexpr_chunk_end::keyexpr_chunk_end(r, rs);
        let rkind: u8 = keyexpr_chunk_kind::keyexpr_chunk_kind(r, rs, re);
        let r_stretches: bool = row_star && rkind == 2;
        let mut cur: u64 = 0;
        if r_stretches && prev & 1 == 1 {
            cur = 1;
        }
        let mut j: u32 = 0;
        let mut cs: u32 = 0;
        let mut cmore: bool = true;
        while cmore && j < 63 {
            let jb: u32 = sce_forge_runtime::algorithm::proven::add::<u32>(j, 1);
            let left: bool = sce_forge_runtime::algorithm::proven::shr::<u64, _>(cur, j) & 1 == 1;
            if sce_forge_runtime::algorithm::proven::shr::<u64, _>(prev, j) == 0 && !left {
                cmore = false;
            } else {
                let ce: u32 = keyexpr_chunk_end::keyexpr_chunk_end(c, cs);
                let ckind: u8 = keyexpr_chunk_kind::keyexpr_chunk_kind(c, cs, ce);
                let up: bool = sce_forge_runtime::algorithm::proven::shr::<u64, _>(prev, jb) & 1 == 1;
                let diag: bool = sce_forge_runtime::algorithm::proven::shr::<u64, _>(prev, j) & 1 == 1;
                let mut v: bool = false;
                if r_stretches {
                    v = up || ckind != 3 && left;
                } else {
                    if col_star && ckind == 2 {
                        v = left || rkind != 3 && up;
                    } else {
                        if diag && !(dead_star && (rkind == 2 || ckind == 2)) {
                            if r_first {
                                v = keyexpr_chunk_relate::keyexpr_chunk_relate(r, rs, re, c, cs, ce, relation, wild_single, wild_dsl);
                            } else {
                                v = keyexpr_chunk_relate::keyexpr_chunk_relate(c, cs, ce, r, rs, re, relation, wild_single, wild_dsl);
                            }
                        }
                    }
                }
                if v {
                    cur = cur | sce_forge_runtime::algorithm::proven::shl::<u64, _>(1u64, jb);
                }
                j = jb;
                if (ce as usize) < c.len() {
                    cs = sce_forge_runtime::algorithm::proven::add::<u32>(ce, 1);
                } else {
                    cmore = false;
                }
            }
        }
        if cur == 0 {
            return false;
        }
        prev = cur;
        if (re as usize) < r.len() {
            rs = sce_forge_runtime::algorithm::proven::add::<u32>(re, 1);
        } else {
            rmore = false;
        }
    }
    return sce_forge_runtime::algorithm::proven::shr::<u64, _>(prev, m) & 1 == 1;
}