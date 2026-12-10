// SCE-GENERATED — DO NOT EDIT
// source-hash: ee8ea1a9ae6d662771db214e81859fb8fa6584c48c9173c9688fa1b49439ea53
// source: serde_leb128_value.scxml
// SCE-MAP: serde_leb128_value.scxml:19 :: _forge_body

// SCE Forge: Auto-generated from Extended SCXML (sce:kind="algorithm")
// Runtime: sce_forge_runtime
// Do not edit — regenerate from the source SCXML file.
//
// RFC §synth-5-A: pure synchronous function with bounded loops. Free
// function, no instance state. `#![no_std]`-clean when no `bytes`
// parameter (this fixture: no_std_clean = false).

use super::serde_leb128_read;

/// The digest of the document this unit is generated from (docs/adr/0174): a unit
/// that names this one by its path is held to it where the two are compiled.
#[allow(dead_code)]
pub const SCE_DOCUMENT_DIGEST: u64 = 0xee8ea1a9ae6d6627;

#[allow(clippy::all)]
#[allow(unused_assignments)]
#[inline]
pub fn serde_leb128_value(bytes: &[u8]) -> Result<serde_leb128_read::SerdeLeb128ReadPayload, sce_forge_runtime::algorithm::AlgorithmError> {
    let mut value: u64 = 0;
    let mut length: u32 = 0;
    let mut i: u32 = 0;
    while length == 0 && i < bytes.len() as u32 {
        let b: u8 = sce_forge_runtime::algorithm::at(&bytes, i)?;
        if i == 9 {
            if !(b < 2) {
                return Err(sce_forge_runtime::algorithm::AlgorithmError::Precondition);
            }
        }
        let low: u64 = (b & 127) as u64;
        value = value | sce_forge_runtime::algorithm::proven::shl::<u64, _>(low, sce_forge_runtime::algorithm::proven::mul::<u32>(7, i));
        if b & 128 == 0 {
            length = sce_forge_runtime::algorithm::proven::add::<u32>(i, 1);
        }
        i = sce_forge_runtime::algorithm::proven::add::<u32>(i, 1);
    }
    if !(length != 0) {
        return Err(sce_forge_runtime::algorithm::AlgorithmError::Precondition);
    }
    let read = serde_leb128_read::SerdeLeb128ReadPayload { value: value, length: length };
    return Ok(read);
}