// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The one-lock form (`wz_one_lock`): a read task beside the program's calls with no face's locks
//! to hold a link's values under. The read holds the session's lock for each step of a link and
//! lets it go only while it hands a record out, so a step waits for whoever holds the session, and
//! a callback finds the session free.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use wz_capi_port::{SessionDrive, SubscriberSink, WireKey};
use wz_session_core::locality::Locality;
use wz_session_core::publish_options::PublishOptions;
use wz_session_core::sink::SampleRef;

use super::{open, until, CatchAll, Command, Engine, Router};
use crate::{EngineHandle, EngineHold};

/// Wait on the test's thread, with the read task stepping the session, until `done`, for at
/// most five seconds.
fn until_seen(what: &str, done: impl Fn() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(5);
    while !done() {
        assert!(Instant::now() < deadline, "timed out waiting for {what}");
        std::thread::sleep(Duration::from_millis(1));
    }
}

/// A Push the router sends while the test's thread holds the session's lock is not read: the read
/// task's step of the link waits for the session, and takes the Push once the lock is let go.
/// The CONTROL is the same Push reaching the subscriber after. Turned red by a step of the link
/// in this form that reads its input without the session's lock (`Session::walk`).
#[test]
fn a_links_step_in_the_one_lock_form_waits_for_the_session() {
    let router = Router::start(CatchAll::None);
    let engine = open(&router);
    let got = Arc::new(AtomicUsize::new(0));
    let into = got.clone();
    engine
        .declare_entity_on_wire(
            "demo/**",
            WireKey::literal(),
            None,
            wz_capi_port::EntityOrder::subscriber(
                Locality::Any,
                SubscriberSink::shared(move |_: &SampleRef<'_>| {
                    into.fetch_add(1, Ordering::SeqCst);
                }),
            ),
        )
        .expect("the session declares the subscriber");
    until(&engine, "the router to see the subscriber", || {
        router.seen(|s| s.declares >= 1)
    });
    SessionDrive::start_read_task(&*engine).expect("a read task");
    let reads = || engine.takes.pump_reads.load(Ordering::SeqCst);
    let before = engine.with_session_held(|| {
        let before = reads();
        router.send(Command::Push("demo/held", b"v"));
        std::thread::sleep(Duration::from_millis(300));
        assert_eq!(
            reads(),
            before,
            "no step read the link while the session was held"
        );
        assert_eq!(got.load(Ordering::SeqCst), 0, "nothing was handed out");
        before
    });
    until_seen("CONTROL: the push once the session is let go", || {
        got.load(Ordering::SeqCst) == 1
    });
    assert!(
        reads() > before,
        "the step that handed it out read the link"
    );
    router.send(Command::Close);
    SessionDrive::close(&*engine);
}

