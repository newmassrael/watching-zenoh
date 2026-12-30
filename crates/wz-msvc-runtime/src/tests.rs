// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The runtime held to the standard library's own operations: the memory functions and the 64-bit
//! division on any x86 host (the x86 Linux and Windows builds run them alike), and the labels a
//! program's calls reach, under their test names, on the MSVC targets.

use std::vec;
use std::vec::Vec;

use crate::mem::{self, AVX2, SSE2};

/// Every level this processor runs: SSE2 always, AVX2 where it is detected.
fn levels() -> Vec<u8> {
    let mut out = vec![SSE2];
    if mem::level() == AVX2 {
        out.push(AVX2);
    }
    out
}

/// `len` bytes of a fixed sequence, different for each `seed`.
fn pattern(len: usize, seed: u32) -> Vec<u8> {
    let mut x = seed.wrapping_mul(2_654_435_761).wrapping_add(0x9E37_79B9);
    (0..len)
        .map(|_| {
            x ^= x << 13;
            x ^= x >> 17;
            x ^= x << 5;
            x as u8
        })
        .collect()
}

/// The sizes at and around every boundary of the paths: each size to 300, the string instruction's
/// thresholds, and the copy that writes around the caches.
fn sizes() -> Vec<usize> {
    let mut out: Vec<usize> = (0..=300).collect();
    for edge in [512usize, 1024, 2048, 4096, 8192, 65536, 2 << 20] {
        out.extend([edge - 1, edge, edge + 1, edge + 33]);
    }
    out
}

/// The offsets a size is tried at: every alignment within 16 bytes for the short sizes, a few for
/// the long ones.
fn offsets(size: usize) -> &'static [usize] {
    if size <= 300 {
        &[0, 1, 2, 3, 4, 7, 8, 9, 15, 16, 17, 31, 32, 33]
    } else {
        &[0, 1, 15, 32]
    }
}

const GUARD: usize = 64;

#[test]
fn memcpy_copies_every_size_and_alignment_and_nothing_else() {
    let mut checked = 0;
    for level in levels() {
        for size in sizes() {
            let src = pattern(size + GUARD, size as u32);
            for &soff in offsets(size) {
                for &doff in offsets(size) {
                    let mut dst = vec![0xEEu8; size + 2 * GUARD];
                    // SAFETY: both ranges lie in their own buffers, which do not overlap.
                    let ret = unsafe {
                        mem::memcpy_at(
                            level,
                            dst.as_mut_ptr().add(doff),
                            src.as_ptr().add(soff),
                            size,
                        )
                    };
                    assert_eq!(
                        ret,
                        dst.as_mut_ptr().wrapping_add(doff),
                        "level {level} size {size}"
                    );
                    assert_eq!(
                        &dst[doff..doff + size],
                        &src[soff..soff + size],
                        "level {level} size {size} src+{soff} dst+{doff}"
                    );
                    assert!(
                        dst[..doff].iter().all(|&b| b == 0xEE),
                        "wrote below, size {size}"
                    );
                    assert!(
                        dst[doff + size..].iter().all(|&b| b == 0xEE),
                        "wrote past, size {size}"
                    );
                    checked += 1;
                }
            }
        }
    }
    assert!(checked > 5000, "ANTI-VACUITY: {checked} copies");
}

/// Overlap in both directions at every distance a path splits on, held to `copy_within`.
#[test]
fn memmove_copies_overlapping_ranges_either_way() {
    let deltas: [isize; 18] = [
        -129, -128, -65, -64, -33, -32, -17, -16, -1, 1, 16, 17, 32, 33, 64, 65, 128, 129,
    ];
    let mut checked = 0;
    for level in levels() {
        for size in sizes() {
            for delta in deltas {
                let span = 200usize;
                let base = pattern(size + 2 * span, size as u32 ^ 0x55);
                let s = span;
                let d = (span as isize + delta) as usize;
                let mut want = base.clone();
                want.copy_within(s..s + size, d);
                let mut have = base;
                let p = have.as_mut_ptr();
                // SAFETY: both ranges lie in `have`; `memmove` allows them to overlap.
                let ret = unsafe { mem::memmove_at(level, p.add(d), p.add(s), size) };
                assert_eq!(ret, p.wrapping_add(d));
                assert!(have == want, "level {level} size {size} delta {delta}");
                checked += 1;
            }
            // Apart: the copy without overlap the function hands on.
            let src = pattern(size, 7);
            let mut dst = vec![0u8; size];
            // SAFETY: two buffers of `size` bytes.
            unsafe { mem::memmove_at(level, dst.as_mut_ptr(), src.as_ptr(), size) };
            assert!(dst == src, "level {level} size {size} apart");
        }
    }
    assert!(checked > 5000, "ANTI-VACUITY: {checked} moves");
}

