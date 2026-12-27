// SCE-GENERATED — DO NOT EDIT
// source-hash: 30aa315ee2071975b9ce5c39ff90f49952e552d7763becffe0118b96beb107f6
// source: cobs_decode.scxml
// SCE-MAP: cobs_decode.scxml:100 :: _forge_body

// SCE Forge: Auto-generated from Extended SCXML (sce:kind="algorithm")
// Runtime: sce_forge_runtime
// Do not edit — regenerate from the source SCXML file.
//
// RFC §synth-5-A: pure synchronous function with bounded loops. Free
// function, no instance state. `#![no_std]`-clean when no `bytes`
// parameter (this fixture: no_std_clean = false).

use sce_forge_runtime::portable::SceBytes;

/// The digest of the document this unit is generated from (docs/adr/0174): a unit
/// that names this one by its path is held to it where the two are compiled.
#[allow(dead_code)]
pub const SCE_DOCUMENT_DIGEST: u64 = 0x30aa315ee2071975;

#[allow(clippy::all)]
#[inline]
pub fn cobs_decode<SceStorage: ::sce_forge_runtime::portable::ListStorage>(data: &[u8], out: &mut SceBytes<1507, SceStorage>) -> Result<(), sce_forge_runtime::algorithm::AlgorithmError> {
    cobs_decode_into(data, &mut out.destination())
}

/// The body of [`cobs_decode`], which writes the value it returns into
/// the part of a collection its caller hands it (docs/adr/0210, D8).
#[allow(clippy::all)]
#[allow(unused_assignments)]
pub fn cobs_decode_into<SceStorage: ::sce_forge_runtime::portable::ListStorage, const SCE_ROOM: usize>(data: &[u8], out: &mut ::sce_forge_runtime::portable::Destination<'_, u8, SCE_ROOM, SceStorage>) -> Result<(), sce_forge_runtime::algorithm::AlgorithmError> {
    let n: u32 = data.len() as u32;
    let _ = &n;
    out.clear();
    out.reserve(1507);
    let mut i: u32 = 0;
    let mut prev: u16 = 255;
    let mut done: bool = false;
    while (i as usize) < data.len() && done == false {
        let code: u16 = sce_forge_runtime::algorithm::checked::at(&data, i as i128)? as u16;
        i = sce_forge_runtime::algorithm::proven::u32::add(i, 1);
        if code == 0 {
            done = true;
        } else {
            if prev != 255 {
                let z: u8 = 0;
                out.push(z)?;
            }
            let mut j: u16 = 1;
            while j < code && (i as usize) < data.len() {
                out.push(sce_forge_runtime::algorithm::checked::at(&data, i as i128)?)?;
                i = sce_forge_runtime::algorithm::proven::u32::add(i, 1);
                j = sce_forge_runtime::algorithm::proven::u16::add(j, 1);
            }
            prev = code;
        }
    }
    return Ok(());
}