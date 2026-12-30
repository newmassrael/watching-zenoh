// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What the tests of a group ask a session as the member they play (`super::group_wire`), and
//! what the session said on the group, as it reads.

use std::sync::{Arc, Mutex};

#[cfg(feature = "threads")]
use wz_capi_port::SessionDrive;
use wz_capi_port::{SubscriberSink, WireKey};
use wz_codecs::declare::DeclareVariantIn;
use wz_runtime_coop::ClockSource;
use wz_session_core::frame_encode::encode_frame_with_interest;
use wz_session_core::interest_build::{build_interest_exact, InterestKinds};
use wz_session_core::locality::Locality;
use wz_session_core::network_message::NetworkMessage;
use wz_session_core::sink::SampleRef;
use wz_session_core::transport_profile::owned::InterestOwned;

#[cfg(feature = "threads")]
use super::group_stack::Engine;
use super::group_stack::Network;
use super::group_wire::{beacon, hand_in, walk_datagram};
use crate::{CoopLinks, Session};

/// Declare a subscriber on `keyexpr` of `engine`, a member on the host's clock or on the world's,
/// and the payloads it is handed, in order.
pub(super) fn subscribe<L: CoopLinks + 'static, C: ClockSource + Clone + 'static>(
    engine: &Session<L, C>,
    keyexpr: &str,
) -> Arc<Mutex<Vec<Vec<u8>>>> {
    let heard = Arc::new(Mutex::new(Vec::<Vec<u8>>::new()));
    let into = Arc::clone(&heard);
    engine
        .declare_entity_on_wire(
            keyexpr,
            WireKey::literal(),
            None,
            wz_capi_port::ListenerAsk::subscriber(Locality::Any, {
                let into = Arc::clone(&into);
                SubscriberSink::shared(move |sample: &SampleRef<'_>| {
                    into.lock().unwrap().push(sample.payload.to_vec());
                })
            }),
        )
        .expect("a session with ids left declares");
    heard
}

/// The member that asks, known to the session by its beacon alone.
pub(super) const ASKING: u8 = 7;

/// What the session sent on the group, as it reads: a JOIN, or a declaration of the kind
/// named, the `DeclareFinal` among them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Said {
    Join,
    Keyexpr,
    Subscriber,
    Final,
    Other,
}

/// Hand the session the asking member's beacon with `interest` behind it, its first frame.
pub(super) fn ask(network: &Network, interest: InterestOwned) {
    let mut datagram = beacon(ASKING);
    datagram.extend_from_slice(&encode_frame_with_interest(0, interest, true));
    hand_in(network, 1, ASKING, &datagram);
}

/// Read the session until `done`, at most 200 reads.
#[cfg(feature = "threads")]
pub(super) fn read_until(session: &Engine, what: &str, mut done: impl FnMut() -> bool) {
    for _ in 0..200 {
        if done() {
            return;
        }
        SessionDrive::read(session, false).expect("the session reads");
    }
    assert!(done(), "{what}");
}

/// What `datagram` says, into `said`: each JOIN, and each declaration whose interest id is
/// `interest` (`None`, a declaration that answers no Interest).
pub(super) fn said_in(datagram: &[u8], interest: Option<u64>, said: &mut Vec<Said>) {
    walk_datagram(datagram, |message| {
        let declare = match message {
            None => {
                said.push(Said::Join);
                return;
            }
            Some(NetworkMessage::Declare(declare)) => declare,
            Some(_) => return,
        };
        if declare.interest_id.as_option().copied() != interest {
            return;
        }
        said.push(match &declare.body {
            DeclareVariantIn::CodecZenohDeclKexpr(_) => Said::Keyexpr,
            DeclareVariantIn::CodecZenohDeclSubscriber(_) => Said::Subscriber,
            DeclareVariantIn::CodecZenohDeclFinal(_) => Said::Final,
            _ => Said::Other,
        });
    });
}

/// What member 1 sent from datagram `since` on: each JOIN, and each declaration whose
/// interest id is `interest` (`None`, a declaration that answers no Interest).
pub(super) fn said(network: &Network, since: usize, interest: Option<u64>) -> Vec<Said> {
    let datagrams = network.datagrams.lock().unwrap();
    let mut said = Vec::new();
    for (_, datagram) in datagrams[since..].iter().filter(|(from, _)| *from == 1) {
        said_in(datagram, interest, &mut said);
    }
    said
}

/// The declarations of `said` but the JOINs.
pub(super) fn declarations(said: &[Said]) -> Vec<Said> {
    said.iter()
        .copied()
        .filter(|said| *said != Said::Join)
        .collect()
}

/// A CURRENT Interest in subscribers on `key`, of id `id`, asking for exactly that.
pub(super) fn subscribers_on(id: u64, key: &str) -> InterestOwned {
    build_interest_exact(
        id,
        InterestKinds::SUBSCRIBERS,
        true,
        false,
        Some((0, Some(key))),
    )
    .expect("an Interest")
}
