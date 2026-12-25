// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The PEM bytes a TLS config key names, resolved from a file path or a base64 token.
//!
//! The edge that holds the key spellings resolves "path or base64" once and hands PEM BYTES
//! inward, so no layer below it carries key-encoding knowledge. [`pem_of_file`] and, with the
//! `base64` feature, `pem_of_base64` are that resolution: the tokio engine's rustls configs and
//! the cooperative engine's channels take what they return. A build whose channel is Mbed TLS
//! decodes a base64 token by that library's decoder, as zenoh-pico's link does, and leaves
//! `base64` off, so its image carries one decoder.
//!
//! Reading the file is the host's. The crate is `no_std` with `alloc` without its `std`
//! feature, because the pico C library's cooperative engine links no `std`
//! (`docs/size/win-budget/std-heap.md`, S1) and reads the file through its own host layer; with
//! `std`, `read_pem_file` and `decode_base64_pem` are the same resolution read through
//! `std::fs` and spoken as `io::Result`, as the tokio runtime's config surface speaks.

#![cfg_attr(not(any(test, feature = "std")), no_std)]

#[cfg(test)]
use wz_test_panics as _;

extern crate alloc;

use alloc::vec::Vec;

/// Why the material a TLS config key names is not PEM bytes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PemError {
    /// The file the path names holds nothing: a misconfiguration that fails fast rather than
    /// building a certless config.
    Empty,
    /// The token is not standard (RFC 4648) base64 once its surrounding whitespace is trimmed.
    #[cfg(feature = "base64")]
    Base64(base64::DecodeError),
}

impl core::fmt::Display for PemError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            PemError::Empty => f.write_str("TLS PEM file is empty"),
            #[cfg(feature = "base64")]
            PemError::Base64(err) => write!(f, "TLS PEM token is not base64: {err}"),
        }
    }
}

#[cfg(feature = "std")]
impl std::error::Error for PemError {}

/// The PEM bytes a file held, `bytes` being the whole file as the host read it: refused when
/// empty. This is the wz analogue of zenoh-rust reading the `*_FILE` config keys
/// (`tokio::fs::read` in `zenoh-link-tls/src/utils.rs`) and of pico's file-path `TLS_CONFIG_*`
/// keys.
pub fn pem_of_file(bytes: Vec<u8>) -> Result<Vec<u8>, PemError> {
    if bytes.is_empty() {
        return Err(PemError::Empty);
    }
    Ok(bytes)
}

/// Decode base64-wrapped PEM into the raw PEM bytes the decoders consume. Mirrors pico's
/// `*_BASE64` TLS config keys (and zenoh-rust's `*_base64`): a multi-line PEM base64-wrapped into
/// one token so it survives a transport that cannot carry raw newlines (an env var, a JSON
/// field). The decoded bytes ARE PEM — feed them to a decoder like any other PEM source.
/// Standard (RFC 4648) alphabet, matching zenoh-rust's `base64_decode`.
///
/// Surrounding whitespace is trimmed first (a base64 blob from a file or env var commonly
/// carries a trailing newline, which the strict STANDARD engine would otherwise reject);
/// internal non-alphabet bytes still error.
#[cfg(feature = "base64")]
pub fn pem_of_base64(b64: &str) -> Result<Vec<u8>, PemError> {
    let mut pem = Vec::new();
    pem_of_base64_into(b64, &mut pem)?;
    Ok(pem)
}

/// [`pem_of_base64`] into `pem`, which holds no byte: for a private key, whose bytes a refused
/// token leaves part of in the caller's own buffer, for the caller to wipe.
#[cfg(feature = "base64")]
pub fn pem_of_base64_into(b64: &str, pem: &mut Vec<u8>) -> Result<(), PemError> {
    use base64::{engine::general_purpose, Engine};
    general_purpose::STANDARD
        .decode_vec(b64.trim(), pem)
        .map_err(PemError::Base64)
}

/// [`pem_of_file`] over the file at `path`, read through `std::fs`. A missing file is the
/// operating system's refusal; malformed material is `InvalidData`.
///
/// Synchronous `std::fs::read` by design: a TLS config is built ONCE at startup, not on a hot
/// path, so reading it synchronously keeps the otherwise-sync config builders free of async
/// colouring (the rustls-idiomatic shape — rustls' own examples load cert files synchronously).
#[cfg(feature = "std")]
pub fn read_pem_file(path: impl AsRef<std::path::Path>) -> std::io::Result<Vec<u8>> {
    pem_of_file(std::fs::read(path)?).map_err(invalid_data)
}

