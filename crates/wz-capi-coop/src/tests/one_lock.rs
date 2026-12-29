// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The one-lock form (`wz_one_lock`): a read task beside the program's calls with no face's locks
//! to hold a link's values under. The read holds the session's lock for each step of a link and
//! lets it go only while it hands a record out, so a step waits for whoever holds the session, and
//! a callback finds the session free.
//!
//! The sessions are of the simulated world (`tests::sim`), under each seed of its list. Where a
//! test needs the session held by one thread as another comes to it, the second thread tells that it
//! came to wait (`Takes::before_session_wait`) or that it ended without waiting, and the holder
//! waits for that word, not for a time.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{mpsc, Arc, Mutex};

use wz_capi_port::{SessionDrive, SubscriberSink, WireKey};
use wz_session_core::locality::Locality;
use wz_session_core::publish_options::PublishOptions;
use wz_session_core::sink::SampleRef;

use super::sim::{each_seed, Sim, SimEngine};
use super::CatchAll;
use crate::EngineHold;

/// The reads the second thread makes at most to hand the Push out.
const READS: usize = 64;

/// Have `engine` run `run` once, on the thread that next comes to wait for its session's lock.
fn at_the_next_wait(engine: &SimEngine, run: impl FnOnce() + Send + 'static) {
    engine.takes.before_session_wait.set(Box::new(run));
}

/// Declare a subscriber of `keyexpr` on `engine`, which hands what it hears to `sink`.
fn subscribe(engine: &SimEngine, keyexpr: &str, sink: SubscriberSink) {
    engine
        .declare_entity_on_wire(
            keyexpr,
            WireKey::literal(),
            None,
            wz_capi_port::ListenerAsk::subscriber(Locality::Any, sink),
        )
        .expect("the session declares the subscriber");
}

/// A read made while another thread holds the session's lock comes to wait for it and has taken
/// nothing of the link's input by then, though a Push lies at the link's end; it takes the Push
/// once the lock is let go. The CONTROL is that Push reaching the subscriber by the same reads.
/// Turned red by a read in this form that goes to a link without the session's lock: it ends, or
/// counts the Push as taken, while the session is held (`Session::walk`).
#[test]
fn a_links_step_in_the_one_lock_form_waits_for_the_session() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = sim.stand_in(CatchAll::None);
        let engine = sim.open(sim.config());
        let got = Arc::new(AtomicUsize::new(0));
        let into = got.clone();
        subscribe(
            &engine,
            "demo/**",
            SubscriberSink::shared(move |_: &SampleRef<'_>| {
                into.fetch_add(1, Ordering::SeqCst);
            }),
        );
        sim.rest(&engine);
        router.push("demo/held", b"v");
        router.turn_alone();

        let session: &SimEngine = &engine;
        let heard = &got;
        let reads = || session.takes.pump_reads.load(Ordering::SeqCst);
        let before = reads();
        let (waits, told) = mpsc::channel();
        let ends = waits.clone();
        std::thread::scope(|scope| {
            session.with_session_held(|| {
                at_the_next_wait(session, move || {
                    let _ = waits.send(true);
                });
                scope.spawn(move || {
                    for _ in 0..READS {
                        let _ = SessionDrive::read(session, false);
                        if heard.load(Ordering::SeqCst) > 0 {
                            break;
                        }
                    }
                    let _ = ends.send(false);
                });
                assert_eq!(told.recv(), Ok(true), "the read waits for the session");
                assert_eq!(
                    (reads(), heard.load(Ordering::SeqCst)),
                    (before, 0),
                    "nothing read of the link, and nothing handed out, while it is held"
                );
            });
        });
        assert_eq!(
            heard.load(Ordering::SeqCst),
            1,
            "CONTROL: the Push once the session is let go"
        );
        assert!(reads() > before, "the read that handed it out is counted");
    });
}

