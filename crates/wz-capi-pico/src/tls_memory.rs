// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The memory the TLS library's arena lies in (`zext.h`, the TLS memory doors).
//!
//! The first `tls/` link of the process starts Mbed TLS on an arena, by default a block of
//! the host's pages (`wz_capi_coop::tls::HOST_ROOM`). A program that places all of its memory
//! hands the library its own block first (`zext_tls_memory_place`), as long as the sessions it holds
//! at once take (`zext_tls_memory_storage_size`), and can take it back while
//! the library has not started on it (`zext_tls_memory_release`); a place and its release are a
//! pair, so a place over placed memory and a release of none are refused. Once the library started
//! on it the block is the library's for the process: its allocator is process-wide, and the
//! identities and roots made from it are lent for the program's life.

use core::ffi::c_void;
use core::num::NonZeroUsize;
use core::ptr::NonNull;

use wz_capi_coop::tls::{arena_for, place_arena, release_arena, ArenaRefused};

use crate::ffi::{guarded, size_into};
use crate::result::{ZResult, Z_EINVAL, Z_ERR_NULL, Z_OK};

/// Every refusal of the arena is a call its state cannot take, which zenoh-pico answers with
/// `Z_EINVAL` (`_Z_ERR_INVALID`); the variants stay apart so a new state is mapped here on
/// purpose.
fn code_of(refused: ArenaRefused) -> ZResult {
    match refused {
        ArenaRefused::Started | ArenaRefused::Placed | ArenaRefused::NothingPlaced => Z_EINVAL,
    }
}

/// The bytes to hand `zext_tls_memory_place` for `links` TLS sessions held at once in the process, one
/// for each `tls/` or `dtls/` link of each session, wherever the bytes start, in `out` (rule E4), 0 on
/// every refusal. `Z_OK`; `Z_ERR_NULL` for a NULL `out`; `Z_EINVAL` for no link;
/// `Z_ERR_SYSTEM_OUT_OF_MEMORY` for a size past the address space.
///
/// # Safety
/// `out` is null or writable.
#[no_mangle]
pub unsafe extern "C" fn zext_tls_memory_storage_size(links: usize, out: *mut usize) -> ZResult {
    guarded(|| {
        let bytes = match links {
            0 => Err(Z_EINVAL),
            links => Ok(arena_for(links)),
        };
        // SAFETY: the caller's.
        unsafe { size_into(out, bytes) }
    })
}

/// Hand the TLS library the `len` bytes at `base` for its arena: the first `tls/` link of the
/// process starts the library on them in place of a block of its own. `Z_OK`; `Z_ERR_NULL` for a
/// NULL `base`; `Z_EINVAL` for a `len` of 0, while memory is placed (a release gives it back
/// first), or once the library has started; nothing is taken on a refusal.
///
/// # Safety
/// The `len` bytes at `base` are writable, and the program neither reads, writes nor frees them
/// until `zext_tls_memory_release` gives them back; once the library has started on them, never
/// again.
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
/// it, or after a start the program made itself, which left it unused: `Z_OK`. `Z_EINVAL` with no
/// memory placed, and once the library has started on the placed memory, which it keeps for the
/// process.
#[no_mangle]
pub extern "C" fn zext_tls_memory_release() -> ZResult {
    guarded(|| release_arena().map_or_else(code_of, |()| Z_OK))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The size grows by each link, and no link, a count past the address space and a NULL `out` are
    /// refused, the size 0. Turned red by a size that wraps, or one the same for any count.
    #[test]
    fn the_size_of_the_tls_memory_goes_by_its_links() {
        let size = |links: usize| {
            let mut out = 1;
            // SAFETY: `out` is live.
            let code = unsafe { zext_tls_memory_storage_size(links, &mut out) };
            (code, out)
        };
        let ((one, of_one), (two, of_two), (_, of_three)) = (size(1), size(2), size(3));
        assert_eq!((one, two), (Z_OK, Z_OK));
        assert!(of_one > 0 && of_two > of_one);
        assert_eq!(of_three - of_two, of_two - of_one, "each link as much");
        assert_eq!(size(0), (Z_EINVAL, 0));
        let no_room = crate::result::Z_ERR_SYSTEM_OUT_OF_MEMORY;
        assert_eq!(size(usize::MAX), (no_room, 0));
        // SAFETY: null is the case the door refuses.
        let null = unsafe { zext_tls_memory_storage_size(1, core::ptr::null_mut()) };
        assert_eq!(null, Z_ERR_NULL);
    }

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

    /// A place over placed memory, a release of none and either after the start are refused with
    /// zenoh-pico's code for a call the state cannot take. Turned red by a refusal mapped to
    /// `Z_OK`, which a program reads as memory taken or given back.
    #[test]
    fn every_refusal_of_the_arena_is_z_einval() {
        for refused in [
            ArenaRefused::Started,
            ArenaRefused::Placed,
            ArenaRefused::NothingPlaced,
        ] {
            assert_eq!(code_of(refused), Z_EINVAL, "{refused:?}");
        }
    }
}
