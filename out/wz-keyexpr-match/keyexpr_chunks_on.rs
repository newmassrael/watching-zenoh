// SCE-GENERATED — DO NOT EDIT
// source-hash: e55227340b9d0afa3e345fd5901f4079c0f609c281d6c6107be19439546bfebc
// source: keyexpr_chunks_on.scxml
// SCE-MAP: keyexpr_chunks_on.scxml:10 :: _forge_body

// SCE Forge: Auto-generated from Extended SCXML (sce:kind="algorithm")
// Runtime: sce_forge_runtime
// Do not edit — regenerate from the source SCXML file.
//
// RFC §synth-5-A: pure synchronous function with bounded loops. Free
// function, no instance state. `#![no_std]`-clean when no `bytes`
// parameter (this fixture: no_std_clean = false).

use super::keyexpr_chunk_end;

/// The digest of the document this unit is generated from (docs/adr/0174): a unit
/// that names this one by its path is held to it where the two are compiled.
#[allow(dead_code)]
pub const SCE_DOCUMENT_DIGEST: u64 = 0xe55227340b9d0afa;

#[allow(clippy::all)]
#[allow(unused_assignments)]
pub fn keyexpr_chunks_on(k: &[u8], s: u32, count: u32) -> u32 {
    let n: u32 = k.len() as u32;
    let mut at: u32 = s;
    let mut left: u32 = count;
    while left > 0 {
        let e: u32 = keyexpr_chunk_end::keyexpr_chunk_end(k, at);
        at = n;
        if (e as usize) < k.len() {
            at = sce_forge_runtime::algorithm::proven::u32::add(e, 1);
        }
        left = sce_forge_runtime::algorithm::proven::u32::sub(left, 1);
    }
    return at;
}