/// A subscriber's callback puts on its own session as the read hands it a record, and the put is
/// sent: the read lets the session's lock go while it hands a record out, and takes it again once
/// the callback returns. The CONTROL is the router receiving the put. One thread makes every call,
/// so nothing holds the session but the read. Turned red by a read that holds the session's lock
/// across a record's callbacks (`DirectSink::let_go`): the put comes to wait for the lock its own
/// thread holds.
#[test]
fn a_callback_in_the_one_lock_form_finds_the_session_free() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = sim.stand_in(CatchAll::Held);
        let engine = sim.open(sim.config());
        let sent = Arc::new(Mutex::new(Vec::new()));
        let (into, session) = (sent.clone(), EngineHold::downgrade(&engine));
        subscribe(
            &engine,
            "demo/in/**",
            SubscriberSink::shared(move |_: &SampleRef<'_>| {
                let Some(engine) = session.upgrade() else {
                    return;
                };
                let put = engine.publish_on_wire_all(
                    "demo/out",
                    &WireKey::literal(),
                    b"out",
                    &PublishOptions::put().with_locality(Locality::Remote),
                );
                into.lock().unwrap().push(put.is_ok());
            }),
        );
        sim.rest(&engine);
        at_the_next_wait(&engine, || {
            panic!("a call waits for the session on the one thread there is")
        });
        router.push("demo/in/a", b"in");
        sim.reads_until(&engine, "the callback's put to return", || {
            !sent.lock().unwrap().is_empty()
        });
        assert_eq!(*sent.lock().unwrap(), [true], "the put was taken");
        sim.reads_until(&engine, "CONTROL: the router to receive the put", || {
            router.seen(|s| s.samples.iter().any(|(k, _)| k == "demo/out"))
        });
    });
}

/// A put that may be dropped, made by a publisher's write filter while another thread sends on the
/// session's one face, is dropped behind that send and answers by its session's
/// `send-without-link`: under `accept` it comes to wait for the session to read the key the
/// session's own subscriber is handed it on, and is answered as sent; the CONTROL is `refuse`, under
/// which it ends without waiting, told its drop, and the subscriber is handed nothing. As the
/// send-lock form's (`Session::dropped_answer`). Turned red by a filter's put answered as its drop
/// before its session's rule is asked.
#[cfg(all(
    feature = "local-subscriber",
    feature = "listen",
    wz_held_waits,
    not(wz_in_place)
))]
#[test]
fn a_filters_put_dropped_in_the_one_lock_form_is_answered_by_its_policy() {
    use wz_capi_port::{FanoutError, FilterPlane, FilteredPut, FilteredWrite};
    use wz_session_core::policy::SendWithoutLink;
    use wz_session_core::qos::CongestionControl;

    for without_link in [SendWithoutLink::Refuse, SendWithoutLink::Accept] {
        each_seed(|seed| {
            let sim = Sim::new(seed);
            let _router = sim.stand_in(CatchAll::None);
            let config = sim.config();
            let mut policy = super::delivering_locally(&config);
            policy
                .select_send_without_link(without_link)
                .expect("the test build's domain holds every value");
            let engine = sim.open_under(config, policy);
            let filter = engine
                .declare_write_filter(
                    FilterPlane::Subscribers,
                    "own/dropped",
                    &WireKey::literal(),
                    None,
                    Locality::Any,
                    None,
                )
                .expect("a session with ids left declares")
                .id;
            let got = Arc::new(AtomicUsize::new(0));
            let into = got.clone();
            subscribe(
                &engine,
                "own/**",
                SubscriberSink::shared(move |_: &SampleRef<'_>| {
                    into.fetch_add(1, Ordering::SeqCst);
                }),
            );
            sim.rest(&engine);

            let (session, heard): (&SimEngine, _) = (&engine, &got);
            let (waits, told) = mpsc::channel();
            let ends = waits.clone();
            let (waited, answer) = std::thread::scope(|scope| {
                let (waited, putting) = session.with_session_sending(0, || {
                    at_the_next_wait(session, move || {
                        let _ = waits.send(true);
                    });
                    let putting = scope.spawn(move || {
                        let options =
                            PublishOptions::put().with_congestion_control(CongestionControl::Drop);
                        let write = FilteredWrite::Options(&options);
                        let answer = session.publish_filtered(filter, b"dropped", write);
                        let _ = ends.send(false);
                        answer
                    });
                    let waited = told.recv().expect("the put waits or ends");
                    assert_eq!(heard.load(Ordering::SeqCst), 0, "none while it is held");
                    (waited, putting)
                });
                (waited, putting.join().expect("the put returns"))
            });
            let expected = match without_link {
                SendWithoutLink::Refuse => {
                    (false, FilteredPut::Sent(Err(FanoutError::HeldConduit)), 0)
                }
                _ => (true, FilteredPut::Sent(Ok(1)), 1),
            };
            assert_eq!((waited, answer, heard.load(Ordering::SeqCst)), expected);
        });
    }
}

