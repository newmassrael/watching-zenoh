// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The C runtime an MSVC-target library without `std` links in Visual Studio's place.
//!
//! On `x86_64-pc-windows-msvc` and `i686-pc-windows-msvc` the compiler's own code calls what it
//! expects of the C runtime: the memory functions (`memcpy`, `memmove`, `memset`, `memcmp`) and
//! `strlen`, which `core` reads a C string with, `wcslen`, which the compiler makes of a loop over
//! 16-bit units to a zero one (a Windows text), the floating remainder `fmod` (and `fmodf` on x64)
//! a float's `%` is, the stack probe `__chkstk`, the `_fltused`
//! marker an object that uses floating point names, the DLL's entry `_DllMainCRTStartup`, the
//! language handler `__CxxFrameHandler3` the prebuilt `core`'s unwind tables name, and on x86 the
//! 64-bit multiplication, division and shift helpers. The C code the library links (Mbed TLS, for the `tls/` link) calls two
//! more of Visual Studio's runtime: its string searches `strchr` and `strstr` (`string`), and the
//! buffer security check's runtime the compiler's `/GS` code calls (`gs`). What that C code calls
//! of the system's own C runtime (the UCRT), it imports from the system by name. The toolchain's `compiler_builtins` defines none of them for these
//! targets, where they are the C runtime's: the link of the pico C library with the toolchain's
//! linker and no library of Visual Studio leaves these names unresolved and no other. This crate
//! defines them, so that library links without Visual Studio and imports no C runtime DLL.
//!
//! The image's load configuration directory, which Visual Studio's runtime defines too and the
//! loader reads the security cookie and Control Flow Guard's table from, is here as well
//! (`load_config`), with the guard's check and dispatch pointers it names: a DLL linked with
//! `/guard:cf` without it carries the table and nothing that points the loader at it.
//!
//! It is linked by a library without `std` alone (`wz-capi-pico-lib` in a build that does not
//! unwind): a program with `std` links the C runtime, whose entry also starts that runtime, and two
//! definitions of a name would meet. The labels are in `symbols`; the functions they reach are Rust
//! functions under Rust names, which the tests call on any x86 host.
//!
//! Under a sanitizer an MSVC target's library takes the toolset's C runtime instead, and this crate
//! defines none of its labels (`toolset_c_runtime`, which `build.rs` sets and whose libraries it
//! names, by the rule of `c_runtime`): the sanitizer's runtime there is the toolset's, built over
//! that C runtime, whose static part its libraries bring onto the link and whose entry alone sets
//! up and runs what the sanitizer registers to run at the exit. So the instrumented library is a
//! DLL of the toolset's C runtime, as the programs built under the sanitizer beside it are, and the
//! release, under none, imports no C runtime DLL still.
//!
//! `no_builtins`: the copy and fill loops below would otherwise be read by the compiler as the very
//! functions they implement, and call them.

#![no_std]
#![no_builtins]

#[cfg(test)]
use wz_test_panics as _;

#[cfg(test)]
extern crate std;

#[cfg(any(target_arch = "x86", target_arch = "x86_64"))]
pub mod mem;

#[cfg(any(target_arch = "x86", target_arch = "x86_64"))]
pub mod string;

#[cfg(any(target_arch = "x86", target_arch = "x86_64"))]
pub mod math;

#[cfg(any(target_arch = "x86", target_arch = "x86_64"))]
pub mod gs;

#[cfg(target_arch = "x86")]
pub mod int64;

pub mod load_config;

#[cfg(all(
    windows,
    target_env = "msvc",
    any(target_arch = "x86", target_arch = "x86_64"),
    not(toolset_c_runtime)
))]
mod symbols;

#[cfg(test)]
mod c_runtime;

#[cfg(all(test, any(target_arch = "x86", target_arch = "x86_64")))]
mod tests;

#[cfg(all(
    windows,
    target_env = "msvc",
    not(any(target_arch = "x86", target_arch = "x86_64"))
))]
compile_error!(
    "wz-msvc-runtime has the C runtime of the x86 and x64 MSVC targets: another MSVC target needs \
     its own memory functions, stack probe and helpers here before a library without std links"
);
