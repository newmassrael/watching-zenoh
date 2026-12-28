// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! Which of its peers a session asks a query of: the one known to cover the key, where the query
//! states no target, and every one of them where none is known to. A peer listens, handed to the
//! simulated world, its clients dial it and each declares one queryable that counts the queries it
//! is asked. Every test runs under each seed of its list.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use wz_capi_port::WireKey;
use wz_session_core::limit_binding::Quota;
use wz_session_core::locality::Locality;
use wz_session_core::query_mode::QueryTarget;
use wz_session_core::query_sink::AnswerParts;

use super::get::{ask, errors_after, remote_get, Leg};
use super::listen::{world_client, world_listening};
use super::sim::{each_seed, HandedSession, SetClock, Sim};
use super::south_interest::{dialled_by, CLIENT, ROUTER};
use crate::{CoopLinks, EngineHold, Session};

/// The key each query asks.
const ASKED: &str = "demo/t/*";

/// A key that covers [`ASKED`].
const COVERS: &str = "demo/t/**";

/// A key that meets [`ASKED`] and does not cover it.
const MEETS: &str = "demo/t/a";

/// How many replies `leg` was handed before its first error, and what each error said.
fn told(leg: &Mutex<Leg>) -> (usize, Vec<Vec<u8>>) {
    let seen = leg.lock().unwrap();
    let (before, said) = errors_after(&seen.replies);
    assert_eq!(
        seen.replies.len(),
        before + said.len(),
        "a reply after an error"
    );
    (before, said.into_iter().map(<[u8]>::to_vec).collect())
}

/// Declare on `session` a queryable on `key`, `complete` or not, which answers each query on
/// [`MEETS`]: how many queries it was asked.
fn responder<L: CoopLinks + 'static>(
    session: &EngineHold<Session<L, SetClock>>,
    key: &str,
    complete: bool,
) -> Arc<AtomicUsize> {
    let asked = Arc::new(AtomicUsize::new(0));
    let count = asked.clone();
    session
        .declare_entity_on_wire(
            key,
            WireKey::literal(),
            None,
            wz_capi_port::ListenerAsk::queryable(
                Locality::Any,
                complete,
                false,
                crate::tests::answering(session, move |_query, out| {
                    count.fetch_add(1, Ordering::SeqCst);
                    out.send(AnswerParts::keyed(MEETS, b"answer"))
                        .expect("a reply on a key under the query's");
                }),
            ),
        )
        .expect("the engine has queryables in this build");
    asked
}

/// A peer that listens with `N` clients, each on a face of its own in the order of `clients`.
fn listener_of<const N: usize>(
    sim: &Sim,
    tune: impl FnOnce(&mut crate::tests::Stated),
) -> (HandedSession, [HandedSession; N]) {
    let (listener, at) = world_listening(sim, |config| {
        config.max_faces = N;
        tune(config);
    });
    let clients = core::array::from_fn(|n| {
        let n = u8::try_from(n).expect("a few clients");
        let client = world_client(sim, &at, 3 + n, 0xc1 + n);
        sim.turns_until("the peer to hold the client's face", || {
            listener.faces_up() == usize::from(n) + 1
        });
        client
    });
    (listener, clients)
}

/// How many queries each of `asked` was asked.
fn counts<const N: usize>(asked: &[Arc<AtomicUsize>; N]) -> [usize; N] {
    core::array::from_fn(|n| asked[n].load(Ordering::SeqCst))
}

