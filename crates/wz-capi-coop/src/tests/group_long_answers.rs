// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What a member of a group answers that is longer than one datagram, over stacks that drop what their
//! sessions have no room for, as a socket whose buffer is full does: a datagram a step, gone on with
//! from where it stopped, so what one that asks hears in the end is all that stands. An answer written at
//! once to such a stack loses it the same declarations each time it is asked for again.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex};

use wz_capi_port::{EntityRow, ListenerAsk, LivelinessSink, SessionDrive, WireKey};
use wz_codecs::declare::DeclareVariantIn;
use wz_session_core::caps::APP_LINK_QUEUE_BYTES;
use wz_session_core::declare::liveliness_sample::{LivelinessSample, LivelinessSampleKind};
use wz_session_core::limit_binding::Quota;
use wz_session_core::network_message::NetworkMessage;

use super::group_stack::{member_config, Network, Turns, WorldMember, GROUP};
use super::group_wire::walk_datagram;
use super::sim::each_seed;
use crate::EngineHold;

/// The longest a member that asks waits for all that stands, its asks that lost a part asked again among
/// it.
const SOON_MS: u64 = 15_000;
/// A batch of which two fill the link of a member's stack, and the least of a whole Ethernet frame.
const BATCHES: [u16; 2] = [1_040, 1_456];
/// What a member's link queues of what its stack gives it: little, as a build for a device does, or an
/// answer of a few datagrams waits there whole and its stack drops none.
const QUEUE: usize = 2_050;

/// The `nth` key of `member`'s tokens, a score of which fill a datagram.
fn key_of(member: u8, nth: usize) -> String {
    format!("demo/alive/{member}/{nth:03}/a-name-as-long-as-those-of-a-deployed-unit")
}

/// Join `member` to the group in batches of `batch` bytes.
fn open(turns: &Turns, network: &Arc<Network>, member: u8, batch: u16) -> EngineHold<WorldMember> {
    let mut config = member_config(member, GROUP);
    config.groups[0].profile.batch_size = batch;
    // A build that states no limit keeps its own (`queues_little`).
    let _ = (config.limits).select_app_link_queue_bytes(Quota::at_most(QUEUE));
    turns
        .open(network, member, config)
        .expect("the member joins")
}

/// Whether the members' links queue no more than [`QUEUE`]: by this build's own limit, or as stated.
fn queues_little() -> bool {
    APP_LINK_QUEUE_BYTES <= QUEUE
        || (member_config(1, GROUP).limits)
            .select_app_link_queue_bytes(Quota::at_most(QUEUE))
            .is_ok()
}

/// Declare a token on `key` of `session`.
fn says(session: &WorldMember, key: &str) -> EntityRow {
    session
        .declare_entity_on_wire(key, WireKey::literal(), None, ListenerAsk::token(()))
        .expect("the engine has liveliness")
        .id
}

/// The keys alive at `session` by what a liveliness subscriber of its with history is told.
fn watch(session: &WorldMember) -> Arc<Mutex<BTreeSet<String>>> {
    let alive: Arc<Mutex<BTreeSet<String>>> = Arc::default();
    let into = Arc::clone(&alive);
    let sink = LivelinessSink::shared(move |sample: LivelinessSample<'_>| {
        let mut alive = into.lock().unwrap();
        match sample.kind {
            LivelinessSampleKind::Put => alive.insert(sample.keyexpr.to_owned()),
            LivelinessSampleKind::Delete => alive.remove(sample.keyexpr),
        };
    });
    session
        .declare_entity_on_wire(
            "demo/alive/**",
            WireKey::literal(),
            None,
            ListenerAsk::liveliness_subscriber(true, sink),
        )
        .expect("the engine has liveliness");
    alive
}

/// Turn until `alive` holds the keys `stand`, each `SOON_MS` at most, and name what is missing and what
/// is too many where it does not.
fn hears_all(turns: &Turns, what: &str, alive: &Mutex<BTreeSet<String>>, stand: &BTreeSet<String>) {
    for _ in 0..SOON_MS / 100 {
        if *alive.lock().unwrap() == *stand {
            return;
        }
        turns.for_ms(100);
    }
    let alive = alive.lock().unwrap();
    let missing: Vec<_> = stand.difference(&alive).map(|key| &key[11..16]).collect();
    let many: Vec<_> = alive.difference(stand).map(|key| &key[11..16]).collect();
    assert!(
        missing.is_empty() && many.is_empty(),
        "{what}: {} of {} missing {missing:?}, {many:?} over",
        missing.len(),
        stand.len()
    );
}

