// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A client's ping through a router: a publisher and a subscriber of one session, the session's
//! read task on a thread of its own, and the program's thread putting a round, spinning with no
//! call into the engine until the read task's callback counted the round's answer, and putting
//! the next at once. The router names each key it sends by the id the client declared for it
//! (the receiver's space), as a zenoh router does, and answers a put only once it heard it, so a
//! put that is answered as sent and never reaches the router ends the rounds.
//!
//! And a client's pong: a subscriber whose callback, on the read task, answers each ping with one
//! put, as the pong of that pair of programs does, the router sending the next ping in the turn
//! it read the answer in.
//!
//! The router is the host's stand-in on a real socket: the read task waits on it as the read task
//! of a program does, and the two threads meet as they do in one.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use wz_capi_port::{
    EngineHolder, FanoutError, FilteredPut, OwnPrefix, SessionDrive, SubscriberSink,
};
use wz_session_core::link_restriction::EntityLinks;
use wz_session_core::locality::Locality;
use wz_session_core::session_tables::{own_key::RowAsk, ListenerAsk};
use wz_session_core::sink::SampleRef;
use wz_session_core::wire_id::ExprId;

use super::DoorPut;
use super::{open, CatchAll, Command, Engine, Router, Stages};
use crate::EngineHold;

/// The key the client puts on.
const PING: &str = "test/ping";
/// The key the client hears its answers on.
const PONG: &str = "test/pong";
/// The rounds of one session.
const ROUNDS: usize = 20;
/// The sessions of a run whose answers come at once: each session's first put is the one that
/// names its key and plans the puts after it, and the longest to return.
const SESSIONS: usize = 20;
/// The rounds of the one session of a long run: a program's ping makes thousands in its warm-up,
/// each of them the two threads' meeting again.
const LONG: usize = 20_000;
/// How long a step of a round may take before the run is given up.
const WITHIN: Duration = Duration::from_secs(5);

/// Wait for `done` with no read made here: the session's read task reads.
fn within(what: &str, mut done: impl FnMut() -> bool) {
    let deadline = Instant::now() + WITHIN;
    while !done() {
        assert!(Instant::now() < deadline, "timed out waiting for {what}");
        std::thread::sleep(Duration::from_millis(1));
    }
}

/// How the router tells the client of the subscriber its puts are for.
#[derive(Clone, Copy)]
enum Told {
    /// A declaration of its own on the key's text, with no Interest named.
    Unasked,
    /// The answer a zenoh router gives the client's Interest: the subscriber on the id the client
    /// declared, stamped with the Interest, then the Interest's final.
    #[cfg(feature = "liveliness-get")]
    Answered,
}

/// When the router answers a put.
#[derive(Clone, Copy)]
enum Answers {
    /// Once the test read that the router heard the put, which has returned by then.
    OnceHeard,
    /// In the stand-in's turn that read the put, which the put may not have returned from yet.
    AtOnce,
}

/// The client's side of the rounds on `engine`: its publisher's write filter, the id it
/// declared its subscriber's key by, and the count of the answers its callback heard.
struct Ping {
    filter: wz_capi_port::FilterId,
    /// The id of the Interest the publisher's write filter asked: the one taken after the
    /// publisher's own.
    #[cfg(feature = "liveliness-get")]
    interest: u64,
    #[cfg(feature = "liveliness-get")]
    ping: ExprId,
    pong: ExprId,
    heard: Arc<AtomicUsize>,
}

