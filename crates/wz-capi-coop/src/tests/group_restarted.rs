// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A node of a group ends without a word and starts again under its id at another port, with another
//! token, and a session reads its first words by a step that finds the lease of its address of
//! before over: the end and the new start are two things, each told.

use std::sync::{Arc, Mutex};

use wz_capi_port::{ListenerAsk, LivelinessSink, SessionDrive, WireKey};
use wz_session_core::declare::liveliness_sample::{
    LivelinessSample,
    LivelinessSampleKind::{self, Delete, Put},
};
use wz_session_core::frame_encode::encode_frame_with_declare;
use wz_session_core::interest_build::interest_body;
use wz_session_core::network_message::NetworkMessage;
use wz_session_core_test_support as fx;

use super::group_stack::{member_config, Network, Turns, GROUP};
use super::group_wire::{hand_in_from, params, walk_datagram};

const OLD: &str = "demo/alive/old";
const NEW: &str = "demo/alive/new";
const OLD_AT: &str = "udp/198.51.100.7:40001";
const NEW_AT: &str = "udp/198.51.100.7:40002";
const LEASE_MS: u64 = 1_000;
const NODE: u8 = 11;

type Told = Arc<Mutex<Vec<(LivelinessSampleKind, String)>>>;

/// How the JOIN and the token of the node's new life come to the session.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Comes {
    InOneDatagram,
    InTwo,
    /// The second once the session read the first.
    InTwoReads,
}

/// The JOIN of the node, whose next number is `next`.
fn join(next: u64) -> Vec<u8> {
    let mut stated = params(NODE);
    stated.lease_ms = LEASE_MS;
    let mask = wz_session_core::sn::mask_from_res(stated.seq_num_res);
    let conduits = wz_session_core::sn::MulticastTxConduits::new(mask);
    let mut join = wz_session_core::multicast_join::encode_join(&stated, &conduits);
    // The header of the extension that carries the patch level, and the level.
    let level = [0x27, wz_session_core::extpatch::CURRENT_PATCH];
    let patch = if join.ends_with(&level) {
        level.len()
    } else {
        0
    };
    let at = join.len() - patch - 2;
    assert_eq!(join[at..at + 2], [0, 0], "CONTROL: the numbers' place");
    join[at..at + 2].fill(u8::try_from(next).expect("a number of one byte"));
    join
}

fn token(sn: u64, key: &str, asked: Option<u64>) -> Vec<u8> {
    let token = fx::decl_token(1, 0, Some(key));
    let said = match asked {
        Some(id) => fx::declare_envelope_decl_token_with_interest(token, id),
        None => fx::declare_envelope_decl_token(token),
    };
    encode_frame_with_declare(sn, fx::stamped(said), true)
}

