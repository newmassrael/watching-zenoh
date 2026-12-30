// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What a thread that does not drive a session sends on its group past what the group's link holds:
//! that thread may not call the program, so the link holds what it was told it took until the drive
//! thread's next step, as a link to one peer does.

use wz_capi_port::{GetOf, GetOrder, ListenerAsk, QueryRow, ReplyCallback};
use wz_session_core::frame_encode::encode_frame_with_request;
use wz_session_core::query_sink::{AnswerParts, ReplyFrom};
use wz_session_core::request_build::build_request_query;

use super::*;
use crate::tests::app_step::{elsewhere, this_thread};
use crate::tests::group_stack::source;
use crate::tests::group_wire::beacon;

/// The member whose query the session answers, known to it by its beacon alone.
const ASKS: u8 = 7;

/// What comes before the number of a message in its key.
const HEAD: &str = "demo/held/";

/// The key of the message numbered `nth`, `more` bytes longer than one that is told apart.
fn key_of(nth: usize, more: usize) -> String {
    format!("{HEAD}{nth:04}{}", "k".repeat(more))
}

/// The numbers of the messages in `datagrams`, in their order.
fn numbers_in(datagrams: &[Vec<u8>]) -> Vec<usize> {
    let head = HEAD.as_bytes();
    let of = |datagram: &Vec<u8>| -> Vec<usize> {
        let keys = datagram.windows(head.len() + 4);
        keys.filter_map(|key| key.strip_prefix(head))
            .map(|digits| core::str::from_utf8(digits).ok()?.parse().ok())
            .map(|number| number.expect("a number of the test's"))
            .collect()
    };
    datagrams.iter().flat_map(of).collect()
}

/// A message another thread sends: whether the session answers that it took the one of a number.
type Sends<'a> = &'a dyn Fn(&Engine, usize) -> bool;

/// Have another thread send `many` messages by `sends` between two steps, and hold the session to
/// its word: each message it answered it took leaves in the next step, in their order and with
/// nothing of the others, and those it refused are the last ones, each counted lost once. CONTROL:
/// more than one batch was sent, so some are refused, and none leaves before the step.
fn what_was_taken_leaves(member: &Member, many: usize, case: &str, sends: Sends<'_>) {
    let step = || {
        let _ = member.engine.step_reported(0).expect("the member steps");
    };
    step();
    for round in 0..3 {
        let case = format!("{case}, round {round}");
        let numbers = many * round..many * (round + 1);
        let before = member.stack.took.lock().unwrap().len();
        let lost = member.lost();
        let took: Vec<bool> = numbers
            .clone()
            .map(|nth| elsewhere(|| sends(&member.engine, nth)))
            .collect();
        assert_eq!(
            member.stack.took.lock().unwrap().len(),
            before,
            "CONTROL: {case}"
        );
        let held = took.iter().take_while(|took| **took).count();
        assert!(held > 0, "{case}: none was taken");
        assert!(!took[held..].contains(&true), "{case}: {took:?}");
        step();
        let left = numbers_in(&member.stack.took.lock().unwrap()[before..]);
        let whole: Vec<usize> = numbers.take(held).collect();
        assert_eq!(left, whole, "{case}: {held} were taken");
        assert!(held < many, "CONTROL: {case}: the batch fills");
        let refused = u64::try_from(many - held).expect("a count of the test's");
        assert_eq!(member.lost() - lost, refused, "{case}: {held} were taken");
        for _ in 0..4 {
            step();
        }
        let left = numbers_in(&member.stack.took.lock().unwrap()[before..]);
        assert_eq!(left, whole, "{case}: nothing more leaves");
    }
}

/// A member its test's thread steps, for `run`.
fn stepped(run: impl Fn(&Member)) {
    each_seed(|seed| {
        let member = Member::over(seed, Some(this_thread));
        hears(&member, &beacon(ASKS));
        run(&member);
        SessionDrive::close(&*member.engine);
        member.transport.end_drive(this_thread());
    });
}

/// Hand `member` the `datagram` of the member that asks, and step it.
fn hears(member: &Member, datagram: &[u8]) {
    let link = member.stack.link.lock().unwrap().expect("the group joined");
    member
        .transport
        .received(link, datagram, Some(&source(ASKS)))
        .expect("the transport takes the datagram");
    let _ = member.engine.step_reported(0).expect("the member steps");
}

/// Publish on the key numbered `nth` as `options` says: whether the session took it.
fn publishes(
    engine: &Engine,
    nth: usize,
    more: usize,
    payload: &[u8],
    options: PublishOptions<'_>,
    congestion: CongestionControl,
) -> bool {
    let options = options
        .with_locality(Locality::Remote)
        .with_congestion_control(congestion);
    engine
        .publish_on_wire_all(&key_of(nth, more), &WireKey::literal(), payload, &options)
        .is_ok()
}

/// Two puts of a thousand bytes, five of three hundred, four hundred of five and a dozen under long
/// keys, more than a batch each: those the session took leave in the next step, and the ones past the batch alone are
/// refused. Turned red by a put refused for want of room that lets go of the batch its link holds
/// (`AppGroupSocket::new` that keeps none for the program's step).
#[test]
fn puts_of_another_thread_past_a_batch_leave_the_group_what_it_took() {
    for (bytes, many, more) in [(1_000, 2, 0), (300, 5, 0), (5, 400, 0), (5, MANY, LONG)] {
        for (congestion, ..) in CLASSES {
            stepped(|member| {
                let case = format!("{many} of {bytes} bytes, {congestion:?}");
                let payload = vec![0x2e; bytes];
                what_was_taken_leaves(member, many, &case, &|engine, nth| {
                    publishes(
                        engine,
                        nth,
                        more,
                        &payload,
                        PublishOptions::put(),
                        congestion,
                    )
                });
            });
        }
    }
}