/// Declare the client's publisher on [`PING`] and its subscriber on [`PONG`] as a program of the
/// pico ABI declares them: the publisher's whole key and its aggregated write filter, which keeps
/// the plain way a put with no options is sent, and the subscriber announced on its key's text
/// with its key declared beside.
fn declare(engine: &Engine) -> Ping {
    let levels = super::levels_to(Locality::Remote);
    let (publisher, loan) = engine
        .declare_row(
            PING,
            super::filter_key(None),
            EntityLinks::ANY,
            RowAsk::WriteFilter(&mut super::publisher_ask(levels, true)),
        )
        .expect("the publisher is declared");
    let ping = super::lent_id(loan);
    assert_ne!(
        ping, 0,
        "CONTROL: the publisher's declaration names its whole key"
    );
    let heard = Arc::new(AtomicUsize::new(0));
    let counted = heard.clone();
    engine
        .declare_row(
            PONG,
            super::own_key(OwnPrefix::NonWild, None),
            EntityLinks::ANY,
            RowAsk::Listener(&mut Some(ListenerAsk::subscriber(
                Locality::Any,
                SubscriberSink::shared(move |_: &SampleRef<'_>| {
                    counted.fetch_add(1, Ordering::SeqCst);
                }),
            ))),
        )
        .expect("the subscriber is declared");
    let pong = engine
        .keyexpr_declarations()
        .into_iter()
        .find_map(|(id, text)| (text == PONG).then_some(id))
        .expect("the subscriber's key is declared");
    Ping {
        filter: publisher.row_id(),
        #[cfg(feature = "liveliness-get")]
        interest: u64::from(
            // SAFETY: the loan is the publisher's row's, which stands for the session.
            unsafe { wz_session_core::session_tables::FilterFacts::beside_loan(loan) }.entity(),
        ) + 1,
        #[cfg(feature = "liveliness-get")]
        ping,
        pong,
        heard,
    }
}

/// The rounds of one session of a client told of its puts' subscriber as `told` says and
/// answered as `answers` says. Each round: one put with no options, which the router must hear;
/// the router's answer on the id the client declared for [`PONG`]; and the program's wait, a
/// spin on the count with no call into the engine, as a program that counts in its callback
/// waits, which ends only on the round's exact count. The next round's put follows the count at
/// once. A put the engine refuses behind a send it found in flight is put again, as the program
/// puts again one that failed. How many puts were so refused.
fn rounds(told: Told, answers: Answers, count: usize) -> usize {
    rounds_read_as(told, answers, count, |_| {})
}

/// [`rounds`] of a session that `read_as` set up before its read task starts.
fn rounds_read_as(
    told: Told,
    answers: Answers,
    count: usize,
    read_as: impl FnOnce(&Engine),
) -> usize {
    let stages = Stages::begin("rounds", "the router's start");
    let router = Router::start(CatchAll::None);
    match told {
        Told::Unasked => {}
        // The stand-in's own answer to the Interest is left out, so the test's answer is the one
        // the client reads: told before the open, whose handshake the stand-in's turns carry, so
        // it is heard before the client's Interest can be.
        #[cfg(feature = "liveliness-get")]
        Told::Answered => router.send(Command::MuteInterests),
    }
    stages.enter("the open and the declarations");
    let engine = open(&router);
    let client = declare(&engine);
    read_as(&engine);
    SessionDrive::start_read_task(&*engine).expect("the session's read task starts");
    stages.enter("the router hearing the Interest and the subscriber");
    within("the router to hear the Interest and the subscriber", || {
        router.seen(|s| s.interests > 0 && !s.subscribers.is_empty())
    });
    assert!(
        engine.write_filter_active(client.filter),
        "CONTROL: nothing matches the publisher yet"
    );
    // The stand-in takes its commands in order, so it answers puts at once from before the
    // declaration that lets the first put through.
    if matches!(answers, Answers::AtOnce) {
        router.send(Command::AnswerPushes(client.pong));
    }
    match told {
        Told::Unasked => router.send(Command::DeclareSubscriber(7, PING)),
        #[cfg(feature = "liveliness-get")]
        Told::Answered => router.send(Command::AnswerSubscriberByAlias(
            client.interest,
            7,
            client.ping,
        )),
    }
    stages.enter("the publisher's write filter opening");
    within("the publisher's write filter to open", || {
        !engine.write_filter_active(client.filter)
    });
    stages.enter("the rounds");
    let mut refused = 0;
    for round in 1..=count {
        stages.at(round);
        loop {
            match engine.put_bare(client.filter, b"ping") {
                FilteredPut::Sent(Ok(_)) => break,
                FilteredPut::Sent(Err(FanoutError::HeldConduit)) => refused += 1,
                put => panic!("round {round}: the put is answered as sent or refused: {put:?}"),
            }
        }
        if matches!(answers, Answers::OnceHeard) {
            let deadline = Instant::now() + WITHIN;
            while router.seen(|s| s.pushes) != round && Instant::now() < deadline {
                std::thread::sleep(Duration::from_millis(1));
            }
            assert_eq!(
                router.seen(|s| s.pushes),
                round,
                "round {round}: the router heard this many puts"
            );
            router.send(Command::PushReceiverAlias(client.pong, b"pong"));
        }
        // The program's wait: a spin on the count, with no call into the engine.
        let deadline = Instant::now() + WITHIN;
        while client.heard.load(Ordering::SeqCst) != round && Instant::now() < deadline {
            std::hint::spin_loop();
        }
        assert_eq!(
            client.heard.load(Ordering::SeqCst),
            round,
            "round {round}: the callback heard this many answers; the router heard {} puts, \
             and {refused} put(s) were refused and put again",
            router.seen(|s| s.pushes),
        );
    }
    assert_eq!(
        router.seen(|s| s.pushes),
        count,
        "the router heard each round's put once"
    );
    stages.enter("the close");
    SessionDrive::close(&*engine);
    refused
}

