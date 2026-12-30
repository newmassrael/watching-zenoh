// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The Pushes of one publisher on one link, known by their bytes and handed as a run
//! (`engine::repeats`): what is heard is what a read of each Push hands, whatever changes between
//! two of them. The changes are the ones a Push kept stands on:
//!
//! | what changes | the test |
//! |---|---|
//! | a subscriber on the key declared, or undeclared | `the_pushes_of_a_run_are_heard_as_each_read_apart` |
//! | the key the peer's id names | the same |
//! | the rows or the key of an id kept beside the last | `a_kept_name_is_not_read_past_what_it_stands_on` |
//! | a Push that says more than the last, or another key's between | the same as the first |
//! | the rows or the naming of an id of a list every node holds | `listed_ids_take_turns`, of the build's and of one given at the open |
//! | the time or the attachment a Push says, or that it says one | `the_pushes_of_a_frame_are_handed_each_with_the_parts_it_says` |
//! | its encoding | `a_publishers_changing_encodings_repeat_one_kept_push` |
//! | its source, or that it says one | `nodes_that_publish_on_one_key_repeat_one_kept_push` |
//! | whether it is a Put or a Del | `the_puts_and_deletions_of_a_key_repeat_one_kept_push` |
//! | a row gone while a run is on it | `a_subscriber_undeclared_during_a_run_is_called_no_more` |
//! | the session closed | `a_session_closed_hands_no_push_of_a_run` |
//! | a let-go owed to the run's callback | `a_let_go_deferred_during_a_run_runs_before_the_next_push` |
//! | a let-go owed as the run begins | `a_run_begun_while_a_let_go_is_owed_hands_each_push_in_a_delivery_of_its_own` |
//! | a machine the run's subscriber takes up | `a_machine_taken_up_during_a_run_is_walked_with_the_pushes_after_it` |
//! | an answer the link comes to owe, which no Push waits for | `a_run_goes_on_past_the_push_whose_callback_left_its_link_owing` |
//! | the link | `listen_host::a_new_links_pushes_are_read_by_its_own_declarations` |
//! | a second link of the peer's, standing or gone again | `multilink_join`'s tests of a face two links carry |
//! | the key gate | `SessionTables::set_key_gate`'s own, which tells every reader of the rows |
//!
//! Each test runs in the simulated world (`tests::sim`) under each seed of its list, the
//! engine's own IP links over the world's sockets.

#[cfg(feature = "advanced")]
use std::sync::atomic::AtomicPtr;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use wz_capi_port::{EntityRow, SessionDrive, SubscriberSink, WireKey};
use wz_session_core::locality::Locality;
use wz_session_core::sink::SampleRef;
#[cfg(any(feature = "shared-key-ids", feature = "static-key-ids"))]
use wz_session_core::wire_id::ExprId;

use super::sim::{each_seed, IpEngine, Sim};
use super::{CatchAll, Command, Said};
use crate::EngineHandle;

/// What the subscribers of a test heard, in order: the subscriber, the key and the payload.
type Heard = Arc<Mutex<Vec<(u8, String, Vec<u8>)>>>;

/// Declare subscriber `name` on `key`, which puts what it hears in `heard`.
fn hear(engine: &IpEngine, heard: &Heard, name: u8, key: &str) -> EntityRow {
    let into = heard.clone();
    engine
        .declare_entity_on_wire(
            key,
            WireKey::literal(),
            None,
            wz_capi_port::ListenerAsk::subscriber(
                Locality::Any,
                SubscriberSink::shared(move |sample: &SampleRef<'_>| {
                    into.lock().unwrap().push((
                        name,
                        sample.keyexpr.to_owned(),
                        sample.payload.to_vec(),
                    ));
                }),
            ),
        )
        .expect("the session declares the subscriber")
        .id
}

/// The Pushes handed as repeats.
fn repeats(engine: &IpEngine) -> usize {
    engine.takes.repeats.load(Ordering::SeqCst)
}

/// Have `engine` read what its peer named before the peer Pushes: a Declare read in one take of the
/// link with the Pushes behind it keeps the session held for them, and none is handed as a repeat with
/// the session held (`DirectSink::reads_repeats`).
fn rests_behind_its_names(sim: &Sim, engine: &IpEngine) {
    sim.rest(engine);
}

/// Everything heard of one course of Pushes and changes between them, and how many of its Pushes
/// were handed as repeats, with a read that keeps Pushes or one that keeps none.
fn heard_of_a_course(seed: u64, keeps: bool) -> (Vec<(u8, String, Vec<u8>)>, usize) {
    let sim = Sim::new(seed);
    let router = sim.stand_in(CatchAll::None);
    let engine = sim.open_ip(sim.config());
    engine.takes.repeats_off.store(!keeps, Ordering::SeqCst);
    let heard = Heard::default();
    let mut all = 0;
    let mut send = |command: Command, more: usize| {
        router.send(command);
        all += more;
        sim.reads_until(&engine, "the samples", || {
            heard.lock().unwrap().len() >= all
        });
        assert_eq!(heard.lock().unwrap().len(), all, "each heard once");
    };
    let first = hear(&engine, &heard, b'a', "demo/**");
    // Payloads of every length on one key, one a frame and many in one.
    send(Command::Push("demo/x", b"one"), 1);
    send(Command::Push("demo/x", b"three"), 1);
    send(Command::Push("demo/x", &[9; 300]), 1);
    send(Command::PushBatch("demo/x", 20), 20);
    // Another subscriber on the key comes and goes.
    let second = hear(&engine, &heard, b'b', "demo/x");
    send(Command::Push("demo/x", b"two"), 2);
    send(Command::PushBatch("demo/x", 5), 10);
    let _ = engine.undeclare_entity(second);
    send(Command::Push("demo/x", b"alone"), 1);
    send(Command::PushBatch("demo/x", 5), 5);
    // Another key's Pushes between them, and a Push with a time of its own.
    for _ in 0..3 {
        send(Command::Push("demo/y", b"y"), 1);
        send(Command::Push("demo/x", b"x"), 1);
    }
    send(Command::PushStamped("demo/x", b"stamped"), 1);
    send(Command::Push("demo/x", b"plain"), 1);
    // Pushes that say an attachment, and deletions, among them.
    for attached in [&b"att"[..], b""] {
        send(
            Command::PushAttached("demo/x", Some(b"with"), Some(attached)),
            1,
        );
        send(Command::PushAttached("demo/x", None, None), 1);
        send(Command::PushAttached("demo/x", None, Some(attached)), 1);
        send(Command::Push("demo/x", b"plain"), 1);
    }
    // The peer's id names one key, none, and then another.
    send(
        Command::DeclarePushKeepAlivePush(7, "demo/l", b"1", b"2"),
        2,
    );
    send(Command::PushAliasThenUndeclare(7, b"3"), 1);
    send(
        Command::DeclarePushKeepAlivePush(7, "demo/m", b"4", b"5"),
        2,
    );
    // The subscriber the Pushes reach goes, and they reach another, whose own Push tells that
    // those before it were read.
    let _ = engine.undeclare_entity(first);
    hear(&engine, &heard, b'c', "demo/end");
    send(Command::Push("demo/x", b"none"), 0);
    send(Command::PushBatch("demo/x", 3), 0);
    send(Command::Push("demo/end", b"end"), 1);
    send(Command::Push("demo/end", b"end"), 1);
    let heard = heard.lock().unwrap().clone();
    (heard, repeats(&engine))
}

/// What the subscribers hear of a course of Pushes is the same whether a link's read knows the
/// Pushes that repeat one it kept by their bytes or reads each: their keys, their payloads and
/// their order, as subscribers come and go, as the peer's id names another key, and as Pushes on
/// other keys and with times of their own come between. The CONTROL is that the read that keeps
/// Pushes handed repeats and the other none. Turned red by a Push kept past a row written or
/// withdrawn (`Session::rows_moves`), past a record that is no Push (`PushRepeats::forget`), or known
/// by fewer bytes than those up to its Put's header.
#[test]
fn the_pushes_of_a_run_are_heard_as_each_read_apart() {
    each_seed(|seed| {
        let (each, none) = heard_of_a_course(seed, false);
        assert_eq!(
            none, 0,
            "CONTROL: a read that keeps no Push hands no repeat"
        );
        let (runs, some) = heard_of_a_course(seed, true);
        assert_eq!(runs, each);
        assert!(some >= 30, "CONTROL: {some} repeats of the Pushes sent");
        let ends: Vec<_> = each.iter().filter(|(name, ..)| *name == b'c').collect();
        assert_eq!(
            ends.len(),
            2,
            "CONTROL: the last subscriber hears its own two"
        );
    });
}

