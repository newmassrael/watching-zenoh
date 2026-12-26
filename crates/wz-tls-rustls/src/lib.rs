// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! `wz-tls-rustls` -- a secure channel over rustls for the cooperative runtime's stream port.
//!
//! The stream, its dial and its listener are `wz_runtime_coop::tls_stream`'s, written once for
//! every library that seals records. This crate gives what they run over: `RustlsChannel`, one
//! rustls session and the ciphertext it holds on each side, and `RustlsPolicy`, what makes one
//! for a dial or an accept. The peer is verified by its certificate chain against roots
//! ([`Roots`]), as zenoh's TLS link verifies it: the dates are held to a wall clock
//! ([`Clock`]), the name the dial states is checked unless the policy turns the check off, and a
//! listener under mutual TLS requires the dialer's chain to verify against the roots its config
//! names.
//!
//! rustls runs through its unbuffered API, which reads ciphertext from and writes it into slices
//! the caller holds and never touches a socket, so each call into a session is a computation over
//! memory that cannot wait, as the stream asks of a channel. The crate links no `std`.
//!
//! The channel is the `channel` feature, on by default, and it is what links the cooperative
//! runtime. Without it the crate is the material alone ([`Identity`], [`Roots`],
//! [`RustlsTrust`], [`chain_expiry`]): a library that reads an identity as the TLS link reads it,
//! and runs no channel, links no runtime, and so none of the runtime's critical sections.
#![cfg_attr(not(test), no_std)]

#[cfg(test)]
use wz_test_panics as _;

extern crate alloc;

#[cfg(feature = "channel")]
mod channel;
mod expiry;
mod trust;
#[cfg(feature = "channel")]
mod verify;

#[cfg(feature = "channel")]
pub use channel::{QuicTls, RustlsChannel, RustlsPolicy};
pub use expiry::chain_expiry;
/// The error of the PEM reader a [`MaterialCause::Pem`] holds.
pub use rustls::pki_types::pem::Error as PemError;
#[cfg(any(unix, windows))]
pub use trust::WALL_CLOCK;
pub use trust::{
    zid_of, Clock, Identity, MaterialCause, MaterialError, MaterialPart, Roots, RustlsTrust,
    SharedIdentity,
};

#[cfg(feature = "channel")]
use wz_runtime_coop::tls_stream::ChannelError;
#[cfg(feature = "channel")]
use wz_session_core::transport_refusal::LinkOpenError;

/// Why a channel call, or the making of a policy, failed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RustlsError {
    /// The stream under the channel failed.
    Transport,
    /// The heap had no room for a session's buffers.
    OutOfMemory,
    /// The material cannot make the session asked for: PEM that holds no certificate or key, a key
    /// that is not the certificate's, a dial with no roots, a listen with no identity, mutual TLS
    /// missing a half, or a server name rustls cannot send.
    NoTrust,
    /// The clock the dates are read against gave no time: the policy is refused when it is made,
    /// and a handshake whose clock stops is refused, never run without the dates.
    NoClock,
    /// The peer's certificate did not verify: an unknown authority, a date outside its validity,
    /// a name it does not cover, or none presented where one is required; or its end certificate
    /// does not read as a certificate where the link names its peer by it.
    Certificate,
    /// The handshake or a record failed otherwise: an alert the peer sent, a message out of
    /// place, a record that did not decrypt.
    Handshake,
    /// The stream under the channel ended before the handshake did, or the session is closed.
    Closed,
    /// The peer presented no certificate to name it by.
    NoPeer,
    /// A call out of order: a write before the session is open, or one that hands over fewer
    /// bytes than a record already sealed from it.
    State,
}

#[cfg(feature = "channel")]
impl ChannelError for RustlsError {
    const TRANSPORT: Self = RustlsError::Transport;
    const OUT_OF_MEMORY: Self = RustlsError::OutOfMemory;
    const UNREAD_CERTIFICATE: Self = RustlsError::Certificate;

    /// A heap with no room is worth a later try as a full table is; a policy that cannot make a
    /// session is permanent; anything else is the other end not taking the link.
    fn link_open(self) -> LinkOpenError {
        match self {
            RustlsError::OutOfMemory => LinkOpenError::Exhausted,
            RustlsError::NoTrust | RustlsError::NoClock => LinkOpenError::Unsupported,
            _ => LinkOpenError::Refused,
        }
    }
}

impl From<rustls::Error> for RustlsError {
    fn from(error: rustls::Error) -> Self {
        match error {
            rustls::Error::InvalidCertificate(_)
            | rustls::Error::NoCertificatesPresented
            | rustls::Error::InvalidCertRevocationList(_) => RustlsError::Certificate,
            rustls::Error::FailedToGetCurrentTime => RustlsError::NoClock,
            _ => RustlsError::Handshake,
        }
    }
}

#[cfg(test)]
mod tests;
