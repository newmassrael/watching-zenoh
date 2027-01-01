// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The host's library of open tables (`include/zext_tablegen.h`): a config document made the bytes
//! `zext_open_from` opens a session from, and those bytes told as text. The table itself is the
//! device library's (`abi::open_table::tool`); here are its own names, result codes and the one
//! rule of lengths its two outputs keep.

#[cfg(test)]
use wz_test_panics as _;

use core::ffi::{c_char, c_void};
use core::fmt::Write as _;
use std::cell::RefCell;
use std::ffi::CString;
use std::sync::Once;

use abi::open_table::door::ZEXT_OPEN_TABLE_ASKS_TRANSPORT as ASKS_TRANSPORT;
use abi::open_table::door::ZEXT_OPEN_TABLE_ASKS_VALUES as ASKS_VALUES;
use abi::open_table::tool;
use abi::result::{ZEXT_ERR_UNSUPPORTED, Z_ERR_SYSTEM_OUT_OF_MEMORY};
use wz_session_core::diag::{self, Level, Logger, Sink};

/// `ZEXT_TABLEGEN_*`, what every call answers.
#[allow(non_camel_case_types)]
pub type zext_tablegen_result_t = i32;

pub const ZEXT_TABLEGEN_OK: zext_tablegen_result_t = 0;
pub const ZEXT_TABLEGEN_E_NULL: zext_tablegen_result_t = -1;
pub const ZEXT_TABLEGEN_E_INVALID: zext_tablegen_result_t = -2;
pub const ZEXT_TABLEGEN_E_UNSUPPORTED: zext_tablegen_result_t = -3;
pub const ZEXT_TABLEGEN_E_CONFIG: zext_tablegen_result_t = -4;
pub const ZEXT_TABLEGEN_E_MEMORY: zext_tablegen_result_t = -5;
pub const ZEXT_TABLEGEN_E_SHORT: zext_tablegen_result_t = -6;

/// `ZEXT_TABLEGEN_BOUND`.
pub const ZEXT_TABLEGEN_BOUND: u32 = tool::BOUND;
/// `ZEXT_TABLEGEN_ABI_VERSION`.
pub const ZEXT_TABLEGEN_ABI_VERSION: u32 = 1;

thread_local! {
    /// What the code built in said of the refusal under way on this thread.
    static WHY: RefCell<Option<String>> = const { RefCell::new(None) };
}

/// Keeps the warnings and errors of the call of the thread that wrote them.
struct Why;

impl Sink for Why {
    fn write(&self, level: Level, _target: &str, args: core::fmt::Arguments<'_>) {
        if level > Level::Warn {
            return;
        }
        WHY.with(|why| {
            let Ok(mut why) = why.try_borrow_mut() else {
                return;
            };
            if let Some(text) = why.as_mut() {
                if !text.is_empty() {
                    text.push('\n');
                }
                // A write into a string fails only as the formatted value does.
                let _ = text.write_fmt(args);
            }
        });
    }

    fn flush(&self) {}
}

static LOG: Logger<Why> = Logger::new(Why);

/// `body`, and what was said on this thread while it ran. The logger is this library's own copy
/// of the facade's, which nothing outside the library reads or sets.
fn hear<R>(body: impl FnOnce() -> R) -> (R, String) {
    static INSTALL: Once = Once::new();
    INSTALL.call_once(|| {
        if diag::install(&LOG).is_ok() {
            diag::set_level(Some(Level::Warn));
        }
    });
    WHY.with(|why| *why.borrow_mut() = Some(String::new()));
    let answer = body();
    let said = WHY.with(|why| why.borrow_mut().take()).unwrap_or_default();
    (answer, said)
}

/// Write `said` into the `capacity` bytes at `why` as a NUL-terminated text cut to fit, at the end
/// of a character; nothing at a `capacity` of 0.
///
/// # Safety
/// `why` is writable for `capacity` bytes where that is above 0.
unsafe fn tell_why(why: *mut c_char, capacity: usize, said: &str) {
    if capacity == 0 {
        return;
    }
    let mut end = said.len().min(capacity - 1);
    while !said.is_char_boundary(end) {
        end -= 1;
    }
    // SAFETY: the caller's: `end` bytes and the NUL lie within `capacity`.
    unsafe {
        core::ptr::copy_nonoverlapping(said.as_ptr().cast::<c_char>(), why, end);
        why.add(end).write(0);
    }
}

/// `bytes` written into the `capacity` bytes at `out` by the one rule of lengths: `*len` is what they
/// take, a NULL `out` of no capacity asks it, and a short `out` is written nothing.
///
/// # Safety
/// `len` is writable; `out` is writable for `capacity` bytes where that is above 0.
unsafe fn hand_out(
    bytes: &[u8],
    out: *mut u8,
    capacity: usize,
    len: *mut usize,
) -> zext_tablegen_result_t {
    // SAFETY: the caller's.
    unsafe { len.write(bytes.len()) };
    if out.is_null() {
        return ZEXT_TABLEGEN_OK;
    }
    if capacity < bytes.len() {
        return ZEXT_TABLEGEN_E_SHORT;
    }
    // SAFETY: the caller's: `capacity` bytes, which hold all of `bytes`.
    unsafe { core::ptr::copy_nonoverlapping(bytes.as_ptr(), out, bytes.len()) };
    ZEXT_TABLEGEN_OK
}

