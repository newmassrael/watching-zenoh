// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! AES-128-GCM, which every record of the channel is sealed by, held to the standards' answers on
//! each path the library has: the processor's instructions, which it takes where they are there, and
//! the table lookups it falls back on, which a machine that has the instructions otherwise never
//! runs. `build.rs` links `csrc/aes_paths.c` into this package's integration tests: the library the
//! channel links, and the library's own sources built with the tables alone.
#![cfg(all(feature = "vendored", target_os = "linux"))]

use wz_test_panics as _;

use std::ffi::c_int;

use wz_tls_mbedtls::channel::start;

/// The functions of one path (`csrc/aes_paths.c`).
struct Path {
    name: &'static str,
    ecb: unsafe extern "C" fn(c_int, *const u8, u32, *const u8, *mut u8) -> c_int,
    seal: Seal,
    open: Open,
    implementation: unsafe extern "C" fn() -> c_int,
}

type Seal = unsafe extern "C" fn(
    *const u8,
    u32,
    *const u8,
    *const u8,
    usize,
    *const u8,
    usize,
    *mut u8,
    *mut u8,
) -> c_int;
type Open = unsafe extern "C" fn(
    *const u8,
    u32,
    *const u8,
    *const u8,
    usize,
    *const u8,
    usize,
    *const u8,
    *mut u8,
) -> c_int;

macro_rules! paths {
    ($($constant:ident $name:literal $ecb:ident $seal:ident $open:ident $implementation:ident)*) => {
        extern "C" {
            $(
                fn $ecb(encrypt: c_int, key: *const u8, bits: u32, block: *const u8, out: *mut u8) -> c_int;
                fn $seal(
                    key: *const u8, bits: u32, iv: *const u8, aad: *const u8, aad_len: usize,
                    text: *const u8, len: usize, out: *mut u8, tag: *mut u8,
                ) -> c_int;
                fn $open(
                    key: *const u8, bits: u32, iv: *const u8, aad: *const u8, aad_len: usize,
                    text: *const u8, len: usize, tag: *const u8, out: *mut u8,
                ) -> c_int;
                fn $implementation() -> c_int;
            )*
        }
        $(
            const $constant: Path = Path {
                name: $name,
                ecb: $ecb,
                seal: $seal,
                open: $open,
                implementation: $implementation,
            };
        )*
    };
}

paths! {
    LIBRARY "the channel's library" wz_aes_library_ecb wz_aes_library_gcm_seal wz_aes_library_gcm_open
        wz_aes_library_implementation
    TABLES "the tables" wz_aes_tables_ecb wz_aes_tables_gcm_seal wz_aes_tables_gcm_open
        wz_aes_tables_implementation
}

impl Path {
    fn block(&self, encrypt: bool, key: &[u8], block: [u8; 16]) -> [u8; 16] {
        let mut out = [0u8; 16];
        // SAFETY: the key is as long as the bits say and both blocks are 16 bytes, live for the call.
        let ret = unsafe {
            (self.ecb)(
                c_int::from(encrypt),
                key.as_ptr(),
                bits(key),
                block.as_ptr(),
                out.as_mut_ptr(),
            )
        };
        assert_eq!(ret, 0, "{}", self.name);
        out
    }

    fn seal(&self, key: &[u8], iv: &[u8; 12], aad: &[u8], text: &[u8]) -> (Vec<u8>, [u8; 16]) {
        let (mut out, mut tag) = (vec![0u8; text.len()], [0u8; 16]);
        // SAFETY: each pointer is of a buffer of the length given beside it, 12 bytes for the
        // nonce and 16 for the tag, live for the call.
        let ret = unsafe {
            (self.seal)(
                key.as_ptr(),
                bits(key),
                iv.as_ptr(),
                aad.as_ptr(),
                aad.len(),
                text.as_ptr(),
                text.len(),
                out.as_mut_ptr(),
                tag.as_mut_ptr(),
            )
        };
        assert_eq!(ret, 0, "{}", self.name);
        (out, tag)
    }

    /// The text, or `None` when the tag does not prove it.
    fn open(
        &self,
        key: &[u8],
        iv: &[u8; 12],
        aad: &[u8],
        sealed: &[u8],
        tag: &[u8; 16],
    ) -> Option<Vec<u8>> {
        let mut out = vec![0u8; sealed.len()];
        // SAFETY: as in `seal`.
        let ret = unsafe {
            (self.open)(
                key.as_ptr(),
                bits(key),
                iv.as_ptr(),
                aad.as_ptr(),
                aad.len(),
                sealed.as_ptr(),
                sealed.len(),
                tag.as_ptr(),
                out.as_mut_ptr(),
            )
        };
        (ret == 0).then_some(out)
    }
}

fn bits(key: &[u8]) -> u32 {
    u32::try_from(key.len() * 8).expect("a key")
}

fn hex(text: &str) -> Vec<u8> {
    text.as_bytes()
        .chunks(2)
        .map(|pair| u8::from_str_radix(std::str::from_utf8(pair).expect("hex"), 16).expect("hex"))
        .collect()
}

fn block(text: &str) -> [u8; 16] {
    hex(text).try_into().expect("16 bytes")
}

/// Whether this processor has the instructions the library computes AES by.
#[cfg(any(target_arch = "x86", target_arch = "x86_64"))]
fn processor_has_aes() -> bool {
    std::arch::is_x86_feature_detected!("aes")
}