/// The read keeps the Final of a Request it refused in its face's mark, with no lock and no wait,
/// and sends what the face is owed, beside the program's calls, with the session taken before the
/// face's send place: while this thread holds the session's lock, the keep ends and the send comes
/// to wait for it, and a try of the place under the lock, as every send of an operation makes,
/// finds it free. The CONTROL is the one place found with a link. Turned red by a keep that waits
/// for the session, a send that holds the place as it waits for the session, whose place an
/// operation's send finds held and passes over, or one that takes the place with the session
/// never taken.
#[cfg(feature = "queryable")]
#[test]
fn the_read_takes_the_session_before_a_faces_place() {
    let refused = wz_session_core::query_plane::UnsentFinal::of(
        0,
        7,
        0,
        wz_session_core::sample::QosLevel::DEFAULT,
    );
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let _router = sim.stand_in(CatchAll::None);
        let engine = sim.open(sim.config());
        sim.rest(&engine);
        let session: &SimEngine = &engine;
        // In the read's order: the Final is kept, then sent as what its face is owed.
        let steps: [&(dyn Fn() + Sync); 2] = [&|| session.keeps_refused_final(refused), &|| {
            session.sends_owed_at(0)
        }];
        let found = steps.map(|step| {
            let (waits, told) = mpsc::channel();
            let ends = waits.clone();
            at_the_next_wait(session, move || {
                let _ = waits.send(true);
            });
            std::thread::scope(|scope| {
                let mut waited = None;
                let places = session.places_under_the_session(|| {
                    scope.spawn(move || {
                        step();
                        let _ = ends.send(false);
                    });
                    waited = told.recv().ok();
                });
                (waited, places)
            })
        });
        assert_eq!(
            found,
            [(Some(false), (0, 1)), (Some(true), (0, 1))],
            "whether each waited for the session, and the places found held and free under it"
        );
    });
}

/// A subscriber's row handed a record as the one-lock read hands it out: every part as it was
/// offered, read where it lies.
mod rows {
    use std::sync::{Arc, Mutex};

    use wz_capi_port::SubscriberSink;
    use wz_session_core::key_arena::{KeyArena, KeyRef, KeySpace};
    use wz_session_core::limits::SessionLimits;
    use wz_session_core::reliability::Reliability;
    use wz_session_core::sample::{QosLevel, SampleKind, SourceInfo};
    use wz_session_core::sink::SampleRef;

    use crate::engine::SubscriberRow;

    /// A subscriber's row handing what it hears to `sink`, the timestamp shown when `expose`.
    fn row(sink: SubscriberSink, expose: bool) -> SubscriberRow<wz_capi_port::PortCallbacks> {
        SubscriberRow::<wz_capi_port::PortCallbacks>::new(sink, expose)
    }

    /// Hand `sample` to `row` as the session's dispatch hands it to a subscriber's row.
    fn hand(row: &SubscriberRow<wz_capi_port::PortCallbacks>, sample: &SampleRef<'_>) {
        row.hand(sample);
    }

    /// A put whose payload, attachment, encoding schema and timestamp id lie in `datagram` (its
    /// first 7, 3, 4 and 3 bytes), at the data priority, with `source` beside it.
    fn whole<'d>(datagram: &'d [u8], source: &'d SourceInfo) -> SampleRef<'d> {
        SampleRef {
            qos: Some(QosLevel::from_raw(5)),
            attachment: Some(&datagram[7..10]),
            source_info: Some(source.view()),
            timestamp: Some((42, &datagram[14..17])),
            encoding: Some((7, Some(&datagram[10..14]))),
            ..SampleRef::new(
                "demo/a",
                &datagram[..7],
                SampleKind::Put,
                Reliability::BestEffort,
            )
        }
    }

