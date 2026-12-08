// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The session's own admin space, `@/<zid>/session/**`, as zenoh's session declares it at every
//! open whatever its config says (`zenoh/src/api/session.rs` @
//! `admin::init(session.downgrade());`):
//! a queryable of the session's own on that key and one on the key an advanced subscriber asks a
//! publisher's history by, `@adv/pub/<zid>/_/_/@/@/<zid>/session/**`, which answers under the
//! first (`zenoh/src/api/admin.rs` @
//! `pub(crate) fn init(session: WeakSession) {`). Each answers the session's transports, one key a
//! transport (`transport/unicast/<zid>` or `transport/multicast/<zid>`), and each of their links
//! under its transport's key (`link/<hash>`), with upstream's JSON
//! (`zenoh/src/api/admin.rs` @ `struct TransportJson {`), in the order the session lists its faces
//! (`zenoh/src/api/admin.rs` @ `pub(crate) fn on_admin_query(`).
//!
//! A link's key is the decimal of the hash std's `DefaultHasher` gives upstream's `Link`
//! (`zenoh/src/api/admin.rs` @
//! `fn ke_link(link: &Link) -> OwnedKeyExpr {`), whose derived `Hash` reads its fields in their
//! order (`zenoh/src/api/info.rs` @ `pub struct Link {`): the same hasher fed the same values of
//! the same types gives the same key ([`LinkFields`]).
//!
//! A group member's link is told by its ends as the session reports them, this node's end being
//! the group's locator and the peer's the address the member sends from, as the zenoh-c ABI's link
//! doors report it (`crate::events`); upstream's multicast link names its own send socket and the
//! group (`io/zenoh-link-commons/src/lib.rs` @
//! `pub fn new_multicast(link: &LinkMulticast) -> Self {`), so a member's link key and its `src`
//! and `dst` differ from upstream's.

use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};

use wz_session_core::encoding::{packed_no_schema, ID_APPLICATION_JSON};
#[cfg(feature = "local-subscriber")]
use wz_session_core::face::FaceEventKind;
use wz_session_core::face::{FaceSnapshot, LinkSnapshot};
use wz_session_core::json::{escape_into, push_str_array};
use wz_session_core::keyexpr_match::keyexpr_intersects;
use wz_session_core::query_sink::{AnswerParts, ReplyOut};
use wz_session_core::zid_hex::zid_to_zenoh_hex;
use wz_session_core::WhatAmI;

/// The highest priority and the lowest, as the wire numbers them (`Priority::MAX` and
/// `Priority::MIN`, `commons/zenoh-protocol/src/core/mod.rs` @
/// `pub const MIN: Self = Self::Background;`): the band upstream gives a
/// link of a transport that negotiated QoS when its endpoint names none
/// (`zenoh/src/api/info.rs` @ `let priorities = if is_qos {`).
const ALL_PRIORITIES: (u8, u8) = (0, 7);

/// Upstream's priorities by their number, as its derived `Serialize` names them
/// (`commons/zenoh-protocol/src/core/mod.rs` @ `pub enum Priority {`).
const PRIORITY_NAMES: [&str; 8] = [
    "Control",
    "RealTime",
    "InteractiveHigh",
    "InteractiveLow",
    "DataHigh",
    "Data",
    "DataLow",
    "Background",
];

/// The priority a number that names none is read as (`unwrap_or_default`,
/// `zenoh/src/api/admin.rs` @ `impl From<(u8, u8)> for PrioritiesJson {`): `Data`.
const DEFAULT_PRIORITY: usize = 5;

/// `Reliability::BestEffort` and `Reliability::Reliable` as the wire numbers them
/// (`commons/zenoh-protocol/src/core/mod.rs` @
/// `pub enum Reliability {`), which is what their derived hash reads.
const BEST_EFFORT: u8 = 0;
const RELIABLE: u8 = 1;

/// What upstream's `Link` holds of one link, field for field and type for type
/// (`zenoh/src/api/info.rs` @
/// `pub struct Link {`): its zid as the bytes of its `uhlc::ID`, a locator as the
/// text its `EndPoint` holds, a reliability as the number of its `repr(u8)` variant. Each type
/// hashes as the one it stands for, so the derived hash is upstream's.
#[derive(Hash)]
struct LinkFields {
    zid: [u8; 16],
    src: String,
    dst: String,
    group: Option<String>,
    mtu: u16,
    is_streamed: bool,
    interfaces: Vec<String>,
    auth_identifier: Option<String>,
    priorities: Option<(u8, u8)>,
    reliability: Option<u8>,
}

