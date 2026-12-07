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
//!
//! With the `conformance` feature, `conformance` holds a library that fills the trait to the
//! vectors of RFC 9001, for the tests of the crate that fills it.

#![no_std]

// The tests alone link `std`: they fill the trait over ring and meet other ends' packets.
#[cfg(test)]
extern crate std;

#[cfg(any(test, feature = "conformance"))]
pub mod conformance;
pub mod crypto;
pub mod keys;
pub mod protect;
pub mod tls13;

#[cfg(test)]
mod tests;