/// A subscriber's callback on the read task puts on its own session, and the put is sent: the read
/// lets the session's lock go while it hands a record out, and takes it again once the callback
/// returns. The CONTROL is the router receiving the put. Turned red by a read that holds the
/// session's lock across a record's callbacks (`DirectSink::let_go`), where the put would wait
/// for the lock its own thread holds.
#[test]
fn a_callback_in_the_one_lock_form_finds_the_session_free() {
    let router = Router::start(CatchAll::Held);
    let engine = open(&router);
    let watched: Arc<OnceLock<EngineHandle<Engine>>> = Arc::default();
    let sent = Arc::new(Mutex::new(Vec::new()));
    let sink = {
        let (watched, sent) = (watched.clone(), sent.clone());
        SubscriberSink::shared(move |_: &SampleRef<'_>| {
            let Some(engine) = watched.get().and_then(EngineHandle::upgrade) else {
                return;
            };
            let put = engine.publish_on_wire_all(
                "demo/out",
                &WireKey::literal(),
                b"out",
                &PublishOptions::put().with_locality(Locality::Remote),
            );
            sent.lock().unwrap().push(put.is_ok());
        })
    };
    let _ = watched.set(EngineHold::downgrade(&engine));
    engine
        .declare_entity_on_wire(
            "demo/in/**",
            WireKey::literal(),
            None,
            wz_capi_port::EntityOrder::subscriber(Locality::Any, sink),
        )
        .expect("the session declares the subscriber");
    until(&engine, "the router to see the subscriber", || {
        router.seen(|s| s.declares >= 1)
    });
    SessionDrive::start_read_task(&*engine).expect("a read task");
    router.send(Command::Push("demo/in/a", b"in"));
    until_seen("the callback's put to return", || {
        !sent.lock().unwrap().is_empty()
    });
    assert_eq!(*sent.lock().unwrap(), [true], "the put was taken");
    until_seen("CONTROL: the router to receive the put", || {
        router.seen(|s| s.samples.iter().any(|(k, _)| k == "demo/out"))
    });
    router.send(Command::Close);
    SessionDrive::close(&*engine);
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
    let router = Router::start(CatchAll::None);
    let engine = open(&router);
    let refused = wz_session_core::query_plane::UnsentFinal::of(
        0,
        7,
        0,
        wz_session_core::sample::QosLevel::DEFAULT,
    );
    // In the read's order: the Final is kept, then sent as what its face is owed.
    let steps: [&(dyn Fn() + Sync); 2] = [&|| engine.keeps_refused(refused), &|| {
        engine.sends_owed_at(0)
    }];
    let found = steps.map(|step| {
        let (waits, told) = std::sync::mpsc::channel();
        let ends = waits.clone();
        *engine
            .takes
            .before_session_wait
            .lock()
            .expect("the hook's lock") = Some(Box::new(move || {
            let _ = waits.send(true);
        }));
        std::thread::scope(|scope| {
            let mut waited = None;
            let places = engine.places_under_the_session(|| {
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
    router.send(Command::Close);
    SessionDrive::close(&*engine);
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
            source_info: Some(source),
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
                    if view.source_info != Some(&source) {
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

/// A bound over the links' dues that one thread lowers as it arms each due while another thread
/// writes the bound anew from the dues, as a waiting read with nothing held walks them in the
/// one-lock form, is never left past a due armed: each write of the bound compares the word it
/// read. The CONTROL is the bound of the same dues walked alone. Turned red by a word whose
/// compare and write are two steps another thread's write falls between, which loses a lowering.
#[test]
fn a_bound_lowered_beside_a_walk_of_the_one_lock_form_stands_at_no_due_past() {
    use wz_session_core::session_timers::{SessionTimers, TimerEntry, NEVER};
    const DUES: usize = 64;
    const ROUNDS: u64 = 200;
    struct Dues {
        bound: SessionTimers<FormWord>,
        entries: Vec<TimerEntry<FormWord>>,
    }
    let dues = Arc::new(Dues {
        bound: SessionTimers::new(),
        entries: (0..DUES).map(|_| TimerEntry::never()).collect(),
    });
    let earliest = |dues: &Dues| {
        dues.entries
            .iter()
            .map(TimerEntry::at_us)
            .min()
            .unwrap_or(NEVER)
    };
    for round in 0..ROUNDS {
        let walker = {
            let dues = dues.clone();
            std::thread::spawn(move || {
                for _ in 0..DUES {
                    let _ = dues.bound.walk(|| earliest(&dues));
                }
            })
        };
        let base = (ROUNDS - round) * 1_000_000;
        for (at, entry) in dues.entries.iter().enumerate() {
            dues.bound.arm(entry, base + (DUES - at) as u64);
        }
        walker.join().expect("the walker ends");
        assert!(
            dues.bound.next_us() <= earliest(&dues),
            "round {round}: the bound {} stands past the earliest due {}",
            dues.bound.next_us(),
            earliest(&dues)
        );
    }
    assert_eq!(
        dues.bound.walk(|| earliest(&dues)),
        earliest(&dues),
        "CONTROL: a walk alone writes the earliest due"
    );
}