/// Of four peers, a query that states no target asks the first whose complete queryable covers its
/// key, and that one alone: a complete one that only meets the key is passed over, two that cover
/// it are one asked. Where none covers it every peer is asked, and so is every peer by a query
/// that states `All`, whichever covers it. Turned red by a choice made by the completeness alone
/// (`KeyRule::Meets` read as an intersection), by one made where the query names a target, or by a
/// query sent on to the other faces beside the peer chosen (`narrow_to_target` answering and not kept).
#[test]
fn a_query_with_no_target_asks_the_one_peer_that_covers_its_key() {
    type Case = (
        &'static str,
        Option<QueryTarget>,
        [(&'static str, bool); 4],
        [usize; 4],
    );
    let cases: [Case; 6] = [
        ("none complete", None, [(COVERS, false); 4], [1; 4]),
        (
            "one complete",
            None,
            [
                (COVERS, false),
                (COVERS, false),
                (COVERS, true),
                (COVERS, false),
            ],
            [0, 0, 1, 0],
        ),
        (
            "two complete",
            None,
            [
                (COVERS, false),
                (COVERS, true),
                (COVERS, false),
                (COVERS, true),
            ],
            [0, 1, 0, 0],
        ),
        (
            "a complete one that does not cover the key",
            None,
            [
                (MEETS, true),
                (COVERS, false),
                (COVERS, false),
                (COVERS, false),
            ],
            [1; 4],
        ),
        (
            "one that does not cover the key before one that does",
            None,
            [
                (MEETS, true),
                (COVERS, false),
                (COVERS, false),
                (COVERS, true),
            ],
            [0, 0, 0, 1],
        ),
        (
            "every one asked for",
            Some(QueryTarget::All),
            [(COVERS, true); 4],
            [1; 4],
        ),
    ];
    each_seed(|seed| {
        for (case, target, declared, expected) in &cases {
            let sim = Sim::new(seed);
            let (listener, clients) = listener_of::<4>(&sim, |_| {});
            let asked = core::array::from_fn(|n| {
                let (key, complete) = declared[n];
                responder(clients[n].holder(), key, complete)
            });
            sim.turns_to_rest();
            let mut opts = remote_get();
            opts.target = *target;
            let (issued, leg) = ask(&listener, ASKED, &opts, None);
            assert_eq!(issued, Ok(expected.iter().sum()), "{case}");
            sim.turns_until("the get to end", || leg.lock().unwrap().ended);
            assert_eq!(counts(&asked), *expected, "{case}");
            assert_eq!(
                leg.lock().unwrap().replies.len(),
                1,
                "{case}: the replies are of one key"
            );
        }
    });
}

/// The peer chosen for a query is the only one asked, though its link goes before it answers: the
/// get ends with that link, the clock standing still, and the peers that hold an answer are not
/// asked in its place, as upstream ends the query of a face that closes
/// (`zenoh/src/net/routing/dispatcher/queries.rs` @ `fn finalize_pending_queries(`). Its one reply
/// is the error that says the link was lost, which upstream leaves unsaid. The CONTROL is the same
/// query asked again, which the peer left answers whole. Turned red by a lost leg asked of another
/// face, or by a get that ends with it untold or told twice.
#[test]
fn a_query_whose_chosen_peer_goes_ends_with_it() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (listener, [chosen, other]) = listener_of::<2>(&sim, |_| {});
        let asked = [
            responder(chosen.holder(), COVERS, true),
            responder(other.holder(), COVERS, false),
        ];
        sim.turns_to_rest();
        let (issued, leg) = ask(&listener, ASKED, &remote_get(), None);
        assert_eq!(issued, Ok(1), "the chosen peer alone");
        wz_capi_port::SessionDrive::close(&**chosen.holder());
        sim.turns_until("the get to end with the link", || leg.lock().unwrap().ended);
        assert_eq!(
            told(&leg),
            (0, vec![b"Link lost".to_vec()]),
            "nobody answered"
        );
        assert_eq!(counts(&asked), [0, 0], "nobody was asked in its place");

        sim.turns_until("the face to go", || listener.faces_up() == 1);
        let (issued, leg) = ask(&listener, ASKED, &remote_get(), None);
        assert_eq!(issued, Ok(1), "CONTROL: the peer left");
        sim.turns_until("the get to end", || leg.lock().unwrap().ended);
        assert_eq!(told(&leg), (1, Vec::new()), "CONTROL: an answer, whole");
        assert_eq!(counts(&asked), [0, 1], "CONTROL");
    });
}

