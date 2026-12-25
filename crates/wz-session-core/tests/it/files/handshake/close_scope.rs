// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What the Close of a link names where its session holds another link beside it. A peer that reads
//! a Close of the session deletes the whole transport, and one that reads a Close of the link lets
//! that link go alone (`io/zenoh-transport/src/unicast/universal/rx.rs` @ `if session {`), so a
//! link that leaves a session standing names itself.
//!
//! The scope is read off the header the session wrote and not through the session's own decoder,
//! which would hold the write against itself.

use super::world::{establish_capability_pair, EstablishedPair};
use wz_codecs::wire_const::{FLAG_T_CLOSE_S, T_MID_CLOSE};
use wz_session_core::auth_dispatch::{AuthError, AuthMethod, AuthSubExt};
use wz_session_core::close_reason::{CloseReason, CLOSES_NAME_THE_LINK};
use wz_session_core::extmultilink::MultiLinkDispatch;

/// The key each end offers.
const KEY: [u8; 3] = [0x02, 0xAB, 0xCD];

/// A key method of both ends that offers [`KEY`] and keeps what its peer offered. The method two
/// nodes run is the `wz-auth` crate's.
#[derive(Default)]
struct OffersOneKey {
    peers: Option<Vec<u8>>,
}

impl OffersOneKey {
    fn keep(&mut self, sub: Option<AuthSubExt<&[u8]>>) -> Result<(), AuthError> {
        match sub {
            Some(AuthSubExt::Zbuf(key)) => {
                self.peers = Some(key.to_vec());
                Ok(())
            }
            _ => Err(AuthError::Decode),
        }
    }
}

impl AuthMethod for OffersOneKey {
    fn id(&self) -> u8 {
        0x1
    }

    fn open_init_syn(&mut self) -> Result<Option<AuthSubExt>, AuthError> {
        Ok(Some(AuthSubExt::Zbuf(KEY.to_vec())))
    }

    fn accept_recv_init_syn(&mut self, sub: Option<AuthSubExt<&[u8]>>) -> Result<(), AuthError> {
        self.keep(sub)
    }

    fn accept_init_ack(&mut self) -> Result<Option<AuthSubExt>, AuthError> {
        Ok(Some(AuthSubExt::Zbuf(KEY.to_vec())))
    }

    fn open_recv_init_ack(&mut self, sub: Option<AuthSubExt<&[u8]>>) -> Result<(), AuthError> {
        self.keep(sub)
    }

    fn captured_peer_key_bytes(&self) -> Option<Vec<u8>> {
        self.peers.clone()
    }
}

/// One link to the one peer of every link here, established with the multilink extension.
fn link_to_the_peer() -> EstablishedPair {
    establish_capability_pair(|actions| {
        actions
            .install_multilink_dispatch(MultiLinkDispatch::new(Box::new(OffersOneKey::default())));
    })
}

/// The scope bit of the one Close `end` wrote: set for the session, clear for the link.
fn scope_written(end: &EstablishedPair) -> bool {
    let closes: Vec<Vec<u8>> = end
        .init_driver
        .snapshot()
        .sends
        .into_iter()
        .map(|(bytes, _)| bytes)
        .filter(|bytes| bytes.first().map(|header| header & 0x1f) == Some(T_MID_CLOSE))
        .collect();
    let [close] = closes.as_slice() else {
        panic!("one Close, not {closes:02X?}");
    };
    close[0] & FLAG_T_CLOSE_S != 0
}

/// The two links of one session: the second joined the first's by the key both peers offered.
fn a_session_over_two_links() -> (EstablishedPair, EstablishedPair) {
    let (first, second) = (link_to_the_peer(), link_to_the_peer());
    let key = second
        .init_actions
        .multilink_pubkey()
        .expect("the second link read its peer's key");
    let bound = first
        .init_actions
        .authorize_link(&key)
        .expect("the key the first link read");
    first
        .init_actions
        .register_first_link(first.init_actions.link.clone());
    assert_eq!(
        first
            .init_actions
            .add_link(second.init_actions.link.clone(), bound),
        2
    );
    (first, second)
}

/// Turned red by a scope that asks whether the session is established and not what links it
/// holds.
#[test]
fn a_link_closed_beside_another_of_its_session_names_the_link_alone() {
    let (first, _second) = a_session_over_two_links();
    first
        .init_actions
        .send_close_with_reason(CloseReason::Generic);
    assert!(
        !scope_written(&first),
        "the peer of a session that stands on another link is told to delete it"
    );
}

/// The CONTROL: once the other link left, the same Close is the session's, in a build that does
/// not name the link in every Close as zenoh does. Turned red by a scope that counts the links the
/// session ever held.
#[test]
fn the_link_left_alone_closes_in_the_scope_its_build_states() {
    let (first, second) = a_session_over_two_links();
    assert_eq!(first.init_actions.del_link(&second.init_actions.link), 1);
    first
        .init_actions
        .send_close_with_reason(CloseReason::Generic);
    assert_eq!(scope_written(&first), !CLOSES_NAME_THE_LINK);
}
