// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The buffer security check's runtime (`/GS`, the MSVC compiler's default): what C code compiled
//! with it calls. A function with a buffer on its stack stores the process's cookie, XORed with its
//! frame, below its return address when it is entered, and hands the stored value to
//! `__security_check_cookie` before it returns; an x64 function with such a frame names
//! `__GSHandlerCheck` as its exception handler, which checks the cookie of a frame an exception
//! passes through. A value that differs from the cookie ends the process at once (`__fastfail`),
//! as Visual Studio's runtime does: the frame was written past a buffer.
//!
//! The cookie is drawn from the system's random generator when the DLL is attached to the process,
//! before any of its functions runs (`crate::symbols`). The arithmetic is here, on any x86 host, so
//! the tests read it; the labels and the cookie itself are the MSVC targets' (`crate::symbols`).

/// The cookie a module holds before it is attached, Visual Studio's value for the width: a cookie
/// still equal to it was never drawn.
#[cfg(target_arch = "x86_64")]
pub const DEFAULT_COOKIE: usize = 0x0000_2B99_2DDF_A232;
#[cfg(target_arch = "x86")]
pub const DEFAULT_COOKIE: usize = 0xBB40_E64E;

/// The `__fastfail` code of a cookie that differs from the process's.
pub const FAST_FAIL_STACK_COOKIE_CHECK_FAILURE: u32 = 2;
/// The `__fastfail` code of an index the compiler's range check refused.
pub const FAST_FAIL_RANGE_CHECK_FAILURE: u32 = 8;

/// The cookie made from `random` bits, as Visual Studio's runtime makes it: on x64 the top 16 bits
/// clear, so a string copy past a buffer cannot write a whole cookie, and never the default.
pub fn fresh_cookie(random: usize) -> usize {
    #[cfg(target_arch = "x86_64")]
    let cookie = random & 0x0000_FFFF_FFFF_FFFF;
    // x86: the top 16 bits are never zero, for the same reason, read the other way.
    #[cfg(target_arch = "x86")]
    let cookie = if random & 0xFFFF_0000 == 0 {
        random | ((random | 0x4711) << 16)
    } else {
        random
    };
    if cookie == DEFAULT_COOKIE {
        DEFAULT_COOKIE + 1
    } else {
        cookie
    }
}

/// What the system's exception dispatcher hands a language handler on x64 (`DISPATCHER_CONTEXT`),
/// up to the field read here.
#[cfg(target_arch = "x86_64")]
#[repr(C)]
pub struct DispatcherContext {
    pub control_pc: u64,
    pub image_base: u64,
    pub function_entry: *const RuntimeFunction,
    pub establisher_frame: u64,
    pub target_ip: u64,
    pub context_record: *mut core::ffi::c_void,
    pub language_handler: *mut core::ffi::c_void,
    pub handler_data: *const i32,
}

/// A function's entry in the image's exception table (`RUNTIME_FUNCTION`): its unwind data is at
/// the image base plus `unwind_data`.
#[cfg(target_arch = "x86_64")]
#[repr(C)]
pub struct RuntimeFunction {
    pub begin: u32,
    pub end: u32,
    pub unwind_data: u32,
}

/// The cookie the frame at `establisher_frame` stores, XORed back with what the function XORed it
/// with, so it equals the process's cookie when the frame is whole. The handler data of a
/// `/GS` frame (`GS_HANDLER_DATA`) is the cookie's offset, whose low three bits are flags, the
/// fourth (4) saying the frame is aligned: then the cookie lies from the frame plus the second word,
/// rounded down to the third word's alignment. The value XORed into it is the frame, moved by the
/// frame register's offset of the function's unwind data (the high nibble of its fourth byte, in
/// 16-byte units) when it has one.
///
/// # Safety
/// `dispatcher` is the dispatcher's context for a frame of a function whose handler data is a
/// `/GS` frame's, in a mapped image.
#[cfg(target_arch = "x86_64")]
pub unsafe fn frame_cookie(establisher_frame: u64, dispatcher: *const DispatcherContext) -> usize {
    let data = (*dispatcher).handler_data;
    let offset_word = *data;
    let mut base = establisher_frame;
    if offset_word & 4 != 0 {
        let aligned_base_offset = i64::from(*data.add(1));
        let alignment = i64::from(*data.add(2));
        base = (base.wrapping_add_signed(aligned_base_offset) as i64 & -alignment) as u64;
    }
    let cookie_offset = i64::from(offset_word & !7);
    let unwind = ((*dispatcher).image_base + u64::from((*(*dispatcher).function_entry).unwind_data))
        as *const u8;
    let frame_offset = u64::from(*unwind.add(3) >> 4);
    let xor = establisher_frame.wrapping_add(frame_offset * 16);
    let stored = *(base.wrapping_add_signed(cookie_offset) as *const u64);
    (stored ^ xor) as usize
}