/// Turned red by a put of the program's thread that is answered as sent and does not reach the
/// router, and by an answer naming the id the client declared that the read task does not hand
/// its callback, or hands it twice.
#[test]
fn a_client_puts_each_round_once_its_read_task_counted_the_last_answer() {
    assert_eq!(rounds(Told::Unasked, Answers::OnceHeard, ROUNDS), 0);
}

/// The same rounds where the publisher's write filter was opened by the answer a zenoh router
/// gives its Interest. Turned red, beside what turns the rounds above red, by a write filter that
/// such an answer opens for the first put alone.
#[cfg(feature = "liveliness-get")]
#[test]
fn a_client_puts_each_round_through_the_filter_its_routers_answer_opened() {
    assert_eq!(rounds(Told::Answered, Answers::OnceHeard, ROUNDS), 0);
}

/// The rounds where each answer comes in the turn the router read the put in, session after
/// session: the read task may read a round's answer, and count it, before the put it answers
/// has returned to the program's thread, and the program's next put may begin while the read
/// task is still in the step that counted. Turned red by an answer read beside a put in flight
/// that is not handed to the callback, and by a put begun beside the read task's step that is
/// answered as sent and written nowhere.
#[test]
fn a_client_puts_each_round_whose_answer_came_before_its_put_returned() {
    for _ in 0..SESSIONS {
        assert_eq!(rounds(Told::Unasked, Answers::AtOnce, ROUNDS), 0);
    }
}

/// The same, through the filter a zenoh router's answer to its Interest opened.
#[cfg(feature = "liveliness-get")]
#[test]
fn a_client_puts_each_round_answered_at_once_through_the_filter_its_router_opened() {
    for _ in 0..SESSIONS {
        assert_eq!(rounds(Told::Answered, Answers::AtOnce, ROUNDS), 0);
    }
}

/// One session's long run of rounds answered at once, as a program's warm-up makes them: the
/// program's thread and the read task meet anew in each. Turned red by a round in thousands
/// whose put is answered as sent and written nowhere, or whose answer is read and not handed to
/// the callback; and by a put refused where the session's one other thread, its read task, is
/// in no send.
#[test]
fn a_client_puts_thousands_of_rounds_each_answered_at_once() {
    assert_eq!(
        rounds(Told::Unasked, Answers::AtOnce, LONG),
        0,
        "no put found a send in flight: the read task sends nothing in these rounds"
    );
}