/// A get asked of two peers, one of which leaves with the query unanswered, ends once the other
/// answered it, the clock standing still, and hands out the reply its consolidation held, then once
/// that a link was lost: what the lost face owed goes with it, whichever of the loss and the answer
/// the session reads first. The CONTROL is both peers asked. Turned red by a loss that leaves the
/// lost face's Final owed, which keeps the reply the session holds until the get's deadline, or by
/// an error handed before the held reply, in its place, or again.
#[test]
fn a_get_hands_out_the_reply_it_holds_when_the_other_peer_it_asked_leaves() {
    use wz_session_core::query_mode::ConsolidationMode;
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (listener, [leaving, stays]) = listener_of::<2>(&sim, |_| {});
        let asked = [
            responder(leaving.holder(), COVERS, false),
            responder(stays.holder(), COVERS, false),
        ];
        sim.turns_to_rest();
        let opts = remote_get().with_consolidation(ConsolidationMode::Latest);
        let (issued, leg) = ask(&listener, ASKED, &opts, None);
        assert_eq!(issued, Ok(2), "CONTROL: both peers are asked");
        wz_capi_port::SessionDrive::close(&**leaving.holder());
        sim.turns_until("the get to end", || leg.lock().unwrap().ended);
        assert_eq!(counts(&asked), [0, 1], "seed {seed:#x}: one peer answered");
        assert_eq!(
            told(&leg),
            (1, vec![b"Link lost".to_vec()]),
            "seed {seed:#x}: its reply is handed out, then that the other's link was lost"
        );
    });
}

/// A peer whose rows miss a declaration of its own is not chosen by the ones they hold: what they
/// miss is unknown, so every peer is asked, and the reply of the others is not lost. The CONTROL
/// is the same peers under a quota that holds both declarations, where the one that covers the key
/// is asked alone. Turned red by a choice that reads a missed declaration as a match, as a write's
/// filter does (`RemoteQueryables::misses` not asked).
#[test]
fn a_peer_whose_declarations_were_missed_is_not_chosen() {
    // A build whose domain is one value states no lower quota.
    if wz_session_core::limits::SessionLimits::defaults()
        .select_max_remote_decls(Quota::at_most(1))
        .is_err()
    {
        return;
    }
    each_seed(|seed| {
        for (quota, covering, expected) in [
            (1, MEETS, [1, 1]),
            (1, COVERS, [1, 1]),
            (2, MEETS, [1, 1]),
            (2, COVERS, [1, 0]),
        ] {
            let sim = Sim::new(seed);
            let (listener, [first, second]) = listener_of::<2>(&sim, |config| {
                config
                    .limits
                    .select_max_remote_decls(Quota::at_most(quota))
                    .expect("the quota the test began by asking for");
            });
            let asked = [
                responder(first.holder(), covering, true),
                responder(second.holder(), COVERS, false),
            ];
            sim.turns_to_rest();
            let _missed = responder(first.holder(), "demo/other", false);
            sim.turns_to_rest();
            let (issued, leg) = ask(&listener, ASKED, &remote_get(), None);
            let case = format!("quota {quota}, {covering}");
            assert_eq!(issued, Ok(expected.iter().sum()), "{case}");
            sim.turns_until("the get to end", || leg.lock().unwrap().ended);
            assert_eq!(counts(&asked), expected, "{case}");
        }
    });
}

