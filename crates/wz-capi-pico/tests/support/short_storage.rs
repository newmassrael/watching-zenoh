// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The storage of a door that lays an object in the program's memory, as short by a byte: what the
//! door answers of it, and what the thread is told of the refusal. Of this library's own tests and of
//! its test executables, each of which has `call_cause` at its root.

use core::ffi::c_void;

use wz_host_test_support::program_storage::{self, SizeCall};

/// What the calling thread's last failure says beside its code: its kind and the number.
#[cfg(feature = "call-cause")]
#[allow(dead_code)]
pub(crate) fn cause() -> (u8, i32) {
    use super::call_cause::{zext_call_cause_t, zext_call_get_cause};
    // SAFETY: a zeroed struct of the size it states, live for the call.
    unsafe {
        let mut out: zext_call_cause_t = core::mem::zeroed();
        out.struct_size = size_of::<zext_call_cause_t>();
        assert_eq!(zext_call_get_cause(&mut out), 0);
        (out.kind, out.native)
    }
}

/// [`program_storage::lies_in_what_it_was_told`], each refusal told as storage a byte short in a build
/// that tells why a call failed.
///
/// # Safety
/// As that one's.
// A build may have no door that lays an object in the program's storage.
#[allow(dead_code)]
#[track_caller]
pub unsafe fn lies_in_what_it_was_told(
    size: SizeCall,
    mut lay: impl FnMut(*mut c_void, usize) -> i8,
) {
    let told = |at, len| {
        let code = lay(at, len);
        #[cfg(feature = "call-cause")]
        if code != 0 {
            let short = (super::link_cause::ZEXT_CAUSE_SHORT_STORAGE, 1);
            assert_eq!(cause(), short, "{len} bytes at {at:?}");
        }
        code
    };
    // SAFETY: the caller's.
    unsafe { program_storage::lies_in_what_it_was_told(size, told) }
}
