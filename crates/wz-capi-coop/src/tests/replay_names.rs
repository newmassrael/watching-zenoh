// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! How a put and a get name a declared key to a peer whose link is new, in every build: by the
//! declaration only where that peer was told it.

use wz_capi_port::{SessionApi, WireKey};
#[cfg(feature = "query")]
use wz_runtime_coop::ClockSource;
use wz_session_core::locality::Locality;
use wz_session_core::publish_options::PublishOptions;
use wz_session_core::qos::CongestionControl;
use wz_session_core::replay_pacing::ReplayPacing;
use wz_session_core::wire_id::ExprId;

use super::sim::{each_seed, IpEngine, Sim, StandIn, STAND_IN_AT};
use super::{config_zid, CatchAll, ROUTER_ZID};
use crate::{CoopConfig, EngineHold};

/// The keys the naming tests declare, in the order a replay tells them.
const NAMED: [&str; 2] = ["demo/n/1", "demo/n/2"];

/// A client that dials its stand-in again, with each of [`NAMED`] declared and told: the stand-in,
/// the client, and the holds.
fn opened_naming(sim: &Sim) -> (StandIn, EngineHold<IpEngine>, Vec<wz_capi_port::KeyHold>) {
    let peer = sim.tcp_stand_in(STAND_IN_AT, ROUTER_ZID, CatchAll::Held);
    let client = sim.open_ip(
        sim.config()
            .with(|config| CoopConfig {
                zid: config_zid(0xbd),
                redial_ms: core::num::NonZeroU64::new(50),
                open_timeout_ms: 300,
                ..config
            })
            .dial(vec![format!("tcp/{STAND_IN_AT}")]),
    );
    sim.rest(&client);
    let holds = NAMED
        .iter()
        .map(|key| {
            client
                .acquire_keyexpr(key)
                .expect("room for a key expression declaration")
        })
        .collect();
    sim.rest(&client);
    (peer, client, holds)
}

/// A blocking put on `key`, named by the declaration `id`, and where the build asks, a get on it
/// named the same way (`gets_named`).
fn writes_named(client: &IpEngine, id: ExprId, key: &str) {
    client
        .publish_on_wire_all(
            key,
            &WireKey::aliased(id, None),
            b"named",
            &PublishOptions::put()
                .with_locality(Locality::Remote)
                .with_congestion_control(CongestionControl::Block),
        )
        .expect("a put the link carries");
    #[cfg(feature = "query")]
    gets_named(client, id, key);
}