impl LinkFields {
    /// The link `link` of the face `face`, as upstream makes its `Link` of a transport's link
    /// (`zenoh/src/api/info.rs` @
    /// `pub(crate) fn new(zid: ZenohId, link: &zenoh_link_commons::Link, is_qos: bool) -> Self {`):
    /// with QoS negotiated, the band the endpoint named or every priority, and the reliability it
    /// named or the one its protocol has; without, neither. A group member's link is as zenoh makes
    /// one of its multicast link (`io/zenoh-link-commons/src/lib.rs` @
    /// `pub fn new_multicast(link: &LinkMulticast) -> Self {`): the group's locator, no interface,
    /// unstreamed, no authentication, the MTU of zenoh's UDP multicast link, and the band and
    /// reliability QoS gives a link that names neither.
    fn of(face: &FaceSnapshot, link: &LinkSnapshot) -> Self {
        let qos = face.is_qos;
        let reliable = || {
            if link.reliable.or_else(|| link.is_reliable()) == Some(true) {
                RELIABLE
            } else {
                BEST_EFFORT
            }
        };
        if let Some(group) = &link.group {
            return Self {
                zid: face.zid,
                src: link.src.clone(),
                dst: link.dst.clone(),
                group: Some(group.locator.clone()),
                mtu: crate::session::ZENOH_UDP_MTU,
                is_streamed: false,
                interfaces: Vec::new(),
                auth_identifier: None,
                priorities: qos.then_some(ALL_PRIORITIES),
                // A UDP group delivers best effort, which is what zenoh reads off its locator.
                reliability: qos.then_some(BEST_EFFORT),
            };
        }
        Self {
            zid: face.zid,
            src: link.src.clone(),
            dst: link.dst.clone(),
            group: None,
            mtu: link.mtu,
            is_streamed: link.is_streamed(),
            interfaces: link.interfaces.clone().unwrap_or_default(),
            auth_identifier: link.auth_identifier().map(str::to_owned),
            priorities: qos.then(|| link.priorities.unwrap_or(ALL_PRIORITIES)),
            reliability: qos.then(reliable),
        }
    }

    /// The link's key under its transport's, `link/<hash>` (`zenoh/src/api/admin.rs` @
    /// `fn ke_link(link: &Link) -> OwnedKeyExpr {`).
    fn key(&self) -> String {
        let mut hasher = DefaultHasher::new();
        self.hash(&mut hasher);
        format!("link/{}", hasher.finish())
    }

    /// The link as upstream's `LinkJson` writes it (`zenoh/src/api/admin.rs` @
    /// `struct LinkJson {`): its
    /// priorities and its reliability left out where it has none.
    fn json(&self) -> String {
        let mut out = String::new();
        out.push_str("{\"src\":");
        escape_into(&self.src, &mut out);
        out.push_str(",\"dst\":");
        escape_into(&self.dst, &mut out);
        out.push_str(",\"group\":");
        push_optional(self.group.as_deref(), &mut out);
        out.push_str(&format!(
            ",\"mtu\":{},\"is_streamed\":{},\"interfaces\":",
            self.mtu, self.is_streamed
        ));
        push_str_array(&self.interfaces, &mut out);
        out.push_str(",\"auth_identifier\":");
        push_optional(self.auth_identifier.as_deref(), &mut out);
        if let Some((start, end)) = self.priorities {
            out.push_str(&format!(
                ",\"priorities\":{{\"start\":\"{}\",\"end\":\"{}\"}}",
                priority_name(start),
                priority_name(end)
            ));
        }
        if let Some(reliability) = self.reliability {
            out.push_str(",\"reliability\":");
            out.push_str(if reliability == RELIABLE {
                "\"Reliable\""
            } else {
                "\"BestEffort\""
            });
        }
        out.push('}');
        out
    }
}

/// `text` as a JSON string, or `null` for none.
fn push_optional(text: Option<&str>, out: &mut String) {
    match text {
        Some(text) => escape_into(text, out),
        None => out.push_str("null"),
    }
}