#[test]
fn memset_fills_with_the_low_byte_only_within_the_range() {
    let mut checked = 0;
    for level in levels() {
        for size in sizes() {
            for &off in offsets(size) {
                for (value, byte) in [(0, 0u8), (0xA5, 0xA5), (0x1FF, 0xFF), (-1, 0xFF)] {
                    let mut buf = vec![0x11u8; size + 2 * GUARD];
                    // SAFETY: the range lies in `buf`.
                    let ret =
                        unsafe { mem::memset_at(level, buf.as_mut_ptr().add(off), value, size) };
                    assert_eq!(ret, buf.as_mut_ptr().wrapping_add(off));
                    assert!(
                        buf[off..off + size].iter().all(|&b| b == byte),
                        "level {level} size {size}"
                    );
                    assert!(
                        buf[..off].iter().all(|&b| b == 0x11),
                        "wrote below, size {size}"
                    );
                    assert!(
                        buf[off + size..].iter().all(|&b| b == 0x11),
                        "wrote past, size {size}"
                    );
                    checked += 1;
                }
            }
        }
    }
    assert!(checked > 5000, "ANTI-VACUITY: {checked} fills");
}

/// Equal ranges compare 0; a range that differs answers the difference of the first differing
/// bytes read unsigned (0x00 against 0xFF is below), wherever the difference lies.
#[test]
fn memcmp_answers_the_first_difference_read_unsigned() {
    let mut checked = 0;
    for level in levels() {
        for size in sizes() {
            let a = pattern(size + GUARD, size as u32 ^ 0xA);
            let off = if size > 300 { 1 } else { 3 };
            let a = &a[off..off + size];
            let b = a.to_vec();
            // SAFETY: both ranges are `size` bytes.
            assert_eq!(
                unsafe { mem::memcmp_at(level, a.as_ptr(), b.as_ptr(), size) },
                0,
                "size {size}"
            );
            let positions: Vec<usize> = if size <= 70 {
                (0..size).collect()
            } else {
                [
                    0,
                    1,
                    15,
                    16,
                    31,
                    63,
                    64,
                    127,
                    128,
                    size / 2,
                    size - 17,
                    size - 16,
                    size - 1,
                ]
                .into_iter()
                .filter(|&k| k < size)
                .collect()
            };
            for k in positions {
                for (x, y) in [(0x00u8, 0xFFu8), (0xFF, 0x00), (0x7F, 0x80), (0x41, 0x42)] {
                    let (mut p, mut q) = (a.to_vec(), b.clone());
                    p[k] = x;
                    q[k] = y;
                    // A difference after the first one does not change the answer.
                    if k + 1 < size {
                        p[size - 1] ^= 0x5A;
                    }
                    let want = i32::from(x) - i32::from(y);
                    // SAFETY: both ranges are `size` bytes.
                    let have = unsafe { mem::memcmp_at(level, p.as_ptr(), q.as_ptr(), size) };
                    assert_eq!(have, want, "level {level} size {size} at {k}");
                    checked += 1;
                }
            }
        }
    }
    assert!(checked > 5000, "ANTI-VACUITY: {checked} comparisons");
}

#[test]
fn strlen_counts_to_the_first_zero_at_every_alignment() {
    for len in (0..=100).chain([255, 256, 4095, 5000]) {
        for off in 0..32 {
            let mut buf = vec![b'x'; off + len + 1 + 32];
            buf[off + len] = 0;
            // SAFETY: a zero byte ends the string within `buf`.
            let have = unsafe { mem::strlen(buf.as_ptr().add(off)) };
            assert_eq!(have, len, "length {len} at +{off}");
        }
    }
}

#[test]
fn wcslen_counts_to_the_first_zero_unit_at_every_alignment() {
    for len in (0..=100).chain([255, 256, 4095, 5000]) {
        for off in 0..16 {
            // A unit with one zero byte, either one, is not the zero unit.
            let mut buf = vec![0x0100u16; off + len + 1 + 16];
            for unit in buf.iter_mut().skip(1).step_by(2) {
                *unit = 0x0001;
            }
            buf[off + len] = 0;
            // SAFETY: a zero unit ends the string within `buf`.
            let have = unsafe { mem::wcslen(buf.as_ptr().add(off)) };
            assert_eq!(have, len, "length {len} at +{off}");
        }
    }
}

/// The values a division helper splits on: the halves of the word, the signs, and their neighbours.
#[cfg(target_arch = "x86")]
const EDGES: [u64; 20] = [
    0,
    1,
    2,
    3,
    7,
    0x7FFF_FFFF,
    0x8000_0000,
    0xFFFF_FFFF,
    0x1_0000_0000,
    0x1_0000_0001,
    0x1_FFFF_FFFF,
    0xFFFF_FFFF_0000_0000,
    0x7FFF_FFFF_FFFF_FFFE,
    0x7FFF_FFFF_FFFF_FFFF,
    0x8000_0000_0000_0000,
    0x8000_0000_0000_0001,
    0xFFFF_FFFF_FFFF_FFFE,
    u64::MAX,
    0x0123_4567_89AB_CDEF,
    0xFEDC_BA98_7654_3210,
];