/// How many tokens each datagram of `sent` that `member` sent declares, those with none aside.
fn tellings(sent: &[(u8, Vec<u8>)], member: u8) -> Vec<usize> {
    (sent.iter().filter(|(from, _)| *from == member))
        .map(|(_, datagram)| {
            let mut tells = 0;
            walk_datagram(datagram, |message| {
                tells += usize::from(matches!(
                    message,
                    Some(NetworkMessage::Declare(declare))
                        if matches!(&declare.body, DeclareVariantIn::CodecZenohDeclToken(_))
                ));
            });
            tells
        })
        .filter(|tells| *tells > 0)
        .collect()
}

/// A member that joins a group hears every token another holds, though its stack has room for no more
/// than one datagram or two: the answer goes a datagram a step, and the next answer after it. The CONTROL
/// is an answer of several datagrams. Turned red by an answer written at once (`GroupTx::in_turn`), of
/// which the stack drops the same end each time, or by one begun anew at each step
/// (`TableViewMut::members_told`). Run under each seed of `SEEDS`.
#[test]
fn a_long_answer_goes_a_datagram_a_step() {
    const TOKENS: usize = 90;
    each_seed(|seed| {
        for batch in BATCHES {
            let turns = Turns::new(seed);
            let network = Arc::new(Network::default());
            let first = open(&turns, &network, 1, batch);
            let stand: BTreeSet<String> = (0..TOKENS).map(|nth| key_of(1, nth)).collect();
            for key in &stand {
                says(&first, key);
            }
            turns.for_ms(1_000);
            let asker = open(&turns, &network, 2, batch);
            let alive = watch(&asker);
            let mut parts = 0;
            for _ in 0..200 {
                let since = network.datagrams.lock().unwrap().len();
                turns.turn();
                let told = tellings(&network.datagrams.lock().unwrap()[since..], 1).len();
                assert!(told <= 1, "{told} at once of {batch} bytes, seed {seed:#x}");
                parts += told;
            }
            assert!(parts > 2, "CONTROL: {parts} of {batch} bytes");
            let what = format!("batches of {batch}, seed {seed:#x}");
            hears_all(&turns, &what, &alive, &stand);
            SessionDrive::close(&*asker);
            SessionDrive::close(&*first);
        }
    });
}

/// Several members that answer one ask are each heard whole by a member whose stack has room for one of
/// their datagrams, whether the answer of each is of one or of several: each draws the steps it says them in
/// apart from the others (`multicast_dispatch::answer_slot`). So are they by a member that joins while
/// they answer. The CONTROLS are how many datagrams the first answer of the first is of. Turned red by
/// members that answer in step. Run under each seed of `SEEDS`.
#[test]
fn answers_of_several_members_are_heard_whole() {
    const MEMBERS: u8 = 4;
    let [short, long] = BATCHES;
    each_seed(|seed| {
        for (batch, tokens, whole, joins) in [
            (short, 12, true, false),
            (long, 18, true, false),
            (short, 30, false, false),
            (short, 30, false, true),
            (long, 30, false, true),
        ] {
            let turns = Turns::new(seed);
            let network = Arc::new(Network::default());
            let members: Vec<_> = (1..=MEMBERS)
                .map(|member| open(&turns, &network, member, batch))
                .collect();
            let mut stand = BTreeSet::new();
            for (member, session) in (1..).zip(&members) {
                for nth in 0..tokens {
                    let key = key_of(member, nth);
                    says(session, &key);
                    stand.insert(key);
                }
                turns.for_ms(200);
            }
            turns.for_ms(2_000);
            let what = format!("{tokens} tokens in batches of {batch}, seed {seed:#x}");
            let since = network.datagrams.lock().unwrap().len();
            let asker = open(&turns, &network, MEMBERS + 1, batch);
            let alive = watch(&asker);
            turns.for_ms(15);
            let newcomer = joins.then(|| {
                let newcomer = open(&turns, &network, MEMBERS + 2, batch);
                (watch(&newcomer), newcomer)
            });
            hears_all(&turns, &format!("the asker, {what}"), &alive, &stand);
            let first = tellings(&network.datagrams.lock().unwrap()[since..], 1);
            assert_eq!(first[0] == tokens, whole, "CONTROL: {first:?}, {what}");
            if let Some((beside, newcomer)) = newcomer {
                hears_all(&turns, &format!("the newcomer, {what}"), &beside, &stand);
                SessionDrive::close(&*newcomer);
            }
            for session in members.iter().chain([&asker]) {
                SessionDrive::close(&**session);
            }
        }
    });
}

