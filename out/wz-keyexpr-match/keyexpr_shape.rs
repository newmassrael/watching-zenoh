// SCE-GENERATED — DO NOT EDIT
// source-hash: e9274caab1e5b9d532f78297d8ca2a68072e0287a98e3973faf7fb7b5df5a85f
// source: keyexpr_shape.scxml
// SCE-MAP: keyexpr_shape.scxml:12 :: _forge_body

// SCE Forge: Auto-generated from Extended SCXML (sce:kind="algorithm")
// Runtime: sce_forge_runtime
// Do not edit — regenerate from the source SCXML file.
//
// RFC §synth-5-A: pure synchronous function with bounded loops. Free
// function, no instance state. `#![no_std]`-clean when no `bytes`
// parameter (this fixture: no_std_clean = false).

use super::keyexpr_shape_schema;

/// The digest of the document this unit is generated from (docs/adr/0174): a unit
/// that names this one by its path is held to it where the two are compiled.
#[allow(dead_code)]
pub const SCE_DOCUMENT_DIGEST: u64 = 0xe9274caab1e5b9d5;

#[allow(clippy::all)]
#[allow(unused_assignments)]
#[inline]
pub fn keyexpr_shape(k: &[u8]) -> keyexpr_shape_schema::KeyexprShapeSchemaPayload {
    let n: u32 = k.len() as u32;
    let mut chunks: u32 = 1;
    let mut empty: bool = n == 0;
    let mut star: bool = false;
    let mut double_star: bool = false;
    let mut dollar: bool = false;
    let mut run: u8 = 0;
    let mut stars: u8 = 0;
    for &byte in k.iter() {
        if byte == 47 {
            if run == 0 {
                empty = true;
            }
            if run == 2 && stars == 2 {
                double_star = true;
            }
            if chunks < n {
                chunks = sce_forge_runtime::algorithm::proven::add::<u32>(chunks, 1);
            }
            run = 0;
            stars = 0;
        } else {
            if byte == 36 {
                dollar = true;
            }
            if byte == 42 {
                star = true;
                if stars < 3 {
                    stars = sce_forge_runtime::algorithm::proven::add::<u8>(stars, 1);
                }
            }
            if run < 3 {
                run = sce_forge_runtime::algorithm::proven::add::<u8>(run, 1);
            }
        }
    }
    if run == 0 {
        empty = true;
    }
    if run == 2 && stars == 2 {
        double_star = true;
    }
    let shape = keyexpr_shape_schema::KeyexprShapeSchemaPayload { chunks: if empty { 0 } else { chunks }, star: star, double_star: double_star, dollar: dollar };
    return shape;
}