/// The rounds of a session whose pool's owners all went: a driver that drops each owner the
/// start hands it, as an executor that went drops its tasks, leaves the read task with no owner
/// to give a face to. Each face stays with the seat, which reads it alone, and each answer is
/// read as it comes. A round left to the seat's bound takes a third of the lease, the run ten of
/// them. CONTROL: the same rounds read by the process's pool
/// (`a_client_puts_each_round_whose_answer_came_before_its_put_returned`). Turned red by a seat
/// that leaves a face it could not give an owner to its wait's bound.
#[cfg(all(
    wz_owners,
    feature = "driven-reader",
    feature = "listen",
    feature = "query",
    feature = "queryable"
))]
#[test]
fn a_client_whose_pool_makes_no_owner_has_each_round_read_at_once() {
    const OWNERLESS: usize = 10;
    let pool = Box::leak(Box::new(crate::engine::owners::OwnerPool::new()));
    pool.name(core::num::NonZeroUsize::new(2))
        .expect("the build holds that many owners");
    assert!(
        pool.drive_owners(Box::new(|_owner: Box<dyn wz_capi_port::DrivenOwner>| {})),
        "a pool made here has no driver yet"
    );
    let begun = Instant::now();
    assert_eq!(
        rounds_read_as(Told::Unasked, Answers::AtOnce, OWNERLESS, |engine| {
            engine.use_pool(pool)
        }),
        0
    );
    assert!(
        begun.elapsed() < Duration::from_secs(10),
        "{OWNERLESS} rounds took {:?}",
        begun.elapsed()
    );
}

/// A start of the read task whose pool gets no thread from the host is refused, as zenoh-pico's
/// start is where its thread is refused, and no owner is made after it: the owners are the
/// start's. CONTROL: the same start, the host giving threads, starts and makes the width's
/// owners, which end with the close. Turned red by a start that makes no owner, or one that
/// answers a refused thread as started (`Session::start_reader`).
#[cfg(all(
    wz_owners,
    feature = "listen",
    feature = "query",
    feature = "queryable"
))]
#[test]
fn a_start_whose_pool_gets_no_thread_is_refused() {
    let pool = Box::leak(Box::new(crate::engine::owners::OwnerPool::new()));
    pool.name(core::num::NonZeroUsize::new(2))
        .expect("the build holds that many owners");
    pool.refuse_threads(true);
    let router = Router::start(CatchAll::None);
    let config = super::config(&router);
    let mut policy = crate::engine::resolve_policy(&config);
    policy
        .select_concurrent_reads(wz_session_core::policy::ConcurrentReads::On)
        .expect("a build carrying concurrent-reads admits it on");
    let engine = super::open_with_under(config, policy);
    engine.use_pool(pool);
    assert_eq!(
        SessionDrive::start_read_task(&*engine),
        Err(wz_capi_port::ReadTaskStartRefused::NoThread),
        "no thread, no start"
    );
    assert_eq!(pool.owners_now(), 0, "no owner made");
    pool.refuse_threads(false);
    assert_eq!(
        SessionDrive::start_read_task(&*engine),
        Ok(()),
        "CONTROL: the host gives threads"
    );
    assert_eq!(pool.owners_now(), 2, "the start made the width's owners");
    SessionDrive::close(&*engine);
    within("the owners to end with the close", || {
        pool.owners_now() == 0
    });
}

/// The client's side of a pong on an engine: the id it declared its subscriber's key by, and
/// what its callback counted.
struct Pong {
    filter: wz_capi_port::FilterId,
    ping: ExprId,
    /// The pings the callback was handed.
    heard: Arc<AtomicUsize>,
    /// The answers the callback's put was answered as sent for.
    answered: Arc<AtomicUsize>,
    /// The answers the callback's put was answered anything else for.
    refused: Arc<AtomicUsize>,
}

