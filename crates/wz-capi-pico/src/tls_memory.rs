// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The memory the TLS library's arena lies in (`zext.h`, the TLS memory doors).
//!
//! The first `tls/` link of the process starts Mbed TLS on an arena, by default a block of
//! `wz_capi_coop::tls::HOST_ARENA` bytes of the heap. A program that places all of its memory
//! hands the library its own block first (`zext_tls_memory_place`), and can take it back while
//! the library has not started on it (`zext_tls_memory_release`). Once the library has started
//! on it the block is the library's for the process: its allocator is process-wide, and the
//! identities and roots made from it are lent for the program's life.

use core::ffi::c_void;
use core::num::NonZeroUsize;
use core::ptr::NonNull;

use wz_capi_coop::tls::{place_arena, release_arena, ArenaRefused};

use crate::ffi::guarded;
use crate::result::{ZResult, Z_EINVAL, Z_ERR_NULL, Z_OK};

fn code_of(refused: ArenaRefused) -> ZResult {
    match refused {
        ArenaRefused::Started => Z_EINVAL,
    }
}

/// Hand the TLS library the `len` bytes at `base` for its arena: the first `tls/` link of the
/// process starts the library on them in place of the heap's block. A second call before then
/// replaces the first, whose memory is the program's again. `Z_OK`; `Z_ERR_NULL` for a NULL
/// `base`; `Z_EINVAL` for a `len` of 0, or once the library has started; nothing is taken on a
/// refusal.
///
/// # Safety
/// The `len` bytes at `base` are writable, and the program neither reads, writes nor frees them
/// until `zext_tls_memory_release` or another place gives them back; once the library has
/// started on them, never again.
#[no_mangle]
pub unsafe extern "C" fn zext_tls_memory_place(base: *mut c_void, len: usize) -> ZResult {
    guarded(|| {
        let Some(base) = NonNull::new(base.cast::<u8>()) else {
            return Z_ERR_NULL;
        };
        let Some(len) = NonZeroUsize::new(len) else {
            return Z_EINVAL;
        };
        // SAFETY: the caller's contract above is `place_arena`'s.
        unsafe { place_arena(base, len) }.map_or_else(code_of, |()| Z_OK)
    })
}

/// Give the memory placed for the TLS library's arena back while the library has not started on
/// it: `Z_OK`, also with nothing placed or when the library started without it; `Z_EINVAL` once
/// the library has started on the placed memory, which it keeps for the process.
#[no_mangle]
pub extern "C" fn zext_tls_memory_release() -> ZResult {
    guarded(|| release_arena().map_or_else(code_of, |()| Z_OK))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A NULL base and an empty length are refused before the library is asked. Turned red by a
    /// door that hands the library a NULL arena, which it reads as the platform's own.
    #[test]
    fn a_null_base_and_a_length_of_zero_are_refused() {
        let mut memory = [0u8; 16];
        // SAFETY: the null case is the door's own; a length of 0 is refused before any memory is
        // read.
        unsafe {
            assert_eq!(zext_tls_memory_place(core::ptr::null_mut(), 64), Z_ERR_NULL);
            assert_eq!(
                zext_tls_memory_place(memory.as_mut_ptr().cast(), 0),
                Z_EINVAL
            );
        }
    }
}
