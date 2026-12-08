// SCE-GENERATED — DO NOT EDIT
// source-hash: 78f9e9980d20d6a0bcc25418b65c35bcbcc057fd67e01a443db006328e6f46c6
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
pub const SCE_DOCUMENT_DIGEST: u64 = 0x78f9e9980d20d6a0;

#[allow(clippy::all)]
#[allow(unused_assignments)]
#[inline]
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