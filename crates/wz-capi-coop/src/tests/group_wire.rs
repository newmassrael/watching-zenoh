// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What a test plays a group's member by on the wire: the member's beacon, the hand of a datagram
//! to a session as its stack hands one in, and the walk of what a session sent.

use wz_session_core::inbound::{parse_inbound_consuming, InboundFrame};
use wz_session_core::join_decode::read_join;
use wz_session_core::limits::SessionLimits;
use wz_session_core::multicast_join::encode_join;
use wz_session_core::multicast_params::MulticastParams;
use wz_session_core::network_message::{parse_frame_payload, NetworkMessage};
use wz_session_core::policy::SessionPolicy;
use wz_session_core::session_init_params::{LinkRxConf, TxQueueConf};
use wz_session_core::sn::{mask_from_res, MulticastTxConduits};
use wz_session_core::wire_const::T_MID_JOIN;
use wz_session_core::WhatAmI;

use super::group_stack::{source, Network};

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
#[cfg(any(
    feature = "threads",
    all(feature = "liveliness", feature = "multicast-beside-unicast"),
    all(feature = "push", feature = "queryable", wz_face_places)
))]
pub(super) fn beacon(member: u8) -> Vec<u8> {
    beacon_under(&params(member))
}

/// The beacon of a member under `params`, which says its first frame is numbered 0.
pub(super) fn beacon_under(params: &MulticastParams) -> Vec<u8> {
    encode_join(
        params,
        &MulticastTxConduits::new(mask_from_res(params.seq_num_res)),
    )
}

/// The beacon of `member`, whose JOIN says that the next number of either of its channels is
/// `next`: its last two bytes, or the two ahead of the patch level a build that reassembles
/// ends it with.
#[cfg(all(
    feature = "liveliness",
    any(feature = "multicast-beside-unicast", feature = "threads")
))]
pub(super) fn beacon_at(member: u8, next: u8) -> Vec<u8> {
    numbered(beacon(member), next)
}

/// [`beacon_at`] of the beacon `join`, which says its first frame is numbered 0.
#[cfg(any(
    all(feature = "liveliness", feature = "multicast-beside-unicast"),
    all(
        feature = "threads",
        any(feature = "liveliness", all(feature = "query", feature = "queryable"))
    )
))]
pub(super) fn numbered(mut join: Vec<u8>, next: u8) -> Vec<u8> {
    // The header of the extension that carries the level, and the level.
    let level = [0x27, wz_session_core::extpatch::CURRENT_PATCH];
    let patch = if join.ends_with(&level) {
        level.len()
    } else {
        0
    };
    let at = join.len() - patch - 2;
    assert_eq!(join[at..at + 2], [0, 0], "CONTROL: the numbers' place");
    join[at..at + 2].fill(next);
    join
}

/// `number` as the wire carries it, seven bits a byte.
#[cfg(all(feature = "liveliness", feature = "multicast-beside-unicast"))]
pub(super) fn vle(mut number: u64) -> Vec<u8> {
    let mut bytes = Vec::new();
    while number > 0x7f {
        bytes.push(number as u8 | 0x80);
        number >>= 7;
    }
    bytes.push(number as u8);
    bytes
}

/// `join`, which says no life, saying one: the head of the last thing before the extension says that
/// one follows.
#[cfg(all(feature = "liveliness", feature = "multicast-beside-unicast"))]
pub(super) fn saying_life(mut join: Vec<u8>, life: u32, changes: u32) -> Vec<u8> {
    let level = [0x27, wz_session_core::extpatch::CURRENT_PATCH];
    let last = if join.ends_with(&level) {
        join.len() - level.len()
    } else {
        0
    };
    join[last] |= 0x80;
    let body = [life, changes].map(|number| vle(number.into())).concat();
    join.push(0x49);
    join.push(u8::try_from(body.len()).expect("a short body"));
    join.extend(body);
    join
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

/// Whether `asked` is a session's ask of its group for all that stands of its members' subscribers and
/// queryables, on the key it declared ahead of it. Their tokens are asked for apart
/// (`docs/group-token-knowledge.md`, rule 2).
#[cfg(feature = "liveliness")]
pub(super) fn asks_what_stands(
    asked: &wz_session_core::transport_profile::owned::InterestOwned,
) -> bool {
    let of_all = wz_session_core::interest_build::interest_body(&asked.header_c_or_f)
        .is_some_and(|body| body.su() && body.qu());
    asked.c() && of_all
}

/// Whether `asked` names its key by a number its sender declared ahead of it, which a session takes back
/// behind it: neither of the two is a change of what it declares (`docs/group-token-knowledge.md`, rule 10).
#[cfg(all(
    feature = "liveliness",
    feature = "multicast-beside-unicast",
    any(
        all(feature = "interest-answer", feature = "push"),
        all(feature = "query", feature = "queryable")
    )
))]
pub(super) fn asks_by_a_number(
    asked: &wz_session_core::transport_profile::owned::InterestOwned,
) -> bool {
    use wz_session_core::wireexpr_resolve::id_and_suffix;
    let body = wz_session_core::interest_build::interest_body(&asked.header_c_or_f);
    let key = body.and_then(|body| body.keyexpr.as_option());
    asked.c()
        && matches!(key.map(|key| id_and_suffix(&key.body)), Some((number, None)) if number != 0)
}

