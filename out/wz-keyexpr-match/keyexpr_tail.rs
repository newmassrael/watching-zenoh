// SCE-GENERATED — DO NOT EDIT
// source-hash: d026f2360f2205a8b666e9921dd15a6ae00befb2c0850d531d3a7fa1f354f253
// source: keyexpr_tail.scxml
// SCE-MAP: keyexpr_tail.scxml:18 :: _forge_body

// SCE Forge: Auto-generated from Extended SCXML (sce:kind="algorithm")
// Runtime: sce_forge_runtime
// Do not edit — regenerate from the source SCXML file.
//
// RFC §synth-5-A: pure synchronous function with bounded loops. Free
// function, no instance state. `#![no_std]`-clean when no `bytes`
// parameter (this fixture: no_std_clean = false).

use super::keyexpr_tail_schema;
use super::keyexpr_chunk_end;
use super::keyexpr_chunk_kind;

/// The digest of the document this unit is generated from (docs/adr/0174): a unit
/// that names this one by its path is held to it where the two are compiled.
#[allow(dead_code)]
pub const SCE_DOCUMENT_DIGEST: u64 = 0xd026f2360f2205a8;

#[allow(clippy::all)]
#[allow(unused_assignments)]
pub fn keyexpr_tail(k: &[u8], s: u32) -> keyexpr_tail_schema::KeyexprTailSchemaPayload {
    let n: u32 = k.len() as u32;
    let mut at: u32 = s;
    let mut more: bool = (s as usize) < k.len();
    let mut whole: bool = true;
    let mut star: bool = false;
    let mut start: u32 = s;
    let mut chunks: u32 = 0;
    while more {
        let e: u32 = keyexpr_chunk_end::keyexpr_chunk_end(k, at);
        let kind: u8 = keyexpr_chunk_kind::keyexpr_chunk_kind(k, at, e);
        if e == at {
            whole = false;
        }
        if e == at || kind == 3 {
            more = false;
        } else {
            at = n;
            if (e as usize) < k.len() {
                at = sce_forge_runtime::algorithm::proven::u32::add(e, 1);
                if at as usize == k.len() {
                    whole = false;
                }
            }
            more = (at as usize) < k.len();
            if kind == 2 {
                star = true;
                start = at;
                chunks = 0;
            } else {
                if (chunks as usize) < k.len() {
                    chunks = sce_forge_runtime::algorithm::proven::u32::add(chunks, 1);
                }
            }
        }
    }
    let tail = keyexpr_tail_schema::KeyexprTailSchemaPayload { whole: whole, star: star, start: start, chunks: chunks };
    return tail;
}