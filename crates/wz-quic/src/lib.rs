// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A QUIC connection of fixed memory, for an image with no allocator
//! (`docs/design/slot-quic.md`).
//!
//! The crate holds the protocol and no cipher: what it needs of a crypto library it asks through
//! [`crypto::Crypto`], and what it writes itself is what the RFCs state over those primitives.
//!
//! - [`crypto`]: the primitives asked for, and the keys a library holds.
//! - [`tls13`]: what of TLS 1.3 (RFC 8446) the connection carries.
//! - [`keys`]: the secrets and keys of packet protection (RFC 9001, 5.1, 5.2 and 6).
//! - [`protect`]: packet protection itself (RFC 9001, 5.3, 5.4 and 5.8).

#![no_std]

#[cfg(test)]
use wz_test_panics as _;

// The tests alone link `std`: they fill the trait over ring and meet other ends' packets.
#[cfg(test)]
extern crate std;

#[cfg(any(test, feature = "conformance"))]
pub mod conformance;
pub mod crypto;
pub mod keys;
pub mod protect;
pub mod table;
pub mod tls13;

#[cfg(test)]
mod tests;

// The capacities the tables are counted by, generated from the one declaration
// (`deploy/wz-config.toml`) an image's Kconfig states them in.
#[path = "limits_generated.rs"]
mod limits;

/// A limit: `stated` is the text of the build's `WZ_LIMIT_<NAME>`, if it set one; the session
/// core's own reading of the same text.
const fn limit(stated: Option<&str>, default: usize) -> usize {
    let Some(text) = stated else {
        return default;
    };
    let digits = text.as_bytes();
    assert!(!digits.is_empty(), "a WZ_LIMIT_* value is empty");
    let mut value = 0usize;
    let mut rest = digits;
    while let [digit, tail @ ..] = rest {
        assert!(
            digit.is_ascii_digit(),
            "a WZ_LIMIT_* value is not a decimal number"
        );
        let next = match value.checked_mul(10) {
            Some(tens) => tens.checked_add(digit.saturating_sub(b'0') as usize),
            None => None,
        };
        assert!(
            next.is_some(),
            "a WZ_LIMIT_* value is past the address space"
        );
        value = match next {
            Some(next) => next,
            None => 0,
        };
        rest = tail;
    }
    value
}
