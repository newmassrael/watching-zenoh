// SCE-GENERATED — DO NOT EDIT
// source-hash: b2fca5d569b5de15f1bedac21fe63897a5943021b2e0443550a23ec73556a103
// source: serde_leb128_length.scxml
// SCE-MAP: serde_leb128_length.scxml:16 :: _forge_body

// SCE Forge: Auto-generated from Extended SCXML (sce:kind="algorithm")
// Runtime: sce_forge_runtime
// Do not edit — regenerate from the source SCXML file.
//
// RFC §synth-5-A: pure synchronous function with bounded loops. Free
// function, no instance state. `#![no_std]`-clean when no `bytes`
// parameter (this fixture: no_std_clean = true).

/// The digest of the document this unit is generated from (docs/adr/0174): a unit
/// that names this one by its path is held to it where the two are compiled.
#[allow(dead_code)]
pub const SCE_DOCUMENT_DIGEST: u64 = 0xb2fca5d569b5de15;

#[allow(clippy::all)]
#[allow(unused_assignments)]
pub fn serde_leb128_length(value: u64) -> u32 {
    let mut n: u32 = 1;
    while n < 10 {
        if sce_forge_runtime::algorithm::proven::shr::<u64, _>(value, sce_forge_runtime::algorithm::proven::mul::<u32>(7, n)) == 0 {
            return n;
        }
        n = sce_forge_runtime::algorithm::proven::add::<u32>(n, 1);
    }
    return n;
}