#[cfg(target_arch = "aarch64")]
fn processor_has_aes() -> bool {
    std::arch::is_aarch64_feature_detected!("aes")
}

/// The configuration asks for no instructions of another processor.
#[cfg(not(any(target_arch = "x86", target_arch = "x86_64", target_arch = "aarch64")))]
fn processor_has_aes() -> bool {
    false
}

/// The library takes the processor's instructions wherever the processor has them, and the other
/// path under test is the tables on any processor. The start of the channel's library is asked first,
/// as a program's is. Turned red by a configuration that leaves the instructions out, which every
/// answer below would still pass.
#[test]
fn the_library_computes_aes_by_the_processors_instructions_where_it_has_them() {
    let arena: &'static mut [u8] = vec![0u8; 64 << 10].leak();
    start(arena).expect("the library starts on its arena");
    // SAFETY: neither takes an argument; each asks the processor and answers.
    let (library, tables) = unsafe { ((LIBRARY.implementation)(), (TABLES.implementation)()) };
    assert_eq!(library, c_int::from(processor_has_aes()));
    assert_eq!(tables, 0, "the other path is the tables");
}

/// The worked examples of FIPS 197, appendix C: one block under a key of each length, encrypted and
/// decrypted, by each path.
#[test]
fn each_path_answers_fips_197() {
    let plain = block("00112233445566778899aabbccddeeff");
    let key: Vec<u8> = (0u8..32).collect();
    for (len, cipher) in [
        (16, "69c4e0d86a7b0430d8cdb78070b4c55a"),
        (24, "dda97ca4864cdfe06eaf70a0ec0d7191"),
        (32, "8ea2b7ca516745bfeafc49904b496089"),
    ] {
        for path in [LIBRARY, TABLES] {
            let sealed = path.block(true, &key[..len], plain);
            assert_eq!(sealed, block(cipher), "{} at {len} bytes", path.name);
            assert_eq!(
                path.block(false, &key[..len], sealed),
                plain,
                "{}",
                path.name
            );
        }
    }
}

/// Test cases 2 and 4 of the GCM specification (McGrew and Viega, appendix B) under AES-128, by each
/// path: one block with nothing beside it, and 60 bytes with 20 authenticated beside them, whose
/// last block is short.
#[test]
fn each_path_answers_the_gcm_specification() {
    let case_4 = (
        "feffe9928665731c6d6a8f9467308308",
        "cafebabefacedbaddecaf888",
        "feedfacedeadbeeffeedfacedeadbeefabaddad2",
        "d9313225f88406e5a55909c5aff5269a86a7a9531534f7da2e4c303d8a318a72\
         1c3c0c95956809532fcf0e2449a6b525b16aedf5aa0de657ba637b39",
        "42831ec2217774244b7221b784d0d49ce3aa212f2c02a4e035c17e2329aca12e\
         21d514b25466931c7d8f6a5aac84aa051ba30b396a0aac973d58e091",
        "5bc94fbc3221a5db94fae95ae7121a47",
    );
    let case_2 = (
        "00000000000000000000000000000000",
        "000000000000000000000000",
        "",
        "00000000000000000000000000000000",
        "0388dace60b6a392f328c2b971b2fe78",
        "ab6e47d42cec13bdf53a67b21257bddf",
    );
    for (key, iv, aad, plain, sealed, tag) in [case_2, case_4] {
        let (key, aad, plain) = (hex(key), hex(aad), hex(plain));
        let iv: [u8; 12] = hex(iv).try_into().expect("12 bytes");
        for path in [LIBRARY, TABLES] {
            let (out, made) = path.seal(&key, &iv, &aad, &plain);
            assert_eq!(out, hex(sealed), "{}", path.name);
            assert_eq!(made, block(tag), "{}", path.name);
            assert_eq!(
                path.open(&key, &iv, &aad, &out, &made),
                Some(plain.clone()),
                "{}",
                path.name
            );
        }
    }
}

/// What one path seals the other opens, at every length about a block's edge and at a record's, and
/// each refuses a changed byte of the text, of what is authenticated beside it, and of the tag.
#[test]
fn the_two_paths_seal_and_open_for_each_other() {
    let key: [u8; 16] = std::array::from_fn(|i| 0x2d ^ u8::try_from(i * 17).expect("a byte"));
    let iv = [0x5a; 12];
    let aad = [0x17, 0x03, 0x03, 0x00, 0x35];
    for len in (0..=65usize).chain([1024, 1500, 16384]) {
        let plain: Vec<u8> = (0..len).map(|i| (i % 251) as u8).collect();
        let sealed = LIBRARY.seal(&key, &iv, &aad, &plain);
        assert_eq!(sealed, TABLES.seal(&key, &iv, &aad, &plain), "{len} bytes");
        let (text, tag) = sealed;
        for path in [LIBRARY, TABLES] {
            assert_eq!(
                path.open(&key, &iv, &aad, &text, &tag).as_ref(),
                Some(&plain)
            );
            let mut other_tag = tag;
            other_tag[15] ^= 1;
            assert_eq!(path.open(&key, &iv, &aad, &text, &other_tag), None);
            let mut other_aad = aad;
            other_aad[4] ^= 1;
            assert_eq!(path.open(&key, &iv, &other_aad, &text, &tag), None);
            if let Some(last) = len.checked_sub(1) {
                let mut other_text = text.clone();
                other_text[last] ^= 0x80;
                assert_eq!(path.open(&key, &iv, &aad, &other_text, &tag), None);
            }
        }
    }
}