/// The puts another thread's calls were told taken leave as the session closes with no step between, in
/// their order and ahead of nothing lost. CONTROL: more than a batch was put, so some are refused, and
/// none leaves before the close. Turned red by a close that lets go of the batch its group's link holds.
#[test]
fn a_close_sends_the_group_what_another_thread_put() {
    for (congestion, ..) in CLASSES {
        each_seed(|seed| {
            let member = Member::over(seed, Some(this_thread));
            let _ = member.engine.step_reported(0).expect("the member steps");
            let before = member.stack.took.lock().unwrap().len();
            let took: Vec<bool> = (0..MANY)
                .map(|nth| {
                    let options = PublishOptions::put();
                    elsewhere(|| publishes(&member.engine, nth, LONG, b"held", options, congestion))
                })
                .collect();
            let held = took.iter().take_while(|took| **took).count();
            assert!((1..MANY).contains(&held), "CONTROL: {took:?}");
            assert!(!took[held..].contains(&true), "{took:?}");
            assert_eq!(member.stack.took.lock().unwrap().len(), before, "CONTROL");
            SessionDrive::close(&*member.engine);
            let left = numbers_in(&member.stack.took.lock().unwrap()[before..]);
            let whole: Vec<usize> = (0..held).collect();
            assert_eq!(left, whole, "{congestion:?}");
            member.transport.end_drive(this_thread());
        });
    }
}

/// How many messages of each kind are sent under long keys, and how many bytes longer their keys are,
/// so they fill more than a batch.
const MANY: usize = 12;
const LONG: usize = 116;

/// Deletes and gets past a batch, as the puts above.
#[test]
fn deletes_and_gets_of_another_thread_past_a_batch_leave_the_group_what_it_took() {
    for (congestion, ..) in CLASSES {
        stepped(|member| {
            let case = format!("deletes, {congestion:?}");
            what_was_taken_leaves(member, MANY, &case, &|engine, nth| {
                publishes(engine, nth, LONG, &[], PublishOptions::del(), congestion)
            });
        });
    }
    stepped(|member| {
        what_was_taken_leaves(member, MANY, "gets", &|engine, nth| {
            let options = crate::tests::get::remote_get();
            let (key, literal) = (key_of(nth, LONG), WireKey::literal());
            let order = GetOrder::plain(&key, &literal, GetOf::Query(options.ask()));
            let issued = engine.issue_get(&order, None, ReplyCallback::shared(|_| {}));
            issued.is_ok_and(|links| links > 0)
        });
    });
}

/// The declarations of another thread, which a session never refuses, all leave in the next step in
/// their order: those the batch held, and behind them all that stand, told again for the ones past
/// it. CONTROL: more than a batch was declared, so some were told again. Turned red as the puts above
/// are.
#[test]
fn declarations_of_another_thread_past_a_batch_all_leave_the_group() {
    stepped(|member| {
        let before = member.stack.took.lock().unwrap().len();
        elsewhere(|| {
            for nth in 0..MANY {
                let (key, ask) = (key_of(nth, LONG), ListenerAsk::token(()));
                member
                    .engine
                    .declare_entity_on_wire(&key, WireKey::literal(), None, ask)
                    .expect("a session refuses no token");
            }
        });
        assert_eq!(member.stack.took.lock().unwrap().len(), before, "CONTROL");
        let _ = member.engine.step_reported(0).expect("the member steps");
        let left = numbers_in(&member.stack.took.lock().unwrap()[before..]);
        let again = left.len().checked_sub(MANY).expect("each of them left");
        assert!((1..MANY).contains(&again), "CONTROL: {left:?}");
        let whole: Vec<usize> = (0..again).chain(0..MANY).collect();
        assert_eq!(left, whole);
    });
}

/// The replies another thread makes to a member's query past a batch, as the puts above.
#[test]
fn replies_of_another_thread_past_a_batch_leave_the_group_what_it_took() {
    stepped(|member| {
        let kept: Arc<Mutex<Option<QueryRow>>> = Arc::default();
        let slot = Arc::clone(&kept);
        let every = format!("{HEAD}**");
        crate::tests::queryable::declare(&member.engine, &every, move |engine, _query, row| {
            *slot.lock().unwrap() = engine.keep_query(row).expect("room to keep the query");
        });
        let key = wz_session_core::wire_key::WireKey::from_parts(0, Some(&every));
        let asked = build_request_query(5, key.expect("a key")).expect("a query");
        hears(member, &encode_frame_with_request(0, asked, true));
        let row = kept.lock().unwrap().take().expect("the kept query");
        what_was_taken_leaves(member, MANY, "replies", &|engine, nth| {
            let key = key_of(nth, LONG);
            let answer = AnswerParts::keyed(&key, b"reply");
            let answer = (&answer).into();
            engine
                .reply_query(row, &key, &answer, ReplyFrom::default())
                .is_ok()
        });
        member.engine.release_query(row);
    });
}
