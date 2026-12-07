// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The `tls/` link's channel on a host by `wz-tls-rustls`: rustls on upstream zenoh's provider,
//! verifying a peer's chain as zenoh's TLS link does.
//!
//! rustls keeps no process-wide state, so nothing starts; an identity or a set of roots is made
//! once for each distinct PEM and lent for the program, as the Mbed TLS channel's are, so a
//! program that opens the same session a thousand times makes one of each. The dates are read on
//! the host's wall clock at each handshake, so a certificate that lapsed while the program ran is
//! refused at its next handshake.

use alloc::boxed::Box;
use alloc::vec::Vec;

use wz_platform::os::Mutex;
use wz_tls_rustls::{
    Identity, MaterialError, Roots, RustlsError, RustlsPolicy, RustlsTrust, WALL_CLOCK,
};

use super::{HostChannel, HostTlsError};

/// The channel of rustls.
pub struct RustlsTls;

impl HostChannel for RustlsTls {
    type Error = RustlsError;
    type Material = MaterialError;
    type Identity = Identity;
    type Roots = Roots;
    type Policy = RustlsPolicy;

    fn start() -> Result<(), RustlsError> {
        Ok(())
    }

    /// The identity made from `chain` and `key`, made once for each distinct pair.
    fn identity(
        chain: &[u8],
        key: &[u8],
    ) -> Result<&'static Identity, HostTlsError<RustlsError, MaterialError>> {
        type Entry = (Vec<u8>, Vec<u8>, &'static Identity);
        static MADE: Mutex<Vec<Entry>> = Mutex::new(Vec::new());
        let mut made = MADE.lock();
        if let Some((_, _, kept)) = made.iter().find(|(c, k, _)| c == chain && k == key) {
            return Ok(kept);
        }
        let kept: &'static Identity = Box::leak(Box::new(
            Identity::from_pem(chain, key).map_err(HostTlsError::Material)?,
        ));
        made.push((chain.to_vec(), key.to_vec(), kept));
        Ok(kept)
    }

    /// The public authorities and the roots `roots` (PEM) names, made once for each distinct
    /// bundle.
    fn roots(roots: &[u8]) -> Result<&'static Roots, HostTlsError<RustlsError, MaterialError>> {
        type Entry = (Vec<u8>, &'static Roots);
        static MADE: Mutex<Vec<Entry>> = Mutex::new(Vec::new());
        let mut made = MADE.lock();
        if let Some((_, kept)) = made.iter().find(|(r, _)| r == roots) {
            return Ok(kept);
        }
        let kept: &'static Roots = Box::leak(Box::new(
            Roots::of(Some(roots)).map_err(HostTlsError::Material)?,
        ));
        made.push((roots.to_vec(), kept));
        Ok(kept)
    }

    /// The public authorities and the roots `roots` (PEM) names, for a dial, where a bundle that
    /// holds no certificate is the public authorities alone, as zenoh's dial reads it; made once
    /// for each distinct bundle.
    fn dial_roots(
        roots: &[u8],
    ) -> Result<&'static Roots, HostTlsError<RustlsError, MaterialError>> {
        type Entry = (Vec<u8>, &'static Roots);
        static MADE: Mutex<Vec<Entry>> = Mutex::new(Vec::new());
        let mut made = MADE.lock();
        if let Some((_, kept)) = made.iter().find(|(r, _)| r == roots) {
            return Ok(kept);
        }
        let kept: &'static Roots = Box::leak(Box::new(
            Roots::for_dial(roots).map_err(HostTlsError::Material)?,
        ));
        made.push((roots.to_vec(), kept));
        Ok(kept)
    }

    /// The public authorities alone, made once: a dial with no roots of its config's own reaches
    /// a server they vouch for, as zenoh's does.
    fn public_roots() -> Result<Option<&'static Roots>, HostTlsError<RustlsError, MaterialError>> {
        static MADE: Mutex<Option<&'static Roots>> = Mutex::new(None);
        let mut made = MADE.lock();
        if let Some(kept) = *made {
            return Ok(Some(kept));
        }
        let kept: &'static Roots =
            Box::leak(Box::new(Roots::of(None).map_err(HostTlsError::Material)?));
        *made = Some(kept);
        Ok(Some(kept))
    }

    fn chain(
        identity: Option<&'static Identity>,
        roots: Option<&'static Roots>,
        mutual: bool,
        verify_name: bool,
    ) -> Result<RustlsPolicy, HostTlsError<RustlsError, MaterialError>> {
        Ok(RustlsPolicy::chain(RustlsTrust {
            identity,
            roots,
            mutual,
            verify_name,
            clock: WALL_CLOCK,
        })?)
    }

    // rustls reads the clock itself at each handshake.
    fn state_the_time(_roots: &'static Roots) {}

    /// A heap with no room for a session's buffers is `TLS_DROP_NO_ROOM`; anything else is the
    /// handshake's, the kind of failure its code.
    #[cfg(feature = "event-ring")]
    fn drop_reason(error: RustlsError) -> (u64, u32) {
        use wz_node_time::observation::events::{TLS_DROP_NO_ROOM, TLS_DROP_OTHER};

        match error {
            RustlsError::OutOfMemory => (TLS_DROP_NO_ROOM, 0),
            other => (TLS_DROP_OTHER, other as u32),
        }
    }
}
