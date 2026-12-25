// SCE-GENERATED — DO NOT EDIT
// source-hash: e9a631108f7184e931a73d4650346e04fdc839e4ee3e3c67935ebeb224012a21
// source: crc32.scxml


// SCE Forge: Auto-generated test-vector sidecar (RFC §synth-5-B B2)
// Companion to crc32.rs — do not edit; regenerate from the source SCXML.

use super::crc32::*;

#[test]
fn test_vector_crc32_l83() {
    let actual = crc32(&[0x31u8, 0x32u8, 0x33u8, 0x34u8, 0x35u8, 0x36u8, 0x37u8, 0x38u8, 0x39u8]);
    let expected: u32 = 0xfc4f2be9u32;
    assert_eq!(
        actual, expected,
        "<sce:test-vector> at SCXML L83: crc32(data=0x313233343536373839) returned {actual:?}, expected {expected:?}"
    );
}