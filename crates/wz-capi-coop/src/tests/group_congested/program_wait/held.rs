// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What a thread that does not drive a session sends on its group past what the group's link holds:
//! that thread may not call the program, so the link holds what it was told it took until the drive
//! thread's next step, as a link to one peer does.

use wz_capi_port::{GetOf, GetOrder, ListenerAsk, QueryRow, ReplyCallback};
use wz_session_core::frame_encode::encode_frame_with_request;
use wz_session_core::network_message::NetworkMessage;
use wz_session_core::query_sink::{AnswerParts, ReplyFrom};
use wz_session_core::request_build::build_request_query;

use super::*;
use crate::tests::group_stack::source;
use crate::tests::group_wire::{beacon, walk_datagram};
use crate::tests::program_thread::{elsewhere, this_thread};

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

type Engine = EngineOver<Links>;

/// A message another thread sends: whether the session answers that it took the one of a number.
type Sends<'a> = &'a dyn Fn(&Engine, usize) -> bool;

/// Have another thread send `many` messages by `sends` between two steps, and hold the session to
/// its word: each message it answered it took leaves in the next step, in their order and with
/// nothing of the others, and those it refused are the last ones, each counted lost once where
/// `counted` and never otherwise. CONTROL: more than one batch was sent, so some are refused, and none
/// leaves before the step.
fn what_was_taken_leaves(
    member: &Member,
    many: usize,
    case: &str,
    counted: bool,
    sends: Sends<'_>,
) {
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
        let refused = if counted { many - held } else { 0 };
        let refused = u64::try_from(refused).expect("a count of the test's");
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

/// Whether a put under `congestion` that no link took is counted lost: one that may not be dropped is
/// its program's to make again.
fn counts(congestion: CongestionControl) -> bool {
    matches!(congestion, CongestionControl::Drop)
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
                what_was_taken_leaves(member, many, &case, counts(congestion), &|engine, nth| {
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

/// The bytes of a put its group's link holds no more than a part of at once, and how many times it is
/// made again at most, a step after each.
const PAST_THE_RING: usize = 5_000;
const AGAIN: usize = 8;

/// Hold `datagrams` to one put of [`PAST_THE_RING`] bytes `byte`, sent in fragments once and whole: one
/// number after another, the last of them alone the end.
fn one_put_in_fragments(case: &str, byte: u8, datagrams: &[Vec<u8>]) {
    let (mut numbers, mut goes_on, mut bytes) = (Vec::new(), Vec::new(), 0);
    for datagram in datagrams {
        if let Ok(InboundFrame::Fragment {
            sn, more, payload, ..
        }) = parse_inbound(datagram)
        {
            numbers.push(sn);
            goes_on.push(more);
            bytes += payload.iter().filter(|at| **at == byte).count();
        }
    }
    assert!(
        numbers.windows(2).all(|pair| pair[1] == pair[0] + 1),
        "{case}: {numbers:?}"
    );
    let end = goes_on.iter().position(|more| !more);
    assert_eq!(end, goes_on.len().checked_sub(1), "{case}: {goes_on:?}");
    assert_eq!(bytes, PAST_THE_RING, "{case}");
}

/// A put of another thread that no batch holds is refused at the fragment its group's link has no room
/// for, and the same put made again after a step goes on from there, so it leaves once and whole over
/// the steps it takes; each refusal is counted where the put may be dropped. One its program gives up
/// holds nothing up: a short put after it is taken, and leaves a long one after that whole. CONTROL: the
/// first was refused before it was taken. Turned red by a refusal that cuts the chain the group's link
/// keeps (`Session::groups_until_room` making its last pass at once), under which no step ends the put.
#[test]
fn a_put_past_the_ring_of_another_thread_goes_on_to_the_group_where_it_stopped() {
    for (congestion, ..) in CLASSES {
        stepped(|member| {
            let step = || {
                let _ = member.engine.step_reported(0).expect("the member steps");
            };
            let took = |from: usize| member.stack.took.lock().unwrap()[from..].to_vec();
            let put = |byte: u8, len: usize| {
                let said = elsewhere(|| put_by(&member.engine, &vec![byte; len], congestion));
                step();
                said.is_ok()
            };
            let refusals = |byte: u8| (0..AGAIN).position(|_| put(byte, PAST_THE_RING));
            step();
            let case = format!("{congestion:?}");
            let (before, lost) = (took(0).len(), member.lost());
            let refused = refusals(0xa7).expect("the steps end the put");
            assert_ne!(refused, 0, "CONTROL: {case}");
            one_put_in_fragments(&case, 0xa7, &took(before));
            let counted = if counts(congestion) { refused } else { 0 };
            let counted = u64::try_from(counted).expect("a count of the test's");
            assert_eq!(member.lost() - lost, counted, "{case}");

            assert!(!put(0xb8, PAST_THE_RING), "CONTROL: {case}: given up");
            assert!(put(0xc9, 5), "{case}: a short put behind it");
            let before = took(0).len();
            refusals(0xda).expect("the steps end the put after it");
            let case = format!("{case}, after one given up");
            one_put_in_fragments(&case, 0xda, &took(before));
        });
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
            what_was_taken_leaves(member, MANY, &case, counts(congestion), &|engine, nth| {
                publishes(engine, nth, LONG, &[], PublishOptions::del(), congestion)
            });
        });
    }
    stepped(|member| {
        what_was_taken_leaves(member, MANY, "gets", true, &|engine, nth| {
            let options = crate::tests::get::remote_get();
            let (key, literal) = (key_of(nth, LONG), WireKey::literal());
            let order = GetOrder::plain(&key, &literal, GetOf::Query(options.ask()));
            let issued = engine.issue_get(&order, None, ReplyCallback::shared(|_| {}));
            issued.is_ok_and(|links| links > 0)
        });
    });
}

/// The session is stepped by the test's thread, and tells what it tells again in turns of one every ten
/// milliseconds where `paced`.
fn declaring(seed: u64, paced: bool) -> Member {
    let member = Member::under(seed, Some(this_thread), |limits, policy| {
        if paced {
            use wz_session_core::policy::DeclarationSyncPacing;
            policy
                .select_declaration_sync_pacing(DeclarationSyncPacing::On)
                .expect("a build with the pacing admits it on");
            limits
                .select_declaration_sync_burst_messages(1)
                .expect("a test build takes a burst of one");
            limits
                .select_declaration_sync_interval_ms(10)
                .expect("a test build takes the interval");
        }
    });
    let _ = member.engine.step_reported(0).expect("the member steps");
    member
}

/// Declare the token of the number `nth` on `member`.
fn declares(member: &Member, nth: usize) {
    member
        .engine
        .declare_entity_on_wire(
            &key_of(nth, LONG),
            WireKey::literal(),
            None,
            ListenerAsk::token(()),
        )
        .expect("a session refuses no token");
}

/// The declarations of another thread, which a session never refuses, all leave in the next step, or in
/// a close with no step after them, each once and in their order: those the batch held, and behind them
/// the ones past it, in no turns though what is told again goes in some. A declaration of the thread that
/// steps, made before that step, goes at once behind them all, and ahead of the put after it. CONTROL:
/// nothing leaves before, and a batch holds fewer. Turned red by the group told again what it was told
/// (`replay::tell_group_held` that walks each row), by what it had no room for told in the turns of what
/// is told again, of which a close makes one (`GroupNotes::tell_untold`), by a close that tells the
/// group none of it, and by a declaration that overtakes them (`Replays::tell_groups`).
#[test]
fn declarations_of_another_thread_past_a_batch_all_leave_the_group_once() {
    #[derive(Clone, Copy, Debug, PartialEq)]
    enum Then {
        Steps,
        Closes,
        DeclaresAndPuts,
    }
    for paced in [false, true] {
        for then in [Then::Steps, Then::Closes, Then::DeclaresAndPuts] {
            each_seed(|seed| {
                let case = format!("{then:?}, paced: {paced}");
                let member = declaring(seed, paced);
                let took = |from: usize| member.stack.took.lock().unwrap()[from..].to_vec();
                let before = took(0).len();
                elsewhere(|| (0..MANY).for_each(|nth| declares(&member, nth)));
                assert_eq!(took(0).len(), before, "CONTROL: {case}");
                let mut many = MANY;
                match then {
                    Then::Steps => {
                        let _ = member.engine.step_reported(0).expect("the member steps");
                    }
                    Then::Closes => SessionDrive::close(&*member.engine),
                    Then::DeclaresAndPuts => {
                        declares(&member, MANY);
                        let (options, congestion) = (PublishOptions::put(), CLASSES[0].0);
                        let put = MANY + 1;
                        assert!(
                            publishes(&member.engine, put, LONG, b"", options, congestion),
                            "{case}"
                        );
                        many += 2;
                    }
                }
                let left = took(before);
                assert_eq!(numbers_in(&left), (0..many).collect::<Vec<_>>(), "{case}");
                let first = numbers_in(&left[..1]).len();
                assert!((1..MANY).contains(&first), "CONTROL: {case}: {first}");
                for _ in 0..4 * usize::from(then != Then::Closes) {
                    member.sim.advance_ms(10);
                    let _ = member.engine.step_reported(0).expect("the member steps");
                }
                assert_eq!(
                    numbers_in(&took(before)).len(),
                    many,
                    "{case}: and never again"
                );
                SessionDrive::close(&*member.engine);
                member.transport.end_drive(this_thread());
            });
        }
    }
}

/// The declarations of another thread past a batch are lost by nobody where they leave in the next step,
/// or in a close with no step before it, though each found no room as it was made; where the stack takes
/// nothing of the close, each past the batch is counted once by then, those of the batch being the link's
/// to count as it ends. CONTROL: more than one batch leaves. Turned red by a declaration counted as its group had no room
/// for it (`GroupFace::tell_held`), and by a close that counts none of what it left untold
/// (`GroupFace::count_untold`).
#[test]
fn a_declaration_held_past_a_batch_is_counted_lost_only_where_it_never_leaves() {
    #[derive(Clone, Copy, Debug, PartialEq)]
    enum Then {
        Steps,
        Closes,
        ClosesFull,
    }
    for paced in [false, true] {
        each_seed(|seed| {
            let mut batch = 0;
            for then in [Then::Steps, Then::Closes, Then::ClosesFull] {
                let case = format!("{then:?}, paced: {paced}");
                let member = declaring(seed, paced);
                let took = || member.stack.took.lock().unwrap();
                let (before, lost) = (took().len(), member.lost());
                elsewhere(|| (0..MANY).for_each(|nth| declares(&member, nth)));
                assert_eq!(took().len(), before, "CONTROL: {case}");
                assert_eq!(member.lost(), lost, "{case}: as they were made");
                if then == Then::Steps {
                    for _ in 0..4 {
                        let _ = member.engine.step_reported(0).expect("the member steps");
                    }
                    batch = numbers_in(&took()[before..=before]).len();
                    assert!((1..MANY).contains(&batch), "CONTROL: {case}: {batch}");
                    assert_eq!(member.lost(), lost, "{case}: as they left");
                }
                if then == Then::ClosesFull {
                    *member.stack.room.lock().unwrap() = 0;
                }
                let counted = Arc::new(std::sync::OnceLock::new());
                let into = Arc::clone(&counted);
                let count = move |session: &dyn core::any::Any| {
                    let session = session.downcast_ref::<Engine>().expect("the session");
                    let _ = into.set(session.link_counts_as_closed().messages_lost_this_life);
                };
                member.engine.takes.close_marked.set(Box::new(count));
                SessionDrive::close(&*member.engine);
                let never = if then == Then::ClosesFull {
                    MANY - batch
                } else {
                    0
                };
                let after = *counted.get().expect("the close wrote what was left");
                assert_eq!(after - lost, never as u64, "{case}: as the session closed");
                member.transport.end_drive(this_thread());
            }
        });
    }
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
        what_was_taken_leaves(member, MANY, "replies", true, &|engine, nth| {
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

/// How many calls another thread makes before a close with no step between, and by how many bytes the
/// key each names is longer, one session for each: what those calls come to ends at every byte about the
/// end of a batch, the last few the end of an answer takes among them.
const CLOSED_AFTER: usize = 10;
const LONGER: core::ops::Range<usize> = 40..200;

/// Have a session `readied` for it close with no step after ten calls another thread makes by `sends`,
/// each naming a key of its number, at every length of [`LONGER`], and `judge` what each call was
/// answered and what left in the close, which says whether one batch held all of it. CONTROL: one did at
/// some length and not at another, so the walk crosses the end of a batch, and nothing leaves before the
/// close.
fn closes_behind<R>(
    case: &str,
    readied: impl Fn(&Member) -> R,
    sends: impl Fn(&Engine, &R, usize, usize) -> bool,
    judge: impl Fn(&str, &[bool], &[Vec<u8>]) -> bool,
) {
    each_seed(|seed| {
        let mut within = [false; 2];
        for more in LONGER {
            let case = format!("{case}, {more} longer");
            let member = Member::over(seed, Some(this_thread));
            hears(&member, &beacon(ASKS));
            let ready = readied(&member);
            let took = || member.stack.took.lock().unwrap();
            let before = took().len();
            let answered: Vec<bool> = elsewhere(|| {
                let calls = 0..CLOSED_AFTER;
                calls
                    .map(|nth| sends(&member.engine, &ready, nth, more))
                    .collect()
            });
            assert_eq!(took().len(), before, "CONTROL: {case}");
            SessionDrive::close(&*member.engine);
            within[usize::from(judge(&case, &answered, &took()[before..]))] = true;
            member.transport.end_drive(this_thread());
        }
        assert_eq!(within, [true; 2], "CONTROL: {case}");
    });
}

/// Each message the session `answered` it took `left`, in their order and with none of the others, which
/// are the last ones: whether it took all of them.
fn what_was_taken_left(case: &str, answered: &[bool], left: &[Vec<u8>]) -> bool {
    let held = answered.iter().take_while(|took| **took).count();
    assert!(!answered[held..].contains(&true), "{case}: {answered:?}");
    let whole: Vec<usize> = (0..held).collect();
    assert_eq!(numbers_in(left), whole, "{case}: {held} were taken");
    held == answered.len()
}

/// The puts of either class, the deletes and the gets another thread's calls were told taken leave as the
/// session closes with no step after them, wherever in the batch the last of them ends.
#[test]
fn a_close_sends_the_group_each_put_delete_and_get_it_took() {
    for (congestion, ..) in CLASSES {
        for options in [PublishOptions::put, PublishOptions::del] {
            closes_behind(
                &format!("{congestion:?}, {:?}", options()),
                |_| (),
                |engine, (), nth, more| publishes(engine, nth, more, &[], options(), congestion),
                what_was_taken_left,
            );
        }
    }
    closes_behind(
        "gets",
        |_| (),
        |engine, (), nth, more| {
            let options = crate::tests::get::remote_get();
            let (key, literal) = (key_of(nth, more), WireKey::literal());
            let order = GetOrder::plain(&key, &literal, GetOf::Query(options.ask()));
            let issued = engine.issue_get(&order, None, ReplyCallback::shared(|_| {}));
            issued.is_ok_and(|links| links > 0)
        },
        what_was_taken_left,
    );
}

/// The replies another thread makes, each to a query of its own that it then lets go of, leave as the
/// session closes with no step after them, and the end of each answer with them: a member that holds the
/// replies of its get until the answer ends would hear none of an answer whose end stayed behind.
/// Turned red by a close that leaves the Finals in their queries' rows (`Session::write_rows_left`).
#[test]
fn a_close_sends_the_group_each_reply_it_took_and_the_end_of_its_answer() {
    closes_behind(
        "replies",
        |member| {
            let kept: Arc<Mutex<Vec<QueryRow>>> = Arc::default();
            let slot = Arc::clone(&kept);
            let every = format!("{HEAD}**");
            crate::tests::queryable::declare(&member.engine, &every, move |engine, _query, row| {
                let row = engine.keep_query(row).expect("room to keep the query");
                slot.lock().unwrap().extend(row);
            });
            for nth in (0u32..).take(CLOSED_AFTER) {
                let key = wz_session_core::wire_key::WireKey::from_parts(0, Some(&every));
                let asked = build_request_query(5 + nth, key.expect("a key")).expect("a query");
                hears(member, &encode_frame_with_request(nth.into(), asked, true));
            }
            let kept = core::mem::take(&mut *kept.lock().unwrap());
            assert_eq!(kept.len(), CLOSED_AFTER, "CONTROL: each query was kept");
            kept
        },
        |engine, kept, nth, more| {
            let key = key_of(nth, more);
            let answer = AnswerParts::keyed(&key, b"reply");
            let answer = (&answer).into();
            let sent = engine.reply_query(kept[nth], &key, &answer, ReplyFrom::default());
            engine.release_query(kept[nth]);
            sent.is_ok()
        },
        |case, answered, left| {
            let mut finals = 0;
            for datagram in left {
                walk_datagram(datagram, |message| {
                    let last = matches!(message, Some(NetworkMessage::ResponseFinal(_)));
                    finals += usize::from(last);
                });
            }
            assert_eq!(finals, answered.len(), "{case}: an answer's end");
            what_was_taken_left(case, answered, left)
        },
    );
}

/// The declarations another thread makes, which a session never refuses, all leave as the session closes
/// with no step after them, each once: those the batch held, and behind them the ones past it. Turned
/// red by a close that leaves what its group had no room for untold (`Session::write_rows_left`).
#[test]
fn a_close_tells_the_group_each_declaration_it_took() {
    closes_behind(
        "tokens",
        |_| (),
        |engine, (), nth, more| {
            let (key, ask) = (key_of(nth, more), ListenerAsk::token(()));
            engine
                .declare_entity_on_wire(&key, WireKey::literal(), None, ask)
                .is_ok()
        },
        |case, answered, left| {
            assert!(!answered.contains(&false), "{case}: {answered:?}");
            let whole: Vec<usize> = (0..answered.len()).collect();
            assert_eq!(numbers_in(left), whole, "{case}");
            numbers_in(&left[..1]) == whole
        },
    );
}
