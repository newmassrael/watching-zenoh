// SCE-GENERATED — DO NOT EDIT
// source-hash: e9a631108f7184e931a73d4650346e04fdc839e4ee3e3c67935ebeb224012a21
// source: crc32.scxml
// SCE-MAP: crc32.scxml:49 :: _forge_body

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
pub const SCE_DOCUMENT_DIGEST: u64 = 0xe9a631108f7184e9;

#[allow(clippy::all)]
#[allow(unused_assignments)]
pub fn crc32(data: &[u8]) -> u32 {
    let mut crc: u32 = 0xFFFFFFFF;
    for &b in data.iter() {
        let bb: u32 = b as u32;
        crc = crc ^ bb;
        let mut i: u8 = 0;
        while i < 8 {
            if crc & 1 != 0 {
                crc = crc >> 1 ^ 0x04C11DB7;
            } else {
                crc = crc >> 1;
            }
            i = sce_forge_runtime::algorithm::proven::u8::add(i, 1);
        }
    }
    return crc ^ 0xFFFFFFFF;
}