/// A Push stamped by its sender is known by the bytes before its time as one that says none is:
/// each after the first is handed as a repeat with its own time and payload, as a read of it hands
/// them, and one that says no time between them is a repeat too, handed with none. Turned red by a
/// read that keeps no Push with a time, or that hands the time of the one it kept.
#[test]
fn each_stamped_push_after_the_first_is_handed_as_a_repeat_with_its_time() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = sim.stand_in(CatchAll::None);
        let engine = sim.open_ip(sim.config());
        type Times = Vec<(Option<u64>, Vec<u8>)>;
        let heard = Arc::new(Mutex::new(Times::new()));
        let into = heard.clone();
        engine
            .declare_entity_on_wire(
                "demo/**",
                WireKey::literal(),
                None,
                wz_capi_port::ListenerAsk::subscriber(
                    Locality::Any,
                    SubscriberSink::shared(move |sample: &SampleRef<'_>| {
                        let time = sample.timestamp.map(|(time, _)| time);
                        into.lock().unwrap().push((time, sample.payload.to_vec()));
                    }),
                ),
            )
            .expect("the session declares the subscriber");
        let time = Some(super::router_stamp(0).time);
        let course: [(Command, Option<u64>, &[u8]); 7] = [
            (Command::PushStamped("demo/x", b"one"), time, b"one"),
            (Command::PushStamped("demo/x", b"two"), time, b"two"),
            (Command::Push("demo/x", b"bare"), None, b"bare"),
            (Command::Push("demo/x", b"more"), None, b"more"),
            (Command::PushStamped("demo/x", b"three"), time, b"three"),
            (Command::Push("demo/x", b"again"), None, b"again"),
            (Command::PushStamped("demo/x", b"four"), time, b"four"),
        ];
        let mut told = Times::new();
        for (handed, (command, time, payload)) in course.into_iter().enumerate() {
            router.send(command);
            told.push((time, payload.to_vec()));
            sim.reads_until(&engine, "the sample", || {
                heard.lock().unwrap().len() >= told.len()
            });
            assert_eq!(*heard.lock().unwrap(), told);
            assert_eq!(repeats(&engine), handed, "{payload:?}");
        }
    });
}

/// A Push with an attachment and a deletion, with an attachment or none, are handed as repeats once
/// any Push of their key was kept, each with its own attachment and as what it is: a put or a deletion. Red
/// on either read whole each time, on an attachment or a payload of the Push kept handed again, and
/// on a deletion handed as a put.
#[test]
fn each_attached_push_and_deletion_after_the_first_is_handed_as_a_repeat() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = sim.stand_in(CatchAll::None);
        let engine = sim.open_ip(sim.config());
        type Said = Vec<(Option<Vec<u8>>, Option<Vec<u8>>)>;
        let heard = Arc::new(Mutex::new(Said::new()));
        let into = heard.clone();
        engine
            .declare_entity_on_wire(
                "demo/**",
                WireKey::literal(),
                None,
                wz_capi_port::ListenerAsk::subscriber(
                    Locality::Any,
                    SubscriberSink::shared(move |sample: &SampleRef<'_>| {
                        assert_eq!(sample.keyexpr, "demo/x");
                        let deleted = sample.kind == wz_session_core::sample_kind::SampleKind::Del;
                        assert!(!deleted || sample.payload.is_empty());
                        into.lock().unwrap().push((
                            (!deleted).then(|| sample.payload.to_vec()),
                            sample.attachment.map(<[u8]>::to_vec),
                        ));
                    }),
                ),
            )
            .expect("the session declares the subscriber");
        type Case = (Option<&'static [u8]>, Option<&'static [u8]>);
        let course: [Case; 10] = [
            (Some(b"one"), Some(b"a")),
            (Some(b"two"), Some(b"another")),
            (Some(b""), Some(b"")),
            (None, None),
            (None, None),
            (None, Some(b"a")),
            (None, Some(b"another")),
            (Some(b"three"), Some(b"b")),
            (None, None),
            (None, Some(b"")),
        ];
        let mut told = Said::new();
        for (handed, (value, attachment)) in course.into_iter().enumerate() {
            router.send(Command::PushAttached("demo/x", value, attachment));
            told.push((value.map(<[u8]>::to_vec), attachment.map(<[u8]>::to_vec)));
            sim.reads_until(&engine, "the sample", || {
                heard.lock().unwrap().len() >= told.len()
            });
            assert_eq!(*heard.lock().unwrap(), told);
            assert_eq!(repeats(&engine), handed, "{value:?} {attachment:?}");
        }
    });
}

/// The first Push on a key is read and kept, and each one after it, in its frame or a later one,
/// is handed as a repeat. Turned red by a Push kept only for the frame that carried it, by a read
/// that asks what it knows of a frame's first record alone, or by a read that forgets what it
/// keeps at a record of another kind it passes over.
#[test]
fn each_push_after_the_first_on_a_key_is_handed_as_a_repeat() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = sim.stand_in(CatchAll::None);
        let engine = sim.open_ip(sim.config());
        let heard = Heard::default();
        hear(&engine, &heard, b'a', "demo/**");
        let count = || heard.lock().unwrap().len();
        router.send(Command::Push("demo/x", b"v"));
        sim.reads_until(&engine, "the first", || count() == 1);
        assert_eq!(repeats(&engine), 0, "the first is read");
        router.send(Command::PushBatch("demo/x", 16));
        sim.reads_until(&engine, "a frame of them", || count() == 17);
        assert_eq!(repeats(&engine), 16, "each of the frame is a repeat");
        router.send(Command::Push("demo/x", b"v"));
        sim.reads_until(&engine, "the last", || count() == 18);
        assert_eq!(repeats(&engine), 17, "and one of a frame of its own");
    });
}

/// The Pushes of a link that publishes on many keys, each named whole, by an id its peer declared, of
/// one byte or of two, or by one and what follows it, are repeats of the one Push kept, whichever
/// key the last was on and in whichever frame: each is heard on its own key, with its own payload,
/// in the order sent. Red on a Push kept for each key, whose places a sixth key puts out, on the key
/// or the row of the one before handed to the next, and on an id read as another's.
#[test]
fn the_pushes_of_a_link_on_many_keys_are_each_a_repeat_on_its_key() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = sim.stand_in(CatchAll::None);
        let engine = sim.open_ip(sim.config());
        let heard = Heard::default();
        hear(&engine, &heard, b'x', "demo/x");
        hear(&engine, &heard, b'i', "id/**");
        hear(&engine, &heard, b'y', "demo/y");
        router.send(Command::DeclareKeyexpr(7, "id/seven"));
        router.send(Command::DeclareKeyexpr(300, "id/other"));
        rests_behind_its_names(&sim, &engine);
        let frame = [
            ((0, Some("demo/x")), b'x', "demo/x"),
            ((7, None), b'i', "id/seven"),
            ((0, Some("demo/y")), b'y', "demo/y"),
            ((300, None), b'i', "id/other"),
            ((7, None), b'i', "id/seven"),
            ((7, Some("/more")), b'i', "id/seven/more"),
            ((0, Some("id/whole")), b'i', "id/whole"),
            ((0, Some("demo/x")), b'x', "demo/x"),
        ];
        let mut told = Vec::new();
        for frames in 1..=2 {
            router.send(Command::PushNamed(frame.map(|(key, ..)| key).to_vec()));
            told.extend(
                (0u8..)
                    .zip(frame)
                    .map(|(place, (_, row, key))| (row, key.to_owned(), vec![place])),
            );
            sim.reads_until(&engine, "the frame", || {
                heard.lock().unwrap().len() >= told.len()
            });
            assert_eq!(*heard.lock().unwrap(), told);
            assert_eq!(
                repeats(&engine),
                frame.len() * frames - 1,
                "all but the first"
            );
        }
    });
}

/// A key two subscribers hear, one none hears and an id its peer let go of come between the Pushes on
/// a key one hears: each Push is heard by whoever its own key reaches, and each whose key names
/// something is known by its bytes. Red on a Push handed to the first of the rows its key reaches, on one of
/// a key no row hears handed to the row of the last, and on one kept put out by either.
#[test]
fn a_key_of_no_row_alone_between_repeats_reaches_its_own() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = sim.stand_in(CatchAll::None);
        let engine = sim.open_ip(sim.config());
        let heard = Heard::default();
        hear(&engine, &heard, b'a', "demo/**");
        hear(&engine, &heard, b'b', "demo/two");
        let one = (0, Some("demo/one"));
        let mut told = Vec::new();
        // The first frame's first is read to be kept, and one on an id that names nothing is read to
        // be dropped.
        for (between, reached, handed) in [
            ((0, Some("demo/two")), &b"ab"[..], 2),
            ((0, Some("none/of/them")), &[], 3),
            ((9, None), &[], 2),
        ] {
            let before = repeats(&engine);
            router.send(Command::PushNamed(vec![one, between, one]));
            told.push((b'a', "demo/one".to_owned(), vec![0]));
            for row in reached {
                told.push((*row, "demo/two".to_owned(), vec![1]));
            }
            told.push((b'a', "demo/one".to_owned(), vec![2]));
            sim.reads_until(&engine, "the frame", || {
                heard.lock().unwrap().len() >= told.len()
            });
            assert_eq!(*heard.lock().unwrap(), told, "{between:?}");
            assert_eq!(repeats(&engine) - before, handed, "{between:?}");
        }
    });
}

