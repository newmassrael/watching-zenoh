// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The content encoding of a compressed admin reply, the one codec of it both ways. Upstream's
//! metrics leg gzips its document unless the query states `compression=false`, and says so by the
//! end of its encoding:
//! `zenoh/src/net/runtime/adminspace.rs` @ `if query.parameters().get("compression") != Some("false") {`
//!
//! The metrics leg of every engine compresses with [`gzip`] here, and a client of a node that
//! compressed, wz's or upstream's, reads the document back with [`decoded`].
//!
//! Behind `metrics-gzip`, which the zenoh preset alone turns on: the owner's decision of
//! 2026-12-09 takes this compressor where the one of 2026-09-10 took none, and keeps it out of
//! every build of an MCU, of lwIP and of the pico ABI.

use alloc::borrow::Cow;
use alloc::vec::Vec;
use std::io::{Read, Write};

/// The selector parameter a metrics query states its compression by.
pub const COMPRESSION_PARAMETER: &str = "compression";

/// What the encoding of a compressed reply ends with:
/// `zenoh/src/net/runtime/adminspace.rs` @ `encoding.push_str(";content-encoding=gzip");`
pub const GZIP_SUFFIX: &str = ";content-encoding=gzip";

/// Whether a query whose [`COMPRESSION_PARAMETER`] reads `compression` is answered compressed:
/// every query but one that states `false`, a bare or another value included, as upstream reads
/// it (`!= Some("false")`).
pub fn compresses(compression: Option<&str>) -> bool {
    compression != Some("false")
}

/// `document` gzipped as upstream compresses its metrics
/// (`flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast())`).
pub fn gzip(document: &[u8]) -> Vec<u8> {
    let mut encoder = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
    // A write into memory has nowhere to fail.
    encoder
        .write_all(document)
        .expect("a gzip stream written into memory");
    encoder.finish().expect("a gzip stream written into memory")
}

/// The document a reply of encoding `encoding` carries in `payload`: inflated where the encoding
/// ends with [`GZIP_SUFFIX`], and `payload` as it is otherwise. A payload that claims gzip and is
/// no gzip stream is refused with what the codec read of it.
pub fn decoded<'a>(encoding: &str, payload: &'a [u8]) -> std::io::Result<Cow<'a, [u8]>> {
    if !encoding.ends_with(GZIP_SUFFIX) {
        return Ok(Cow::Borrowed(payload));
    }
    let mut document = Vec::new();
    flate2::read::GzDecoder::new(payload).read_to_end(&mut document)?;
    Ok(Cow::Owned(document))
}

/// `encoding` without the content encoding it ends with, if any: the type of the document a
/// reply carries once [`decoded`].
pub fn document_encoding(encoding: &str) -> &str {
    encoding.strip_suffix(GZIP_SUFFIX).unwrap_or(encoding)
}

#[cfg(test)]
mod tests {
    use super::*;

    const DOCUMENT: &[u8] = b"# HELP zenoh_build Zenoh build version.\n# EOF\n";

    /// A document gzipped here is a gzip stream (its magic first) that [`decoded`] reads back
    /// whole, under an encoding that ends with the suffix; under one that does not, the payload is
    /// handed back untouched. Turned red by a codec that writes something other than gzip, or a
    /// reader that inflates what claims no content encoding.
    #[test]
    fn a_gzipped_document_is_read_back_under_the_gzip_encoding_alone() {
        let packed = gzip(DOCUMENT);
        assert_eq!(
            &packed[..2],
            &[0x1f, 0x8b],
            "a gzip stream begins with its magic"
        );
        assert_ne!(packed.as_slice(), DOCUMENT);
        let encoding =
            "application/openmetrics-text; version=1.0.0; charset=utf-8;content-encoding=gzip";
        assert_eq!(
            decoded(encoding, &packed).expect("inflates").as_ref(),
            DOCUMENT
        );
        assert_eq!(
            decoded(document_encoding(encoding), DOCUMENT)
                .expect("nothing to inflate")
                .as_ref(),
            DOCUMENT
        );
        assert_eq!(
            document_encoding(encoding),
            "application/openmetrics-text; version=1.0.0; charset=utf-8"
        );
    }

    /// A payload that claims gzip and is no gzip stream is refused, not handed back as the
    /// document. Turned red by a reader that falls back to the raw bytes.
    #[test]
    fn a_payload_that_claims_gzip_and_is_none_is_refused() {
        assert!(decoded(GZIP_SUFFIX, DOCUMENT).is_err());
    }

    /// Every query is answered compressed but one that states `compression=false`: a bare key
    /// and any other value compress, as upstream's `!= Some("false")` reads them. Turned red by a
    /// presence test, which would leave `?compression` uncompressed.
    #[test]
    fn only_compression_false_asks_for_the_document_uncompressed() {
        assert!(compresses(None));
        assert!(compresses(Some("")));
        assert!(compresses(Some("true")));
        assert!(compresses(Some("no")));
        assert!(!compresses(Some("false")));
    }
}