/// What a member declares and takes back between two datagrams of its answer is told as it is done, and
/// what the answer says after it agrees: the asker holds in the end what stands, and no token taken back.
/// Turned red by an answer whose place counts rows that move (`AnswerProgress::stopped`), or by one that
/// tells what was taken back before it came to it. Run under each seed of `SEEDS`.
#[test]
fn what_changes_between_two_datagrams_of_an_answer_is_heard() {
    const TOKENS: usize = 80;
    each_seed(|seed| {
        for after in [10, 25, 40, 60] {
            let turns = Turns::new(seed);
            let network = Arc::new(Network::default());
            let first = open(&turns, &network, 1, BATCHES[0]);
            let mut stand = BTreeMap::new();
            for nth in 0..TOKENS {
                let key = key_of(1, nth);
                stand.insert(key.clone(), says(&first, &key));
            }
            turns.for_ms(1_000);
            let asker = open(&turns, &network, 2, BATCHES[0]);
            let alive = watch(&asker);
            turns.for_ms(after);
            for nth in [1, TOKENS / 2, TOKENS - 1] {
                let row = stand.remove(&key_of(1, nth)).expect("it stands");
                first.undeclare_entity(row);
            }
            for nth in 0..3 {
                let key = key_of(1, TOKENS + nth);
                stand.insert(key.clone(), says(&first, &key));
            }
            let what = format!("changed {after} ms after, seed {seed:#x}");
            hears_all(&turns, &what, &alive, &stand.into_keys().collect());
            SessionDrive::close(&*asker);
            SessionDrive::close(&*first);
        }
    });
}

/// A member whose process reads its stack only now and then hears a long answer whole: what it lost it
/// asks for again, and the answer to that meets its reads elsewhere. The CONTROL is that its stack dropped
/// some, where the reads lie further apart than the parts do. Turned red by an answer each of whose
/// datagrams lies as far from the ask as it lay the last time (`GroupNotes::answers_apart_ms`). Run under
/// each seed of `SEEDS`.
#[test]
fn a_member_that_reads_seldom_hears_a_long_answer_whole() {
    const TOKENS: usize = 60;
    each_seed(|seed| {
        for apart_ms in [20, 50, 100] {
            let turns = Turns::new(seed);
            let network = Arc::new(Network::default());
            // A stack that keeps two datagrams of a batch.
            network.keeps.store(true, Ordering::SeqCst);
            network.socket_bytes.store(2_080, Ordering::SeqCst);
            let first = open(&turns, &network, 1, BATCHES[0]);
            let stand: BTreeSet<String> = (0..TOKENS).map(|nth| key_of(1, nth)).collect();
            for key in &stand {
                says(&first, key);
            }
            turns.for_ms(1_000);
            let asker = open(&turns, &network, 2, BATCHES[0]);
            let alive = watch(&asker);
            let mut reads = 0;
            while *alive.lock().unwrap() != stand && reads * apart_ms < SOON_MS {
                turns.for_ms_without(1, apart_ms);
                turns.turn();
                reads += 1;
            }
            let heard = alive.lock().unwrap().len();
            let dropped = network.dropped.load(Ordering::SeqCst);
            let what = format!("read each {apart_ms} ms, {dropped} dropped, seed {seed:#x}");
            assert_eq!(heard, TOKENS, "{what}");
            assert!(
                apart_ms < 50 || dropped > 0 || !queues_little(),
                "CONTROL: {what}"
            );
            SessionDrive::close(&*asker);
            SessionDrive::close(&*first);
        }
    });
}