/// Pairs over the edges and a fixed sequence of every width of dividend and divisor.
#[cfg(target_arch = "x86")]
fn division_pairs() -> Vec<(u64, u64)> {
    let mut out: Vec<(u64, u64)> = EDGES
        .iter()
        .flat_map(|&n| EDGES.iter().map(move |&d| (n, d)))
        .collect();
    let mut x: u64 = 0x2545_F491_4F6C_DD1D;
    for _ in 0..20_000 {
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        let n = x >> (x as u32 % 64);
        let d = x.rotate_left(29) >> ((x >> 8) as u32 % 64);
        out.push((n, d));
    }
    out.retain(|&(_, d)| d != 0);
    out
}

/// The helpers agree with the compiler's own division (the C runtime's helper on Windows, the
/// compiler's built-ins on Linux), the signed ones with its wrapping division.
#[cfg(target_arch = "x86")]
#[test]
fn the_division_helpers_agree_with_the_compilers_division() {
    use crate::int64::{alldiv, allrem, aulldiv, aullrem};
    let pairs = division_pairs();
    for &(n, d) in &pairs {
        assert_eq!(aulldiv(n, d), n / d, "{n:#x} / {d:#x}");
        assert_eq!(aullrem(n, d), n % d, "{n:#x} % {d:#x}");
        let (sn, sd) = (n as i64, d as i64);
        assert_eq!(alldiv(sn, sd), sn.wrapping_div(sd), "{sn} / {sd}");
        assert_eq!(allrem(sn, sd), sn.wrapping_rem(sd), "{sn} % {sd}");
    }
    assert_eq!(
        alldiv(i64::MIN, -1),
        i64::MIN,
        "the quotient past the range wraps"
    );
    assert_eq!(allrem(i64::MIN, -1), 0);
    assert!(pairs.len() > 19_000, "ANTI-VACUITY: {} pairs", pairs.len());
}

/// The product helper agrees with the compiler's wrapping product, signed and unsigned alike.
#[cfg(target_arch = "x86")]
#[test]
fn the_product_helper_agrees_with_the_compilers_product() {
    use crate::int64::allmul;
    let pairs = division_pairs();
    for &(a, b) in &pairs {
        assert_eq!(allmul(a, b), a.wrapping_mul(b), "{a:#x} * {b:#x}");
        assert_eq!(
            allmul(a, b) as i64,
            (a as i64).wrapping_mul(b as i64),
            "{} * {}",
            a as i64,
            b as i64
        );
    }
    assert!(pairs.len() > 19_000, "ANTI-VACUITY: {} pairs", pairs.len());
}

/// Values and counts a shift is asked: the edges and a fixed sequence, each by every count a register's
/// low byte can hold about the two words' ends.
#[cfg(target_arch = "x86")]
fn shift_values() -> Vec<u64> {
    division_pairs()
        .into_iter()
        .take(600)
        .map(|(n, _)| n)
        .chain([0, 1, 1 << 31, 1 << 32, 1 << 63, u64::MAX])
        .collect()
}

/// `value` shifted by the helper `at`, called as the compiler calls one: the value in `edx:eax`, the
/// count in `cl` under a word whose other bytes say nothing. The count's word and the register that
/// held the helper's address are read back, which the helper keeps.
#[cfg(target_arch = "x86")]
fn shifted(at: unsafe extern "C" fn(), value: u64, count: u8) -> u64 {
    let counted = 0xA5A5_A500 | u32::from(count);
    let (lo, hi, count_after, at_after): (u32, u32, u32, u32);
    // SAFETY: the helper reads and writes `eax`, `edx`, `ecx`'s low byte and the flags alone.
    unsafe {
        core::arch::asm!(
            "call edi",
            inout("edi") at as usize => at_after,
            inout("eax") value as u32 => lo,
            inout("edx") (value >> 32) as u32 => hi,
            inout("ecx") counted => count_after,
        );
    }
    assert_eq!(count_after, counted, "the count's register is as it was");
    assert_eq!(at_after, at as usize as u32, "a register it is not told of");
    (u64::from(hi) << 32) | u64::from(lo)
}