/// The takes of the session's lock that handing the `n` Pushes of the one frame `frame` sends made: those of
/// the Pushes a record's dispatch handed, each under a take of its own, and those a run made
/// (`repeats`), beside the repeats it handed.
#[cfg(feature = "std")]
fn takes_of_a_frame(
    sim: &Sim,
    router: &super::sim::StandIn,
    engine: &IpEngine,
    count: impl Fn() -> usize,
    (frame, n): (Command, usize),
) -> (usize, usize) {
    let takes = &engine.takes;
    let (pushes, ran) = (takes.pushes_handed.load(Ordering::SeqCst), repeats(engine));
    let heard = count();
    takes.live_sites.lock().clear();
    takes.track_sites.store(true, Ordering::SeqCst);
    router.send(frame);
    sim.reads_until(engine, "the frame", || count() == heard + n);
    takes.track_sites.store(false, Ordering::SeqCst);
    let of_runs: usize = std::mem::take(&mut *takes.live_sites.lock())
        .into_iter()
        .filter(|((file, _), _)| file.ends_with("repeats.rs"))
        .map(|(_, took)| took)
        .sum();
    let pushes = takes.pushes_handed.load(Ordering::SeqCst) - pushes;
    (pushes + of_runs, repeats(engine) - ran)
}

/// A frame of Pushes on one key takes the session's lock for its first Push, read whole and kept, and
/// for the second, whose key is told of the one kept; the repeats after it begin their calls with
/// nothing of the session held, and a frame whose first Push repeats one kept takes it none. The CONTROL is that the repeats were handed. Turned
/// red by a run that begins its call under the session's lock (`Session::begin_repeat`).
#[cfg(feature = "std")]
#[test]
fn a_frame_of_pushes_takes_the_sessions_lock_until_its_key_is_told() {
    const N: u8 = 16;
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = sim.stand_in(CatchAll::None);
        let engine = sim.open_ip(sim.config());
        let heard = Heard::default();
        hear(&engine, &heard, b'a', "demo/**");
        let count = || heard.lock().unwrap().len();
        let frame = || (Command::PushBatch("demo/x", N), usize::from(N));
        let (took, ran) = takes_of_a_frame(&sim, &router, &engine, count, frame());
        assert_eq!(
            ran,
            usize::from(N) - 1,
            "CONTROL: all but the first are repeats"
        );
        assert_eq!(took, 2, "the first Push's take, and its key's");
        let (took, ran) = takes_of_a_frame(&sim, &router, &engine, count, frame());
        assert_eq!(ran, usize::from(N), "CONTROL: each is a repeat");
        assert_eq!(took, 0, "a frame of repeats takes none");
    });
}

/// A Push on another key than the last takes the session's lock once where its key is to be read off
/// the peer's ids, and none where the rows are told to a read team's threads (`wz_pushes_apart`) and
/// it says its key whole or on an id told before; one on the same key takes none. The CONTROL is that
/// each was handed as a repeat. A link whose peer spelled every key out keeps no name, and one thread asks
/// it for none. Red on a key named whole read under the lock there, on a second take for a key, and on a
/// Push that asks a link that keeps no name.
#[cfg(feature = "std")]
#[test]
fn a_push_on_another_key_takes_the_sessions_lock_for_an_id_alone() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = sim.stand_in(CatchAll::None);
        let engine = sim.open_ip(sim.config());
        let heard = Heard::default();
        hear(&engine, &heard, b'a', "demo/**");
        let count = || heard.lock().unwrap().len();
        router.send(Command::DeclareKeyexpr(7, "demo/seven"));
        router.send(Command::DeclareKeyexpr(8, "demo/eight"));
        rests_behind_its_names(&sim, &engine);
        // The first is kept, and the second read with the session held for the first of its keys.
        router.send(Command::PushBatch("demo/z", 2));
        sim.reads_until(&engine, "the first two", || count() == 2);
        let whole = [(0, Some("demo/x")), (0, Some("demo/y"))];
        let ids = [(7, None), (8, None)];
        let apart = cfg!(wz_pushes_apart);
        for ([one, other], takes) in [
            (whole, if apart { 0 } else { 3 }),
            (ids, if apart { 2 } else { 3 }),
        ] {
            let frame = vec![one, one, other, one, one];
            let n = frame.len();
            let sent = (Command::PushNamed(frame), n);
            let (took, ran) = takes_of_a_frame(&sim, &router, &engine, count, sent);
            assert_eq!(ran, n, "CONTROL: each is a repeat");
            assert_eq!(took, takes, "{one:?} and {other:?}");
            #[cfg(all(wz_names_kept, not(wz_pushes_apart)))]
            assert_eq!(engine.takes.names_asked.load(Ordering::SeqCst), 0);
        }
    });
}

/// The texts the peer's ids name in a test, kept as long as the program runs, as a command holds one.
#[cfg(feature = "std")]
fn texts(texts: impl IntoIterator<Item = String>) -> Vec<&'static str> {
    texts.into_iter().map(|text| &*text.leak()).collect()
}

/// Keys named by ids that take turns are each told once, and then handed off the names a link's read
/// keeps, as many as those: with no take of the session where the links are read side by side
/// (`KeptNames`), and else under one that tells nothing (`PlacedNames`). A key whose name was put out is
/// told again, as each is where the names hold their texts and those are longer than their room together,
/// and where the names lie in the kept Push's bytes and one takes those.
/// Every Push is heard on its own key whichever way it went. The CONTROL is that each was handed as a
/// repeat. Red on a link that knows the last key alone, on a name read off another's place, text
/// or bytes, and on a take for a key told where the names hold their texts.
#[cfg(feature = "std")]
#[test]
fn keys_named_by_ids_take_turns_with_no_take_of_the_sessions_lock() {
    const NAMES: usize = 16;
    let numbered = |ids: &[u16]| -> Vec<(u16, &'static str)> {
        let named = ids.iter().map(|id| format!("demo/{id}"));
        ids.iter().copied().zip(texts(named)).collect()
    };
    let long = texts((1..=4).map(|at| format!("demo/{at}{}", "l".repeat(74))));
    // A key of `len` bytes, or the shortest that a subscriber hears.
    let sized = |len: usize| texts([format!("demo/{}", "s".repeat(len.max(6) - 5))])[0];
    let all: Vec<u16> = (1..=NAMES as u16).collect();
    let past = NAMES as u16 + 1;
    let apart = |takes: usize, elsewhere: usize| {
        if cfg!(wz_pushes_apart) {
            takes
        } else {
            elsewhere
        }
    };
    let kept = |told: usize, elsewhere: usize| {
        if cfg!(wz_names_kept) {
            told
        } else {
            elsewhere
        }
    };
    // What a peer declares, which is no more than one peer may, and the frames it sends, each with the
    // takes of the session it makes and the keys told.
    let peers = [
        (
            numbered(&all),
            vec![
                (all.clone(), NAMES, NAMES, "each is told"),
                (
                    all.clone(),
                    apart(0, NAMES),
                    kept(0, NAMES),
                    "each is known",
                ),
            ],
        ),
        (
            // The one past them shares the place of the first.
            numbered(&[1, 2, 3, past]),
            vec![
                (vec![1, 2, 3], 3, 3, "the three are told"),
                (
                    vec![1, past, 1, past],
                    apart(3, 4),
                    kept(3, 4),
                    "two put each other out",
                ),
                (
                    vec![2, 3, 2, 3],
                    apart(0, 4),
                    kept(0, 4),
                    "the others stand",
                ),
            ],
        ),
        (
            (1..).zip(long).collect(),
            vec![
                (vec![1, 2, 3, 4], 4, 4, "the long ones are told"),
                // No room holds the texts of the four, and one of them leaves the names no bytes where
                // they lie in the Push's.
                (vec![1, 2, 3, 4], 4, 4, "the long ones again"),
                (
                    vec![3, 4, 3, 4],
                    apart(0, 4),
                    apart(0, 4),
                    "two of them fit",
                ),
            ],
        ),
        (
            // The second and its Push end where the names begin, and the third's one byte past it.
            (1..).zip([1, 54, 55].map(sized)).collect(),
            vec![
                (vec![1, 2], 2, 2, "the short ones are told"),
                (
                    vec![1, 2, 1, 2],
                    apart(0, 4),
                    kept(0, 4),
                    "each leaves the names",
                ),
                (vec![1, 3], apart(1, 2), kept(1, 2), "a longer one is told"),
                (
                    vec![1, 2],
                    apart(0, 2),
                    apart(0, 2),
                    "and leaves none where it lies on them",
                ),
                (vec![1, 2], apart(0, 2), kept(0, 2), "which are kept again"),
            ],
        ),
    ];
    for (ids, frames) in &peers {
        each_seed(|seed| {
            let sim = Sim::new(seed);
            let router = sim.stand_in(CatchAll::None);
            let engine = sim.open_ip(sim.config());
            let heard = Heard::default();
            hear(&engine, &heard, b'a', "demo/**");
            let count = || heard.lock().unwrap().len();
            for (id, text) in ids {
                router.send(Command::DeclareKeyexpr(*id, text));
            }
            rests_behind_its_names(&sim, &engine);
            router.send(Command::PushBatch("demo/z", 2));
            sim.reads_until(&engine, "the first two", || count() == 2);
            for (keys, takes, named, why) in frames {
                let before = count();
                let named_before = engine.takes.keys_named.load(Ordering::SeqCst);
                let n = keys.len();
                let frame = keys.iter().map(|id| (*id, None)).collect();
                let sent = (Command::PushNamed(frame), n);
                let (took, ran) = takes_of_a_frame(&sim, &router, &engine, count, sent);
                assert_eq!(ran, n, "CONTROL: each is a repeat: {why}");
                assert_eq!(took, *takes, "{why}");
                let now = engine.takes.keys_named.load(Ordering::SeqCst);
                assert_eq!(now - named_before, *named, "{why}");
                let told: Vec<_> = keys
                    .iter()
                    .zip(0u8..)
                    .map(|(id, place)| {
                        let (_, text) = ids.iter().find(|(at, _)| at == id).expect("declared");
                        (b'a', (*text).to_owned(), vec![place])
                    })
                    .collect();
                assert_eq!(heard.lock().unwrap()[before..], told, "{why}");
            }
        });
    }
}

