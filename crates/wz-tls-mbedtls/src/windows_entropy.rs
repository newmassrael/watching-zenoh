// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The process's random number generator, `ProcessPrng` (`bcryptprimitives.dll`), imported for the
//! entropy source the C side gives PSA Crypto on Windows (`mbedtls_platform_get_entropy` in
//! `csrc/wz_tls.c`, selected by `MBEDTLS_PSA_DRIVER_GET_ENTROPY` in
//! `config/wz_tls_crypto_config.h`). The library's own Windows source
//! (`MBEDTLS_PSA_BUILTIN_GET_ENTROPY`, `platform/platform_util.c` of TF-PSA-Crypto) calls
//! `BCryptGenRandom` and so loads `bcrypt.dll`, a layer over the same generator; the pico C
//! library's own randomness (wz-capi-pico `src/os/windows.rs`, `random_fill`), the session's
//! (`wz_runtime_posix::windows::WindowsEntropy`) and the buffer security cookie
//! (`wz-msvc-runtime`) draw from `ProcessPrng` with no layer between, and the library's DLL loads
//! no `bcrypt.dll`.
//!
//! The function is defined in C, not here: a `#[no_mangle]` function of a crate is exported by every
//! `cdylib` that links it, and this one is no name of the C ABI. Imported by DLL name, it needs no
//! import library of the Windows SDK, which has none for it.

// x86 decorates a `stdcall` name (`_ProcessPrng@8`) that the DLL's export has not, so the loader
// is told the bare name there.
#[cfg_attr(
    target_arch = "x86",
    link(
        name = "bcryptprimitives.dll",
        kind = "raw-dylib",
        modifiers = "+verbatim",
        import_name_type = "undecorated"
    )
)]
#[cfg_attr(
    not(target_arch = "x86"),
    link(
        name = "bcryptprimitives.dll",
        kind = "raw-dylib",
        modifiers = "+verbatim"
    )
)]
#[expect(
    dead_code,
    reason = "declared for the import entry the C side links against; Rust does not call it"
)]
extern "system" {
    fn ProcessPrng(data: *mut u8, len: usize) -> i32;
}

#[cfg(test)]
mod tests {
    use core::ffi::c_int;

    extern "C" {
        fn mbedtls_platform_get_entropy(
            flags: u32,
            estimate_bits: *mut usize,
            output: *mut u8,
            output_size: usize,
        ) -> c_int;
    }

    /// `PSA_ERROR_NOT_SUPPORTED` (`psa/crypto_values.h`).
    const PSA_ERROR_NOT_SUPPORTED: c_int = -134;

    #[test]
    fn the_source_fills_the_buffer_and_counts_every_bit() {
        let mut first = [0u8; 64];
        let mut second = [0u8; 64];
        let mut bits = 0usize;
        // SAFETY: both buffers are 64 writable bytes and `bits` a writable `usize`.
        unsafe {
            assert_eq!(
                mbedtls_platform_get_entropy(0, &mut bits, first.as_mut_ptr(), 64),
                0
            );
            assert_eq!(bits, 512);
            assert_eq!(
                mbedtls_platform_get_entropy(0, &mut bits, second.as_mut_ptr(), 64),
                0
            );
        }
        // Two draws of 512 bits agree with a probability of 2^-512.
        assert_ne!(first, second);
    }

    #[test]
    fn a_flag_it_does_not_implement_is_refused() {
        let mut out = [0u8; 8];
        let mut bits = 0usize;
        // SAFETY: as above.
        let ret = unsafe { mbedtls_platform_get_entropy(1, &mut bits, out.as_mut_ptr(), 8) };
        assert_eq!(ret, PSA_ERROR_NOT_SUPPORTED);
        assert_eq!(bits, 0);
    }
}