/// The shift helpers agree with the compiler's own shifts at every count of a 64-bit value, and past
/// it answer as the C runtime's do: zero, and the sign alone for the signed one.
#[cfg(target_arch = "x86")]
#[test]
fn the_shift_helpers_agree_with_the_compilers_shifts() {
    use crate::int64::{allshl, allshr, aullshr};
    for value in shift_values() {
        for count in 0..=255u8 {
            let by = u32::from(count);
            let signed = value as i64;
            assert_eq!(
                shifted(allshl, value, count),
                value.checked_shl(by).unwrap_or(0),
                "{value:#x} << {count}"
            );
            assert_eq!(
                shifted(aullshr, value, count),
                value.checked_shr(by).unwrap_or(0),
                "{value:#x} >> {count}"
            );
            assert_eq!(
                shifted(allshr, value, count) as i64,
                signed >> by.min(63),
                "{signed} >> {count}"
            );
        }
    }
}

/// The string searches agree with a search of the same bytes by the standard library, at every
/// place a match or a near match can start.
#[test]
fn the_string_searches_agree_with_the_standard_librarys() {
    use crate::string::{strchr, strstr};
    let haystacks: [&[u8]; 6] = [
        b"",
        b"a",
        b"-----BEGIN CERTIFICATE-----",
        b"CN=node,O=wz,C=KR",
        b"aaab aab ab b",
        b"x509 x509v3 x5",
    ];
    let needles: [&[u8]; 8] = [b"", b"a", b"ab", b"aab", b"-----", b"O=", b"x5", b"absent"];
    let mut checked = 0;
    for h in haystacks {
        let hz = [h, &b"\0"[..]].concat();
        for c in 0u8..=255 {
            // SAFETY: `hz` ends in a zero byte.
            let got = unsafe { strchr(hz.as_ptr(), i32::from(c)) };
            let want = if c == 0 {
                Some(h.len())
            } else {
                h.iter().position(|&b| b == c)
            };
            assert_eq!(
                (!got.is_null()).then(|| got as usize - hz.as_ptr() as usize),
                want,
                "strchr {h:?} {c}"
            );
            checked += 1;
        }
        for n in needles {
            let nz = [n, &b"\0"[..]].concat();
            // SAFETY: both end in a zero byte.
            let got = unsafe { strstr(hz.as_ptr(), nz.as_ptr()) };
            let want = if n.is_empty() {
                Some(0)
            } else {
                h.windows(n.len()).position(|w| w == n)
            };
            assert_eq!(
                (!got.is_null()).then(|| got as usize - hz.as_ptr() as usize),
                want,
                "strstr {h:?} {n:?}"
            );
            checked += 1;
        }
    }
    assert!(checked > 1500, "ANTI-VACUITY: {checked} searches");
}

/// A drawn cookie keeps the form Visual Studio's runtime gives it: on x64 its top 16 bits clear, on
/// x86 never clear, and never the default a module holds before its attach.
#[test]
fn a_fresh_cookie_has_the_runtimes_form() {
    use crate::gs::{fresh_cookie, DEFAULT_COOKIE};
    for random in [
        0usize,
        1,
        0x4711,
        DEFAULT_COOKIE,
        usize::MAX,
        usize::MAX / 3,
    ] {
        let cookie = fresh_cookie(random);
        assert_ne!(cookie, DEFAULT_COOKIE, "{random:#x}");
        #[cfg(target_arch = "x86_64")]
        assert_eq!(cookie >> 48, 0, "{random:#x}");
        #[cfg(target_arch = "x86")]
        assert_ne!(cookie >> 16, 0, "{random:#x}");
    }
    assert_eq!(fresh_cookie(DEFAULT_COOKIE), DEFAULT_COOKIE + 1);
    assert_eq!(fresh_cookie(0x1234_5678), 0x1234_5678);
}

/// The x64 handler reads a frame's cookie where its handler data and its function's unwind data
/// put it: at the frame plus the offset, or from the aligned base when the frame is aligned, and
/// XORed with the frame moved by the frame register's offset.
#[cfg(target_arch = "x86_64")]
#[test]
fn the_frame_cookie_is_read_where_the_handler_data_puts_it() {
    use crate::gs::{frame_cookie, DispatcherContext, RuntimeFunction};
    const COOKIE: u64 = 0x0000_1234_5678_9ABC;
    // An image of one function: its unwind data at offset 16, whose fourth byte holds the frame
    // register's offset in its high nibble.
    for frame_offset in [0u8, 2] {
        for aligned in [false, true] {
            let mut image = [0u8; 64];
            image[16 + 3] = frame_offset << 4;
            let entry = RuntimeFunction {
                begin: 0,
                end: 8,
                unwind_data: 16,
            };
            let mut stack = [0u64; 64];
            let frame = stack.as_ptr() as u64 + 8 * 8;
            let xor = frame + u64::from(frame_offset) * 16;
            // Unaligned: the cookie at the frame plus 40. Aligned: from the frame plus 24, rounded
            // down to 32, plus 40.
            let base = if aligned { (frame + 24) & !31 } else { frame };
            let slot = ((base + 40 - stack.as_ptr() as u64) / 8) as usize;
            stack[slot] = COOKIE ^ xor;
            // The frame as the handler is given it, taken from the stack as written.
            let frame = stack.as_ptr() as u64 + 8 * 8;
            let data: [i32; 3] = if aligned {
                [40 | 4, 24, 32]
            } else {
                [40, 0, 0]
            };
            let dispatcher = DispatcherContext {
                control_pc: 0,
                image_base: image.as_ptr() as u64,
                function_entry: &entry,
                establisher_frame: frame,
                target_ip: 0,
                context_record: core::ptr::null_mut(),
                language_handler: core::ptr::null_mut(),
                handler_data: data.as_ptr(),
            };
            // SAFETY: every pointer the context names lies in this frame's own arrays.
            let read = unsafe { frame_cookie(frame, &dispatcher) };
            assert_eq!(
                read as u64, COOKIE,
                "frame offset {frame_offset} aligned {aligned}"
            );
        }
    }
}