/// A peer names its keys by any id the wire has: seventeen keys by the ids 1 to 17, more than the rows
/// kept for it, and one by the last id, are each heard by a Push that names its id alone, and so is
/// the last id once it names another key, and once more after it was taken back. The CONTROL is that
/// the session refused none but the Push that named the id while it stood for no key. Turned red by a bound on a peer's ids, whose key past it a Push names and
/// nobody hears.
#[test]
fn a_push_is_heard_by_every_id_its_peer_declared() {
    use wz_session_core::wire_id::ExprId;
    const IDS: ExprId = 17;
    const LAST: ExprId = ExprId::MAX;
    if wz_session_core::caps::MAX_PEER_KEYEXPR_ALIASES < usize::from(LAST) {
        // A microcontroller's image keeps a peer the few rows it states.
        return;
    }
    let keys: Vec<(ExprId, &'static str)> = (1..=IDS)
        .chain([LAST])
        .map(|id| (id, &*Box::leak(format!("demo/id/{id}").into_boxed_str())))
        .collect();
    each_seed(|seed| {
        super::warnings::keep();
        let sim = Sim::new(seed);
        let router = sim.stand_in(CatchAll::None);
        let engine = sim.open_ip(sim.config());
        let heard = Heard::default();
        hear(&engine, &heard, b'a', "demo/**");
        let mut told = Vec::new();
        let names = |told: &mut Vec<(u8, String, Vec<u8>)>, named: &[(ExprId, &'static str)]| {
            router.send(Command::PushNamed(
                named.iter().map(|(id, _)| (*id, None)).collect(),
            ));
            told.extend(
                (0u8..)
                    .zip(named)
                    .map(|(place, (_, key))| (b'a', (*key).to_owned(), vec![place])),
            );
            sim.reads_until(&engine, "the frame", || {
                heard.lock().unwrap().len() >= told.len()
            });
            assert_eq!(*heard.lock().unwrap(), *told);
        };
        for (id, key) in &keys {
            router.send(Command::DeclareKeyexpr(*id, key));
        }
        names(&mut told, &keys);
        names(&mut told, &[keys[0], keys[usize::from(IDS) - 1]]);
        router.send(Command::DeclareKeyexpr(LAST, "demo/again"));
        names(&mut told, &[(LAST, "demo/again"), keys[0]]);
        let refused = super::warnings::take();
        assert_eq!(refused, [""; 0], "CONTROL: none was refused");
        // One Push that names the id while it stands, and one once it was taken back.
        router.send(Command::PushAliasThenUndeclare(LAST, b"gone"));
        told.push((b'a', "demo/again".to_owned(), b"gone".to_vec()));
        router.send(Command::DeclareKeyexpr(LAST, "demo/back"));
        names(&mut told, &[(LAST, "demo/back"), keys[0]]);
        let refused = super::warnings::take();
        assert_eq!(refused.len(), 1, "{refused:?}");
        assert!(refused[0].contains("of number 65535"), "{refused:?}");
    });
}

/// What the kept names of a peer's ids stand on changes between two frames that name the same ids: a
/// subscriber more on one of the keys, that one gone again, and an id its peer gives another key, one
/// the same row hears and one another does. Each Push reaches the rows its key reaches then. Red on a
/// name kept past a move of the rows, and past a record that is no Push.
#[test]
fn a_kept_name_is_not_read_past_what_it_stands_on() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = sim.stand_in(CatchAll::None);
        let engine = sim.open_ip(sim.config());
        let heard = Heard::default();
        hear(&engine, &heard, b'a', "demo/**");
        router.send(Command::DeclareKeyexpr(7, "demo/seven"));
        router.send(Command::DeclareKeyexpr(8, "demo/eight"));
        let mut told = Vec::new();
        let turns = |told: &mut Vec<(u8, String, Vec<u8>)>, names: [(&[u8], &str); 2]| {
            router.send(Command::PushNamed([(7, None), (8, None)].repeat(2)));
            for (place, (rows, key)) in (0u8..).zip(names.repeat(2)) {
                told.extend(rows.iter().map(|row| (*row, key.to_owned(), vec![place])));
            }
            sim.reads_until(&engine, "the frame", || {
                heard.lock().unwrap().len() >= told.len()
            });
            assert_eq!(*heard.lock().unwrap(), *told);
        };
        turns(&mut told, [(b"a", "demo/seven"), (b"a", "demo/eight")]);
        turns(&mut told, [(b"a", "demo/seven"), (b"a", "demo/eight")]);
        let more = hear(&engine, &heard, b'b', "demo/eight");
        turns(&mut told, [(b"a", "demo/seven"), (b"ab", "demo/eight")]);
        let _ = engine.undeclare_entity(more);
        turns(&mut told, [(b"a", "demo/seven"), (b"a", "demo/eight")]);
        router.send(Command::PushAliasThenUndeclare(7, b"last"));
        router.send(Command::DeclareKeyexpr(7, "demo/other"));
        told.push((b'a', "demo/seven".to_owned(), b"last".to_vec()));
        turns(&mut told, [(b"a", "demo/other"), (b"a", "demo/eight")]);
        turns(&mut told, [(b"a", "demo/other"), (b"a", "demo/eight")]);
        // The frame that names 7's key by the id takes it back and gives it another: twice, so that the
        // second learns the name in the frame that ends it.
        for (key, says) in [
            ("demo/other", &[None, Some("demo/third")]),
            ("demo/third", &[None, Some("demo/fourth")]),
        ] {
            router.send(Command::PushThenName(7, says));
            told.extend([0, 1].map(|place| (b'a', key.to_owned(), vec![place])));
        }
        turns(&mut told, [(b"a", "demo/fourth"), (b"a", "demo/eight")]);
        // The text of an id is its declaration's whichever name is kept: the row alone may be the one before's.
        hear(&engine, &heard, b'c', "lab/**");
        for (key, row) in [("demo/fourth", b"a"), ("lab/fifth", b"c")] {
            router.send(Command::DeclareKeyexpr(7, key));
            turns(&mut told, [(row, key), (b"a", "demo/eight")]);
            turns(&mut told, [(row, key), (b"a", "demo/eight")]);
        }
    });
}

/// A record that is no Push comes between two Pushes on one key: the second is known by its bytes
/// still, its key read again with the session held, as that record may have named the key anew, and
/// the one after it read no more. Turned red by a kept Push such a record puts out, and by one whose
/// key it leaves told.
#[test]
fn a_record_that_is_no_push_leaves_the_kept_push_its_key_unread() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = sim.stand_in(CatchAll::None);
        let engine = sim.open_ip(sim.config());
        let heard = Heard::default();
        hear(&engine, &heard, b'a', "demo/**");
        let named = || engine.takes.keys_named.load(Ordering::SeqCst);
        router.send(Command::PushBatch("demo/x", 2));
        sim.reads_until(&engine, "the first two", || {
            heard.lock().unwrap().len() == 2
        });
        assert_eq!(
            (repeats(&engine), named()),
            (1, 1),
            "CONTROL: the first kept"
        );
        router.send(Command::DeclareKeyexpr(7, "demo/seven"));
        rests_behind_its_names(&sim, &engine);
        router.send(Command::PushBatch("demo/x", 2));
        sim.reads_until(&engine, "the two behind", || {
            heard.lock().unwrap().len() == 4
        });
        assert_eq!((repeats(&engine), named()), (3, 2));
    });
}

/// A key two subscribers hear is known by its bytes, each Push on it handed to both by the walk that
/// hands any record, in no run: its rows are found with nothing of the session held where they are told
/// to a read team's threads (`wz_pushes_apart`), and under a take a Push elsewhere. Turned red by a
/// Push handed to the first of its rows alone, and by a take of the lock a read team's threads would
/// meet on.
#[cfg(feature = "std")]
#[test]
fn a_push_two_subscribers_hear_is_handed_to_both_by_the_walk_of_its_rows() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = sim.stand_in(CatchAll::None);
        let engine = sim.open_ip(sim.config());
        let heard = Heard::default();
        hear(&engine, &heard, b'a', "demo/**");
        hear(&engine, &heard, b'b', "demo/x");
        let count = || heard.lock().unwrap().len() / 2;
        router.send(Command::PushBatch("demo/x", 8));
        sim.reads_until(&engine, "the first frame", || count() == 8);
        assert_eq!(repeats(&engine), 7, "all but the first");
        let frame = (Command::PushBatch("demo/x", 8), 8);
        let (took, ran) = takes_of_a_frame(&sim, &router, &engine, count, frame);
        assert_eq!(ran, 8);
        assert_eq!(took, if cfg!(wz_pushes_apart) { 0 } else { 8 });
        assert_eq!(engine.takes.stretches.load(Ordering::SeqCst), 0);
        let each: Vec<u8> = heard.lock().unwrap().iter().map(|(row, ..)| *row).collect();
        assert_eq!(each, b"ab".repeat(16), "each in the table's order");
    });
}