/// The name of the priority `number`, `Data` for a number that names none.
fn priority_name(number: u8) -> &'static str {
    PRIORITY_NAMES
        .get(usize::from(number))
        .copied()
        .unwrap_or(PRIORITY_NAMES[DEFAULT_PRIORITY])
}

/// The key of the transport `face` is, under the session's prefix
/// (`zenoh/src/api/admin.rs` @ `fn ke_transport(transport: &Transport) -> OwnedKeyExpr {`).
fn transport_key(face: &FaceSnapshot) -> String {
    let kind = if face.is_multicast {
        "multicast"
    } else {
        "unicast"
    };
    format!("transport/{kind}/{}", zid_to_zenoh_hex(&face.zid))
}

/// The transport `face` is, as upstream's `TransportJson` writes it
/// (`zenoh/src/api/admin.rs` @
/// `struct TransportJson {`): `is_shm` only where `shm` says the build has shared memory.
fn transport_json(face: &FaceSnapshot, whatami: WhatAmI, shm: bool) -> String {
    let mut out = format!(
        "{{\"zid\":\"{}\",\"whatami\":\"{}\",\"is_qos\":{}",
        zid_to_zenoh_hex(&face.zid),
        whatami.to_str(),
        face.is_qos
    );
    if shm {
        out.push_str(&format!(",\"is_shm\":{}", face.is_shm));
    }
    out.push('}');
    out
}

/// The session's own admin space: the prefix it answers under, the prefix of its advanced
/// publisher's history, and whether its transports report shared memory.
#[derive(Clone, Debug)]
pub(super) struct SessionAdmin {
    prefix: String,
    adv_prefix: String,
    shm: bool,
}

impl SessionAdmin {
    /// The admin space of the session `zid` (`zenoh/src/api/admin.rs` @
    /// `fn ke_prefix(own_zid: &keyexpr) -> OwnedKeyExpr {`), whose
    /// transports state `is_shm` where `shm` says so, as zenoh's do with its `shared-memory`.
    pub(super) fn new(zid: &[u8; 16], shm: bool) -> Self {
        let zid = zid_to_zenoh_hex(zid);
        Self {
            prefix: format!("@/{zid}/session"),
            adv_prefix: format!("@adv/pub/{zid}/_/_/@/@/{zid}/session"),
            shm,
        }
    }

    /// The keys its two queryables are declared on: the session's prefix and its advanced
    /// publisher's, each followed by `/**`.
    pub(super) fn queryable_keys(&self) -> [String; 2] {
        [
            format!("{}/**", self.prefix),
            format!("{}/**", self.adv_prefix),
        ]
    }

    /// Answer `query_key`, asked of the queryable of the advanced publisher's prefix where
    /// `advertised`, with each of `faces` and each of their links whose key under that prefix it
    /// intersects, each answered under the session's prefix (`zenoh/src/api/admin.rs` @
    /// `fn reply<T: serde::Serialize>(`).
    /// A face whose role the wire does not name is no transport upstream could hold, and is left
    /// out. How many answers were written.
    pub(super) fn answer(
        &self,
        faces: &[FaceSnapshot],
        query_key: &str,
        advertised: bool,
        out: &mut dyn ReplyOut,
    ) -> usize {
        let matched = if advertised {
            &self.adv_prefix
        } else {
            &self.prefix
        };
        let mut written = 0;
        let mut reply = |key: &str, body: &str| {
            if !keyexpr_intersects(query_key, &format!("{matched}/{key}")) {
                return;
            }
            let reply_key = format!("{}/{key}", self.prefix);
            if out
                .send(AnswerParts::keyed_encoded_parts(
                    &reply_key,
                    body.as_bytes(),
                    packed_no_schema(ID_APPLICATION_JSON),
                    None,
                ))
                .is_ok()
            {
                written += 1;
            }
        };
        for face in faces {
            let Some(whatami) = WhatAmI::from_wire(face.whatami) else {
                continue;
            };
            let transport = transport_key(face);
            reply(&transport, &transport_json(face, whatami, self.shm));
            for link in &face.links {
                let link = LinkFields::of(face, link);
                reply(&format!("{transport}/{}", link.key()), &link.json());
            }
        }
        written
    }