/// `count` pairs of a fixed sequence of bit patterns, different for each `seed`: every sign,
/// exponent and significand, with the second operand's exponent near the first's half the time,
/// where the division takes few steps and the remainder is often a subnormal or zero.
fn operand_bits(count: usize, seed: u64, width: u32, fraction: u32) -> Vec<(u64, u64)> {
    let mut s = seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1;
    let mut next = move || {
        s ^= s << 13;
        s ^= s >> 7;
        s ^= s << 17;
        s
    };
    let mask = if width == 64 {
        u64::MAX
    } else {
        (1u64 << width) - 1
    };
    let exponent = (mask >> 1) & !((1u64 << fraction) - 1);
    (0..count)
        .map(|i| {
            let a = next() & mask;
            let mut b = next() & mask;
            if i % 2 == 0 {
                let lowered = (a & exponent).saturating_sub((next() % 6) << fraction);
                b = (b & !exponent) | lowered;
            }
            (a, b)
        })
        .collect()
}

/// The values every remainder is tried at, of both signs: zeros, the smallest and largest
/// subnormals, the smallest normal, small integers, a third, the largest finite, the infinities and
/// a NaN.
macro_rules! specials {
    ($float:ty) => {{
        let mut out = vec![
            0.0,
            <$float>::from_bits(1),
            <$float>::from_bits(3),
            <$float>::MIN_POSITIVE - <$float>::from_bits(1),
            <$float>::MIN_POSITIVE,
            0.5,
            1.0,
            1.5,
            2.0,
            3.0,
            7.0,
            1.0 / 3.0,
            10.0,
            1e10,
            <$float>::MAX,
            <$float>::INFINITY,
            <$float>::NAN,
        ];
        let negated: Vec<$float> = out.iter().map(|v| -v).collect();
        out.extend(negated);
        out
    }};
}

/// `fmod` answers what the standard library's remainder of two `f64`s answers (the host's C
/// runtime's `fmod`), bit for bit, a NaN where it answers one: at every pair of special values and
/// at a million pairs of patterns.
#[test]
fn fmod_is_the_exact_remainder_of_the_host() {
    let specials = specials!(f64);
    let mut pairs: Vec<(f64, f64)> = Vec::new();
    for &x in &specials {
        for &y in &specials {
            pairs.push((x, y));
        }
    }
    pairs.extend(
        operand_bits(1_000_000, 1, 64, 52)
            .into_iter()
            .map(|(a, b)| (f64::from_bits(a), f64::from_bits(b))),
    );
    for (x, y) in pairs {
        let (got, want) = (crate::math::fmod(x, y), x % y);
        if want.is_nan() {
            assert!(got.is_nan(), "fmod({x:e}, {y:e}) = {got:e}, not a NaN");
        } else {
            assert_eq!(
                got.to_bits(),
                want.to_bits(),
                "fmod({x:e}, {y:e}) = {got:e}, not {want:e}"
            );
        }
    }
}

/// `fmodf` answers what the standard library's remainder of two `f32`s answers, as `fmod` does.
#[test]
fn fmodf_is_the_exact_remainder_of_the_host() {
    let specials = specials!(f32);
    let mut pairs: Vec<(f32, f32)> = Vec::new();
    for &x in &specials {
        for &y in &specials {
            pairs.push((x, y));
        }
    }
    pairs.extend(
        operand_bits(1_000_000, 2, 32, 23)
            .into_iter()
            .map(|(a, b)| (f32::from_bits(a as u32), f32::from_bits(b as u32))),
    );
    for (x, y) in pairs {
        let (got, want) = (crate::math::fmodf(x, y), x % y);
        if want.is_nan() {
            assert!(got.is_nan(), "fmodf({x:e}, {y:e}) = {got:e}, not a NaN");
        } else {
            assert_eq!(
                got.to_bits(),
                want.to_bits(),
                "fmodf({x:e}, {y:e}) = {got:e}, not {want:e}"
            );
        }
    }
}

