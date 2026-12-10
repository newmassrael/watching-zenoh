// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The links a session may hold to one peer (zenoh's `transport/unicast/max_links`), and the
//! multilink extension each link's handshake runs when that is more than one: the link presents an
//! ephemeral RSA key of the session's and proves it holds its private half, and learns the peer's
//! the same way, so a later link to the same peer is known by the key it presents. Upstream makes
//! one such key for its transport manager and admits whatever key the peer presents, because the
//! key names a peer's session and authorises nothing
//! (`io/zenoh-transport/src/unicast/establishment/ext/multilink.rs` @
//! `pub(crate) fn make<R>(rng: &mut R, is_multilink: bool) -> ZResult<Self>`); a session here is
//! that manager. The extension's half of the handshake is the session core's
//! (`MultiLinkDispatch`), and the method it drives is `wz-auth`'s, whose `rsa` needs `std`.

#[cfg(feature = "reassembly")]
use alloc::boxed::Box;
use core::num::NonZeroUsize;

#[cfg(feature = "reassembly")]
use wz_auth::pubkey::rsa::RsaPrivateKey;
#[cfg(feature = "reassembly")]
use wz_auth::pubkey::{generate_keypair, PubKeyMethod};
#[cfg(feature = "reassembly")]
use wz_session_core::auth_dispatch::AuthError;
#[cfg(feature = "reassembly")]
use wz_session_core::extmultilink::MultiLinkDispatch;

#[cfg(feature = "reassembly")]
use crate::session_drive::SessionRole;

/// The size of the key, upstream's (`KEY_SIZE` in the file the module cites). The wire carries a
/// key of any size, so a peer that makes its own of this size reads this one.
#[cfg(feature = "reassembly")]
const KEY_SIZE: usize = 512;

/// The most links a session holds to one peer when that is more than one, the only count that
/// runs the extension: at one, upstream's default, a link offers none and reads none
/// (`is_multilink` is `max_links > 1` at upstream's open and accept).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MaxLinks(NonZeroUsize);

impl MaxLinks {
    /// `max_links` as a count that runs the extension, `None` for one or none.
    pub fn new(max_links: usize) -> Option<Self> {
        NonZeroUsize::new(max_links)
            .filter(|count| count.get() > 1)
            .map(Self)
    }

    /// The count.
    pub fn get(self) -> usize {
        self.0.get()
    }
}

/// The multilink extension of one session: its key, made once, and the most links it holds to one
/// peer. Never printed with its key. Built where the session's links run their handshakes, the
/// transport state that installs each link's dispatch (`TransportState::peer_links`).
#[cfg(feature = "reassembly")]
#[derive(Clone)]
pub struct PeerLinks {
    key: RsaPrivateKey,
    max_links: MaxLinks,
}

#[cfg(feature = "reassembly")]
impl PeerLinks {
    /// The extension of a session that holds up to `max_links` links to one peer, over a fresh key
    /// drawn from the host's entropy. Refused when the host gives none, as upstream builds no
    /// manager then.
    pub fn new(max_links: MaxLinks) -> Result<Self, AuthError> {
        Ok(Self {
            key: generate_keypair(KEY_SIZE)?,
            max_links,
        })
    }

    /// The most links the session holds to one peer.
    pub fn max_links(&self) -> MaxLinks {
        self.max_links
    }

    /// The dispatch a link on the `role` side of its handshake runs, its own so no two handshakes
    /// share a challenge: the initiator's method on a link the session dials, the responder's on
    /// one it takes, each over the session's one key and admitting any key of the peer's. The
    /// responder's challenge is drawn by the session core at each InitAck.
    pub(crate) fn dispatch(&self, role: SessionRole) -> MultiLinkDispatch {
        let method = match role {
            SessionRole::Initiator => PubKeyMethod::initiator(self.key.clone()),
            SessionRole::Acceptor => PubKeyMethod::responder(self.key.clone(), None),
        };
        MultiLinkDispatch::new(Box::new(method))
    }
}

