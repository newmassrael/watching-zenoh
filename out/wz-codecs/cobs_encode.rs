// SCE-GENERATED — DO NOT EDIT
// source-hash: 8ef49f79860cb6cefd1ee2b8879be50769e399f7bf4824a8d4689168deeea2a9
// source: cobs_encode.scxml
// SCE-MAP: cobs_encode.scxml:71 :: _forge_body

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
pub const SCE_DOCUMENT_DIGEST: u64 = 0x8ef49f79860cb6ce;

#[allow(clippy::all)]
#[inline]
pub fn cobs_encode<SceStorage: ::sce_forge_runtime::portable::ListStorage>(data: &[u8], out: &mut SceBytes<1516, SceStorage>) -> Result<(), sce_forge_runtime::algorithm::AlgorithmError> {
    cobs_encode_into(data, &mut out.destination())
}

/// The body of [`cobs_encode`], which writes the value it returns into
/// the part of a collection its caller hands it (docs/adr/0210, D8).
#[allow(clippy::all)]
#[allow(unused_assignments)]
pub fn cobs_encode_into<SceStorage: ::sce_forge_runtime::portable::ListStorage, const SCE_ROOM: usize>(data: &[u8], out: &mut ::sce_forge_runtime::portable::Destination<'_, u8, SCE_ROOM, SceStorage>) -> Result<(), sce_forge_runtime::algorithm::AlgorithmError> {
    let n: u32 = data.len() as u32;
    let _ = &n;
    out.clear();
    out.reserve(1516);
    let mut p: u32 = 0;
    let mut done: bool = false;
    while done == false {
        let mut q: u32 = p;
        let mut run: u16 = 0;
        while (q as usize) < data.len() && run < 254 && sce_forge_runtime::algorithm::checked::at(&data, q as i128)? != 0 {
            q = sce_forge_runtime::algorithm::proven::u32::add(q, 1);
            run = sce_forge_runtime::algorithm::proven::u16::add(run, 1);
        }
        let code: u8 = sce_forge_runtime::algorithm::proven::u16::add(run, 1) as u8;
        out.push(code)?;
        let mut k: u32 = p;
        while k < q {
            out.push(sce_forge_runtime::algorithm::checked::at(&data, k as i128)?)?;
            k = sce_forge_runtime::algorithm::proven::u32::add(k, 1);
        }
        if q as usize >= data.len() {
            done = true;
        } else {
            if run < 254 {
                p = sce_forge_runtime::algorithm::proven::u32::add(q, 1);
                if p as usize >= data.len() {
                    let last: u8 = 1;
                    out.push(last)?;
                    done = true;
                }
            } else {
                p = q;
            }
        }
        if done == true && run >= 254 {
            let tail: u8 = 1;
            out.push(tail)?;
        }
    }
    return Ok(());
}