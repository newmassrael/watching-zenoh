// SCE-GENERATED — DO NOT EDIT
// source-hash: dbf51d73db241f944c5429ae6a1494f352be2dbebce210bba38a93631bf954ba
// source: serde_leb128_byte.scxml
// SCE-MAP: serde_leb128_byte.scxml:17 :: _forge_body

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
pub const SCE_DOCUMENT_DIGEST: u64 = 0xdbf51d73db241f94;

#[allow(clippy::all)]
#[allow(unused_assignments)]
#[inline]
pub fn serde_leb128_byte(value: u64, k: u32) -> u8 {
    if k < 10 {
        let low: u8 = (sce_forge_runtime::algorithm::proven::shr::<u64, _>(value, sce_forge_runtime::algorithm::proven::mul::<u32>(7, k)) & 127) as u8;
        if k < 9 {
            if sce_forge_runtime::algorithm::proven::shr::<u64, _>(value, sce_forge_runtime::algorithm::proven::mul::<u32>(7, sce_forge_runtime::algorithm::proven::add::<u32>(k, 1))) != 0 {
                return sce_forge_runtime::algorithm::proven::add::<u8>(low, 128);
            }
        }
        return low;
    }
    return 0;
}