#[cfg(feature = "reassembly")]
impl core::fmt::Debug for PeerLinks {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("PeerLinks")
            .field("max_links", &self.max_links.get())
            .finish_non_exhaustive()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// One or none is upstream's default and runs no extension; two and more do. Turned red by a
    /// count of one that runs it, which would put the extension on every link of a default
    /// session.
    #[test]
    fn only_a_count_above_one_runs_the_extension() {
        assert_eq!(MaxLinks::new(0), None);
        assert_eq!(MaxLinks::new(1), None);
        assert_eq!(MaxLinks::new(2).map(MaxLinks::get), Some(2));
        assert_eq!(MaxLinks::new(7).map(MaxLinks::get), Some(7));
    }

    /// The extension's key and the dispatch each link runs over it, built with the transport state
    /// that installs them.
    #[cfg(feature = "reassembly")]
    mod key {
        use super::*;
        use alloc::vec::Vec;
        use wz_session_core::transport_profile::ExtEntryOwned;

        fn exts(ext: Option<ExtEntryOwned>) -> Vec<ExtEntryOwned> {
            ext.into_iter().collect()
        }

        fn links(max_links: usize) -> PeerLinks {
            PeerLinks::new(MaxLinks::new(max_links).expect("more than one link")).expect("a key")
        }

        /// The key each end of a handshake learned of the other's, the dialler's first.
        type Learned = (Option<Vec<u8>>, Option<Vec<u8>>);

        /// The four messages of a handshake between a link `dialler` dials and one `taker`
        /// takes, through the session core's dispatch as a link runs them: what each end learned.
        fn handshake(dialler: &PeerLinks, taker: &PeerLinks) -> Result<Learned, AuthError> {
            let mut open = dialler.dispatch(SessionRole::Initiator);
            let mut accept = taker.dispatch(SessionRole::Acceptor);
            accept.set_drawn_challenge(Some(0x0102_0304_0506_0708));
            let init_syn = open.open_init_syn()?;
            accept.accept_recv_init_syn(&exts(init_syn))?;
            let init_ack = accept.accept_init_ack()?;
            open.open_recv_init_ack(&exts(init_ack))?;
            let open_syn = open.open_open_syn()?;
            accept.accept_recv_open_syn(&exts(open_syn))?;
            let open_ack = accept.accept_open_ack()?;
            open.open_recv_open_ack(&exts(open_ack))?;
            Ok((open.captured_peer_pubkey(), accept.captured_peer_pubkey()))
        }

        /// A link one session dials and a link another takes each learn the other session's key,
        /// and a second link between them learns the same keys: the key names the session, not
        /// the link. Turned red by a key made per link, or by a dispatch of the wrong side, whose
        /// messages do not answer each other.
        #[test]
        fn each_end_learns_the_other_sessions_one_key_on_every_link() {
            let (dialler, taker) = (links(2), links(3));
            let first = handshake(&dialler, &taker).expect("the first link");
            let second = handshake(&dialler, &taker).expect("the second link");
            assert!(first.0.is_some() && first.1.is_some(), "{first:?}");
            assert_eq!(first, second);
            assert_ne!(
                first.0, first.1,
                "each end learned the other's key, not its own"
            );
        }

        /// A taker admits the key of any session that dials it, as upstream's disabled lookup
        /// does. Turned red by a responder built over an empty set, which admits none.
        #[test]
        fn a_taker_admits_any_sessions_key() {
            let taker = links(2);
            for _ in 0..2 {
                assert!(handshake(&links(2), &taker).is_ok());
            }
        }

        /// The printed form names the count and nothing of the key. Turned red by a derived
        /// `Debug`, which prints the private key's parts.
        #[test]
        fn the_printed_form_holds_no_key() {
            assert_eq!(
                alloc::format!("{:?}", links(4)),
                "PeerLinks { max_links: 4, .. }"
            );
        }
    }
}
