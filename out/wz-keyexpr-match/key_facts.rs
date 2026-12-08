// SCE-GENERATED — DO NOT EDIT
// source-hash: c8d7536d89ae22749a7a35a8b62db002f8432c24716262cbc722835ec13105d8
// source: key_facts.scxml
// SCE-MAP: key_facts.scxml:26 :: _forge_body

// SCE Forge: Auto-generated from Extended SCXML (sce:kind="algorithm")
// Runtime: sce_forge_runtime
// Do not edit — regenerate from the source SCXML file.
//
// RFC §synth-5-A: pure synchronous function with bounded loops. Free
// function, no instance state. `#![no_std]`-clean when no `bytes`
// parameter (this fixture: no_std_clean = false).

use super::key_facts_schema;

/// The digest of the document this unit is generated from (docs/adr/0174): a unit
/// that names this one by its path is held to it where the two are compiled.
#[allow(dead_code)]
pub const SCE_DOCUMENT_DIGEST: u64 = 0xc8d7536d89ae2274;

#[allow(clippy::all)]
#[allow(unused_assignments)]
#[inline]
pub fn key_facts(text: &[u8], bounded: bool, chunk_bound: u32) -> key_facts_schema::KeyFactsSchemaPayload {
    let mut wild: bool = false;
    let mut doubled: bool = false;
    let mut slashes: u32 = 0;
    let mut seen: bool = false;
    let mut first: u8 = 0;
    let mut previous: u8 = 0;
    for &b in text.iter() {
        if !seen {
            first = b;
            seen = true;
        }
        if b == 42 {
            wild = true;
        }
        if b == 47 {
            if previous == 47 {
                doubled = true;
            }
            if slashes < chunk_bound {
                slashes = sce_forge_runtime::algorithm::proven::add::<u32>(slashes, 1);
            }
        }
        previous = b;
    }
    let facts = key_facts_schema::KeyFactsSchemaPayload { wild: wild, key: seen && first != 47 && previous != 47 && !doubled && (!bounded || slashes < chunk_bound) };
    return facts;
}