// SCE-GENERATED — DO NOT EDIT
// source-hash: 232f45de1346b381840f144fcbc2ab439852f6bf51ad1b647ba92220021a5bb1
// source: serde_unsigned_value.scxml
// SCE-MAP: serde_unsigned_value.scxml:19 :: _forge_body

// SCE Forge: Auto-generated from Extended SCXML (sce:kind="algorithm")
// Runtime: sce_forge_runtime
// Do not edit — regenerate from the source SCXML file.
//
// RFC §synth-5-A: pure synchronous function with bounded loops. Free
// function, no instance state. `#![no_std]`-clean when no `bytes`
// parameter (this fixture: no_std_clean = false).

/// The digest of the document this unit is generated from (docs/adr/0174): a unit
/// that names this one by its path is held to it where the two are compiled.
#[allow(dead_code)]
pub const SCE_DOCUMENT_DIGEST: u64 = 0x232f45de1346b381;

#[allow(clippy::all)]
#[allow(unused_assignments)]
#[inline]
pub fn serde_unsigned_value_t1_wn6_uint32(bytes: &[u8]) -> Result<u32, sce_forge_runtime::algorithm::AlgorithmError> {
    if !(bytes.len() >= 32 / 8) {
        return Err(sce_forge_runtime::algorithm::AlgorithmError::Precondition);
    }
    let mut v: u32 = 0;
    let mut k: u32 = 0;
    while k < sce_forge_runtime::algorithm::proven::div::<u32>(32u32, 8u32) {
        let b: u32 = sce_forge_runtime::algorithm::at(&bytes, k)? as u32;
        v = v | sce_forge_runtime::algorithm::proven::shl::<u32, _>(b, sce_forge_runtime::algorithm::proven::mul::<u32>(8, k));
        k = sce_forge_runtime::algorithm::proven::add::<u32>(k, 1);
    }
    return Ok(v);
}