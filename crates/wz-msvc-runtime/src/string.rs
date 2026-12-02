// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The string searches of Visual Studio's C runtime (`VCRUNTIME140.dll`, not the system's UCRT):
//! `strchr` and `strstr`, which C code the library links calls (Mbed TLS's certificate and PEM
//! readers). The UCRT's string functions are the system's and are imported from it by name where
//! they are called (`wz-tls-mbedtls`); these two are not in it, as `memcpy` and `strlen` are not.
//!
//! Byte loops: the strings they search are a certificate's names and a PEM header, a few dozen
//! bytes, and each read stays within the string, its terminator included.

use core::ptr::null_mut;

/// The C runtime's `strchr`: the first `c` (as a byte) in `s`, its terminator included, so a
/// search for zero finds the terminator; null when there is none.
///
/// # Safety
/// `s` points at a string ended by a zero byte.
pub unsafe extern "C" fn strchr(s: *const u8, c: i32) -> *mut u8 {
    let c = c as u8;
    let mut p = s;
    loop {
        let b = *p;
        if b == c {
            return p.cast_mut();
        }
        if b == 0 {
            return null_mut();
        }
        p = p.add(1);
    }
}

/// The C runtime's `strstr`: the first place `needle` occurs in `haystack`, `haystack` itself
/// for an empty needle; null when it does not occur.
///
/// # Safety
/// Both point at strings ended by a zero byte.
pub unsafe extern "C" fn strstr(haystack: *const u8, needle: *const u8) -> *mut u8 {
    if *needle == 0 {
        return haystack.cast_mut();
    }
    let mut p = haystack;
    while *p != 0 {
        // A mismatch stops the comparison, at the latest at the haystack's terminator, which
        // differs from every byte of the needle before its own.
        let mut i = 0;
        while *needle.add(i) != 0 && *p.add(i) == *needle.add(i) {
            i += 1;
        }
        if *needle.add(i) == 0 {
            return p.cast_mut();
        }
        p = p.add(1);
    }
    null_mut()
}