#[cfg(all(windows, target_env = "msvc"))]
mod labels {
    use core::ffi::c_void;
    use std::vec;

    extern "C" {
        #[link_name = "wzrt_memcpy"]
        fn label_memcpy(d: *mut u8, s: *const u8, n: usize) -> *mut u8;
        #[link_name = "wzrt_memmove"]
        fn label_memmove(d: *mut u8, s: *const u8, n: usize) -> *mut u8;
        #[link_name = "wzrt_memset"]
        fn label_memset(d: *mut u8, c: i32, n: usize) -> *mut u8;
        #[link_name = "wzrt_memcmp"]
        fn label_memcmp(a: *const u8, b: *const u8, n: usize) -> i32;
        #[link_name = "wzrt_strlen"]
        fn label_strlen(s: *const u8) -> usize;
        #[link_name = "wzrt_wcslen"]
        fn label_wcslen(s: *const u16) -> usize;
        #[link_name = "wzrt_fmod"]
        fn label_fmod(x: f64, y: f64) -> f64;
        #[link_name = "wzrt___CxxFrameHandler3"]
        fn label_frame_handler(
            r: *mut c_void,
            f: *mut c_void,
            c: *mut c_void,
            d: *mut c_void,
        ) -> i32;
        #[link_name = "wzrt__fltused"]
        static LABEL_FLTUSED: i32;
    }

    extern "system" {
        #[link_name = "wzrt__DllMainCRTStartup"]
        fn label_entry(module: *mut c_void, reason: u32, reserved: *mut c_void) -> i32;
    }

    /// A call of each memory function's C name reaches its function with its arguments as they
    /// were passed, and returns its answer.
    #[test]
    fn the_memory_labels_reach_their_functions() {
        let src: vec::Vec<u8> = (0..=255u8).collect();
        let mut dst = vec![0u8; 256];
        // SAFETY: each range lies in its buffer, and `text` ends in a zero byte.
        unsafe {
            assert_eq!(
                label_memcpy(dst.as_mut_ptr(), src.as_ptr(), 256),
                dst.as_mut_ptr()
            );
            assert!(dst == src);
            assert_eq!(label_memcmp(dst.as_ptr(), src.as_ptr(), 256), 0);
            dst[200] = 0;
            assert_eq!(label_memcmp(dst.as_ptr(), src.as_ptr(), 256), -200);
            label_memmove(dst.as_mut_ptr().add(1), dst.as_ptr(), 255);
            assert_eq!(&dst[1..201], &src[0..200]);
            label_memset(dst.as_mut_ptr(), 0x17C, 256);
            assert!(dst.iter().all(|&b| b == 0x7C));
            let text = b"seventeen bytes!!\0";
            assert_eq!(label_strlen(text.as_ptr()), 17);
            let wide = [0x100u16, 1, 0x100, 0, 7];
            assert_eq!(label_wcslen(wide.as_ptr()), 3);
        }
    }

    /// The `DllMain` of the test program, which the entry hands each notice on to: it answers the
    /// reason, and that it was handed the module and what is reserved as the loader hands them.
    extern "C" fn dll_main(module: *mut c_void, reason: u32, reserved: *mut c_void) -> i32 {
        if module as usize == 0x1000 && reserved as usize == 0x2000 {
            reason as i32
        } else {
            -1
        }
    }

    #[cfg(target_arch = "x86_64")]
    core::arch::global_asm!(
        ".text",
        ".globl wzrt_DllMain",
        "wzrt_DllMain:",
        "jmp {}",
        sym dll_main
    );
    #[cfg(target_arch = "x86")]
    core::arch::global_asm!(
        ".text",
        ".globl _wzrt_DllMain@12",
        "_wzrt_DllMain@12:",
        "push dword ptr [esp + 12]",
        "push dword ptr [esp + 12]",
        "push dword ptr [esp + 12]",
        "call {}",
        "add esp, 12",
        "ret 12",
        sym dll_main
    );

    /// The entry hands every notice on to the library's `DllMain`, the process's attach after the
    /// cookie was drawn, and answers what it answers. Turned red by an entry that answers itself, or
    /// one that loses an argument over the draw.
    #[test]
    fn the_entry_hands_every_notice_on() {
        for reason in 0..4 {
            // SAFETY: the entry reads the reason alone, and the test's `DllMain` reads no memory.
            let answer =
                unsafe { label_entry(0x1000 as *mut c_void, reason, 0x2000 as *mut c_void) };
            assert_eq!(answer, reason as i32);
        }
    }