/// A get on `key`, named by the declaration `id`, which the session's link carries.
#[cfg(feature = "query")]
fn gets_named(client: &IpEngine, id: ExprId, key: &str) {
    assert_eq!(
        client.issue_get(
            &wz_capi_port::GetOrder::plain(
                key,
                &WireKey::aliased(id, None),
                wz_capi_port::GetOf::Query(super::get::remote_get().ask())
            ),
            None,
            wz_capi_port::ReplyCallback::shared(|_: &wz_session_core::reply_sink::ReplyRef<'_>| {}),
        ),
        Ok(1),
        "a get the link carries"
    );
}

/// How a write on `key`, declared as `id`, names it to a peer whose replay has not ended: by the
/// declaration where the session keeps what its peers were told and the peer was `told` it, and
/// whole otherwise, waiting for no turn of the replay.
fn amid_a_replay(id: ExprId, key: &str, told: bool) -> (ExprId, Option<String>) {
    if told && !cfg!(wz_told_at_once) {
        (id, None)
    } else {
        (0, Some(key.to_owned()))
    }
}

/// How a get names the key declared as `id` right after a put named it `put`. The same, but where
/// each face keeps a place of its own and no plan is written: there a get writes the link what it is
/// owed before it names its key, and a put does not, so the get names by `id` what the put, made
/// before that declaration was told, named whole.
#[cfg(feature = "query")]
fn get_after_a_put(put: &(ExprId, Option<String>), id: ExprId) -> (ExprId, Option<String>) {
    if cfg!(all(wz_face_places, not(wz_plans), not(wz_told_at_once))) {
        (id, None)
    } else {
        put.clone()
    }
}

/// How `peer` was sent the key of each put, none of them by a declaration the peer had not been
/// told; what it was sent of each get is [`requests_of`].
fn names_of(peer: &StandIn) -> Vec<(ExprId, Option<String>)> {
    peer.seen(|seen| {
        assert_eq!(seen.undeclared_pushes, [], "a put the peer cannot resolve");
        seen.push_keys.clone()
    })
}

/// A put and a get made once a new link is up and before its replay told the peer anything, the
/// window an operation of another thread or of a callback falls into, name their key so that the
/// peer reads them: whole, or by the declaration where the form wrote the link what it was owed
/// before it named the key (`Session::write_told_under`), which the peer then holds; once the
/// replay told it the declaration they name it by its id. CONTROLS: the first link, told the
/// declaration, is sent it by its id, and the writes were made in that window. Turned red by a key
/// named by a declaration the link's replay has not told (`Replays::names_everywhere`,
/// `Replays::names_on`), which the peer reads as an id it does not hold.
#[test]
fn a_write_made_before_a_new_links_replay_names_its_key_so_the_peer_reads_it() {
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::Arc;
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (peer, client, holds) = opened_naming(&sim);
        let id = crate::tests::held_mapping(&holds[1]);
        writes_named(&client, id, NAMED[1]);
        sim.rest(&client);
        assert_eq!(
            names_of(&peer),
            [(id, None)],
            "CONTROL: a link told the declaration is sent its id (seed {seed:#x})"
        );
        #[cfg(feature = "query")]
        assert_eq!(
            requests_of(&peer),
            [(id, None)],
            "CONTROL: and a get's (seed {seed:#x})"
        );
        drop(peer);
        sim.reads_until(&client, "the link to be lost", || client.faces_up() == 0);
        let made = Arc::new(AtomicBool::new(false));
        let session = EngineHold::downgrade(&client);
        client.takes.after_bring_up.set(Box::new({
            let made = Arc::clone(&made);
            move || {
                if let Some(client) = session.upgrade() {
                    writes_named(&client, id, NAMED[1]);
                    made.store(true, Ordering::SeqCst);
                }
            }
        }));
        let next = sim.tcp_stand_in(STAND_IN_AT, ROUTER_ZID, CatchAll::Held);
        sim.steps_with_time(&client, 10, "the replay to tell every key", || {
            next.seen(|seen| seen.keyexprs.len()) == NAMED.len()
        });
        sim.rest(&client);
        assert!(
            made.load(Ordering::SeqCst),
            "CONTROL: the writes were made before the replay (seed {seed:#x})"
        );
        writes_named(&client, id, NAMED[1]);
        sim.rest(&client);
        let named = names_of(&next);
        let whole = amid_a_replay(id, NAMED[1], false);
        assert!(
            named.len() == 2 && (named[0] == whole || named[0] == (id, None)),
            "read before the replay, whole or by what the peer held: {named:?} (seed {seed:#x})"
        );
        assert_eq!(
            named[1],
            (id, None),
            "by its id after the replay (seed {seed:#x})"
        );
        #[cfg(feature = "query")]
        assert_eq!(
            requests_of(&next),
            [get_after_a_put(&named[0], id), (id, None)],
            "a get before the replay and one after it (seed {seed:#x})"
        );
        for hold in holds {
            hold.release(&*client);
        }
    });
}

