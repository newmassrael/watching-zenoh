// SCE-GENERATED — DO NOT EDIT
// source-hash: a9b4b62bd21a1263ea921ae5339a08580987c81d3e0c089eb347a144be548cde
// source: locator_hint_end.scxml
// SCE-MAP: locator_hint_end.scxml:20 :: _forge_body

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
pub const SCE_DOCUMENT_DIGEST: u64 = 0xa9b4b62bd21a1263;

#[allow(clippy::all)]
#[allow(unused_assignments)]
#[inline]
pub fn locator_hint_end(declared: bool, hello: bool, permanent: bool, now_ms: u64, lifetime_ms: u64) -> Option<u64> {
    if declared && !permanent {
        return None;
    }
    if hello && permanent {
        return None;
    }
    if permanent {
        return Some(18446744073709551615);
    }
    return Some(u64::saturating_add(now_ms, lifetime_ms));
}