    /// The handler searches on; the marker is a zero.
    #[test]
    fn the_handler_searches_on() {
        // SAFETY: the handler reads no argument, and the marker is a word of the label's.
        unsafe {
            let null = core::ptr::null_mut();
            assert_eq!(
                label_frame_handler(null, null, null, null),
                1,
                "ExceptionContinueSearch"
            );
            assert_eq!(core::ptr::read_volatile(&raw const LABEL_FLTUSED), 0);
        }
    }

    /// The stack probe touches the pages of the size asked and keeps every register but the stack
    /// pointer, which x64's leaves alone.
    #[cfg(target_arch = "x86_64")]
    #[test]
    fn the_stack_probe_keeps_the_registers_and_the_stack_pointer() {
        for size in [0x10usize, 0xFFF, 0x1000, 0x1001, 0x10000 + 0x123] {
            let (rax, rcx, moved): (usize, usize, usize);
            // SAFETY: the probe reads the pages below the stack pointer of this thread's stack,
            // which is larger than the largest size; the stack pointer is put back whatever it does.
            unsafe {
                core::arch::asm!(
                    "mov {base}, rsp",
                    "call wzrt___chkstk",
                    "mov {moved}, {base}",
                    "sub {moved}, rsp",
                    "mov rsp, {base}",
                    base = out(reg) _,
                    moved = out(reg) moved,
                    inout("rax") size => rax,
                    inout("rcx") 0x5A5A_5A5A_5A5A_5A5Ausize => rcx,
                );
            }
            assert_eq!(
                moved, 0,
                "the x64 probe does not move the stack pointer, size {size:#x}"
            );
            assert_eq!(rax, size);
            assert_eq!(rcx, 0x5A5A_5A5A_5A5A_5A5A);
        }
    }

    /// x86's probe lowers the stack pointer by the size, as the compiler's call expects, and keeps
    /// every other register.
    #[cfg(target_arch = "x86")]
    #[test]
    fn the_stack_probe_lowers_the_stack_pointer_by_the_size() {
        for size in [0x10u32, 0xFFF, 0x1000, 0x1001, 0x10000 + 0x123] {
            let (eax, ecx, lowered): (u32, u32, u32);
            // SAFETY: as on x64; the stack pointer is put back after it is read.
            unsafe {
                core::arch::asm!(
                    "mov {base}, esp",
                    "call _wzrt__chkstk",
                    "mov {lowered}, {base}",
                    "sub {lowered}, esp",
                    "mov esp, {base}",
                    base = out(reg) _,
                    lowered = out(reg) lowered,
                    inout("eax") size => eax,
                    inout("ecx") 0x5A5A_5A5Au32 => ecx,
                );
            }
            assert_eq!(
                lowered, size,
                "the x86 probe lowers the stack pointer by the size"
            );
            assert_eq!(eax, size);
            assert_eq!(ecx, 0x5A5A_5A5A);
        }
    }

    /// Calls the division helper at `$label` as the compiler calls one: the dividend and the
    /// divisor pushed, the helper to pop them. Gives the result and the bytes left on the stack.
    #[cfg(target_arch = "x86")]
    macro_rules! call_helper {
        ($label:literal, $n:expr, $d:expr) => {{
            let (n, d): (u64, u64) = ($n, $d);
            let args: [u32; 4] = [n as u32, (n >> 32) as u32, d as u32, (d >> 32) as u32];
            let (lo, hi, left): (u32, u32, u32);
            // SAFETY: the helper reads the four words pushed; the stack pointer is put back
            // whatever it popped, so a helper that pops otherwise fails the test, not the program.
            unsafe {
                // `edi`, which the helper keeps, holds the stack pointer across the call and then the
                // bytes the helper left on the stack, which put back the stack pointer: a register
                // the asm names itself, since `clobber_abi` admits no output of a register class.
                core::arch::asm!(
                    "mov edi, esp",
                    "push dword ptr [{args} + 12]",
                    "push dword ptr [{args} + 8]",
                    "push dword ptr [{args} + 4]",
                    "push dword ptr [{args}]",
                    concat!("call ", $label),
                    "sub edi, esp",
                    "add esp, edi",
                    args = in(reg) args.as_ptr(),
                    out("edi") left,
                    lateout("eax") lo,
                    lateout("edx") hi,
                    clobber_abi("C"),
                );
            }
            ((u64::from(hi) << 32) | u64::from(lo), left)
        }};
    }