    /// What the space publishes of the change `event` of the face `face`, as upstream's session
    /// publishes its transport and link events (`zenoh/src/api/admin.rs` @
    /// `// Subscribe to transport events and publish them to the adminspace`): each key under
    /// the session's prefix and the JSON put there, `None` for a delete. A unicast face that comes
    /// tells its transport and then its links, as upstream tells a new transport and then its first
    /// link (`io/zenoh-transport/src/unicast/manager.rs` @
    /// `// notify transport's callback interface that there is a new link`); one lost with its last
    /// link tells each link and then its transport
    /// (`io/zenoh-transport/src/unicast/universal/transport.rs` @
    /// `pub(crate) async fn del_link(&self, link: Link) -> ZResult<()> {`), and one closed whole
    /// its transport alone (`:154-176`). A change of one link of a face that stands tells that link
    /// alone. A member of a group tells its transport alone, as upstream's group tells no link of
    /// its members (`io/zenoh-transport/src/multicast/transport.rs` @
    /// `pub(super) fn del_peer(&self, locator: &Locator, reason: u8) -> ZResult<()> {`). A face
    /// whose role the wire does not name tells nothing, as it is answered nothing.
    #[cfg(feature = "local-subscriber")]
    pub(super) fn told(
        &self,
        event: FaceEventKind,
        face: &FaceSnapshot,
    ) -> Vec<(String, Option<String>)> {
        let Some(whatami) = WhatAmI::from_wire(face.whatami) else {
            return Vec::new();
        };
        let arrival = event.is_arrival();
        let transport = transport_key(face);
        let links_told = !face.is_multicast && (arrival || !event.of_face() || !face.closed_whole);
        let mut told: Vec<(String, Option<String>)> = if links_told {
            face.links
                .iter()
                .map(|link| {
                    let link = LinkFields::of(face, link);
                    (
                        format!("{}/{transport}/{}", self.prefix, link.key()),
                        arrival.then(|| link.json()),
                    )
                })
                .collect()
        } else {
            Vec::new()
        };
        if event.of_face() {
            let body = arrival.then(|| transport_json(face, whatami, self.shm));
            let at = if arrival { 0 } else { told.len() };
            told.insert(at, (format!("{}/{transport}", self.prefix), body));
        }
        told
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use wz_session_core::face::GroupLink;
    use wz_session_core::link::{LinkCause, LinkKind};
    use wz_session_core::query_sink::{ErrParts, ReplyError};

    /// What a test's replies were: each key and its body.
    #[derive(Default)]
    struct Replies(Vec<(String, String)>);

    impl ReplyOut for Replies {
        fn send(&mut self, parts: AnswerParts<'_>) -> Result<(), ReplyError> {
            let key = parts.key.unwrap_or_default().to_owned();
            let body = match parts.body {
                wz_session_core::query_sink::PartsBody::Put(bytes) => {
                    String::from_utf8(bytes.to_vec()).expect("a JSON body")
                }
                _ => String::new(),
            };
            self.0.push((key, body));
            Ok(())
        }
        fn send_err(&mut self, _: ErrParts<'_>) -> Result<(), ReplyError> {
            Ok(())
        }
        fn with_responder(&mut self, _: &[u8], _: u32) {}
        fn clear_responder(&mut self) {}
        fn responder(&self) -> Option<(&[u8], u32)> {
            None
        }
    }

    fn zid(first: u8) -> [u8; 16] {
        let mut zid = [0; 16];
        zid[0] = first;
        zid
    }

    fn tcp_link() -> LinkSnapshot {
        LinkSnapshot {
            src: "tcp/127.0.0.1:7447".to_owned(),
            dst: "tcp/127.0.0.1:50000".to_owned(),
            kind: Some(LinkKind::Tcp),
            interfaces: Some(vec!["lo".to_owned()]),
            mtu: 65_535,
            group: None,
            cert_common_name: None,
            priorities: None,
            reliable: None,
            cause: LinkCause::UNSTATED,
        }
    }

    fn face(qos: bool, links: Vec<LinkSnapshot>) -> FaceSnapshot {
        FaceSnapshot {
            zid: zid(0xab),
            whatami: 1,
            is_qos: qos,
            is_multicast: false,
            is_shm: false,
            links,
            closed_whole: false,
        }
    }

    /// A link's hash is std's `DefaultHasher` over upstream's `Link` as its derived `Hash`
    /// feeds it: the zid as a 16-byte array (its length, then its bytes), each locator and
    /// text as a `str` (its bytes, then the byte `0xff` std's hasher ends one with), an `Option`
    /// by its discriminant as an `isize` and then what it holds, the reliability as its `u8`.
    /// Turned red by a field out of upstream's order, of another type, or hashed in another form.
    #[test]
    fn a_links_key_is_the_hash_upstreams_link_derives() {
        let fields = LinkFields::of(&face(true, vec![tcp_link()]), &tcp_link());
        let mut fed = DefaultHasher::new();
        fed.write_usize(16);
        fed.write(&zid(0xab));
        fed.write(b"tcp/127.0.0.1:7447");
        fed.write_u8(0xff);
        fed.write(b"tcp/127.0.0.1:50000");
        fed.write_u8(0xff);
        fed.write_isize(0);
        fed.write_u16(65_535);
        fed.write_u8(1);
        fed.write_usize(1);
        fed.write(b"lo");
        fed.write_u8(0xff);
        fed.write_isize(0);
        fed.write_isize(1);
        fed.write_u8(0);
        fed.write_u8(7);
        fed.write_isize(1);
        fed.write_u8(RELIABLE);
        assert_eq!(fields.key(), format!("link/{}", fed.finish()));
    }

    /// A transport and its link are answered with upstream's JSON under the session's prefix: QoS
    /// gives the link every priority and its protocol's reliability, and without QoS it has
    /// neither. Turned red by a field renamed, reordered or written where upstream leaves it out.
    #[test]
    fn a_transport_and_its_link_are_answered_with_upstreams_json() {
        let admin = SessionAdmin::new(&zid(0x01), false);
        let mut replies = Replies::default();
        let faces = [face(true, vec![tcp_link()])];
        assert_eq!(
            admin.answer(&faces, "@/1/session/**", false, &mut replies),
            2
        );
        let peer = "ab";
        assert_eq!(
            replies.0[0].0,
            format!("@/1/session/transport/unicast/{peer}")
        );
        assert_eq!(
            replies.0[0].1,
            format!("{{\"zid\":\"{peer}\",\"whatami\":\"peer\",\"is_qos\":true}}")
        );
        assert!(replies.0[1]
            .0
            .starts_with(&format!("@/1/session/transport/unicast/{peer}/link/")));
        assert_eq!(
            replies.0[1].1,
            "{\"src\":\"tcp/127.0.0.1:7447\",\"dst\":\"tcp/127.0.0.1:50000\",\"group\":null,\
             \"mtu\":65535,\"is_streamed\":true,\"interfaces\":[\"lo\"],\"auth_identifier\":null,\
             \"priorities\":{\"start\":\"Control\",\"end\":\"Background\"},\
             \"reliability\":\"Reliable\"}"
        );
        let mut plain = Replies::default();
        let faces = [face(false, vec![tcp_link()])];
        admin.answer(&faces, "@/1/session/**", false, &mut plain);
        assert!(
            plain.0[1].1.ends_with("\"auth_identifier\":null}"),
            "{}",
            plain.0[1].1
        );
    }

    /// A build with shared memory states it of each transport, and one without leaves it out.
    /// Turned red by `is_shm` written by a build without it.
    #[test]
    fn a_transport_states_shared_memory_where_the_build_has_it() {
        let mut replies = Replies::default();
        let faces = [face(false, Vec::new())];
        SessionAdmin::new(&zid(0x01), true).answer(&faces, "@/1/session/**", false, &mut replies);
        assert!(
            replies.0[0].1.ends_with(",\"is_shm\":false}"),
            "{}",
            replies.0[0].1
        );
    }

    /// A group's member is a multicast transport, and its link the one zenoh makes of its group:
    /// the group's locator, no interface, unstreamed, best effort. Turned red by a member answered
    /// as a unicast transport or its link given the unicast link's facts.
    #[test]
    fn a_groups_member_is_a_multicast_transport() {
        let mut member = face(
            true,
            vec![LinkSnapshot {
                group: Some(GroupLink {
                    locator: "udp/224.0.0.224:7446".to_owned(),
                    endpoint: "udp/224.0.0.224:7446".to_owned(),
                }),
                ..tcp_link()
            }],
        );
        member.is_multicast = true;
        let mut replies = Replies::default();
        SessionAdmin::new(&zid(0x01), false).answer(
            &[member],
            "@/1/session/transport/multicast/**",
            false,
            &mut replies,
        );
        assert_eq!(replies.0.len(), 2);
        assert!(replies.0[1]
            .1
            .contains("\"group\":\"udp/224.0.0.224:7446\",\"mtu\":"));
        assert!(replies.0[1]
            .1
            .contains("\"is_streamed\":false,\"interfaces\":[],\"auth_identifier\":null"));
        assert!(replies.0[1].1.ends_with("\"reliability\":\"BestEffort\"}"));
    }

    /// A face that comes is told as its transport put and then each of its links put, under the
    /// keys the queryables answer them by; one lost with its last link as each link deleted and
    /// then its transport. Turned red by a change told under another key, a delete that carries a
    /// body, or a transport told after its links where it comes.
    #[cfg(feature = "local-subscriber")]
    #[test]
    fn a_face_that_comes_and_is_lost_is_told_as_its_transport_and_links() {
        let admin = SessionAdmin::new(&zid(0x01), false);
        let face = face(false, vec![tcp_link()]);
        let mut answered = Replies::default();
        admin.answer(
            core::slice::from_ref(&face),
            "@/1/session/**",
            false,
            &mut answered,
        );
        let came = admin.told(FaceEventKind::Up, &face);
        assert_eq!(
            came,
            answered
                .0
                .iter()
                .map(|(key, body)| (key.clone(), Some(body.clone())))
                .collect::<Vec<_>>()
        );
        let went = admin.told(FaceEventKind::Down, &face);
        assert_eq!(
            went,
            vec![
                (answered.0[1].0.clone(), None),
                (answered.0[0].0.clone(), None)
            ]
        );
    }

    /// A face whose transport was closed whole is told as its transport deleted and no link, as
    /// upstream closes a transport without deleting its links; a member of a group tells its
    /// transport alone whether it comes or goes, as upstream's group tells no link of its members.
    /// The CONTROL is the same face lost with its link, told with it. Turned red by a departure
    /// that tells the links of a transport closed whole, or a member's link told.
    #[cfg(feature = "local-subscriber")]
    #[test]
    fn a_transport_closed_whole_and_a_groups_member_are_told_without_their_links() {
        let admin = SessionAdmin::new(&zid(0x01), false);
        let lost = face(false, vec![tcp_link()]);
        let transport = format!(
            "@/1/session/transport/unicast/{}",
            zid_to_zenoh_hex(&lost.zid)
        );
        assert_eq!(
            admin.told(FaceEventKind::Down, &lost).len(),
            2,
            "CONTROL: a face lost with its link tells it"
        );
        let closed = FaceSnapshot {
            closed_whole: true,
            ..lost
        };
        assert_eq!(
            admin.told(FaceEventKind::Down, &closed),
            vec![(transport, None)]
        );
        let member = FaceSnapshot {
            is_multicast: true,
            closed_whole: false,
            ..closed
        };
        let member_transport = format!(
            "@/1/session/transport/multicast/{}",
            zid_to_zenoh_hex(&member.zid)
        );
        let came = admin.told(FaceEventKind::Up, &member);
        assert_eq!(came.len(), 1, "{came:?}");
        assert_eq!(came[0].0, member_transport);
        assert!(came[0].1.is_some(), "a member that comes is put");
        assert_eq!(
            admin.told(FaceEventKind::Down, &member),
            vec![(member_transport, None)]
        );
    }

    /// The advanced publisher's queryable is matched under its own prefix and answers under the
    /// session's; a query under neither, or under the other prefix, is answered nothing by it.
    /// Turned red by an answer under the advanced prefix or one matched against the session's.
    #[test]
    fn the_advanced_queryable_answers_under_the_sessions_prefix() {
        let admin = SessionAdmin::new(&zid(0x01), false);
        let faces = [face(false, Vec::new())];
        let mut replies = Replies::default();
        assert_eq!(
            admin.answer(
                &faces,
                "@adv/pub/1/_/_/@/@/1/session/**",
                true,
                &mut replies
            ),
            1
        );
        assert_eq!(replies.0[0].0, "@/1/session/transport/unicast/ab");
        let mut none = Replies::default();
        assert_eq!(admin.answer(&faces, "@/1/session/**", true, &mut none), 0);
        assert_eq!(
            admin.answer(&faces, "@/1/session/link/**", false, &mut none),
            0
        );
        assert_eq!(
            admin.queryable_keys(),
            [
                "@/1/session/**".to_owned(),
                "@adv/pub/1/_/_/@/@/1/session/**".to_owned()
            ]
        );
    }
}
