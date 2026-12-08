// SCE-GENERATED — DO NOT EDIT
// source-hash: 44667f3aab53938e2f3c6b9208d46acaaeaab56fe9a82bb23aba52ca57fc67be
// source: serde_unsigned_byte.scxml
// SCE-MAP: serde_unsigned_byte.scxml:24 :: _forge_body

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
pub const SCE_DOCUMENT_DIGEST: u64 = 0x44667f3aab53938e;

#[allow(clippy::all)]
#[allow(unused_assignments)]
#[inline]
pub fn serde_unsigned_byte_t1_wn6_uint16(value: u16, k: u32) -> u8 {
    if k < sce_forge_runtime::algorithm::proven::div::<u32>(16u32, 8u32) {
        let b: u8 = (sce_forge_runtime::algorithm::proven::shr::<u16, _>(value, sce_forge_runtime::algorithm::proven::mul::<u32>(8, k)) & 255) as u8;
        return b;
    }
    return 0;
}