    /// Each helper's C name answers the compiler's own division and pops its two operands.
    #[cfg(target_arch = "x86")]
    #[test]
    fn the_division_labels_answer_and_pop_their_operands() {
        for (n, d) in super::division_pairs().into_iter().take(2_000) {
            let (q, left) = call_helper!("_wzrt__aulldiv", n, d);
            assert_eq!((q, left), (n / d, 0), "{n:#x} / {d:#x}");
            let (r, left) = call_helper!("_wzrt__aullrem", n, d);
            assert_eq!((r, left), (n % d, 0), "{n:#x} % {d:#x}");
            let (sn, sd) = (n as i64, d as i64);
            let (q, left) = call_helper!("_wzrt__alldiv", n, d);
            assert_eq!((q as i64, left), (sn.wrapping_div(sd), 0), "{sn} / {sd}");
            let (r, left) = call_helper!("_wzrt__allrem", n, d);
            assert_eq!((r as i64, left), (sn.wrapping_rem(sd), 0), "{sn} % {sd}");
            let (p, left) = call_helper!("_wzrt__allmul", n, d);
            assert_eq!((p, left), (n.wrapping_mul(d), 0), "{n:#x} * {d:#x}");
        }
    }

    /// Each shift's C name answers the compiler's own shift.
    #[cfg(target_arch = "x86")]
    #[test]
    fn the_shift_labels_answer_the_compilers_shifts() {
        extern "C" {
            #[link_name = "wzrt__allshl"]
            fn label_allshl();
            #[link_name = "wzrt__allshr"]
            fn label_allshr();
            #[link_name = "wzrt__aullshr"]
            fn label_aullshr();
        }
        for value in super::shift_values() {
            for count in 0..64u8 {
                assert_eq!(super::shifted(label_allshl, value, count), value << count);
                assert_eq!(super::shifted(label_aullshr, value, count), value >> count);
                let signed = super::shifted(label_allshr, value, count) as i64;
                assert_eq!(signed, value as i64 >> count);
            }
        }
    }

    extern "C" {
        #[link_name = "wzrt_strchr"]
        fn label_strchr(s: *const u8, c: i32) -> *mut u8;
        #[link_name = "wzrt_strstr"]
        fn label_strstr(h: *const u8, n: *const u8) -> *mut u8;
        #[link_name = "wzrt___security_cookie"]
        static LABEL_COOKIE: usize;
    }

    #[cfg(target_arch = "x86_64")]
    extern "C" {
        #[link_name = "wzrt___security_check_cookie"]
        fn label_check_cookie(cookie: usize);
    }
    #[cfg(target_arch = "x86")]
    extern "fastcall" {
        #[link_name = "wzrt___security_check_cookie"]
        fn label_check_cookie(cookie: usize);
    }

    #[cfg(target_arch = "x86_64")]
    extern "C" {
        #[link_name = "wzrt_fmodf"]
        fn label_fmodf(x: f32, y: f32) -> f32;
    }

    /// The floating remainder's C names reach their functions with their operands and answer
    /// theirs, on x86 through the x87 register a `cdecl` call returns a `double` in.
    #[test]
    fn the_remainder_labels_reach_their_functions() {
        // SAFETY: the labels jump to the remainder functions, which take two numbers.
        unsafe {
            assert_eq!(label_fmod(7.5, 2.0).to_bits(), 1.5f64.to_bits());
            assert_eq!(label_fmod(-7.5, 2.0).to_bits(), (-1.5f64).to_bits());
            #[cfg(target_arch = "x86_64")]
            assert_eq!(label_fmodf(7.5, -2.0).to_bits(), 1.5f32.to_bits());
        }
    }

    /// The string searches' C names reach their functions.
    #[test]
    fn the_string_labels_reach_their_functions() {
        let text = b"CN=node,O=wz\0";
        // SAFETY: both strings end in a zero byte.
        unsafe {
            assert_eq!(
                label_strchr(text.as_ptr(), i32::from(b',')),
                text.as_ptr().add(7).cast_mut()
            );
            assert!(label_strchr(text.as_ptr(), i32::from(b'#')).is_null());
            assert_eq!(
                label_strstr(text.as_ptr(), c"O=".as_ptr().cast()),
                text.as_ptr().add(8).cast_mut()
            );
            assert!(label_strstr(text.as_ptr(), c"OU=".as_ptr().cast()).is_null());
        }
    }

    /// The process's attach draws the cookie, and the check of a stored value equal to it returns.
    #[test]
    fn the_attach_draws_the_cookie_and_its_check_passes_it() {
        // SAFETY: the entry's attach writes the cookie, which no frame of this test holds yet; the
        // check reads it and returns when the value is equal.
        unsafe {
            assert_eq!(
                label_entry(0x1000 as *mut c_void, 1, 0x2000 as *mut c_void),
                1
            );
            let cookie = core::ptr::read_volatile(&raw const LABEL_COOKIE);
            assert_ne!(
                cookie,
                crate::gs::DEFAULT_COOKIE,
                "the attach drew no cookie"
            );
            assert_eq!(
                crate::gs::fresh_cookie(cookie),
                cookie,
                "the cookie has the runtime's form"
            );
            label_check_cookie(cookie);
        }
    }
}
