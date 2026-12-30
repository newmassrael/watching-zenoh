// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The `tls/` link's channel on a host by `wz-tls-rustls`: rustls on upstream zenoh's provider,
//! verifying a peer's chain as zenoh's TLS link does.
//!
//! rustls keeps no process-wide state, so nothing starts; an identity is made once for the
//! sessions open with it and a set of roots once for each distinct PEM and lent for the program,
//! as the Mbed TLS channel's are. The dates are read on
//! the host's wall clock at each handshake, so a certificate that lapsed while the program ran is
//! refused at its next handshake.

use alloc::sync::Arc;
use alloc::vec::Vec;

use wz_heap::Block;
use wz_platform::os::Mutex;
use wz_platform::secret_bytes::SecretBytes;
use wz_session_core::bounded::heap_copy;
use wz_tls_rustls::{
    Identity, MaterialError, MaterialPart, Roots, RustlsError, RustlsPolicy, RustlsTrust,
    SharedIdentity, WALL_CLOCK,
};

use super::shared::OpenMaterial;
use super::{HostChannel, HostTlsError, PemFault};

/// The channel of rustls.
pub struct RustlsTls;

/// Why material of a session makes no channel of the library's.
type Refused = HostTlsError<RustlsError, MaterialError>;

/// The roots made for the program, each beside the PEM bundle it was made of.
type MadeRoots = Mutex<Vec<(Vec<u8>, &'static Roots)>>;

/// The roots of the bundle `pem` in `made`, or else those `make` makes of it now.
fn roots_of(
    made: &MadeRoots,
    pem: &[u8],
    make: impl FnOnce() -> Result<Roots, MaterialError>,
) -> Result<&'static Roots, Refused> {
    let mut made = made.lock();
    if let Some((_, kept)) = made.iter().find(|(held, _)| held == pem) {
        return Ok(kept);
    }
    made.try_reserve(1).map_err(|_| Refused::NoMemory)?;
    let held = heap_copy(pem).ok_or(Refused::NoMemory)?;
    let kept = lent(make().map_err(HostTlsError::Material)?)?;
    made.push((held, kept));
    Ok(kept)
}

/// `roots` lent for the program.
fn lent(roots: Roots) -> Result<&'static Roots, Refused> {
    let kept = Block::try_new(roots).map_err(|_| Refused::NoMemory)?;
    // SAFETY: a block nothing gives back.
    Ok(unsafe { Block::into_raw(kept).as_ref() })
}

impl HostChannel for RustlsTls {
    type Error = RustlsError;
    type Material = MaterialError;
    type Identity = SharedIdentity;
    type Roots = Roots;
    type Policy = RustlsPolicy;

    fn start() -> Result<(), RustlsError> {
        Ok(())
    }

    fn identity(chain: &[u8], key: &SecretBytes) -> Result<SharedIdentity, Refused> {
        static OPEN: OpenMaterial<Identity> = OpenMaterial::new();
        let made = OPEN.of(chain, key, || {
            Identity::from_pem(chain, key).map_err(HostTlsError::Material)
        })?;
        Ok(Arc::new(made))
    }

    /// The public authorities and the roots `roots` (PEM) names, made once for each distinct
    /// bundle.
    fn roots(roots: &[u8]) -> Result<&'static Roots, Refused> {
        static MADE: MadeRoots = Mutex::new(Vec::new());
        roots_of(&MADE, roots, || Roots::of(Some(roots)))
    }

    /// The public authorities and the roots `roots` (PEM) names, for a dial, where a bundle that
    /// holds no certificate is the public authorities alone, as zenoh's dial reads it; made once
    /// for each distinct bundle.
    fn dial_roots(roots: &[u8]) -> Result<&'static Roots, Refused> {
        static MADE: MadeRoots = Mutex::new(Vec::new());
        roots_of(&MADE, roots, || Roots::for_dial(roots))
    }

    /// The public authorities alone, made once: a dial with no roots of its config's own reaches
    /// a server they vouch for, as zenoh's does.
    fn public_roots() -> Result<Option<&'static Roots>, Refused> {
        static MADE: Mutex<Option<&'static Roots>> = Mutex::new(None);
        let mut made = MADE.lock();
        if let Some(kept) = *made {
            return Ok(Some(kept));
        }
        let kept = lent(Roots::of(None).map_err(HostTlsError::Material)?)?;
        *made = Some(kept);
        Ok(Some(kept))
    }

    fn roots_fault(roots: &[u8], refuses_empty: bool) -> Option<(PemFault, Refused)> {
        let read = if refuses_empty {
            Roots::of(Some(roots))
        } else {
            Roots::for_dial(roots)
        };
        let refused = read.err()?;
        Some((PemFault::NoCertificate, HostTlsError::Material(refused)))
    }

    fn pair_fault(chain: &[u8], key: &SecretBytes) -> Option<(PemFault, Refused)> {
        let refused = Identity::from_pem(chain, key).err()?;
        let fault = match refused.part {
            _ if refused.is_unpaired() => PemFault::NotAPair,
            MaterialPart::Key => PemFault::NoKey,
            MaterialPart::Chain | MaterialPart::Roots => PemFault::NoCertificate,
        };
        Some((fault, HostTlsError::Material(refused)))
    }

    fn chain(
        identity: Option<SharedIdentity>,
        roots: Option<&'static Roots>,
        mutual: bool,
        verify_name: bool,
    ) -> Result<RustlsPolicy, Refused> {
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
