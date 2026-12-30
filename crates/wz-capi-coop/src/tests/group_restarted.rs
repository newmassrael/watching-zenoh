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
/// The lease of the scene whose steps are walked, and zenoh-pico's own.
const LEASE_MS: u64 = 1_000;
const PICO_LEASE_MS: u64 = 10_000;
const NODE: u8 = 11;

/// How often a member says a JOIN: past the lease, so what keeps the node in it is its KeepAlives,
/// and what waits for its next JOIN waits longer than the test allows.
const JOIN_MS: u64 = 2_500;
/// How long after the old life's lease ended, or the session read the new life where that is later,
/// the old one is told gone at the latest.
const GONE_MS: u64 = 200;
/// How long after the session read it the new token is told: a few steps.
const SOON_MS: u64 = 25;
/// How long past the lease's end the session may not have stepped as the new life is read.
const STEPLESS_MS: u64 = 4;

/// When each thing was told, in ms from the last word of the old life.
type Told = Vec<(u64, LivelinessSampleKind, String)>;

/// How the JOIN and the token of the node's new life come to the session: of one that says no token
/// the JOIN alone.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Comes {
    OneDatagram,
    TwoDatagrams,
    /// The second once the session read the first.
    TwoReads,
}

/// The JOIN of the node, of the lease `lease_ms`, whose next number is `next`.
fn join(lease_ms: u64, next: u64) -> Vec<u8> {
    let mut stated = params(NODE);
    stated.lease_ms = lease_ms;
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

fn token(sn: u64, (id, key): (u64, &str), asked: Option<u64>) -> Vec<u8> {
    let token = fx::decl_token(id, 0, Some(key));
    let said = match asked {
        Some(id) => fx::declare_envelope_decl_token_with_interest(token, id),
        None => fx::declare_envelope_decl_token(token),
    };
    encode_frame_with_declare(sn, fx::stamped(said), true)
}

/// What the session was told of from the end of the old life on, its new life read from `new_at`
/// `past_ms` after the old one was heard last, its token of the id `id` where it says one, the old
/// life's being of 1, both and the session of the lease `lease_ms`, the session stepped `steps` times
/// each millisecond.
fn runs(
    lease_ms: u64,
    new_at: &str,
    comes: Comes,
    past_ms: u64,
    id: Option<u64>,
    steps: usize,
) -> Told {
    let join = |next| join(lease_ms, next);
    let turns = Turns::new(1);
    let network = Arc::new(Network::default());
    let mut config = member_config(1, GROUP);
    config.groups[0].profile.lease_ms = lease_ms;
    config.groups[0].profile.join_interval_ms = JOIN_MS;
    let session = turns.open(&network, 1, config).expect("the member joins");
    let told: Arc<Mutex<Told>> = Arc::default();
    let now = Arc::new(Mutex::new(0));
    let (into, at) = (Arc::clone(&told), Arc::clone(&now));
    let sink = LivelinessSink::shared(move |sample: LivelinessSample<'_>| {
        let at = *at.lock().unwrap();
        into.lock()
            .unwrap()
            .push((at, sample.kind, sample.keyexpr.to_owned()));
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
    hand_in_from(&network, 1, OLD_AT, &token(0, (1, OLD), None));
    turns.turn_of(3, 0);
    assert_eq!(
        core::mem::take(&mut *told.lock().unwrap()),
        [(0, Put, OLD.to_owned())],
        "CONTROL: the old life's token"
    );
    // Up to three before it the session is stepped as time passes, and not from there, but of one
    // that comes long after the lease ended.
    let unread_ms = if past_ms > lease_ms + STEPLESS_MS {
        past_ms
    } else {
        past_ms.min(lease_ms) - 3
    };
    for _ in 0..unread_ms {
        turns.turn_of(steps, 1);
        *now.lock().unwrap() += 1;
    }
    turns.turn_of(0, past_ms - unread_ms);
    *now.lock().unwrap() = past_ms;
    let mut read = network.datagrams.lock().unwrap().len();
    let mut next = 1;
    let mut knows = false;
    let says = |next, asked| id.map(|id| token(next, (id, NEW), asked));
    let first = says(0, None).unwrap_or_default();
    match comes {
        Comes::OneDatagram => {
            let mut both = join(0);
            both.extend(first);
            hand_in_from(&network, 1, new_at, &both);
        }
        Comes::TwoDatagrams | Comes::TwoReads => {
            hand_in_from(&network, 1, new_at, &join(0));
            if comes == Comes::TwoReads {
                turns.turn_of(1, 0);
            }
            if !first.is_empty() {
                hand_in_from(&network, 1, new_at, &first);
            }
        }
    }
    if id.is_none() {
        next = 0;
    }
    // The new life goes on: it answers what it is asked, and keeps its lease.
    for ms in 0..2 * JOIN_MS + lease_ms {
        turns.turn_of(steps, 1);
        *now.lock().unwrap() += 1;
        let mut asked = Vec::new();
        {
            let said = network.datagrams.lock().unwrap();
            for (_, datagram) in &said[read..] {
                walk_datagram(datagram, |message| {
                    // It takes nothing of a member whose JOIN it did not hear.
                    knows |= message.is_none();
                    let Some(NetworkMessage::Interest(interest)) = message else {
                        return;
                    };
                    let body = interest_body(&interest.header_c_or_f).filter(|_| interest.c());
                    if let Some(body) = body.filter(|_| knows) {
                        asked.push((interest.interest_id, body.to()));
                    }
                });
            }
            read = said.len();
        }
        for (ask, tokens) in asked {
            if let Some(said) = says(next, Some(ask)).filter(|_| tokens) {
                hand_in_from(&network, 1, new_at, &said);
                next += 1;
            }
            let ends = fx::declare_envelope_decl_final_with_interest(ask);
            let ends = encode_frame_with_declare(next, fx::stamped(ends), true);
            hand_in_from(&network, 1, new_at, &ends);
            next += 1;
        }
        if ms % JOIN_MS == JOIN_MS - 1 {
            hand_in_from(&network, 1, new_at, &join(next));
        } else if ms % 250 == 249 {
            let alive = wz_session_core::wire_const::T_MID_KEEP_ALIVE;
            hand_in_from(&network, 1, new_at, &[alive]);
        }
    }
    let heard = told.lock().unwrap().clone();
    SessionDrive::close(&*session);
    heard
}

/// The old life's token is told gone and the new one's there, each once, whether the new life comes
/// at the old one's address or at another, long before its lease ends, after it, or as it does, says
/// a token or none, and whichever of the JOIN, that end and the new token the session reads in one
/// step, and in which order: the clock its steps read is the test's, so each order is one run. The
/// old one is told gone by the end of its lease and the ask made then, whose answer waits for no JOIN
/// of the node, and ahead of the new one of its id. Turned red by a token of the address that ended
/// held at the new one with no ask made for it (`MulticastDispatcher::note_handed_on`), by a life
/// begun again where the old one was asked of at a JOIN alone (`DirectSink::hear_anew`), or by the
/// old one's id said on another key read as the old one said again (`registry::name_token`).
#[test]
fn a_node_that_starts_again_as_its_lease_ends_is_told_gone_and_there() {
    let mut wrong = Vec::new();
    let mut judge = |lease_ms, new_at, comes, past_ms: u64, id: Option<u64>, steps| {
        let told = runs(lease_ms, new_at, comes, past_ms, id, steps);
        let of = |kind, key: &str| {
            let mut of = told.iter().filter(|(_, was, on)| *was == kind && on == key);
            let at = of.next().map(|(at, _, _)| *at);
            at.filter(|_| of.next().is_none())
        };
        let (gone, there) = (of(Delete, OLD), of(Put, NEW));
        let right = told.len() == 1 + usize::from(id.is_some())
            && gone.is_some_and(|at| at <= lease_ms + GONE_MS)
            && there.is_some() == id.is_some()
            && there.is_none_or(|at| at <= past_ms + SOON_MS)
            && (id != Some(1) || told[0].1 == Delete);
        if !right {
            wrong.push(format!(
                "{lease_ms}: {new_at}, {comes:?}, {past_ms} ms, id {id:?}, {steps} steps: {told:?}"
            ));
        }
    };
    /// How long a node is down, from its last word to the first of its next life.
    const DOWN_MS: [u64; 4] = [3, 300, 700, 2_000];
    let as_it_ends = LEASE_MS - 2..=LEASE_MS + STEPLESS_MS;
    let past: Vec<_> = as_it_ends.chain(DOWN_MS).collect();
    for new_at in [OLD_AT, NEW_AT] {
        for &past_ms in &past {
            for steps in [1, 3] {
                judge(LEASE_MS, new_at, Comes::TwoDatagrams, past_ms, None, steps);
                for comes in [Comes::OneDatagram, Comes::TwoDatagrams, Comes::TwoReads] {
                    for id in [1, 2] {
                        judge(LEASE_MS, new_at, comes, past_ms, Some(id), steps);
                    }
                }
            }
        }
        for past_ms in DOWN_MS {
            for id in [None, Some(1), Some(2)] {
                judge(PICO_LEASE_MS, new_at, Comes::TwoDatagrams, past_ms, id, 1);
            }
        }
    }
    assert!(wrong.is_empty(), "{}: {wrong:#?}", wrong.len());
}