/// [`pem_of_base64`], spoken as the `io::Result` the TLS config surface speaks.
#[cfg(feature = "std")]
pub fn decode_base64_pem(b64: &str) -> std::io::Result<Vec<u8>> {
    pem_of_base64(b64).map_err(invalid_data)
}

/// [`pem_of_base64_into`], spoken as the `io::Result` the TLS config surface speaks.
#[cfg(feature = "std")]
pub fn decode_base64_pem_into(b64: &str, pem: &mut Vec<u8>) -> std::io::Result<()> {
    pem_of_base64_into(b64, pem).map_err(invalid_data)
}

/// `InvalidData` is the kind for malformed cert or key material.
#[cfg(feature = "std")]
fn invalid_data(err: PemError) -> std::io::Error {
    std::io::Error::new(std::io::ErrorKind::InvalidData, err)
}

#[cfg(all(test, feature = "std"))]
mod tests {
    use super::*;
    use base64::{engine::general_purpose, Engine};
    use std::io;

    const PEM: &[u8] = b"-----BEGIN CERTIFICATE-----\nMIIB\n-----END CERTIFICATE-----\n";

    /// A directory of this test's own, removed when it goes out of scope.
    struct Scratch(std::path::PathBuf);

    impl Scratch {
        fn new(name: &str) -> Scratch {
            let dir =
                std::env::temp_dir().join(format!("wz-tls-pem-{}-{name}", std::process::id()));
            std::fs::create_dir_all(&dir).expect("create the scratch directory");
            Scratch(dir)
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn a_file_is_read_whole() {
        let scratch = Scratch::new("whole");
        let path = scratch.0.join("cert.pem");
        std::fs::write(&path, PEM).expect("write the file");
        assert_eq!(read_pem_file(&path).expect("read it"), PEM);
    }

    #[test]
    fn an_empty_file_is_refused_as_malformed_material() {
        let scratch = Scratch::new("empty");
        let path = scratch.0.join("empty.pem");
        std::fs::write(&path, b"").expect("write the file");
        let err = read_pem_file(&path).expect_err("an empty file is a misconfiguration");
        assert_eq!(err.kind(), io::ErrorKind::InvalidData);
    }

    #[test]
    fn a_missing_file_is_the_operating_systems_refusal() {
        let scratch = Scratch::new("missing");
        let err = read_pem_file(scratch.0.join("absent.pem")).expect_err("no such file");
        assert_eq!(err.kind(), io::ErrorKind::NotFound);
    }

    #[test]
    fn a_base64_token_decodes_to_the_pem() {
        let token = general_purpose::STANDARD.encode(PEM);
        assert_eq!(decode_base64_pem(&token).expect("decode it"), PEM);
    }

    #[test]
    fn a_trailing_newline_on_the_token_is_trimmed() {
        let token = format!("\n  {}\n", general_purpose::STANDARD.encode(PEM));
        assert_eq!(decode_base64_pem(&token).expect("decode it"), PEM);
    }

    #[test]
    fn the_resolution_without_std_refuses_what_the_readers_refuse() {
        assert_eq!(pem_of_file(PEM.to_vec()), Ok(PEM.to_vec()));
        assert_eq!(pem_of_file(Vec::new()), Err(PemError::Empty));
        let token = format!(" {}\n", general_purpose::STANDARD.encode(PEM));
        assert_eq!(pem_of_base64(&token), Ok(PEM.to_vec()));
        assert!(matches!(pem_of_base64("!!!"), Err(PemError::Base64(_))));
        let mut pem = Vec::new();
        assert_eq!(pem_of_base64_into(&token, &mut pem), Ok(()));
        assert_eq!(pem, PEM);
    }

    #[test]
    fn a_byte_outside_the_alphabet_is_malformed_material() {
        let err = decode_base64_pem("!!!not valid base64!!!").expect_err("not base64");
        assert_eq!(err.kind(), io::ErrorKind::InvalidData);
        let inside = format!("{}\n{}", "AAAA", "AAAA");
        assert!(
            decode_base64_pem(&inside).is_err(),
            "a newline INSIDE the token is not trimmed away"
        );
    }
}