    /// A sample with every part, each lying in the datagram a link lends, is handed to its
    /// subscriber with every part as it was offered, its payload read where it lies. Turned red by
    /// a part the row drops, or a payload it reads anywhere but where it lies.
    #[test]
    fn a_lent_sample_is_handed_with_every_part_where_it_lies() {
        type Seen = (
            String,
            Vec<u8>,
            Option<Vec<u8>>,
            Option<(u32, Option<Vec<u8>>)>,
            usize,
        );
        let source = SourceInfo::new(&[9, 9], 3, 4);
        let datagram = *b"payloadatttext\x01\x02\x03";
        let seen: Arc<Mutex<Vec<Seen>>> = Arc::default();
        let rest: Arc<Mutex<Vec<String>>> = Arc::default();
        let row = {
            let (seen, rest, source) = (seen.clone(), rest.clone(), source.clone());
            row(
                SubscriberSink::shared(move |view: &SampleRef<'_>| {
                    seen.lock().unwrap().push((
                        view.keyexpr.to_owned(),
                        view.payload.to_vec(),
                        view.attachment.map(<[u8]>::to_vec),
                        view.encoding
                            .map(|(id, schema)| (id, schema.map(<[u8]>::to_vec))),
                        view.payload.as_ptr() as usize,
                    ));
                    let mut rest = rest.lock().unwrap();
                    if view.kind != SampleKind::Put {
                        rest.push("kind".to_owned());
                    }
                    if view.reliability != Reliability::BestEffort {
                        rest.push("reliability".to_owned());
                    }
                    if view.qos != Some(QosLevel::from_raw(5)) {
                        rest.push("qos".to_owned());
                    }
                    if view.timestamp != Some((42, &[1u8, 2, 3][..])) {
                        rest.push("timestamp".to_owned());
                    }
                    if view.source_info != Some(source.view()) {
                        rest.push("source info".to_owned());
                    }
                }),
                true,
            )
        };
        hand(&row, &whole(&datagram, &source));
        assert_eq!(
            *seen.lock().unwrap(),
            [(
                "demo/a".to_owned(),
                b"payload".to_vec(),
                Some(b"att".to_vec()),
                Some((7, Some(b"text".to_vec()))),
                datagram.as_ptr() as usize
            )]
        );
        assert_eq!(
            *rest.lock().unwrap(),
            Vec::<String>::new(),
            "every part as offered"
        );
    }

    /// A subscriber that does not see timestamps is handed the sample with no timestamp, and every
    /// other part as it was offered; one that sees them, handed the same record, is handed the
    /// timestamp. Turned red by a row that shows a timestamp it was declared not to see, or hides
    /// another part with it.
    #[test]
    fn a_row_that_sees_no_timestamp_is_handed_every_other_part() {
        type Seen = (bool, Option<Vec<u8>>, Option<(u32, Option<Vec<u8>>)>, bool);
        let source = SourceInfo::new(&[9, 9], 3, 4);
        let datagram = *b"payloadatttext\x01\x02\x03";
        let sample = whole(&datagram, &source);
        let seen: Arc<Mutex<Vec<Seen>>> = Arc::default();
        let noting = |expose| {
            let seen = seen.clone();
            row(
                SubscriberSink::shared(move |view: &SampleRef<'_>| {
                    seen.lock().unwrap().push((
                        view.timestamp.is_some(),
                        view.attachment.map(<[u8]>::to_vec),
                        view.encoding
                            .map(|(id, schema)| (id, schema.map(<[u8]>::to_vec))),
                        view.source_info.is_some(),
                    ));
                }),
                expose,
            )
        };
        let (shown, hidden) = (noting(true), noting(false));
        hand(&shown, &sample);
        hand(&hidden, &sample);
        let (attachment, encoding) = (Some(b"att".to_vec()), Some((7u32, Some(b"text".to_vec()))));
        assert_eq!(
            *seen.lock().unwrap(),
            [
                (true, attachment.clone(), encoding.clone(), true),
                (false, attachment, encoding, true)
            ]
        );
    }

    /// A key arena of 256 bytes the test leaks, so it outlives every key of the test.
    fn key_space() -> KeySpace {
        let layout = std::alloc::Layout::new::<KeyArena<256>>();
        // SAFETY: the layout is of a type of some bytes.
        let block = unsafe { std::alloc::alloc_zeroed(layout) }.cast::<KeyArena<256>>();
        // SAFETY: the zeroed block is a key arena not yet opened (`ZeroEmpty`), and it is never
        // given back, so it lives as long as the test.
        let arena = unsafe { block.as_mut() }.expect("the test allocator answers");
        // SAFETY: the arena is leaked, so it neither moves nor is given back, and nothing but the
        // space reaches it; it gave no space before.
        unsafe { arena.space(SessionLimits::defaults().max_keyexpr_bytes_held()) }
    }

    /// A put of no payload whose keyexpr is the whole text of `key`, as a peer's alias read where
    /// its row keeps it is.
    fn held_sample(key: &KeyRef) -> SampleRef<'_> {
        SampleRef {
            held: Some(key),
            ..SampleRef::new(key.as_str(), &[], SampleKind::Put, Reliability::BestEffort)
        }
    }

    /// A key a sample names by a row of the session's key arena is read where the row's block lies,
    /// by every subscriber handed it, with no copy of it made. Turned red by a row that copies the
    /// key it hands on.
    #[test]
    fn a_held_key_is_read_where_its_block_lies() {
        let keys = key_space();
        let seen: Arc<Mutex<Vec<(String, usize)>>> = Arc::default();
        let noting = || {
            let seen = seen.clone();
            row(
                SubscriberSink::shared(move |sample: &SampleRef<'_>| {
                    let key = sample.keyexpr;
                    seen.lock()
                        .unwrap()
                        .push((key.to_owned(), key.as_ptr() as usize));
                }),
                true,
            )
        };
        let (first, second) = (noting(), noting());
        let key = keys.key("demo/alias").expect("room");
        let at = key.as_str().as_ptr() as usize;
        let sample = held_sample(&key);
        hand(&first, &sample);
        hand(&second, &sample);
        assert_eq!(
            *seen.lock().unwrap(),
            [("demo/alias".to_owned(), at), ("demo/alias".to_owned(), at)],
            "each subscriber reads the key where the block lies"
        );
    }
}