/// A query that asks the complete queryables alone goes to the peers that declared one whose key
/// includes its own and to no other; where none did it is asked of nobody and is over at once. A
/// peer whose declarations were missed is asked too, as what it lacks is unknown. The CONTROL is
/// the same peers under a query that asks every one. Turned red by a query sent whichever its target
/// (`narrow_to_target` not asked), by a choice of the first one alone, by one that reads a
/// peer's held rows for all it declared (`RemoteQueryables::misses` read as no answer), or by a
/// Request that leaves its target out.
#[test]
fn a_query_of_the_complete_ones_asks_every_peer_that_may_hold_one() {
    let lowers = wz_session_core::limits::SessionLimits::defaults()
        .select_max_remote_decls(Quota::at_most(1))
        .is_ok();
    const FOUR: [(&str, bool); 4] = [
        (COVERS, true),
        (COVERS, false),
        (MEETS, true),
        (COVERS, true),
    ];
    each_seed(|seed| {
        for (target, declared, misses, legs, expected) in [
            (QueryTarget::All, FOUR, false, 4, [1, 1, 1, 1]),
            (QueryTarget::AllComplete, FOUR, false, 2, [1, 0, 0, 1]),
            (
                QueryTarget::AllComplete,
                [(COVERS, false); 4],
                false,
                0,
                [0; 4],
            ),
            // The second peer is asked, and its session passes over its incomplete queryable, as the
            // Request says its target.
            (QueryTarget::AllComplete, FOUR, true, 3, [1, 0, 0, 1]),
        ] {
            if misses && !lowers {
                // A build whose domain is one value states no lower quota.
                continue;
            }
            let case = format!("{target:?} of {declared:?}, misses {misses}");
            let sim = Sim::new(seed);
            let (listener, clients) = listener_of::<4>(&sim, |config| {
                if misses {
                    config
                        .limits
                        .select_max_remote_decls(Quota::at_most(1))
                        .expect("the quota the test began by asking for");
                }
            });
            let asked = core::array::from_fn(|n| {
                let (key, complete) = declared[n];
                responder(clients[n].holder(), key, complete)
            });
            sim.turns_to_rest();
            if misses {
                let _missed = responder(clients[1].holder(), "demo/other", true);
                sim.turns_to_rest();
            }
            let mut opts = remote_get();
            opts.target = Some(target);
            let (issued, leg) = ask(&listener, ASKED, &opts, None);
            assert_eq!(issued, Ok(legs), "{case}");
            assert_eq!(leg.lock().unwrap().ended, legs == 0, "{case}: in the call");
            sim.turns_until("the get to end", || leg.lock().unwrap().ended);
            assert_eq!(counts(&asked), expected, "{case}");
        }
    });
}

/// A router tells a session the queryables behind it only where it is asked, so one that told none
/// is asked a query of the complete ones all the same. The CONTROL is a client, which tells each as
/// it makes it: one that told none is asked nothing. Turned red by a peer read as one that told
/// all it declares whatever its role (`told_whole`).
#[test]
fn a_query_of_the_complete_ones_asks_a_router_that_told_of_none() {
    each_seed(|seed| {
        for (node, legs) in [(ROUTER, 1), (CLIENT, 0)] {
            let sim = Sim::new(seed);
            let (listener, _nodes) = dialled_by(&sim, &[node]);
            let mut opts = remote_get();
            opts.target = Some(QueryTarget::AllComplete);
            let (issued, _leg) = ask(&listener, ASKED, &opts, None);
            assert_eq!(issued, Ok(legs), "{:?}", node.2);
        }
    });
}

/// A query that states no target reads what its peers declared only where the session has another
/// to ask: over one link it makes no choice, whether its peer covers the key or not, and over two it
/// makes one. A query that states a target reads it over one link too. Turned red by a choice made
/// over one link, which costs each query of such a session the reading of its peer's rows.
#[test]
fn a_query_over_one_link_makes_no_choice() {
    each_seed(|seed| {
        for (covering, target, links, choices) in [
            (COVERS, None, 1, 0),
            (MEETS, None, 1, 0),
            (COVERS, Some(QueryTarget::AllComplete), 1, 1),
            (COVERS, None, 2, 1),
        ] {
            let sim = Sim::new(seed);
            let (listener, clients): (_, Vec<_>) = if links == 1 {
                let (listener, one) = listener_of::<1>(&sim, |_| {});
                (listener, one.into())
            } else {
                let (listener, two) = listener_of::<2>(&sim, |_| {});
                (listener, two.into())
            };
            let _asked = responder(clients[0].holder(), covering, true);
            sim.turns_to_rest();
            let mut opts = remote_get();
            opts.target = target;
            let made = || listener.takes.get_choices.load(Ordering::Relaxed);
            let before = made();
            let (issued, _leg) = ask(&listener, ASKED, &opts, None);
            assert_eq!(issued, Ok(1), "{covering}, {target:?}, links {links}");
            assert_eq!(
                made() - before,
                choices,
                "{covering}, {target:?}, links {links}"
            );
        }
    });
}