/// A subscriber undeclared by its own callback, in the middle of a frame's Pushes handed to it as
/// a run, is called no more: the Push after it finds its row gone. Turned red by a run that asks
/// the count of the rows once a frame, and by an undeclaration that waits for the run it is made
/// in.
#[test]
fn a_subscriber_undeclared_during_a_run_is_called_no_more() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = sim.stand_in(CatchAll::None);
        let engine = sim.open_ip(sim.config());
        let calls = Arc::new(AtomicUsize::new(0));
        let row = Arc::new(Mutex::new(None));
        let session = crate::EngineHold::downgrade(&engine);
        let (into, at) = (calls.clone(), row.clone());
        let id = engine
            .declare_entity_on_wire(
                "demo/x",
                WireKey::literal(),
                None,
                wz_capi_port::ListenerAsk::subscriber(
                    Locality::Any,
                    SubscriberSink::shared(move |_: &SampleRef<'_>| {
                        if into.fetch_add(1, Ordering::SeqCst) + 1 == 4 {
                            let engine = session.upgrade().expect("the session is open");
                            let id = at.lock().unwrap().take().expect("the row's id");
                            let _ = engine.undeclare_entity(id);
                        }
                    }),
                ),
            )
            .expect("the session declares the subscriber")
            .id;
        *row.lock().unwrap() = Some(id);
        let heard = Heard::default();
        hear(&engine, &heard, b'e', "demo/end");
        router.send(Command::PushBatch("demo/x", 10));
        router.send(Command::Push("demo/end", b"end"));
        sim.reads_until(&engine, "the last Push", || {
            !heard.lock().unwrap().is_empty()
        });
        assert_eq!(calls.load(Ordering::SeqCst), 4);
        assert!(repeats(&engine) >= 1, "CONTROL: a run was handed");
    });
}

/// The subscribers of `demo/b` that one replaces another of, each from its own callback in the
/// middle of a run (`declare_churned`): what they were called, and the calls one of them took
/// after its undeclaration returned.
struct Churn {
    session: EngineHandle<IpEngine>,
    calls: AtomicUsize,
    late: AtomicUsize,
}

/// Declare a subscriber of `demo/b` whose third call undeclares it and declares the next one in
/// its place, so the run it is called in moves on to rows declared and withdrawn under it.
fn declare_churned(churn: &Arc<Churn>) {
    let engine = churn.session.upgrade().expect("the session is open");
    let gone = Arc::new(AtomicBool::new(false));
    let row = Arc::new(Mutex::new(None::<EntityRow>));
    let (state, seen, at) = (churn.clone(), gone.clone(), row.clone());
    let own = AtomicUsize::new(0);
    let id = engine
        .declare_entity_on_wire(
            "demo/b",
            WireKey::literal(),
            None,
            wz_capi_port::ListenerAsk::subscriber(
                Locality::Any,
                SubscriberSink::shared(move |_: &SampleRef<'_>| {
                    state.calls.fetch_add(1, Ordering::SeqCst);
                    if seen.load(Ordering::SeqCst) {
                        state.late.fetch_add(1, Ordering::SeqCst);
                        return;
                    }
                    if own.fetch_add(1, Ordering::SeqCst) + 1 == 3 {
                        let engine = state.session.upgrade().expect("the session is open");
                        if let Some(id) = at.lock().unwrap().take() {
                            let _ = engine.undeclare_entity(id);
                        }
                        seen.store(true, Ordering::SeqCst);
                        declare_churned(&state);
                    }
                }),
            ),
        )
        .expect("the session declares a churned subscriber")
        .id;
    *row.lock().unwrap() = Some(id);
}

/// Subscribers of one key undeclared and declared again from their own callbacks, in the middle of
/// the runs of Pushes handed to them, while a steady one of another key is handed its own: each
/// Push is heard by the steady one once, in order, and no call of a churned one begins after its
/// undeclaration returned. The CONTROL is that churned ones were handed samples, and that repeats
/// were. Turned red by a call begun on a row with the count of the rows asked before the read was
/// counted in as its reader (`Session::begin_repeat`), by a row told gone that does not wait for
/// the readers counted in (`RowsMoved`), or by a run that calls a row after the count moved.
#[test]
fn a_run_calls_no_subscriber_after_its_undeclaration_returned() {
    const BATCHES: usize = 20;
    const BATCH: u8 = 20;
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = sim.stand_in(CatchAll::None);
        let engine = sim.open_ip(sim.config());
        let heard = Heard::default();
        hear(&engine, &heard, b'a', "demo/a");
        let churn = Arc::new(Churn {
            session: crate::EngineHold::downgrade(&engine),
            calls: AtomicUsize::new(0),
            late: AtomicUsize::new(0),
        });
        declare_churned(&churn);
        for batch in 1..=BATCHES {
            router.send(Command::PushBatch("demo/b", BATCH));
            router.send(Command::PushBatch("demo/a", BATCH));
            let all = batch * usize::from(BATCH);
            sim.reads_until(&engine, "the steady subscriber's batch", || {
                heard.lock().unwrap().len() >= all
            });
        }
        let payloads: Vec<Vec<u8>> = heard
            .lock()
            .unwrap()
            .iter()
            .map(|(_, _, payload)| payload.clone())
            .collect();
        let sent: Vec<Vec<u8>> = (0..BATCHES)
            .flat_map(|_| (0..BATCH).map(|index| vec![index]))
            .collect();
        assert_eq!(payloads, sent, "each heard once, in order");
        assert_eq!(
            churn.late.load(Ordering::SeqCst),
            0,
            "a call after its undeclaration"
        );
        assert!(
            churn.calls.load(Ordering::SeqCst) > 0,
            "CONTROL: churned ones heard"
        );
        assert!(repeats(&engine) > 0, "CONTROL: runs were handed");
    });
}

/// A session a callback closes in the middle of a frame hands none of the Pushes after it. Turned
/// red by a run that does not ask whether the session stands.
#[test]
fn a_session_closed_hands_no_push_of_a_run() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = sim.stand_in(CatchAll::None);
        let engine = sim.open_ip(sim.config());
        let calls = Arc::new(AtomicUsize::new(0));
        let session = crate::EngineHold::downgrade(&engine);
        let into = calls.clone();
        engine
            .declare_entity_on_wire(
                "demo/x",
                WireKey::literal(),
                None,
                wz_capi_port::ListenerAsk::subscriber(
                    Locality::Any,
                    SubscriberSink::shared(move |_: &SampleRef<'_>| {
                        if into.fetch_add(1, Ordering::SeqCst) + 1 == 4 {
                            let engine = session.upgrade().expect("the session is open");
                            SessionDrive::close(&*engine);
                        }
                    }),
                ),
            )
            .expect("the session declares the subscriber");
        router.send(Command::PushBatch("demo/x", 10));
        sim.reads_until(&engine, "the Push that closes", || {
            calls.load(Ordering::SeqCst) >= 4
        });
        let _ = SessionDrive::read(&*engine, false);
        assert_eq!(calls.load(Ordering::SeqCst), 4);
        assert!(repeats(&engine) >= 1, "CONTROL: a run was handed");
    });
}

/// A link that joins the face in the middle of a run, and goes again at once, ends what the run
/// stands on: the Push after it is read with the session held, as the peer may have named its keys
/// anew over that link, and the ones after that are a run again. Turned red by a run that does not
/// ask for each Push whether a link joined.
#[cfg(wz_face_joins)]
#[test]
fn a_link_that_joins_during_a_run_has_the_next_push_read_whole() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = sim.stand_in(CatchAll::None);
        let engine = sim.open_ip(sim.config());
        let calls = Arc::new(AtomicUsize::new(0));
        let session = crate::EngineHold::downgrade(&engine);
        let into = calls.clone();
        engine
            .declare_entity_on_wire(
                "demo/x",
                WireKey::literal(),
                None,
                wz_capi_port::ListenerAsk::subscriber(
                    Locality::Any,
                    SubscriberSink::shared(move |_: &SampleRef<'_>| {
                        if into.fetch_add(1, Ordering::SeqCst) + 1 == 4 {
                            let engine = session.upgrade().expect("the session is open");
                            engine.count_a_join();
                        }
                    }),
                ),
            )
            .expect("the session declares the subscriber");
        router.send(Command::Push("demo/x", b"v"));
        sim.reads_until(&engine, "the first", || calls.load(Ordering::SeqCst) == 1);
        router.send(Command::PushBatch("demo/x", 10));
        sim.reads_until(&engine, "the frame", || calls.load(Ordering::SeqCst) == 11);
        assert_eq!(
            repeats(&engine),
            9,
            "each of the frame's but the one after the join is a repeat"
        );
    });
}

