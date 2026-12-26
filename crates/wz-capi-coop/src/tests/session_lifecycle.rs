// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The session lifecycle queries over the engine's own links (`crate::lifecycle`), in the
//! simulated world: a commander's session asks them of a session that listens, and what the
//! listener's faces come to is read there. Which hosts prove a key is the world's
//! (`Sim::prove`).

use std::net::{IpAddr, Ipv4Addr};
use std::sync::{Arc, Mutex};

use wz_capi_port::{QueryableSink, ReplyCallback, WireKey};
use wz_session_core::lifecycle_query::{
    Answered, CloseVerdict, CommanderGrant, HeapGrants, MapSeed, RefusedReason, ResetVerdict,
    SessionLinks, StatusVerdict,
};
use wz_session_core::locality::Locality;
use wz_session_core::query_options::QueryOptions;
use wz_session_core::query_sink::QueryRef;
use wz_session_core::reply_sink::ReplyRef;
use wz_session_core::zid_hex::zid_to_zenoh_hex;
use wz_session_core::WhatAmI;

use super::listen::{world_client, world_listening};
use super::sim::{each_seed, HandedSession, Sim};
use crate::lifecycle::{SessionLifecycle, COMPLETE};
use crate::tests::Stated;

/// The commander's host and zid byte, and those of the peer it commands about.
const COMMANDER: (u8, u8) = (3, 0xc1);
const TARGET: (u8, u8) = (4, 0xc2);

/// The host `10.0.0.{last}` of the world.
fn host(last: u8) -> IpAddr {
    IpAddr::V4(Ipv4Addr::new(10, 0, 0, last))
}

/// The zid of a test session, padded as a key's zid is.
fn padded(byte: u8) -> [u8; 16] {
    let mut zid = [0u8; 16];
    zid[..4].fill(byte);
    zid
}

/// The session's lifecycle queries hosted by `session`, a node of role `whatami` that grants the
/// commander every verb it serves: what each query was answered with, in the order they came.
fn hosting(session: &HandedSession, whatami: WhatAmI) -> Arc<Mutex<Vec<Answered>>> {
    let grant = format!(
        "{}=close,reset,status",
        zid_to_zenoh_hex(&padded(COMMANDER.1))
    );
    let grants =
        HeapGrants::new(vec![CommanderGrant::parse(&grant).expect("a grant")]).expect("one grant");
    let lifecycle = Arc::new(SessionLifecycle::new(
        session.holder(),
        whatami,
        grants,
        MapSeed::new([7; 16]),
    ));
    let answered = Arc::new(Mutex::new(Vec::new()));
    for pattern in lifecycle.patterns() {
        let (lifecycle, into) = (Arc::clone(&lifecycle), Arc::clone(&answered));
        session
            .declare_entity_on_wire(
                &pattern,
                WireKey::literal(),
                None,
                wz_capi_port::ListenerAsk::queryable(
                    Locality::Any,
                    COMPLETE,
                    false,
                    QueryableSink::shared(move |query: &QueryRef<'_>, row, _queryable| {
                        let answer = lifecycle.answer(query, row).expect("the session is open");
                        into.lock().unwrap().push(answer);
                    }),
                ),
            )
            .expect("the session declares the queryable");
    }
    answered
}

/// The body of the one reply to `tail`, asked by `asker` of the listener's lifecycle keys.
fn ask(sim: &Sim, asker: &HandedSession, whatami: WhatAmI, tail: &str) -> String {
    struct End(Arc<Mutex<bool>>);
    impl Drop for End {
        fn drop(&mut self) {
            *self.0.lock().unwrap() = true;
        }
    }
    let key = format!(
        "@/{}/{}/session/{tail}",
        zid_to_zenoh_hex(&padded(0xa1)),
        whatami.to_str()
    );
    let replies = Arc::new(Mutex::new(Vec::new()));
    let ended = Arc::new(Mutex::new(false));
    let end = End(ended.clone());
    let into = replies.clone();
    asker
        .issue_get(
            &wz_capi_port::GetOrder::plain(
                &key,
                &WireKey::literal(),
                wz_capi_port::GetOf::Query(QueryOptions::get().ask()),
            ),
            None,
            ReplyCallback::shared(move |reply: &ReplyRef<'_>| {
                let _held = &end;
                let body = String::from_utf8(reply.payload.to_vec()).expect("a text");
                into.lock().unwrap().push(body);
            }),
        )
        .expect("the engine asks a get");
    sim.turns_until("the get to end", || *ended.lock().unwrap());
    let mut replies = replies.lock().unwrap();
    assert_eq!(replies.len(), 1, "{key}: one reply, {replies:?}");
    replies.remove(0)
}

/// The world of each test: a listener of role `whatami` tuned by `tune`, the commander's session
/// and the target's up on it, and the queries it answered.
fn world(
    sim: &Sim,
    whatami: WhatAmI,
    tune: impl FnOnce(&mut Stated),
) -> (
    HandedSession,
    HandedSession,
    HandedSession,
    Arc<Mutex<Vec<Answered>>>,
) {
    let (listener, at) = world_listening(sim, tune);
    let answered = hosting(&listener, whatami);
    let commander = world_client(sim, &at, COMMANDER.0, COMMANDER.1);
    let target = world_client(sim, &at, TARGET.0, TARGET.1);
    sim.turns_until("the node to hold both", || listener.faces_up() == 2);
    sim.turns_to_rest();
    (listener, commander, target, answered)
}

