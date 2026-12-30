// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The 64-bit integer helpers of the 32-bit MSVC target: `_aulldiv`, `_aullrem`, `_alldiv` and
//! `_allrem`, which the MSVC compiler calls for every 64-bit division and remainder, and
//! `_allmul`, which it calls for a 64-bit product it does not expand (the C side's, Mbed TLS and
//! the channel's `csrc/wz_tls.c`; LLVM expands Rust's in line), and `_allshl`, `_allshr` and
//! `_aullshr`, which it calls for a 64-bit shift by a count it does not know (the same C side's).
//!
//! The convention of the first five is `stdcall`'s: the two operands on the stack, the helper pops
//! both (`ret 16`), the result in `edx:eax`. So each is a `stdcall` function here, and its C name is
//! a label that jumps to it with the caller's stack untouched (`crate::symbols`). A shift's is its
//! own: the value in `edx:eax`, the count in `cl`, the result in `edx:eax` and every other register
//! as it was, so each shift is its instructions alone.
//!
//! Nothing below divides a 64-bit value with the operator, which would call the helper being
//! defined: a divisor below 2^32 takes two hardware divisions, a larger one, whose quotient fits in
//! 32 bits, the shift-and-subtract over the quotient's bits. A divisor of zero faults in the
//! hardware division, as the C runtime's helper does; the compiler checks for one before it calls.

use core::arch::{asm, naked_asm};

/// `(hi:lo) / d` and its remainder, by the hardware division. `d` is not zero and `hi < d`, so
/// the quotient fits in 32 bits.
#[inline(always)]
fn div_64_32(hi: u32, lo: u32, d: u32) -> (u32, u32) {
    let q: u32;
    let r: u32;
    // SAFETY: `hi < d` and `d != 0` (the callers' arguments), so `div` neither faults nor
    // overflows; it reads and writes registers only.
    unsafe {
        asm!("div {d}", d = in(reg) d, inout("eax") lo => q, inout("edx") hi => r,
             options(pure, nomem, nostack));
    }
    (q, r)
}

/// The quotient and the remainder of `n / d`.
#[inline(never)]
pub fn udivmod(n: u64, d: u64) -> (u64, u64) {
    if d >> 32 == 0 {
        let d32 = d as u32;
        let (qh, rh) = div_64_32(0, (n >> 32) as u32, d32);
        let (ql, r) = div_64_32(rh, n as u32, d32);
        ((u64::from(qh) << 32) | u64::from(ql), u64::from(r))
    } else {
        let mut q: u64 = 0;
        let mut r: u64 = n;
        // The divisor shifted up to the dividend's top bit: it cannot shift out of the word.
        let shift = d.leading_zeros() - n.leading_zeros().min(d.leading_zeros());
        let mut i = shift as i32;
        while i >= 0 {
            let ds = d << i;
            if r >= ds {
                r -= ds;
                q |= 1u64 << i;
            }
            i -= 1;
        }
        (q, r)
    }
}

/// `_allmul`: the low 64 bits of the product, which a signed and an unsigned product share. From
/// the 32-bit halves: the low halves' full product, and the two cross products' low 32 bits in the
/// high word (the high halves' product is past 64 bits).
pub extern "stdcall" fn allmul(a: u64, b: u64) -> u64 {
    let (a_lo, a_hi) = (a as u32, (a >> 32) as u32);
    let (b_lo, b_hi) = (b as u32, (b >> 32) as u32);
    let cross = a_lo
        .wrapping_mul(b_hi)
        .wrapping_add(a_hi.wrapping_mul(b_lo));
    (u64::from(a_lo) * u64::from(b_lo)).wrapping_add(u64::from(cross) << 32)
}

/// `_allshl`: `edx:eax` shifted left by `cl`, zero for a count past 63, which the C language gives
/// no meaning and the C runtime's helper answers so.
///
/// # Safety
/// Called by its instruction alone: it takes and gives registers no Rust signature names.
#[unsafe(naked)]
pub unsafe extern "C" fn allshl() {
    naked_asm!(
        "cmp cl, 64",
        "jae 3f",
        "cmp cl, 32",
        "jae 2f",
        "shld edx, eax, cl",
        "shl eax, cl",
        "ret",
        // The count's low five bits are what is left past the word that moves up.
        "2:",
        "mov edx, eax",
        "xor eax, eax",
        "shl edx, cl",
        "ret",
        "3:",
        "xor eax, eax",
        "xor edx, edx",
        "ret",
    )
}

/// `_aullshr`: `edx:eax` shifted right by `cl`, zeros let in; zero for a count past 63.
///
/// # Safety
/// As [`allshl`].
#[unsafe(naked)]
pub unsafe extern "C" fn aullshr() {
    naked_asm!(
        "cmp cl, 64",
        "jae 3f",
        "cmp cl, 32",
        "jae 2f",
        "shrd eax, edx, cl",
        "shr edx, cl",
        "ret",
        "2:",
        "mov eax, edx",
        "xor edx, edx",
        "shr eax, cl",
        "ret",
        "3:",
        "xor eax, eax",
        "xor edx, edx",
        "ret",
    )
}

/// `_allshr`: `edx:eax` shifted right by `cl`, the sign let in; the sign alone for a count past 63.
///
/// # Safety
/// As [`allshl`].
#[unsafe(naked)]
pub unsafe extern "C" fn allshr() {
    naked_asm!(
        "cmp cl, 64",
        "jae 3f",
        "cmp cl, 32",
        "jae 2f",
        "shrd eax, edx, cl",
        "sar edx, cl",
        "ret",
        "2:",
        "mov eax, edx",
        "sar edx, 31",
        "sar eax, cl",
        "ret",
        "3:",
        "sar edx, 31",
        "mov eax, edx",
        "ret",
    )
}

/// `_aulldiv`: the unsigned quotient.
pub extern "stdcall" fn aulldiv(n: u64, d: u64) -> u64 {
    udivmod(n, d).0
}

/// `_aullrem`: the unsigned remainder.
pub extern "stdcall" fn aullrem(n: u64, d: u64) -> u64 {
    udivmod(n, d).1
}

/// `_alldiv`: the signed quotient, rounded toward zero; `i64::MIN / -1` wraps, as the C runtime's.
pub extern "stdcall" fn alldiv(n: i64, d: i64) -> i64 {
    let q = udivmod(n.unsigned_abs(), d.unsigned_abs()).0 as i64;
    if (n < 0) != (d < 0) {
        q.wrapping_neg()
    } else {
        q
    }
}

/// `_allrem`: the signed remainder, of the dividend's sign.
pub extern "stdcall" fn allrem(n: i64, d: i64) -> i64 {
    let r = udivmod(n.unsigned_abs(), d.unsigned_abs()).1 as i64;
    if n < 0 {
        r.wrapping_neg()
    } else {
        r
    }
}