/// The repeats of one frame on one key are handed in one delivery of the reading thread's, which is
/// entered once and left once for them all; another frame's, read in a turn of their own, in
/// another. Turned red by a run that enters a delivery for each Push.
#[test]
fn the_repeats_of_a_frame_are_handed_in_one_delivery() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = sim.stand_in(CatchAll::None);
        let engine = sim.open_ip(sim.config());
        let heard = Heard::default();
        hear(&engine, &heard, b'a', "demo/**");
        let count = || heard.lock().unwrap().len();
        let deliveries = || engine.takes.repeat_deliveries.load(Ordering::SeqCst);
        router.send(Command::Push("demo/x", b"v"));
        sim.reads_until(&engine, "the first", || count() == 1);
        for frames in 1..=2 {
            router.send(Command::PushBatch("demo/x", 16));
            sim.reads_until(&engine, "a frame of them", || count() == 1 + 16 * frames);
            assert_eq!(repeats(&engine), 16 * frames, "CONTROL: each is a repeat");
            assert_eq!(deliveries(), frames);
        }
    });
}

/// What a sample said, its bytes copied: its payload, none of a deletion, its time, its encoding, its
/// source and its attachment.
type Copied = (
    Option<Vec<u8>>,
    Option<u64>,
    Option<(u32, Option<Vec<u8>>)>,
    Option<(Vec<u8>, u32, u32)>,
    Option<Vec<u8>>,
);

/// What the sample of a Push that says `said` says.
fn copied(said: &Said) -> Copied {
    (
        said.payload.map(<[u8]>::to_vec),
        said.time,
        said.encoding
            .map(|(packed, schema)| (packed, schema.map(<[u8]>::to_vec))),
        said.source.map(|(zid, sn)| (zid.to_vec(), 7, sn)),
        said.attachment.map(<[u8]>::to_vec),
    )
}

/// A Push of the payload `payload` that says nothing beside it.
const fn plain(payload: &'static [u8]) -> Said {
    Said {
        payload: Some(payload),
        time: None,
        encoding: None,
        source: None,
        attachment: None,
    }
}

/// Whether the bodies of two Pushes begin alike: the same header (put or deletion, a time or none, an
/// encoding or none, a source or an attachment or neither) and, where no time comes between, the same
/// encoding behind it.
fn begin_alike(one: &Said, other: &Said) -> bool {
    let header = |said: &Said| {
        (
            said.payload.is_some(),
            said.time.is_some(),
            said.encoding.is_some(),
            said.source.is_some() || said.attachment.is_some(),
        )
    };
    header(one) == header(other) && (one.time.is_some() || one.encoding == other.encoding)
}

/// Hold the Pushes of `frame` on one key to being heard as what each says, by a session that kept
/// the first of them before: in one frame, all of them repeats, in one delivery for those that follow
/// each other and begin alike ([`begin_alike`]); then each in a frame of its own, a repeat as well;
/// then in one frame again, whichever was the last. What `more` answers of the session is sent behind
/// them in each frame.
fn heard_as_repeats(frame: &'static [Said], more: impl Fn(&IpEngine) -> Vec<Said>) {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = sim.stand_in(CatchAll::None);
        let engine = sim.open_ip(sim.config());
        let heard = Arc::new(Mutex::new(Vec::<Copied>::new()));
        let into = heard.clone();
        engine
            .declare_entity_on_wire(
                "demo/x",
                WireKey::literal(),
                None,
                wz_capi_port::ListenerAsk::subscriber(
                    Locality::Any,
                    SubscriberSink::shared(move |sample: &SampleRef<'_>| {
                        let puts = sample.kind == wz_session_core::sample_kind::SampleKind::Put;
                        assert!(puts || sample.payload.is_empty());
                        into.lock().unwrap().push((
                            puts.then(|| sample.payload.to_vec()),
                            sample.timestamp.map(|(time, _)| time),
                            sample
                                .encoding
                                .map(|(packed, schema)| (packed, schema.map(<[u8]>::to_vec))),
                            sample
                                .source_info
                                .map(|source| (source.zid().to_vec(), source.eid(), source.sn())),
                            sample.attachment.map(<[u8]>::to_vec),
                        ));
                    }),
                ),
            )
            .expect("the session declares the subscriber");
        let deliveries = || engine.takes.repeat_deliveries.load(Ordering::SeqCst);
        let mut told = Vec::new();
        let mut send = |frame: &[Said]| {
            let before = (repeats(&engine), deliveries());
            router.send(Command::PushEach("demo/x", frame.to_vec()));
            told.extend(frame.iter().map(copied));
            sim.reads_until(&engine, "the samples", || {
                heard.lock().unwrap().len() >= told.len()
            });
            assert_eq!(*heard.lock().unwrap(), told);
            (repeats(&engine) - before.0, deliveries() - before.1)
        };
        let frame = [frame, &more(&engine)].concat();
        let turns = frame
            .windows(2)
            .filter(|pair| !begin_alike(&pair[0], &pair[1]))
            .count();
        assert!(
            (1..frame.len() - 1).contains(&turns),
            "CONTROL: some begin alike and some do not"
        );
        assert_eq!(send(&frame[..1]), (0, 0), "the first is read and kept");
        assert_eq!(send(&frame), (frame.len(), 1 + turns), "{frame:?}");
        for said in &frame {
            assert_eq!(send(core::slice::from_ref(said)), (1, 1), "{said:?}");
        }
        assert_eq!(send(&frame), (frame.len(), 1 + turns), "{frame:?}");
    });
}

/// The Pushes of one frame are handed each with its own time, encoding, source and attachment,
/// whichever of them it says: what one says is not left in the next. Turned red by a delivery made for
/// each Push that begins as the one before it, by one read whole for a part it says, and by a part of
/// the sample before handed again.
#[test]
fn the_pushes_of_a_frame_are_handed_each_with_the_parts_it_says() {
    const SCHEMA: Option<(u32, Option<&[u8]>)> = Some((13, Some(b"xy")));
    const NODE: &[u8] = &[0x52; 3];
    const fn said(sn: u32, time: Option<u64>, attachment: Option<&'static [u8]>) -> Said {
        Said {
            time,
            encoding: SCHEMA,
            source: Some((NODE, sn)),
            attachment,
            ..plain(b"v")
        }
    }
    static FRAME: [Said; 12] = [
        plain(b"a"),
        plain(b""),
        Said {
            time: Some(7),
            ..plain(b"b")
        },
        Said {
            time: Some(1 << 60),
            ..plain(b"")
        },
        plain(b"c"),
        Said {
            attachment: Some(b"one"),
            ..plain(b"d")
        },
        Said {
            attachment: Some(b""),
            ..plain(b"e")
        },
        Said {
            time: Some(1),
            encoding: SCHEMA,
            ..plain(b"f")
        },
        Said {
            time: Some(2),
            encoding: Some((12, None)),
            ..plain(b"g")
        },
        said(127, Some(3), Some(b"three")),
        said(128, Some(4), None),
        said(129, None, Some(b"four")),
    ];
    heard_as_repeats(&FRAME, |_| Vec::new());
}

/// Pushes of one publisher whose encoding changes with each message, or comes and goes, are repeats
/// of one kept Push, each handed with its own encoding. Turned red by a Push read whole for its
/// encoding, by a delivery for each Push of one encoding, and by one encoding handed for another.
#[test]
fn a_publishers_changing_encodings_repeat_one_kept_push() {
    const fn said(packed: u32, schema: Option<&'static [u8]>) -> Said {
        Said {
            encoding: Some((packed, schema)),
            ..plain(b"v")
        }
    }
    static TURNS: [Said; 11] = [
        said(12, None),
        said(14, None),
        said(300, None),
        said(13, Some(b"a")),
        said(13, Some(b"b")),
        said(13, Some(b"longer")),
        said(13, Some(b"longer")),
        said(15, Some(b"")),
        said(16, None),
        plain(b"v"),
        said(16, None),
    ];
    heard_as_repeats(&TURNS, |_| Vec::new());
}

/// Nodes that publish on one key repeat one kept Push, and each Push is handed with the source and
/// the number it says: two that take turns, one of a shorter zid, some that say no source between
/// them, and one that says the session's own, which the engine hands on as it hands every other
/// (its reads are not told who the session is: one that is must ask it of a repeat too, before this
/// is changed). Turned red by a Push read whole for its source, by a delivery for each node of those
/// that follow each other, and by a source of the Push before handed again.
#[test]
fn nodes_that_publish_on_one_key_repeat_one_kept_push() {
    const fn from(zid: &'static [u8], sn: u32) -> Said {
        Said {
            source: Some((zid, sn)),
            ..plain(b"v")
        }
    }
    static ONE: &[u8] = &[0x51; 16];
    static OTHER: &[u8] = &[0x52; 16];
    static TURNS: [Said; 9] = [
        from(ONE, 1),
        from(OTHER, 127),
        from(ONE, 2),
        from(OTHER, 128),
        plain(b"v"),
        from(ONE, 3),
        plain(b"v"),
        from(&[0x53; 3], u32::MAX),
        from(OTHER, 129),
    ];
    heard_as_repeats(&TURNS, |engine| {
        let own = engine.session_zid().as_slice().to_vec();
        vec![Said {
            source: Some((own.leak(), 5)),
            ..plain(b"own")
        }]
    });
}

/// The puts and the deletions of a key repeat one kept Push, each handed as what it is with the time
/// and the source it says. Turned red by either read whole for it, by a delivery for each of the
/// deletions that follow each other, and by a deletion handed as a put or with the payload of the one
/// before.
#[test]
fn the_puts_and_deletions_of_a_key_repeat_one_kept_push() {
    const DELETION: Said = Said {
        payload: None,
        ..plain(b"")
    };
    static TURNS: [Said; 7] = [
        plain(b"v"),
        DELETION,
        plain(b"w"),
        Said {
            time: Some(9),
            source: Some((&[0x51; 16], 1)),
            ..DELETION
        },
        Said {
            encoding: Some((12, None)),
            ..plain(b"x")
        },
        DELETION,
        DELETION,
    ];
    heard_as_repeats(&TURNS, |_| Vec::new());
}