/// The word the one-lock form's sessions keep their dues in, as its lock kind names it.
type FormWord = <crate::form::SessionLock as wz_runtime_coop::sync::LockKind>::Word;

/// A word of the one-lock form written under the session's lock and read by a thread that holds
/// nothing, as a read working out its wait reads a link's due, is read whole: each value written
/// carries its own count in both halves, and every value read has the two halves equal and never
/// goes back. The CONTROL is the reader having read the writer's last value. Turned red by a word
/// of two halves read with no order between them, and, at compile time, by a word that is a cell
/// (`form::UnderCoreLock`'s holders, `HeldUnderOneLock`), which no thread but its holder may load.
#[test]
fn the_one_lock_forms_word_is_read_whole_beside_its_writer() {
    use wz_session_core::runtime_cell::WordCell;
    fn crosses<T: Send + Sync>() {}
    crosses::<FormWord>();
    const WRITES: u64 = 200_000;
    let pair = |count: u64| (count << 32) | count;
    let word = Arc::new(<FormWord as WordCell>::new(pair(0)));
    let writer = {
        let word = word.clone();
        std::thread::spawn(move || {
            for count in 1..=WRITES {
                word.store(pair(count), Ordering::Release);
            }
        })
    };
    let mut last = 0u64;
    while last < WRITES {
        let read = word.load(Ordering::Acquire);
        let (high, low) = (read >> 32, read & u64::from(u32::MAX));
        assert_eq!(high, low, "a value read whole: {read:#x}");
        assert!(
            low >= last,
            "a value read never goes back: {low} after {last}"
        );
        last = low;
    }
    writer.join().expect("the writer ends");
    assert_eq!(
        last, WRITES,
        "CONTROL: the reader read the writer's last value"
    );
}