/// `verb` about the target.
fn about_target(verb: &str) -> String {
    format!("{verb}/{}", zid_to_zenoh_hex(&padded(TARGET.1)))
}

/// Read what the listener holds of the target, close it, and read that its link went: what each
/// test of a role does.
fn a_commander_closes_the_target(whatami: WhatAmI, tune: impl Fn(&mut Stated)) {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        sim.prove(host(COMMANDER.0), padded(COMMANDER.1));
        let (listener, commander, _target, answered) = world(&sim, whatami, &tune);
        assert_eq!(
            ask(&sim, &commander, whatami, &about_target("status")),
            r#"{"verdict":"status","links":{"open":1,"closing":0},"intent":false,"machines":[]}"#
        );
        assert_eq!(listener.faces_up(), 2, "CONTROL: a status ends no link");
        // The target's end does not dial again before the clock is moved on.
        assert_eq!(
            ask(&sim, &commander, whatami, &about_target("close")),
            r#"{"verdict":"closing","links":1}"#
        );
        sim.turns_until("the target's link to end", || listener.faces_up() == 1);
        // The face the link was on keeps what it was opened with until another link takes it.
        assert_eq!(
            ask(&sim, &commander, whatami, &about_target("status")),
            r#"{"verdict":"status","links":{"open":0,"closing":0},"intent":false,"machines":[]}"#
        );
        assert_eq!(
            ask(&sim, &commander, whatami, &about_target("close")),
            r#"{"verdict":"not_found"}"#,
            "the commander's own link stands, and the target's is gone"
        );
        let status = |open| {
            Answered::Status(StatusVerdict::Status {
                links: SessionLinks { open, closing: 0 },
                intent: false,
                machines: 0,
            })
        };
        assert_eq!(
            *answered.lock().unwrap(),
            [
                status(1),
                Answered::Close(CloseVerdict::Closing { links: 1 }),
                status(0),
                Answered::Close(CloseVerdict::NotFound),
            ]
        );
    });
}

/// A commander whose link proved the granted zid reads the links a peer has and has them closed,
/// its own standing. Turned red by a query asked by nobody (`Dispatch::ask_as` left out), a
/// directory that orders no face (`Session::order_closed`), one that orders every face, or one that
/// counts the link a face held last (`standing`).
#[test]
fn a_granted_commander_reads_and_closes_a_peers_links() {
    a_commander_closes_the_target(WhatAmI::Peer, |_| {});
}

/// The same through a node's tables, whose router names who asked.
#[cfg(feature = "router")]
#[test]
fn a_granted_commander_closes_a_peers_links_on_a_node() {
    a_commander_closes_the_target(WhatAmI::Router, |config| {
        config.whatami = WhatAmI::Router;
        config.node = Some(super::router_role::node_ask());
    });
}

/// A generation resets a peer's links once: asked again it is told as taken, by the one answerer
/// every query of the node shares. Turned red by an answerer made for each queryable.
#[test]
fn a_reset_is_taken_once_for_each_generation() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        sim.prove(host(COMMANDER.0), padded(COMMANDER.1));
        let (listener, commander, _target, answered) = world(&sim, WhatAmI::Peer, |_| {});
        let reset = about_target("reset/5");
        assert_eq!(
            ask(&sim, &commander, WhatAmI::Peer, &reset),
            r#"{"verdict":"resetting","links":1}"#
        );
        sim.turns_until("the target's link to end", || listener.faces_up() == 1);
        assert_eq!(
            ask(&sim, &commander, WhatAmI::Peer, &reset),
            r#"{"verdict":"duplicate","generation":5}"#
        );
        assert_eq!(
            *answered.lock().unwrap(),
            [
                Answered::Reset(ResetVerdict::Resetting { links: 1 }),
                Answered::Reset(ResetVerdict::Duplicate { last: 5 }),
            ]
        );
    });
}

/// A peer that states the commander's zid on a link no key proved it on is refused every verb and
/// ends no link; the verb list names what the node serves and asks for no commander. Turned red by
/// a requester read off the zid a peer claims.
#[test]
fn a_peer_that_only_claims_the_commanders_zid_is_refused() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        // The target's host proves the commander's key: no zid the target states.
        sim.prove(host(TARGET.0), padded(COMMANDER.1));
        let (listener, claims, target, answered) = world(&sim, WhatAmI::Peer, |_| {});
        for asker in [&claims, &target] {
            let body = ask(&sim, asker, WhatAmI::Peer, &about_target("close"));
            assert!(body.starts_with(r#"{"verdict":"refused""#), "{body}");
        }
        sim.turns_to_rest();
        assert_eq!(listener.faces_up(), 2, "a refused close ends no link");
        assert_eq!(
            ask(&sim, &claims, WhatAmI::Peer, "verbs"),
            r#"{"verbs":["close","reset","status"]}"#
        );
        let answered = answered.lock().unwrap();
        assert_eq!(
            answered[..2],
            [Answered::Close(CloseVerdict::Refused(RefusedReason::NotPermitted)); 2]
        );
        assert_eq!(answered[2], Answered::Verbs);
    });
}
