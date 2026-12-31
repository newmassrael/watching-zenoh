// SCE-GENERATED — DO NOT EDIT
// source-hash: bc5575950b1d922177e8158874a8c432dd59e162bde560177e769b773a0a0efe
// source: abi_gate_verdict.scxml
// SCE-MAP: abi_gate_verdict.scxml:30 :: _forge_body

// SCE Forge: Auto-generated from Extended SCXML (sce:kind="algorithm")
// Runtime: none
// Do not edit — regenerate from the source SCXML file.
//
// RFC §synth-5-A: pure synchronous function with bounded loops. Free
// function, no instance state. `#![no_std]`-clean when no `bytes`
// parameter (this fixture: no_std_clean = true).

/// The digest of the document this unit is generated from (docs/adr/0174): a unit
/// that names this one by its path is held to it where the two are compiled.
#[allow(dead_code)]
pub const SCE_DOCUMENT_DIGEST: u64 = 0xbc5575950b1d9221;

#[allow(clippy::all)]
#[allow(unused_assignments)]
pub fn abi_gate_verdict(host_major: u32, plugin_major: u32, host_minor: u32, plugin_minor: u32, host_first_size: u32, plugin_size: u32, host_align: u32, plugin_align: u32) -> u8 {
    if plugin_major != host_major {
        return 1;
    }
    if plugin_minor > host_minor {
        return 2;
    }
    if plugin_size < host_first_size {
        return 3;
    }
    if plugin_align != host_align {
        return 4;
    }
    return 0;
}