/// A frame's repeats are asked for in one stretch, and none is asked for past the frame's last
/// record: none for the first Push, read and kept, and one for each frame after it, of many
/// repeats or of one. CONTROL: each Push after the first is a repeat. Turned red by a read that asks
/// for another stretch where the frame's records ended (`Session::hand_repeats`).
#[test]
fn a_frame_of_repeats_is_asked_for_in_one_stretch() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = sim.stand_in(CatchAll::None);
        let engine = sim.open_ip(sim.config());
        let heard = Heard::default();
        hear(&engine, &heard, b'a', "demo/**");
        let count = || heard.lock().unwrap().len();
        let stretches = || engine.takes.stretches.load(Ordering::SeqCst);
        router.send(Command::Push("demo/x", b"v"));
        sim.reads_until(&engine, "the first", || count() == 1);
        assert_eq!(stretches(), 0, "nothing is kept to ask of");
        router.send(Command::PushBatch("demo/x", 16));
        sim.reads_until(&engine, "a frame of them", || count() == 17);
        assert_eq!(repeats(&engine), 16, "CONTROL: each is a repeat");
        assert_eq!(stretches(), 1, "one stretch for the frame");
        router.send(Command::Push("demo/x", b"v"));
        sim.reads_until(&engine, "a frame of one", || count() == 18);
        assert_eq!(repeats(&engine), 17, "CONTROL: the last is a repeat");
        assert_eq!(stretches(), 2, "one stretch for a frame of one");
    });
}

/// The Pushes of a run are handed on though their link comes to owe an answer under one of them:
/// no Push takes the room the answer waits for, so the run is asked of it by the record after its
/// last alone. CONTROL: each Push is heard once, and all but the first are repeats. Turned red by a
/// run that asks before each Push whether the link's read stops for room
/// (`Session::reads_stop_for_room`), which ends this one at the third Push and its delivery with
/// it.
#[cfg(all(wz_owes_answers, feature = "std"))]
#[test]
fn a_run_goes_on_past_the_push_whose_callback_left_its_link_owing() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = sim.stand_in(CatchAll::None);
        let engine = sim.open_ip(sim.config());
        let calls = Arc::new(AtomicUsize::new(0));
        let (count, session) = (calls.clone(), crate::EngineHold::downgrade(&engine));
        engine
            .declare_entity_on_wire(
                "demo/x",
                WireKey::literal(),
                None,
                wz_capi_port::ListenerAsk::subscriber(
                    Locality::Any,
                    SubscriberSink::shared(move |_: &SampleRef<'_>| {
                        if count.fetch_add(1, Ordering::SeqCst) + 1 == 3 {
                            let engine = session.upgrade().expect("the session is open");
                            engine.stand_owing(0, true);
                        }
                    }),
                ),
            )
            .expect("the session declares the subscriber");
        router.send(Command::PushBatch("demo/x", 8));
        sim.reads_until(&engine, "the frame's Pushes", || {
            calls.load(Ordering::SeqCst) >= 8
        });
        assert_eq!(calls.load(Ordering::SeqCst), 8, "CONTROL: each heard once");
        assert_eq!(repeats(&engine), 7, "CONTROL: all but the first repeat it");
        assert_eq!(
            engine.takes.repeat_deliveries.load(Ordering::SeqCst),
            1,
            "handed in one delivery, the link owing under the third of them"
        );
        drop(engine);
    });
}

/// A let-go a callback of a run defers runs once that callback has returned, before the Push after
/// it is handed, and the Pushes after it are handed on: it does not wait for the frame's end.
/// Turned red by a run that hands the next Push without asking what is owed
/// (`Deliveries::owes`).
#[test]
fn a_let_go_deferred_during_a_run_runs_before_the_next_push() {
    /// What the callback and the let-go note, in order: a call by its number, the let-go by 0.
    type Noted = Mutex<Vec<usize>>;
    unsafe fn let_go(at: *mut core::ffi::c_void) {
        // SAFETY: the notes of the test, which outlive the session that runs this.
        unsafe { &*at.cast::<Noted>() }.lock().unwrap().push(0);
    }
    each_seed(|seed| {
        let noted = Arc::new(Noted::default());
        let at = Arc::as_ptr(&noted).cast_mut().cast::<core::ffi::c_void>();
        // SAFETY: `let_go` only notes, from any thread, and `noted` outlives the node's run, as
        // the session is let go of before it.
        let node = Arc::new(unsafe { wz_capi_port::DeferredLetGo::new(let_go, at) });
        let sim = Sim::new(seed);
        let router = sim.stand_in(CatchAll::None);
        let engine = sim.open_ip(sim.config());
        let session = crate::EngineHold::downgrade(&engine);
        let (calls, owed) = (noted.clone(), node.clone());
        engine
            .declare_entity_on_wire(
                "demo/x",
                WireKey::literal(),
                None,
                wz_capi_port::ListenerAsk::subscriber(
                    Locality::Any,
                    SubscriberSink::shared(move |_: &SampleRef<'_>| {
                        let call = {
                            let mut calls = calls.lock().unwrap();
                            let call = calls.len() + 1;
                            calls.push(call);
                            call
                        };
                        if call == 4 {
                            let engine = session.upgrade().expect("the session is open");
                            // SAFETY: the node stands until it runs, deferred this once.
                            unsafe {
                                wz_capi_port::SessionApi::defer_let_go(
                                    &*engine,
                                    core::ptr::NonNull::from(&*owed),
                                )
                            };
                        }
                    }),
                ),
            )
            .expect("the session declares the subscriber");
        router.send(Command::PushBatch("demo/x", 8));
        sim.reads_until(&engine, "the frame's Pushes", || {
            noted.lock().unwrap().len() >= 9
        });
        // The let-go's note is the fifth, so each call after it numbers itself one past its turn.
        assert_eq!(*noted.lock().unwrap(), [1, 2, 3, 4, 0, 6, 7, 8, 9]);
        assert_eq!(
            repeats(&engine),
            7,
            "CONTROL: all but the first are repeats"
        );
        drop(engine);
    });
}

/// While a let-go is owed as a run begins, deferred under another thread's delivery, each Push is a
/// delivery of its own, so the let-go waits for one callback of this thread's at most; once it ran, a
/// frame is one delivery again. Turned red by a run that asks what is owed of nothing but its count
/// (`Session::hand_stretch`).
#[cfg(all(feature = "threads", wz_owed_let_go))]
#[test]
fn a_run_begun_while_a_let_go_is_owed_hands_each_push_in_a_delivery_of_its_own() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = sim.stand_in(CatchAll::None);
        let engine = sim.open_ip(sim.config());
        let heard = Heard::default();
        hear(&engine, &heard, b'a', "demo/**");
        let count = || heard.lock().unwrap().len();
        let deliveries = || engine.takes.repeat_deliveries.load(Ordering::SeqCst);
        router.send(Command::Push("demo/x", b"v"));
        sim.reads_until(&engine, "the first", || count() == 1);
        let owed = engine.owe_let_go();
        router.send(Command::PushBatch("demo/x", 8));
        sim.reads_until(&engine, "a frame while it is owed", || count() == 9);
        assert_eq!(repeats(&engine), 8, "CONTROL: each is a repeat");
        assert_eq!(deliveries(), 8);
        drop(owed);
        router.send(Command::PushBatch("demo/x", 8));
        sim.reads_until(&engine, "a frame after it", || count() == 17);
        assert_eq!(repeats(&engine), 16, "CONTROL: each is a repeat");
        assert_eq!(deliveries(), 9);
    });
}

/// A subscriber whose callback takes up a machine during a run is called no more: the Pushes after
/// that call are walked through the machine, as each repeat of the run. Turned red by a run that
/// asks for the machine as it begins alone (`FrameStretch::next`).
#[cfg(feature = "advanced")]
#[test]
fn a_machine_taken_up_during_a_run_is_walked_with_the_pushes_after_it() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = sim.stand_in(CatchAll::None);
        let engine = sim.open_ip(sim.config());
        let calls = Arc::new(AtomicUsize::new(0));
        let row = Arc::new(Mutex::new(None));
        let (machine, column) = super::column::leaked_machine();
        let (life, _) = super::column::counted_life();
        let life = AtomicPtr::new(life.as_ptr());
        let (count, own, session) = (
            calls.clone(),
            row.clone(),
            crate::EngineHold::downgrade(&engine),
        );
        let declared = engine
            .declare_entity_on_wire(
                "demo/x",
                WireKey::literal(),
                None,
                wz_capi_port::ListenerAsk::subscriber(
                    Locality::Any,
                    SubscriberSink::shared(move |_: &SampleRef<'_>| {
                        if count.fetch_add(1, Ordering::SeqCst) + 1 == 3 {
                            let engine = session.upgrade().expect("the session is open");
                            let own = own.lock().unwrap().expect("the row is declared");
                            let life = core::ptr::NonNull::new(life.load(Ordering::SeqCst))
                                .expect("a life");
                            // SAFETY: the machine and the life are leaked, and attached this once.
                            unsafe { engine.attach_column(own, column, life) }
                                .expect("the subscriber holds a column");
                        }
                    }),
                ),
            )
            .expect("the session declares the subscriber");
        *row.lock().unwrap() = Some(declared.id);
        router.send(Command::PushBatch("demo/x", 8));
        let handed = || machine.handed.lock().len();
        sim.reads_until(&engine, "the frame's Pushes", || {
            calls.load(Ordering::SeqCst) + handed() >= 8
        });
        assert_eq!(
            repeats(&engine),
            7,
            "CONTROL: all but the first are repeats"
        );
        assert_eq!(calls.load(Ordering::SeqCst), 3);
        assert_eq!(handed(), 5);
        drop(engine);
    });
}