/// While a paced replay is under way a put and a get, made on the key the replay has reached and on
/// the one it has not, name their key so that the peer reads them ([`amid_a_replay`]) and wait
/// for no turn of the replay, which the world's clock, moved by this thread only, would never
/// bring; once the replay ended they name it by the declaration. CONTROL: the peer was told the
/// first key alone when they were made. Turned red by a naming that asks whether the link is up and
/// not whether its replay ended (`Replays::told_every_link`, `Replays::names_on`), or by a write
/// that waits for the declaration it names.
#[test]
fn a_write_amid_a_paced_replay_names_its_key_so_the_peer_reads_it() {
    if !ReplayPacing::REACHABLE {
        return;
    }
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (peer, client, holds) = opened_naming(&sim);
        let [first, second] = [0, 1].map(|at: usize| crate::tests::held_mapping(&holds[at]));
        drop(peer);
        sim.reads_until(&client, "the link to be lost", || client.faces_up() == 0);
        client
            .set_replay_pacing(ReplayPacing::new(1, 200))
            .expect("CONTROL: the build reaches a pace");
        let next = sim.tcp_stand_in(STAND_IN_AT, ROUTER_ZID, CatchAll::Held);
        sim.steps_with_time(&client, 10, "the replay's first turn", || {
            next.seen(|seen| !seen.keyexprs.is_empty())
        });
        assert_eq!(
            next.seen(|seen| seen.keyexprs.clone()),
            [u64::from(first)],
            "CONTROL: the replay told the first key alone (seed {seed:#x})"
        );
        writes_named(&client, first, NAMED[0]);
        writes_named(&client, second, NAMED[1]);
        let mut named = vec![
            amid_a_replay(first, NAMED[0], true),
            amid_a_replay(second, NAMED[1], false),
        ];
        sim.steps_with_time(&client, 10, "the replay's second turn", || {
            next.seen(|seen| seen.keyexprs.len()) == NAMED.len()
        });
        writes_named(&client, second, NAMED[1]);
        sim.rest(&client);
        named.push((second, None));
        assert_eq!(
            names_of(&next),
            named,
            "read until the replay ended, by its id after it (seed {seed:#x})"
        );
        #[cfg(feature = "query")]
        assert_eq!(
            requests_of(&next),
            named,
            "a get names its key as the put before it (seed {seed:#x})"
        );
        for hold in holds {
            hold.release(&*client);
        }
    });
}

/// What `peer` was sent as the key of each get, none of them by a declaration the peer had not
/// been told.
#[cfg(feature = "query")]
fn requests_of(peer: &StandIn) -> Vec<(ExprId, Option<String>)> {
    peer.seen(|seen| {
        assert_eq!(
            seen.undeclared_requests,
            [],
            "a get the peer cannot resolve"
        );
        seen.request_wire.clone()
    })
}

/// A get made alone while a paced replay is under way, on the key the replay has not reached yet,
/// is sent at once and names that key whole, which its peer reads, and once the replay told the
/// peer the declaration a get names the key by it: a key named whole waits for no turn of the
/// replay, in every build (`Replays::names_on`). CONTROLS: the peer was told the first key alone
/// when the get was made, and the world's idle waits spend its clock, so a get that waits for the
/// replay's turn ends and is seen to have waited. Turned red by a get that names a key by a
/// declaration its link's replay has not told, or that waits for that turn to name it so.
#[cfg(feature = "query")]
#[test]
fn a_get_amid_a_paced_replay_names_a_key_not_told_yet_whole_at_once() {
    if !ReplayPacing::REACHABLE {
        return;
    }
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (peer, client, holds) = opened_naming(&sim);
        let [first, second] = [0, 1].map(|at: usize| crate::tests::held_mapping(&holds[at]));
        drop(peer);
        sim.reads_until(&client, "the link to be lost", || client.faces_up() == 0);
        client
            .set_replay_pacing(ReplayPacing::new(1, 200))
            .expect("CONTROL: the build reaches a pace");
        let next = sim.tcp_stand_in(STAND_IN_AT, ROUTER_ZID, CatchAll::Held);
        sim.steps_with_time(&client, 10, "the replay's first turn", || {
            next.seen(|seen| !seen.keyexprs.is_empty())
        });
        assert_eq!(
            next.seen(|seen| seen.keyexprs.clone()),
            [u64::from(first)],
            "CONTROL: the replay told the first key alone (seed {seed:#x})"
        );
        sim.spend_idle_waits();
        let asked_at = sim.clock().now_us();
        gets_named(&client, second, NAMED[1]);
        assert_eq!(
            sim.clock().now_us(),
            asked_at,
            "the get waited for the replay's turn (seed {seed:#x})"
        );
        sim.rest(&client);
        assert_eq!(
            requests_of(&next),
            [(0, Some(NAMED[1].to_owned()))],
            "a get before the replay told its key names it whole (seed {seed:#x})"
        );
        sim.steps_with_time(&client, 10, "the replay's second turn", || {
            next.seen(|seen| seen.keyexprs.len()) == NAMED.len()
        });
        gets_named(&client, second, NAMED[1]);
        sim.rest(&client);
        assert_eq!(
            requests_of(&next),
            [(0, Some(NAMED[1].to_owned())), (second, None)],
            "whole before the replay told its key, by its id after (seed {seed:#x})"
        );
        for hold in holds {
            hold.release(&*client);
        }
    });
}
