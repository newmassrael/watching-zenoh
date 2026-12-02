// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The system's C runtime (the UCRT) as the C side calls it, for the pico C library without `std`
//! on an MSVC target, which links no library of Visual Studio or the Windows SDK
//! (`crates/.cargo/capi-nostd.toml`): Mbed TLS's certificate and PEM readers compare and copy
//! strings and format a certificate's names (`snprintf`), and its arena's debug reports write to
//! the error stream. Each function is imported from the API set the system exports it through, as
//! the library imports the UCRT's heap (wz-capi-pico `src/os/windows.rs`), so the DLL needs no C
//! runtime DLL of Visual Studio's. What C code calls of Visual Studio's own runtime (`strchr`,
//! `strstr`, the buffer security check) is defined by `wz-msvc-runtime`.
//!
//! Nothing in Rust calls these: they are here so the link has their import libraries. A build
//! with `std` takes the UCRT from `std`'s C runtime and does not declare them.

use core::ffi::{c_char, c_int, c_uint, c_void};

#[cfg_attr(
    target_arch = "x86",
    link(
        name = "api-ms-win-crt-string-l1-1-0.dll",
        kind = "raw-dylib",
        modifiers = "+verbatim",
        import_name_type = "undecorated"
    )
)]
#[cfg_attr(
    not(target_arch = "x86"),
    link(
        name = "api-ms-win-crt-string-l1-1-0.dll",
        kind = "raw-dylib",
        modifiers = "+verbatim"
    )
)]
#[expect(
    dead_code,
    reason = "declared for the import entries the C objects link against; Rust calls none of them"
)]
extern "C" {
    pub fn strcmp(a: *const c_char, b: *const c_char) -> c_int;
    pub fn strncmp(a: *const c_char, b: *const c_char, n: usize) -> c_int;
    pub fn strncpy(to: *mut c_char, from: *const c_char, n: usize) -> *mut c_char;
}

// The stream and formatting functions the UCRT's `<stdio.h>` inlines `snprintf`, `fprintf` and
// `stderr` into.
#[cfg_attr(
    target_arch = "x86",
    link(
        name = "api-ms-win-crt-stdio-l1-1-0.dll",
        kind = "raw-dylib",
        modifiers = "+verbatim",
        import_name_type = "undecorated"
    )
)]
#[cfg_attr(
    not(target_arch = "x86"),
    link(
        name = "api-ms-win-crt-stdio-l1-1-0.dll",
        kind = "raw-dylib",
        modifiers = "+verbatim"
    )
)]
extern "C" {
    pub fn __acrt_iob_func(index: c_uint) -> *mut c_void;
    pub fn __stdio_common_vfprintf(
        options: u64,
        stream: *mut c_void,
        format: *const c_char,
        locale: *mut c_void,
        args: *mut c_void,
    ) -> c_int;
    pub fn __stdio_common_vsprintf(
        options: u64,
        buffer: *mut c_char,
        count: usize,
        format: *const c_char,
        locale: *mut c_void,
        args: *mut c_void,
    ) -> c_int;
}