/// An Interest that asks a member to say what it holds.
#[cfg(feature = "liveliness")]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Ask {
    pub(super) id: u64,
    /// Whether for its tokens, among others or alone.
    pub(super) tokens: bool,
    /// Whether it is the one a session makes its group where it may have missed something of a token:
    /// zenoh-pico's members answer it nothing, and wz's say their tokens again.
    pub(super) again: bool,
}

#[cfg(feature = "liveliness")]
impl Ask {
    /// `None` for an Interest of what is to come alone, and for the end of one.
    pub(super) fn of(
        asked: &wz_session_core::transport_profile::owned::InterestOwned,
    ) -> Option<Self> {
        let body = wz_session_core::interest_build::interest_body(&asked.header_c_or_f)?;
        let every_token = body.to() && !body.su() && !body.qu() && !body.ke();
        let again = !asked.c()
            && asked.f()
            && every_token
            && body.keyexpr.as_option().is_none()
            && asked.interest_id >> 31 == 1;
        (asked.c() || again).then_some(Self {
            id: asked.interest_id,
            tokens: body.to(),
            again,
        })
    }
}

/// Whether `sent`, what one member sent from some instant on, says the token on `key` of itself behind a
/// JOIN: all a member that let it go then is told of it, where it asks for nothing and reads no node's life
/// in its JOIN, as zenoh, zenoh-pico and a wz node of release 0.2.0 do neither.
#[cfg(all(feature = "liveliness", feature = "multicast-beside-unicast"))]
pub(super) fn says_behind_a_join<'a>(sent: impl IntoIterator<Item = &'a [u8]>, key: &str) -> bool {
    use wz_codecs::declare::DeclareVariantIn;
    use wz_session_core::wireexpr_resolve::id_and_suffix;

    let (mut met, mut says) = (false, false);
    for datagram in sent {
        walk_datagram(datagram, |message| match message {
            None => met = true,
            Some(NetworkMessage::Declare(declare)) if met => {
                if let DeclareVariantIn::CodecZenohDeclToken(token) = &declare.body {
                    let on_key = id_and_suffix(&token.keyexpr.body) == (0, Some(key));
                    says |= on_key && declare.interest_id.as_option().is_none();
                }
            }
            _ => {}
        });
    }
    says
}

