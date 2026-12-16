// SCE-GENERATED — DO NOT EDIT
// source-hash: 72943ac7e93321d1eeee80e762deed9d62a35b151edbf7aa5b563a158ed7f9ac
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
pub const SCE_DOCUMENT_DIGEST: u64 = 0x72943ac7e93321d1;

#[allow(clippy::all)]
#[allow(unused_assignments)]
pub fn serde_unsigned_value_t1_wn6_uint16(bytes: &[u8]) -> Result<u16, sce_forge_runtime::algorithm::AlgorithmError> {
    if !(bytes.len() >= 16 / 8) {
        return Err(sce_forge_runtime::algorithm::AlgorithmError::Precondition);
    }
    let mut v: u16 = 0;
    let mut k: u32 = 0;
    while k < sce_forge_runtime::algorithm::proven::u32::div(16u32, 8u32) {
        let b: u16 = sce_forge_runtime::algorithm::checked::at(&bytes, k as i128)? as u16;
        v = v | sce_forge_runtime::algorithm::proven::u16::shl(b, sce_forge_runtime::algorithm::proven::u32::mul(8, k));
        k = sce_forge_runtime::algorithm::proven::u32::add(k, 1);
    }
    return Ok(v);
}