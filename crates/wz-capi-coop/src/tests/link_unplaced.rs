// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What the log says, at either end, of a link that arrives at a listener with no face free for it:
//! the listener names the peer and the bound it holds, at the first such link and at each doubling,
//! and the node that dialled tells each of its tries by its endpoint and by how the handshake ended.

use wz_session_core::policy::LinkRefusal;

use super::listen::{closed_by_peer, host, raw_dial, refusing, world_client, world_listener_under};
use super::sim::{each_seed, HandedSession, Sim, SESSION_HOST};
use super::{client_config, config_zid, warnings};
use crate::{CoopConfig, OpenPersistence, OpenRetry};

/// A listener of the world that holds one face at most and refuses a link past it as `value` says,
/// that face held by the client handed back, and the endpoint it listens on; nothing of either is
/// told from here on.
fn full_listener(sim: &Sim, value: LinkRefusal) -> (HandedSession, HandedSession, String) {
    warnings::keep();
    let (full, endpoint) = world_listener_under(
        sim,
        SESSION_HOST,
        |config| config.max_faces = 1,
        |config| refusing(config, value),
    );
    let full = sim.hand(full);
    let held = world_client(sim, &endpoint, 3, 0xc1);
    sim.turns_until("the one face to be up", || full.faces_up() == 1);
    drop((warnings::take(), warnings::take_of_links()));
    (full, held, endpoint)
}

/// The lines of the links the session took no face for since the last look.
fn told_of_unplaced() -> Vec<String> {
    let mut told = warnings::take();
    told.retain(|line| line.contains("the session does not take it"));
    told
}

/// Each link past the one face a listener may hold is closed, and told by its peer's locator and by
/// `max_faces` at the first, the second and the fourth, whichever way the peer is refused; once the
/// face is free a link is taken and nothing is told. Turned red by a refusal told of nowhere or at
/// every link (`Session::refuse_unplaced`), or one that names no peer (`tell_unplaced`).
#[test]
fn a_link_past_max_faces_is_told_at_each_doubling_with_its_peer() {
    each_seed(|seed| {
        for value in [LinkRefusal::Fin, LinkRefusal::CloseWithReason] {
            let sim = Sim::new(seed);
            let (full, held, endpoint) = full_listener(&sim, value);
            for refusals in 1..=5 {
                let over = raw_dial(&endpoint, 4);
                sim.turns_until("the listener, full, to close the link", || {
                    closed_by_peer(&over)
                });
                let told = told_of_unplaced();
                if ![1, 2, 4].contains(&refusals) {
                    assert_eq!(told, [""; 0], "{value:?}, link {refusals}");
                    continue;
                }
                let [line] = told.as_slice() else {
                    panic!("{value:?}, link {refusals}: {told:?}");
                };
                assert!(
                    line.starts_with(&format!("link from tcp/{}:", host(4))),
                    "{value:?}: {line}"
                );
                assert!(
                    line.ends_with(&format!(
                        ": the session does not take it: none of its max_faces 1 is free; \
                         {refusals} so far"
                    )),
                    "{value:?}: {line}"
                );
            }
            drop(held);
            sim.turns_until("the face to be free", || full.faces_up() == 0);
            let _taken = world_client(&sim, &endpoint, 5, 0xc2);
            sim.turns_until("the next link to be up", || full.faces_up() == 1);
            assert_eq!(told_of_unplaced(), [""; 0], "{value:?}: a link it took");
        }
    });
}

/// A node that dials a full listener, and again while its open's retry lasts, tells each try by its
/// endpoint and by how the handshake ended: closed by the peer where the listener says why, and its
/// link lost where it ends the link alone; the last, which the open's end may cut, by that. The CONTROL is the listener's own line of the first.
/// Turned red by a try told of nowhere (`FaceUp::keep`), or by one word for every end of a handshake
/// (`Refusal::cause`).
#[test]
fn a_dial_a_full_listener_refuses_is_told_at_each_try_by_how_it_ended() {
    each_seed(|seed| {
        for (value, how) in [
            (LinkRefusal::Fin, "handshake_link_lost"),
            (LinkRefusal::CloseWithReason, "handshake_closed_by_peer"),
        ] {
            let sim = Sim::new(seed);
            let (_full, _held, endpoint) = full_listener(&sim, value);
            // The open waits between two tries with nothing of the world due.
            sim.spend_idle_waits();
            let config = client_config()
                .with(|config| CoopConfig {
                    zid: config_zid(0xc2),
                    persistence: OpenPersistence {
                        connect: OpenRetry::For { ms: 1_000 },
                        ..config.persistence
                    },
                    ..config
                })
                .dial(vec![endpoint]);
            let policy = crate::engine::resolve_policy(&config);
            let opened = sim.open_ip_keyed(host(4), config, policy, crate::OpenKeyIds::none());
            assert!(opened.is_err(), "{value:?}: no face came free");
            let mut told = warnings::take_of_links();
            told.retain(|line| line.starts_with("dial "));
            assert!(told.len() > 1, "{value:?}: each try is told: {told:?}");
            // The open's own end cuts the try under way then, which no word had ended.
            let (last, ended) = told.split_last().expect("told of a try");
            assert!(
                ended.iter().all(|line| *line == format!("dial 0: {how}")),
                "{value:?}: {told:?}"
            );
            assert!(
                [how, "handshake_unanswered"].contains(&last.trim_start_matches("dial 0: ")),
                "{value:?}: {told:?}"
            );
            assert!(
                told_of_unplaced()
                    .first()
                    .is_some_and(|line| line.ends_with("; 1 so far")),
                "{value:?}: CONTROL: the listener told of the first"
            );
        }
    });
}