/// How many JOINs `member` sent its group alone in a datagram, and not ahead of a message in one
/// (`GroupTx::lays_join`), since the group carried `since` of them.
#[cfg(all(feature = "liveliness", feature = "multicast-beside-unicast"))]
pub(super) fn joins_alone(network: &Network, member: u8, since: usize) -> usize {
    let sent = network.datagrams.lock().unwrap();
    let alone = |(from, datagram): &&(u8, Vec<u8>)| {
        *from == member && read_join(datagram).is_some_and(|(_, len)| len == datagram.len())
    };
    sent[since..].iter().filter(alone).count()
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

/// What of `datagram`, which a session sent its group, would have a member of it that names its keys by
/// a list send no more, or leave it with something to hold: an ask for tokens in any form but the one
/// of `docs/group-token-knowledge.md`, rules 2, 4 and 5; or have it declare by numbers of that list what
/// another member then opens its transport anew at: an ask for subscribers or queryables on no key (rule
/// 10). Each datagram a session of a test sends is
/// asked of (`super::group_stack`), so no way of it to its group goes past the one that writes that
/// form (`wz_session_core::group_ask`).
#[cfg(all(feature = "liveliness", feature = "multicast-beside-unicast"))]
pub(super) fn harms(datagram: &[u8]) -> Option<String> {
    use wz_codecs::declare::DeclareVariantIn;
    use wz_session_core::wireexpr_resolve::id_and_suffix;

    // The numbers a key is declared under, and those an ask names one by.
    let (mut named, mut asked_by) = (Vec::<u64>::new(), Vec::new());
    let mut harm = None;
    walk_datagram(datagram, |message| match message {
        Some(NetworkMessage::Declare(declare)) => match &declare.body {
            DeclareVariantIn::CodecZenohDeclKexpr(key) => named.push(key.id),
            DeclareVariantIn::CodecZenohUndeclKexpr(key) => named.retain(|id| *id != key.id),
            _ => {}
        },
        Some(NetworkMessage::Interest(asked)) => {
            let body = wz_session_core::interest_build::interest_body(&asked.header_c_or_f);
            let Some(body) = body.filter(|_| asked.c() || asked.f()) else {
                return;
            };
            if !body.to() {
                if (body.su() || body.qu()) && body.keyexpr.as_option().is_none() {
                    harm = Some(format!("an ask for what stands on no key: {asked:?}"));
                }
                return;
            }
            if Ask::of(&asked).is_some_and(|ask| ask.again) {
                return;
            }
            let key = body.keyexpr.as_option().map(|key| id_and_suffix(&key.body));
            match key {
                Some((number, None)) if named.contains(&number.into()) && !asked.f() => {
                    asked_by.push(u64::from(number));
                }
                _ => harm = Some(format!("an ask for tokens on {key:?}: {asked:?}")),
            }
        }
        _ => {}
    });
    let stands = asked_by.into_iter().find(|number| named.contains(number));
    harm.or_else(|| stands.map(|number| format!("the number {number} of an ask stands")))
}

/// The one form an ask for tokens has harms no member, and each that differs from it in one thing does:
/// a key spelled, or none, one named by a number not declared ahead of it, one asked for what is to come
/// too, and a number not taken back. So does one for a subscriber or a queryable on no key. Turned red by a check that lets any of them by ([`harms`]).
#[cfg(all(feature = "liveliness", feature = "multicast-beside-unicast"))]
#[test]
fn an_ask_for_tokens_harms_none_in_its_one_form() {
    const DECLARED: &[u8] = b"\x1e\x20\xff\xff\x03\x00\x02**";
    const ASKED: &[u8] = b"\x39\x05\x58\xff\xff\x03";
    const AGAIN: &[u8] = b"\x59\x86\x80\x80\x80\x08\x08";
    const TAKEN_BACK: &[u8] = b"\x1e\x01\xff\xff\x03";
    // A reliable frame of the number 0.
    let of = |messages: &[&[u8]]| [&[0x25, 0][..], &messages.concat()].concat();
    for (messages, harmed) in [
        (&[DECLARED, ASKED, TAKEN_BACK][..], false),
        (&[DECLARED, ASKED, AGAIN, TAKEN_BACK], false),
        (&[AGAIN], false),
        // For the subscribers and the queryables, and for the keys.
        (&[DECLARED, b"\x39\x06\x56\xff\xff\x03", TAKEN_BACK], false),
        (&[b"\x39\x06\x06"], true),
        (&[b"\x39\x06\x03"], true),
        (&[b"\x39\x06\x01"], false),
        (&[b"\x39\x05\x78\x00\x02**"], true),
        (&[b"\x39\x05\x08"], true),
        (&[ASKED], true),
        (&[DECLARED, ASKED], true),
        (&[DECLARED, b"\x79\x05\x58\xff\xff\x03", TAKEN_BACK], true),
        (&[b"\x59\x05\x78\x00\x02**"], true),
    ] {
        let datagram = of(messages);
        let mut read = 0;
        walk_datagram(&datagram, |_| read += 1);
        assert_eq!(read, messages.len(), "CONTROL: {datagram:02x?}");
        let harm = harms(&datagram);
        assert_eq!(harm.is_some(), harmed, "{datagram:02x?}: {harm:?}");
    }
}
