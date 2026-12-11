// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A DLL with one global and two doors to it, the control of a build under AddressSanitizer
//! (`Cargo.toml` says why). Its C runtime, and so its entry, is the C library's (`wz_msvc_runtime`).

#![no_std]

// The C runtime under test, whose entry the linker takes for the DLL's.
extern crate wz_msvc_runtime;

const TABLE_LEN: usize = 16;

/// The DLL's global, which the sanitizer surrounds with poisoned bytes once its constructor has
/// registered it.
static TABLE: [u8; TABLE_LEN] = [0x5A; TABLE_LEN];

/// The length of the global, so the program reads its last byte and the one past it.
#[no_mangle]
pub extern "C" fn probe_global_len() -> usize {
    TABLE_LEN
}

/// Byte `index` of the global, an instrumented load; `probe_global_len()` reads past its end.
#[no_mangle]
pub extern "C" fn probe_global_read(index: usize) -> u8 {
    // SAFETY: none past the global's end; the control reads one byte past it on purpose, which a
    // build under AddressSanitizer reports and ends the process on before the read returns.
    unsafe { core::ptr::read_volatile(TABLE.as_ptr().wrapping_add(index)) }
}

#[panic_handler]
fn panic(_: &core::panic::PanicInfo) -> ! {
    loop {
        core::hint::spin_loop();
    }
}