/// What the session was told of from the end of the old life on, its new life read `past_ms` after
/// the old one was heard last, the session stepped `steps` times each millisecond.
fn runs(comes: Comes, past_ms: u64, steps: usize) -> Vec<(LivelinessSampleKind, String)> {
    let turns = Turns::new(1);
    let network = Arc::new(Network::default());
    let mut config = member_config(1, GROUP);
    config.groups[0].profile.lease_ms = LEASE_MS;
    config.groups[0].profile.join_interval_ms = 250;
    let session = turns.open(&network, 1, config).expect("the member joins");
    let told: Told = Arc::default();
    let into = Arc::clone(&told);
    let sink = LivelinessSink::shared(move |sample: LivelinessSample<'_>| {
        into.lock()
            .unwrap()
            .push((sample.kind, sample.keyexpr.to_owned()));
    });
    session
        .declare_entity_on_wire(
            "demo/alive/**",
            WireKey::literal(),
            None,
            ListenerAsk::liveliness_subscriber(true, sink),
        )
        .expect("the engine has liveliness");
    turns.for_ms(1_500);
    hand_in_from(&network, 1, OLD_AT, &join(0));
    turns.turn_of(3, 1);
    hand_in_from(&network, 1, OLD_AT, &token(0, OLD, None));
    turns.turn_of(3, 0);
    assert_eq!(
        core::mem::take(&mut *told.lock().unwrap()),
        [(Put, OLD.to_owned())],
        "CONTROL: the old life's token"
    );
    // Up to three before the lease the session is stepped as time passes, and not from there.
    for _ in 0..LEASE_MS - 3 {
        turns.turn_of(steps, 1);
    }
    turns.turn_of(0, past_ms + 3 - LEASE_MS);
    let mut read = network.datagrams.lock().unwrap().len();
    let mut next = 1;
    match comes {
        Comes::InOneDatagram => {
            let mut both = join(0);
            both.extend(token(0, NEW, None));
            hand_in_from(&network, 1, NEW_AT, &both);
        }
        Comes::InTwo => {
            hand_in_from(&network, 1, NEW_AT, &join(0));
            hand_in_from(&network, 1, NEW_AT, &token(0, NEW, None));
        }
        Comes::InTwoReads => {
            hand_in_from(&network, 1, NEW_AT, &join(0));
            turns.turn_of(1, 0);
            hand_in_from(&network, 1, NEW_AT, &token(0, NEW, None));
        }
    }
    // The new life goes on: it answers what it is asked, and says a JOIN four times in its lease.
    for ms in 0..5_000u64 {
        turns.turn_of(steps, 1);
        let mut asked = Vec::new();
        {
            let said = network.datagrams.lock().unwrap();
            for (_, datagram) in &said[read..] {
                walk_datagram(datagram, |message| {
                    let Some(NetworkMessage::Interest(interest)) = message else {
                        return;
                    };
                    let body = interest_body(&interest.header_c_or_f).filter(|_| interest.c());
                    if let Some(body) = body {
                        asked.push((interest.interest_id, body.to()));
                    }
                });
            }
            read = said.len();
        }
        for (id, tokens) in asked {
            if tokens {
                hand_in_from(&network, 1, NEW_AT, &token(next, NEW, Some(id)));
                next += 1;
            }
            let ends = fx::declare_envelope_decl_final_with_interest(id);
            let ends = encode_frame_with_declare(next, fx::stamped(ends), true);
            hand_in_from(&network, 1, NEW_AT, &ends);
            next += 1;
        }
        if ms % 250 == 249 {
            hand_in_from(&network, 1, NEW_AT, &join(next));
        }
    }
    let heard = told.lock().unwrap().clone();
    SessionDrive::close(&*session);
    heard
}

/// The old life's token is told gone and the new one's there, each once, whichever of the JOIN, the
/// end of the old address's lease and the new token the session reads in one step, and in which
/// order: the clock its steps read is the test's, so each order is one run. Turned red by a token of
/// the address that ended held at the new one under its own id, which the new life gave to another
/// (`hand_over` of `wz_session_core::declare::remote`): the new one is then read as the old one said
/// again, and neither is told.
#[test]
fn a_node_that_starts_again_as_its_lease_ends_is_told_gone_and_there() {
    let mut wrong = Vec::new();
    for comes in [Comes::InOneDatagram, Comes::InTwo, Comes::InTwoReads] {
        for past_ms in LEASE_MS - 2..=LEASE_MS + 4 {
            for steps in [1, 3] {
                let told = runs(comes, past_ms, steps);
                let gone = told
                    .iter()
                    .filter(|(kind, on)| *kind == Delete && on == OLD);
                let there = told.iter().filter(|(kind, on)| *kind == Put && on == NEW);
                if (gone.count(), there.count(), told.len()) != (1, 1, 2) {
                    wrong.push(format!("{comes:?}, {past_ms} ms, {steps} steps: {told:?}"));
                }
            }
        }
    }
    assert!(wrong.is_empty(), "{}: {wrong:#?}", wrong.len());
}
