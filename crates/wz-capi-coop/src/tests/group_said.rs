// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What the tests of a group play by hand and read back: a member's beacon and what it asks
//! handed to a session as its stack would, and what the session sent on the group, as it reads.

use std::sync::{Arc, Mutex};

use wz_capi_port::{SessionDrive, SubscriberSink, WireKey};
use wz_codecs::declare::DeclareVariantIn;
use wz_runtime_coop::ClockSource;
use wz_session_core::frame_encode::encode_frame_with_interest;
use wz_session_core::inbound::{parse_inbound_consuming, InboundFrame};
use wz_session_core::interest_build::{build_interest_exact, InterestKinds};
use wz_session_core::join_decode::read_join;
use wz_session_core::limits::SessionLimits;
use wz_session_core::locality::Locality;
use wz_session_core::multicast_join::encode_join;
use wz_session_core::multicast_params::MulticastParams;
use wz_session_core::network_message::{parse_frame_payload, NetworkMessage};
use wz_session_core::policy::SessionPolicy;
use wz_session_core::session_init_params::{LinkRxConf, TxQueueConf};
use wz_session_core::sink::SampleRef;
use wz_session_core::sn::{mask_from_res, MulticastTxConduits};
use wz_session_core::transport_profile::owned::InterestOwned;
use wz_session_core::wire_const::T_MID_JOIN;
use wz_session_core::WhatAmI;

use super::group_stack::{source, Engine, Network};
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

/// The terms member `member` beacons, the group's (`super::group_stack::profile`).
pub(super) fn params(member: u8) -> MulticastParams {
    let policy = SessionPolicy::defaults();
    MulticastParams {
        whatami: WhatAmI::Peer,
        zid: wz_session_core::session_zid::SessionZid::from_array([member; 4]),
        lease_ms: 10_000,
        join_interval_ms: 100,
        seq_num_res: 0x02,
        req_id_res: 0x02,
        batch_size: 2_048,
        is_qos: false,
        compression: false,
        tx_queue: TxQueueConf::of_snapshot(&policy, &SessionLimits::BUILD),
        link_rx: LinkRxConf::default(),
        max_sessions: None,
        policy,
        limits: SessionLimits::BUILD,
    }
}

/// Member `member`'s beacon, which says its first frame is numbered 0.
pub(super) fn beacon(member: u8) -> Vec<u8> {
    let params = params(member);
    encode_join(
        &params,
        &MulticastTxConduits::new(mask_from_res(params.seq_num_res)),
    )
}

/// Hand `datagram` to `to`'s session as its stack hands in what the group carries, from
/// `from`'s address.
pub(super) fn hand_in(network: &Network, to: u8, from: u8, datagram: &[u8]) {
    hand_in_from(network, to, &source(from), datagram);
}

/// [`hand_in`] from the address `from`.
pub(super) fn hand_in_from(network: &Network, to: u8, from: &str, datagram: &[u8]) {
    let (link, transport) = {
        let joined = network.joined.lock().unwrap();
        let to = joined
            .iter()
            .find(|joined| joined.member == to)
            .expect("the member joined");
        // SAFETY: a row names a transport whose storage stands (`Joined::transport`), and it is
        // held before the lock that keeps the row is let go.
        let held = unsafe { to.transport.hold() };
        (to.link, held.expect("its transport"))
    };
    transport
        .received(link, datagram, Some(from))
        .expect("the stack takes the datagram");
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
pub(super) fn read_until(session: &Engine, what: &str, mut done: impl FnMut() -> bool) {
    for _ in 0..200 {
        if done() {
            return;
        }
        SessionDrive::read(session, false).expect("the session reads");
    }
    assert!(done(), "{what}");
}

/// Hand `each` what `datagram` carries: `None` for a JOIN, and each network message of its
/// frame.
pub(super) fn walk_datagram(datagram: &[u8], mut each: impl FnMut(Option<NetworkMessage>)) {
    let mut rest = datagram;
    while let Some(head) = rest.first() {
        if head & 0x1f == T_MID_JOIN {
            each(None);
            let Some((_, len)) = read_join(rest) else {
                break;
            };
            rest = &rest[len..];
            continue;
        }
        let Ok((InboundFrame::Frame { payload, .. }, _)) = parse_inbound_consuming(rest) else {
            break;
        };
        let messages = parse_frame_payload(&payload).expect("a frame the session wrote");
        for message in messages {
            each(Some(message));
        }
        // A frame's records run to the end of its datagram.
        break;
    }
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