/// A group beside a link is asked nothing where the link's peer covers the key: the query is one
/// peer's. Where that peer only meets the key, the link and the group are both asked. Turned red by
/// a choice made among the links alone while the group is asked beside it (`asks_groups` set
/// whatever `narrow_to_target` answers), or by one a single link never makes (`another` read
/// without the group beside it).
#[cfg(all(
    feature = "group",
    feature = "multicast-beside-unicast",
    feature = "push"
))]
#[test]
fn a_group_is_not_asked_beside_the_peer_that_covers_the_key() {
    use super::listen::{arrived, host};
    use super::sim::SESSION_HOST;
    use super::world_group::open_member;
    use wz_capi_port::PeerLists;

    each_seed(|seed| {
        for (complete, expected) in [(true, [1, 0]), (false, [1, 1])] {
            let sim = Sim::new(seed);
            let listener = open_member(&sim, SESSION_HOST, 0xa1, |config| {
                config.set_listen(vec![format!("tcp/{SESSION_HOST}:0")]);
                config.max_faces = 1;
            });
            let at = crate::tests::listened(&listener)
                .pop()
                .expect("one port is bound");
            let client = arrived(&sim, &listener, 1, || world_client(&sim, &at, 3, 0xc1));
            let member = open_member(&sim, host(4), 0xb2, |_| {});
            let _handed = (sim.beside(&member), sim.beside(&listener));
            let asked = [
                responder(client.holder(), COVERS, complete),
                responder(&member, COVERS, false),
            ];
            sim.turns_with_time(10, "the members to list each other", || {
                listener.group_member_zids() == [vec![0xb2; 4]]
                    && member.group_member_zids() == [vec![0xa1; 4]]
            });
            sim.turns_to_rest();
            let (issued, leg) = ask(&listener, ASKED, &remote_get(), None);
            assert_eq!(issued, Ok(expected.iter().sum()), "complete {complete}");
            sim.turns_with_time(10, "the get to end", || leg.lock().unwrap().ended);
            assert_eq!(counts(&asked), expected, "complete {complete}");
        }
    });
}

/// A query is asked of no peer known to answer nothing on its key (`get-asks-answerers`), whatever
/// target it states, and one that nobody can answer is over as it is asked. Built without the
/// feature every peer is asked and each owes its Final. Turned red by a query that waits for the
/// Final of a peer that declared no queryable, or one its key does not meet
/// (`leave_out_the_silent`).
#[test]
fn a_query_is_asked_of_no_peer_known_to_answer_nothing() {
    const ASKS_ALL: bool = cfg!(not(feature = "get-asks-answerers"));
    each_seed(|seed| {
        for target in [None, Some(QueryTarget::All)] {
            let sim = Sim::new(seed);
            let (listener, clients) = listener_of::<3>(&sim, |_| {});
            let meets = responder(clients[0].holder(), MEETS, false);
            let elsewhere = responder(clients[1].holder(), "demo/elsewhere/**", true);
            sim.turns_to_rest();
            let mut opts = remote_get();
            opts.target = target;
            let (issued, leg) = ask(&listener, ASKED, &opts, None);
            assert_eq!(issued, Ok(if ASKS_ALL { 3 } else { 1 }), "{target:?}");
            sim.turns_until("the get to end", || leg.lock().unwrap().ended);
            assert_eq!(leg.lock().unwrap().replies.len(), 1, "{target:?}");
            assert_eq!(counts(&[meets, elsewhere]), [1, 0], "{target:?}");

            let (issued, leg) = ask(&listener, "demo/nowhere", &opts, None);
            assert_eq!(issued, Ok(if ASKS_ALL { 3 } else { 0 }), "{target:?}");
            assert_eq!(
                leg.lock().unwrap().ended,
                !ASKS_ALL,
                "{target:?}: a get nobody can answer is over before it returns"
            );
        }
    });
}