/// Declare the client's publisher on [`PONG`] and its subscriber on [`PING`], whose callback
/// answers each of the first `count` pings with one put through the publisher, made once, as
/// the program's is.
fn declare_pong(engine: &EngineHold<Engine>, count: usize) -> Pong {
    let levels = super::levels_to(Locality::Remote);
    let (publisher, _) = engine
        .declare_row(
            PONG,
            super::filter_key(None),
            EntityLinks::ANY,
            RowAsk::WriteFilter(&mut super::publisher_ask(levels, true)),
        )
        .expect("the publisher is declared");
    let filter = publisher.row_id();
    let heard = Arc::new(AtomicUsize::new(0));
    let answered = Arc::new(AtomicUsize::new(0));
    let refused = Arc::new(AtomicUsize::new(0));
    let (counted, took, failed) = (heard.clone(), answered.clone(), refused.clone());
    let session = EngineHold::<Engine>::downgrade(engine);
    engine
        .declare_row(
            PING,
            super::own_key(OwnPrefix::NonWild, None),
            EntityLinks::ANY,
            RowAsk::Listener(&mut Some(ListenerAsk::subscriber(
                Locality::Any,
                SubscriberSink::shared(move |_: &SampleRef<'_>| {
                    if counted.fetch_add(1, Ordering::SeqCst) >= count {
                        return;
                    }
                    let Some(engine) = EngineHold::<Engine>::upgrade(&session) else {
                        return;
                    };
                    match engine.put_bare(filter, b"pong") {
                        FilteredPut::Sent(Ok(_)) => took.fetch_add(1, Ordering::SeqCst),
                        _ => failed.fetch_add(1, Ordering::SeqCst),
                    };
                }),
            ))),
        )
        .expect("the subscriber is declared");
    let ping = engine
        .keyexpr_declarations()
        .into_iter()
        .find_map(|(id, text)| (text == PING).then_some(id))
        .expect("the subscriber's key is declared");
    Pong {
        filter,
        ping,
        heard,
        answered,
        refused,
    }
}

/// A client's pong for thousands of pings: its read task hands each ping to the callback, which
/// answers it with one put from inside the call, and the router sends the next ping in the turn
/// it read the answer in, so the next ping can lie in the socket before the read task is back
/// from the step that answered the last. Turned red by a ping the read task read and did not
/// hand to the callback, by a callback's put answered as sent and written nowhere, and by one
/// refused where nothing else of the session sends.
#[test]
fn a_client_answers_thousands_of_pings_each_from_its_callback() {
    let router = Router::start(CatchAll::None);
    let engine = open(&router);
    let client = declare_pong(&engine, LONG);
    SessionDrive::start_read_task(&*engine).expect("the session's read task starts");
    within("the router to hear the Interest and the subscriber", || {
        router.seen(|s| s.interests > 0 && !s.subscribers.is_empty())
    });
    router.send(Command::DeclareSubscriber(7, PONG));
    within("the publisher's write filter to open", || {
        !engine.write_filter_active(client.filter)
    });
    // Each answer the router hears is answered with the next ping; the first is sent here.
    router.send(Command::AnswerPushes(client.ping));
    router.send(Command::PushReceiverAlias(client.ping, b"ping"));
    let counts = || {
        (
            client.heard.load(Ordering::SeqCst),
            client.answered.load(Ordering::SeqCst),
            client.refused.load(Ordering::SeqCst),
            router.seen(|s| s.pushes),
        )
    };
    // The last answer brings one ping more, which the callback counts and leaves unanswered.
    let done = (LONG + 1, LONG, 0, LONG);
    let mut last = counts();
    let mut moved = Instant::now();
    while last != done && moved.elapsed() < WITHIN {
        std::thread::sleep(Duration::from_millis(1));
        let now = counts();
        if now != last {
            last = now;
            moved = Instant::now();
        }
    }
    assert_eq!(
        last, done,
        "the pings the callback heard, the answers its put took and was refused, and the \
         answers the router heard"
    );
    SessionDrive::close(&*engine);
}