/// `ZEXT_TABLEGEN_ABI_VERSION` of the library.
#[no_mangle]
pub extern "C" fn zext_tablegen_abi_version() -> u32 {
    ZEXT_TABLEGEN_ABI_VERSION
}

/// `zext_tablegen.h`: the table of what the config document states.
///
/// # Safety
/// `document` is null or `document_len` readable bytes; `table` is null or writable for `capacity`
/// bytes; `len` is null or writable; `why` is null or writable for `why_capacity` bytes.
#[no_mangle]
#[allow(clippy::too_many_arguments)]
pub unsafe extern "C" fn zext_tablegen_from_document(
    document: *const c_char,
    document_len: usize,
    flags: u32,
    table: *mut c_void,
    capacity: usize,
    len: *mut usize,
    why: *mut c_char,
    why_capacity: usize,
) -> zext_tablegen_result_t {
    if why.is_null() && why_capacity != 0 {
        return ZEXT_TABLEGEN_E_NULL;
    }
    // SAFETY: the caller's: `why_capacity` writable bytes.
    unsafe { tell_why(why, why_capacity, "") };
    if len.is_null() {
        return ZEXT_TABLEGEN_E_NULL;
    }
    // SAFETY: the caller's: a writable length.
    unsafe { len.write(0) };
    if document.is_null() || (table.is_null() && capacity != 0) {
        return ZEXT_TABLEGEN_E_NULL;
    }
    if flags & !(ZEXT_TABLEGEN_BOUND | ASKS_TRANSPORT | ASKS_VALUES) != 0 {
        return ZEXT_TABLEGEN_E_UNSUPPORTED;
    }
    if flags & !ZEXT_TABLEGEN_BOUND != 0 {
        return ZEXT_TABLEGEN_E_INVALID;
    }
    // No object is longer than `isize::MAX` bytes.
    if isize::try_from(document_len).is_err() {
        return ZEXT_TABLEGEN_E_INVALID;
    }
    // SAFETY: the caller's: as many readable bytes.
    let text = unsafe { core::slice::from_raw_parts(document.cast::<u8>(), document_len) };
    let Ok(text) = CString::new(text) else {
        // SAFETY: as above.
        unsafe { tell_why(why, why_capacity, "the document holds a NUL byte") };
        return ZEXT_TABLEGEN_E_CONFIG;
    };
    let (made, said) = hear(|| tool::table_of_document(&text, flags));
    match made {
        // SAFETY: the caller's: `capacity` bytes at a `table` that is not NULL, and a length.
        Ok(bytes) => unsafe { hand_out(&bytes, table.cast(), capacity, len) },
        Err(code) => {
            // SAFETY: as above.
            unsafe { tell_why(why, why_capacity, &said) };
            if code == Z_ERR_SYSTEM_OUT_OF_MEMORY {
                ZEXT_TABLEGEN_E_MEMORY
            } else {
                ZEXT_TABLEGEN_E_CONFIG
            }
        }
    }
}

/// `zext_tablegen.h`: what a table states, as text for a person.
///
/// # Safety
/// `table` is null or `table_len` readable bytes; `text` is null or writable for `capacity` bytes;
/// `len` is null or writable.
#[no_mangle]
pub unsafe extern "C" fn zext_tablegen_to_text(
    table: *const c_void,
    table_len: usize,
    text: *mut c_char,
    capacity: usize,
    len: *mut usize,
) -> zext_tablegen_result_t {
    if len.is_null() {
        return ZEXT_TABLEGEN_E_NULL;
    }
    // SAFETY: the caller's: a writable length.
    unsafe { len.write(0) };
    if table.is_null() || (text.is_null() && capacity != 0) {
        return ZEXT_TABLEGEN_E_NULL;
    }
    if isize::try_from(table_len).is_err() {
        return ZEXT_TABLEGEN_E_INVALID;
    }
    // SAFETY: the caller's: as many readable bytes.
    let bytes = unsafe { core::slice::from_raw_parts(table.cast::<u8>(), table_len) };
    match hear(|| tool::text_of(bytes)).0 {
        Ok(told) => {
            let mut told = told.into_bytes();
            told.push(0);
            // SAFETY: the caller's: `capacity` bytes at a `text` that is not NULL, and a length.
            unsafe { hand_out(&told, text.cast(), capacity, len) }
        }
        Err(Z_ERR_SYSTEM_OUT_OF_MEMORY) => ZEXT_TABLEGEN_E_MEMORY,
        Err(ZEXT_ERR_UNSUPPORTED) => ZEXT_TABLEGEN_E_UNSUPPORTED,
        Err(_) => ZEXT_TABLEGEN_E_INVALID,
    }
}