/// Each repeat of a run names the receive buffer its payload lies in, as a Push read does, so a
/// subscriber that keeps it takes a share rather than copy it. Turned red by a run that hands its
/// repeats with no pool named.
#[cfg(wz_links_lent)]
#[test]
fn each_repeat_names_the_receive_buffer_its_payload_lies_in() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = sim.stand_in(CatchAll::None);
        let engine = sim.open_ip(sim.config());
        let heads = Arc::new(Mutex::new(Vec::<Option<usize>>::new()));
        let into = heads.clone();
        engine
            .declare_entity_on_wire(
                "demo/x",
                WireKey::literal(),
                None,
                wz_capi_port::ListenerAsk::subscriber(
                    Locality::Any,
                    SubscriberSink::shared(move |sample: &SampleRef<'_>| {
                        let at = sample.payload.as_ptr();
                        let head = sample.payload_cell.and_then(|cell| {
                            // SAFETY: the flag of the session's pool, which the cell names.
                            let head = unsafe { cell.head::<crate::arena::LinkCellFlag>(at) };
                            head.map(|head| head.as_ptr() as usize)
                        });
                        into.lock().unwrap().push(head);
                    }),
                ),
            )
            .expect("the session declares the subscriber");
        let mut all = 0;
        let mut send = |command: Command, more: usize| {
            router.send(command);
            all += more;
            sim.reads_until(&engine, "the samples", || {
                heads.lock().unwrap().len() >= all
            });
        };
        send(Command::Push("demo/x", b"v"), 1);
        send(Command::PushBatch("demo/x", 8), 8);
        assert_eq!(
            repeats(&engine),
            8,
            "CONTROL: all but the first are repeats"
        );
        let heads = heads.lock().unwrap();
        // A pool with no other buffer free lends none on: the one link of one thread's.
        assert_eq!(
            heads[0].is_some(),
            cfg!(feature = "threads"),
            "CONTROL: a Push read names its buffer where another is free"
        );
        assert_eq!(heads[1].is_some(), heads[0].is_some());
        assert!(
            heads[1..9].iter().all(|head| *head == heads[1]),
            "one frame's"
        );
    });
}

/// The Pushes a peer names by `ids` in turn, ids of a list it and this session hold that it declares
/// nothing for, have each key told once, and then are handed with none told again, as many as the names a
/// link's read keeps, each heard on the key the list gives its id by the subscriber on `all`: a subscriber
/// more on one of them has every key told anew and reaches both rows, and once it is gone the names stand
/// as before. An id its peer declares another key is read by that one from there on, and one it lets go of
/// by the list, in the frame that learned its name as well. The CONTROL is that
/// each was handed as a repeat. Red on an id of the list told at each message, on a name kept past a move
/// of the rows or past a declaration, and on a row read at another's place.
#[cfg(any(feature = "shared-key-ids", feature = "static-key-ids"))]
pub(super) fn listed_ids_take_turns(
    sim: &Sim,
    router: &super::sim::StandIn,
    engine: &IpEngine,
    ids: &[(ExprId, &'static str)],
    all: &str,
) {
    /// The row that heard each Push and the key it heard it on, in order.
    type Told = Vec<(u8, String)>;
    let heard = Heard::default();
    // The row each key reaches is not the first, so a place read wrong is another's.
    hear(engine, &heard, b'z', "demo/none");
    hear(engine, &heard, b'a', all);
    hear(engine, &heard, b'd', "demo/d");
    let kept = ids[0].1;
    router.send(Command::PushBatch(kept, 2));
    sim.reads_until(engine, "the first two", || heard.lock().unwrap().len() == 2);
    let mut told = vec![(b'a', kept.to_owned()); 2];
    let turn = |told: &mut Told, rows: &dyn Fn(ExprId, &str) -> Told| {
        let named = engine.takes.keys_named.load(Ordering::SeqCst);
        let before = repeats(engine);
        router.send(Command::PushNamed(
            ids.iter().map(|(id, _)| (*id, None)).collect(),
        ));
        for (id, key) in ids {
            told.extend(rows(*id, key));
        }
        sim.reads_until(engine, "the frame", || {
            heard.lock().unwrap().len() >= told.len()
        });
        let each: Vec<_> = heard
            .lock()
            .unwrap()
            .iter()
            .map(|(row, key, _)| (*row, key.clone()))
            .collect();
        assert_eq!(each, *told);
        assert_eq!(repeats(engine) - before, ids.len(), "CONTROL: repeats");
        engine.takes.keys_named.load(Ordering::SeqCst) - named
    };
    let alone = |_: ExprId, key: &str| vec![(b'a', key.to_owned())];
    let (second, both) = (ids[1].0, ids[1].1);
    assert_eq!(turn(&mut told, &alone), ids.len(), "each is told");
    assert_eq!(turn(&mut told, &alone), 0, "each is known");
    let more = hear(engine, &heard, b'b', both);
    let two = |id: ExprId, key: &str| {
        let rows: &[u8] = if id == second { b"ab" } else { b"a" };
        rows.iter().map(|row| (*row, key.to_owned())).collect()
    };
    // A list of the rows is asked again for the first key's by its name kept, the session for none.
    let moved = ids.len() - usize::from(cfg!(wz_pushes_apart));
    assert_eq!(turn(&mut told, &two), moved, "the rows moved");
    let _ = engine.undeclare_entity(more);
    assert_eq!(turn(&mut told, &alone), moved, "and moved again");
    assert_eq!(turn(&mut told, &alone), 0, "each is known");
    router.send(Command::DeclareKeyexpr(second, "demo/d"));
    rests_behind_its_names(sim, engine);
    let other = |id: ExprId, key: &str| {
        if id == second {
            vec![(b'd', "demo/d".to_owned())]
        } else {
            alone(id, key)
        }
    };
    let declared = turn(&mut told, &other);
    assert_eq!(
        declared,
        ids.len(),
        "a declaration may name any of them anew"
    );
    assert_eq!(turn(&mut told, &other), 0, "each is known by either name");
    // A frame that learns a name ends what it stands on, its id declared a key, let go of, or both behind
    // the Pushes: the next frame's are read by what was said last. No name is kept as each but the first
    // begins, so each learns its own.
    let (third, own) = ids[2];
    let frames: [(&[Option<&str>], _, _); 4] = [
        (&[Some("demo/d")], b'a', own),
        (&[None], b'd', "demo/d"),
        (&[Some("demo/none")], b'a', own),
        (&[None, Some("demo/d")], b'z', "demo/none"),
    ];
    for (says, row, key) in frames {
        router.send(Command::PushThenName(third, says));
        told.extend([(row, key.to_owned()), (row, key.to_owned())]);
    }
    sim.reads_until(engine, "the frames that name", || {
        heard.lock().unwrap().len() >= told.len()
    });
    let last = |id: ExprId, key: &str| {
        if id == third {
            vec![(b'd', "demo/d".to_owned())]
        } else {
            other(id, key)
        }
    };
    turn(&mut told, &last);
}

/// The list a session is handed at its open is one whose ids are kept so, its peer announcing the same.
/// Its ids are none its peer declared and none of the build's table.
#[cfg(feature = "shared-key-ids")]
#[test]
fn the_ids_of_a_list_given_at_the_open_take_turns_with_each_key_told_once() {
    use wz_session_core::shared_key_ids::KeyIds;
    let ids: [(ExprId, &'static str); 14] = [
        (40, "lab/rig0/speed"),
        (43, "lab/rig1/speed"),
        (46, "lab/rig2/speed"),
        (49, "lab/rig3/speed"),
        (52, "lab/rig4/speed"),
        (55, "lab/rig5/speed"),
        (58, "lab/rig6/speed"),
        (61, "lab/rig7/speed"),
        (64, "lab/rig8/speed"),
        (67, "lab/rig9/speed"),
        (70, "lab/rig10/speed"),
        (73, "lab/rig11/speed"),
        (76, "lab/rig12/speed"),
        (79, "lab/rig13/speed"),
    ];
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let list = KeyIds::new(ids).expect("a valid list");
        sim.stand_ins_hold(list.clone());
        let router = sim.stand_in(CatchAll::None);
        let config = sim.config();
        let policy = crate::engine::resolve_policy(&config);
        let engine = sim
            .open_ip_keyed(
                super::sim::SESSION_HOST,
                config,
                policy,
                crate::OpenKeyIds::shared(list),
            )
            .expect("the session opens");
        listed_ids_take_turns(&sim, &router, &engine, &ids, "lab/**");
    });
}
