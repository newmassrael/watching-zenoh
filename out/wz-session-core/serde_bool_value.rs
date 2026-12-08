// SCE-GENERATED — DO NOT EDIT
// source-hash: 1a3d26d0fbc0d3ccf52771e47d66037a1b982c49f3d2939b4e052f1ffb109982
// source: serde_bool_value.scxml
// SCE-MAP: serde_bool_value.scxml:11 :: _forge_body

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
pub const SCE_DOCUMENT_DIGEST: u64 = 0x1a3d26d0fbc0d3cc;

#[allow(clippy::all)]
#[allow(unused_assignments)]
#[inline]
pub fn serde_bool_value(byte: u8) -> Result<bool, sce_forge_runtime::algorithm::AlgorithmError> {
    if !(byte < 2) {
        return Err(sce_forge_runtime::algorithm::AlgorithmError::Precondition);
    }
    return Ok(byte == 1);
}