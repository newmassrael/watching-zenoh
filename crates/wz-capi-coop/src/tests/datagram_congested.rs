// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A session over `udp/` to one peer whose socket has no room for a datagram, as one whose send
//! buffer is full until the network card drains it. The socket answers a send at once, so what
//! waits for its room is the put, within the wait of its own class and no longer. The socket is the
//! simulated world's (`tests::sim`), so a wait spends the world's clock alone and its length is read
//! off it.
//! Each test runs under every seed. A build whose session keeps the batch its socket refused answers
//! the put that made it as sent and has the next one wait, so each test puts until one waited.

use wz_capi_port::{FanoutError, SessionDrive, WireKey};
use wz_runtime_coop::session_drive::LOOK_US;
use wz_runtime_coop::ClockSource;
use wz_session_core::locality::Locality;
use wz_session_core::publish_options::PublishOptions;
use wz_session_core::qos::CongestionControl;
use wz_session_core::session_init_params::TxQueueConf;

use super::sim::{each_seed, IpEngine, Sim, StandIn, SESSION_HOST};
use super::CatchAll;
use crate::{CoopConfig, EngineHold};

/// What a droppable put waits for room, at most, in microseconds.
const DROP_WAIT: u64 = 20_000;
/// What a blocking put waits for room, at most, in microseconds: well inside the session's lease.
const CLOSE_WAIT: u64 = 300_000;
/// What the looks a wait for room is made of may add to it, in microseconds.
const LOOKS: u64 = 2 * LOOK_US;
/// The most puts made before one waits, as the module says.
const PUTS: u8 = 4;

/// A client rested on its link to a stand-in, its waits for room the two above, kept past an expiry.
fn opened(sim: &Sim) -> (StandIn, EngineHold<IpEngine>) {
    let router = sim.stand_in(CatchAll::Held);
    let client = sim.open_ip(sim.config().with(|config| CoopConfig {
        tx_queue: TxQueueConf {
            wait_before_drop_us: DROP_WAIT,
            wait_before_close_us: CLOSE_WAIT,
            no_progress_us: None,
            expiry_keeps_session: true,
            batching: false,
            ..config.tx_queue
        },
        ..config
    }));
    sim.rest(&client);
    // Each look of a wait takes its time of the clock, as a host's does.
    sim.spend_idle_waits();
    (router, client)
}

/// Put the byte `value` on `client` as `congestion` says: its answer, and how long it took on the
/// world's clock.
fn put(
    sim: &Sim,
    client: &IpEngine,
    value: u8,
    congestion: CongestionControl,
) -> (Result<usize, FanoutError>, u64) {
    let clock = sim.clock();
    let began_us = clock.now_us();
    let answer = client.publish_on_wire_all(
        "demo/full",
        &WireKey::literal(),
        &[value],
        &PublishOptions::put()
            .with_locality(Locality::Remote)
            .with_congestion_control(congestion),
    );
    (answer, clock.now_us() - began_us)
}

/// The puts `router` heard, each by its byte.
fn heard(router: &StandIn) -> Vec<u8> {
    router.seen(|seen| {
        seen.samples
            .iter()
            .filter_map(|(_, value)| value.first().copied())
            .collect()
    })
}

/// A put whose link's socket is full waits until the socket takes it, droppable or not, where that
/// comes within its class's wait, and every put reaches the peer once, in order. The socket has room
/// again at half that wait. Turned red by a datagram lost at the socket's first refusal, with its
/// put answered as sent (`StreamFlow::sent_with_room`), or by a put that returns past the room.
#[test]
fn a_put_on_a_full_datagram_socket_waits_until_the_socket_takes_it() {
    for (congestion, full_us) in [
        (CongestionControl::Drop, DROP_WAIT / 2),
        (CongestionControl::Block, CLOSE_WAIT / 2),
    ] {
        each_seed(|seed| {
            let sim = Sim::new(seed);
            let (router, client) = opened(&sim);
            sim.fill_datagrams_for(SESSION_HOST, full_us);
            let mut waited = None;
            let mut sent = Vec::new();
            for value in 1..=PUTS {
                let (answer, took_us) = put(&sim, &client, value, congestion);
                assert_eq!(answer, Ok(0), "{congestion:?} {value}, seed {seed:#x}");
                sent.push(value);
                if took_us > 0 {
                    waited = Some(took_us);
                    break;
                }
            }
            let took_us = waited.expect("CONTROL: a put waited");
            assert!(
                (full_us..full_us + LOOKS).contains(&took_us),
                "{congestion:?} returned as the socket had room, in {took_us} us"
            );
            sim.rest(&client);
            assert_eq!(heard(&router), sent, "{congestion:?}, seed {seed:#x}");
            SessionDrive::close(&*client);
        });
    }
}

/// A put whose link's socket takes nothing for as long as it is asked ends with its class's wait,
/// told as a drop is or as an expiry is; the session stands, and the next put leaves once its socket
/// has room, with nothing of the one refused. Turned red by a put that waits in its socket, which
/// never returns here, by one whose wait another than its class's bounds, by one answered as sent,
/// or by a refused put the link sends after all.
#[test]
fn a_put_on_a_datagram_socket_that_takes_nothing_ends_with_its_own_wait() {
    for (congestion, wait_us, told) in [
        (CongestionControl::Drop, DROP_WAIT, FanoutError::HeldConduit),
        (CongestionControl::Block, CLOSE_WAIT, FanoutError::Expired),
    ] {
        each_seed(|seed| {
            let sim = Sim::new(seed);
            let (router, client) = opened(&sim);
            sim.fill_datagrams_of(SESSION_HOST);
            let mut sent = Vec::new();
            let mut refused = None;
            for value in 1..=PUTS {
                match put(&sim, &client, value, congestion) {
                    (Ok(_), took_us) => {
                        assert_eq!(took_us, 0, "a put answered as sent waited for nothing");
                        sent.push(value);
                    }
                    (Err(refusal), took_us) => {
                        refused = Some((refusal, took_us));
                        break;
                    }
                }
            }
            let (refusal, took_us) = refused.expect("a put was refused");
            assert_eq!(refusal, told, "{congestion:?}, seed {seed:#x}");
            assert!(
                (wait_us..wait_us + LOOKS).contains(&took_us),
                "{congestion:?} waited {took_us} us"
            );
            assert!(
                !SessionDrive::is_closed(&*client),
                "{congestion:?}: the session is open"
            );
            assert!(heard(&router).is_empty(), "CONTROL: nothing left");

            sim.drain_datagrams_of(SESSION_HOST);
            let after = PUTS + 1;
            assert_eq!(put(&sim, &client, after, congestion).0, Ok(0), "the next");
            sent.push(after);
            sim.rest(&client);
            assert_eq!(heard(&router), sent, "{congestion:?}, seed {seed:#x}");
            SessionDrive::close(&*client);
        });
    }
}

/// Whether a put of the build counts itself the links that refused it past its wait.
#[cfg(feature = "session-counts")]
const PUTS_COUNT_THEIR_REFUSALS: bool = cfg!(all(wz_send_waits, wz_counts_refused));

/// A put whose datagram the socket had no room for is sent within its wait, and counted by none, or is
/// given up as that ends: a droppable one is counted once, and one that may not be dropped is its
/// caller's, counted by none, where the put counts its refusals itself (`counts_refused_itself`), the
/// forms whose links do not count it for it. The count is the session's sum of each link's
/// (`zext_link_facts_t`'s `messages_lost_this_life`). Turned red by a datagram counted at the
/// socket's first refusal and sent after it, or by one let go of and counted by none.
#[cfg(feature = "session-counts")]
#[test]
fn a_put_refused_for_room_is_sent_or_counted_once() {
    for (congestion, wait_us) in [
        (CongestionControl::Drop, DROP_WAIT),
        (CongestionControl::Block, CLOSE_WAIT),
    ] {
        each_seed(|seed| {
            let sim = Sim::new(seed);
            let (router, client) = opened(&sim);
            let lost = || {
                let counts = client.session_counts().expect("the session counts");
                counts.messages_lost
            };
            let before = lost();
            sim.fill_datagrams_for(SESSION_HOST, wait_us / 2);
            for value in 1..=PUTS {
                let (answer, _) = put(&sim, &client, value, congestion);
                assert_eq!(answer, Ok(0), "{congestion:?} {value}, seed {seed:#x}");
            }
            sim.rest(&client);
            assert_eq!(heard(&router).len(), usize::from(PUTS), "each went");
            assert_eq!(lost(), before, "{congestion:?}: none counted");
            if congestion == CongestionControl::Block && !PUTS_COUNT_THEIR_REFUSALS {
                SessionDrive::close(&*client);
                return;
            }

            sim.fill_datagrams_of(SESSION_HOST);
            let mut callers = 0;
            for value in 1..=PUTS {
                let (answer, _) = put(&sim, &client, value, congestion);
                callers += u64::from(answer == Err(FanoutError::Expired));
            }
            sim.drain_datagrams_of(SESSION_HOST);
            sim.rest(&client);
            let went = u64::try_from(heard(&router).len()).expect("a count") - u64::from(PUTS);
            let counted = lost() - before;
            assert!(went < u64::from(PUTS), "CONTROL: one was refused");
            assert_eq!(callers > 0, congestion == CongestionControl::Block);
            assert_eq!(
                went + counted + callers,
                u64::from(PUTS),
                "{congestion:?}: {went} went, {counted} counted, seed {seed:#x}"
            );
            SessionDrive::close(&*client);
        });
    }
}

/// A put that may not be dropped, refused behind a batch its window filled and its link gave up for
/// want of room, is its caller's still and counted lost by none, as each one refused after it is;
/// what the batch held was answered as sent and is counted, so the puts answered as sent are those
/// the peer heard and those counted lost. Turned red by a refused put counted with the batch ahead
/// of it.
#[cfg(feature = "session-counts")]
#[test]
fn a_put_refused_behind_a_batch_given_up_for_room_is_its_callers_and_not_lost() {
    use wz_capi_port::BatchStep;
    /// Bytes of a put, a few of which fill a datagram.
    const BODY: usize = 400;
    /// The puts made on the full socket: past the batch it refuses, and past the one put refused
    /// behind it.
    const ON_FULL: u8 = 8;
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (router, client) = opened(&sim);
        let clock = sim.clock();
        let put = |value: u8| {
            let began_us = clock.now_us();
            let answer = client.publish_on_wire_all(
                "demo/full",
                &WireKey::literal(),
                &[value; BODY],
                &PublishOptions::put()
                    .with_locality(Locality::Remote)
                    .with_congestion_control(CongestionControl::Block),
            );
            (answer, clock.now_us() - began_us)
        };
        let lost = || client.session_counts().map(|counts| counts.messages_lost);
        assert_eq!(client.batch_all(BatchStep::Start), 1, "the link's window");
        let before = lost();
        sim.fill_datagrams_of(SESSION_HOST);
        let mut answered = Vec::new();
        let mut refused = Vec::new();
        for value in 1..=ON_FULL {
            match put(value) {
                (Ok(_), _) => answered.push(value),
                refusal => refused.push(refusal),
            }
        }
        assert!(
            refused.len() > 1,
            "CONTROL: one refused behind the batch, and more after it"
        );
        for (told, _) in &refused {
            assert_eq!(*told, Err(FanoutError::Expired), "seed {seed:#x}");
        }
        sim.drain_datagrams_of(SESSION_HOST);
        let after = ON_FULL + 1;
        assert_eq!(put(after).0, Ok(0), "the next");
        answered.push(after);
        assert_eq!(client.batch_all(BatchStep::Stop), 1);
        sim.rest(&client);
        let heard = heard(&router).len();
        assert!(heard < answered.len(), "CONTROL: a batch was given up");
        let gone = u64::try_from(answered.len() - heard).expect("a count");
        assert_eq!(
            lost(),
            before.map(|before| before + gone),
            "{} answered as sent, {heard} heard, refused {refused:?}, seed {seed:#x}",
            answered.len()
        );
        SessionDrive::close(&*client);
    });
}

/// Bytes of a put of a window's scenes, of which a datagram holds one and no more than two.
const WINDOW_BODY: usize = 600;

/// Put `value` in [`WINDOW_BODY`] bytes on `client` as `congestion` says: its answer, and how long it
/// took on the world's clock.
fn put_in_window(
    sim: &Sim,
    client: &IpEngine,
    value: u8,
    congestion: CongestionControl,
) -> (Result<usize, FanoutError>, u64) {
    let clock = sim.clock();
    let began_us = clock.now_us();
    let answer = client.publish_on_wire_all(
        "demo/full",
        &WireKey::literal(),
        &[value; WINDOW_BODY],
        &PublishOptions::put()
            .with_locality(Locality::Remote)
            .with_congestion_control(congestion),
    );
    (answer, clock.now_us() - began_us)
}

/// Put values from one on into the open window of `client` until one waits: what its wait came to,
/// those answered as sent before it, and the value that waited.
fn put_until_one_waits(
    sim: &Sim,
    client: &IpEngine,
    congestion: CongestionControl,
) -> (Result<usize, FanoutError>, u64, Vec<u8>, u8) {
    let mut sent = Vec::new();
    for value in 1..=PUTS {
        let (answer, took_us) = put_in_window(sim, client, value, congestion);
        if took_us > 0 {
            return (answer, took_us, sent, value);
        }
        assert_eq!(answer, Ok(0), "{congestion:?} {value} joined the window");
        sent.push(value);
    }
    panic!("CONTROL: {congestion:?}: no put waited behind the batch");
}

/// How long the messages of `congestion` wait for room at most here.
fn wait_of(congestion: CongestionControl) -> u64 {
    match congestion {
        CongestionControl::Drop => DROP_WAIT,
        _ => CLOSE_WAIT,
    }
}

/// A window's batch its full socket refuses at first leaves once the socket has room, and the put
/// behind it with it: nothing of the window is lost, and the put waits no longer than the room took to
/// come. Turned red by a batch given up at its socket's first refusal, its messages answered as sent
/// and never waited for.
#[test]
fn a_windows_batch_refused_at_first_leaves_once_its_socket_has_room() {
    use wz_capi_port::BatchStep;
    for congestion in [CongestionControl::Drop, CongestionControl::Block] {
        let full_us = wait_of(congestion) / 2;
        each_seed(|seed| {
            let case = format!("{congestion:?}, seed {seed:#x}");
            let sim = Sim::new(seed);
            let (router, client) = opened(&sim);
            assert_eq!(client.batch_all(BatchStep::Start), 1, "the link's window");
            sim.fill_datagrams_for(SESSION_HOST, full_us);
            let (answer, took_us, mut sent, value) = put_until_one_waits(&sim, &client, congestion);
            assert_eq!(answer, Ok(0), "{case}");
            sent.push(value);
            assert!(
                (full_us..full_us + LOOKS).contains(&took_us),
                "{took_us} us, {case}"
            );
            assert_eq!(client.batch_all(BatchStep::Stop), 1);
            sim.rest(&client);
            assert_eq!(heard(&router), sent, "{case}");
            SessionDrive::close(&*client);
        });
    }
}

/// A window whose datagram the stack loses answers its flush and its stop as the put in it alone does,
/// and what it held is counted lost once. The CONTROLs are the put alone and that each refusal met a
/// datagram.
#[cfg(all(
    feature = "query",
    feature = "queryable",
    feature = "session-counts",
    feature = "udp-listen",
    any(feature = "threads", feature = "link-facts")
))]
#[test]
fn a_window_whose_datagram_is_lost_answers_as_the_put_in_it() {
    use wz_capi_port::{BatchStep, SessionApi};

    /// ENETUNREACH, EPERM and EMSGSIZE, as Linux numbers them.
    const LOSES: [i32; 3] = [101, 1, 90];
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (router, client) = opened(&sim);
        let lost = || SessionApi::session_counts(&*client).map_or(0, |counts| counts.messages_lost);
        for errno in LOSES {
            for congestion in [CongestionControl::Drop, CongestionControl::Block] {
                for step in [BatchStep::Flush, BatchStep::Stop] {
                    let case = format!("errno {errno}, {congestion:?}, {step:?}, seed {seed:#x}");
                    sim.refuse_next_datagram_of(SESSION_HOST, 0, errno);
                    let (alone, _) = put(&sim, &client, 1, congestion);
                    assert!(alone.is_err(), "CONTROL: {alone:?}, {case}");
                    assert_eq!(client.batch_all(BatchStep::Start), 1, "CONTROL: {case}");
                    let held = put(&sim, &client, 2, congestion);
                    assert_eq!(held, (Ok(0), 0), "CONTROL: the window holds it, {case}");
                    let before = lost();
                    sim.refuse_next_datagram_of(SESSION_HOST, 0, errno);
                    assert!(!client.batch_step(step).written, "{case}");
                    assert!(!sim.owes_a_refusal(SESSION_HOST), "CONTROL: {case}");
                    assert_eq!(lost() - before, 1, "{case}");
                    assert!(client.batch_step(BatchStep::Stop).written, "{case}");
                    assert_eq!(lost() - before, 1, "told once, {case}");
                }
            }
        }
        sim.rest(&client);
        assert_eq!(heard(&router), [], "nothing left");
        SessionDrive::close(&*client);
    });
}

/// A window's batch whose socket never has room is given up once the wait of its messages is over, and
/// the put behind it is refused by that same wait: one call waits once. What the batch held is counted
/// lost. Turned red by a batch given up with no wait, or by a put that waits its own wait after the
/// batch's.
#[cfg(feature = "session-counts")]
#[test]
fn a_windows_batch_and_the_put_behind_it_are_given_up_by_one_wait() {
    use wz_capi_port::BatchStep;
    for (congestion, told) in [
        (CongestionControl::Drop, FanoutError::HeldConduit),
        (CongestionControl::Block, FanoutError::Expired),
    ] {
        let wait_us = wait_of(congestion);
        each_seed(|seed| {
            let case = format!("{congestion:?}, seed {seed:#x}");
            let sim = Sim::new(seed);
            let (router, client) = opened(&sim);
            let lost = || {
                client
                    .session_counts()
                    .map_or(0, |counts| counts.messages_lost)
            };
            assert_eq!(client.batch_all(BatchStep::Start), 1, "the link's window");
            sim.fill_datagrams_of(SESSION_HOST);
            let before = lost();
            let (answer, took_us, sent, _) = put_until_one_waits(&sim, &client, congestion);
            assert_eq!(answer, Err(told), "{case}");
            assert!(
                (wait_us..wait_us + LOOKS).contains(&took_us),
                "{took_us} us, {case}"
            );
            // A put that may be dropped is lost as it is dropped, told or not.
            let dropped = usize::from(matches!(congestion, CongestionControl::Drop));
            assert_eq!(lost() - before, (sent.len() + dropped) as u64, "{case}");
            sim.drain_datagrams_of(SESSION_HOST);
            assert_eq!(client.batch_all(BatchStep::Stop), 1);
            sim.rest(&client);
            assert_eq!(heard(&router), Vec::<u8>::new(), "{case}");
            SessionDrive::close(&*client);
        });
    }
}

/// A put that may be dropped, behind a window's batch that holds one that may not, waits its own wait
/// and is dropped alone, told and counted: the batch stays, and leaves at the window's stop. Turned red
/// by a batch given up by a message whose wait is shorter than those it holds were promised, or by a put
/// that may be dropped held for the wait of one that may not.
#[cfg(feature = "session-counts")]
#[test]
fn a_put_that_may_be_dropped_gives_up_no_batch_of_one_that_may_not() {
    use wz_capi_port::BatchStep;
    const KEPT: u8 = 1;
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (router, client) = opened(&sim);
        let lost = || {
            client
                .session_counts()
                .map_or(0, |counts| counts.messages_lost)
        };
        assert_eq!(client.batch_all(BatchStep::Start), 1, "the link's window");
        sim.fill_datagrams_of(SESSION_HOST);
        let before = lost();
        assert_eq!(
            put_in_window(&sim, &client, KEPT, CongestionControl::Block),
            (Ok(0), 0),
            "CONTROL: the window holds it"
        );
        let mut sent = vec![KEPT];
        let mut dropped = 0;
        for value in KEPT + 1..=KEPT + PUTS {
            match put_in_window(&sim, &client, value, CongestionControl::Drop) {
                (Ok(_), 0) => sent.push(value),
                (answer, took_us) => {
                    assert_eq!(answer, Err(FanoutError::HeldConduit), "seed {seed:#x}");
                    assert!(took_us < DROP_WAIT + LOOKS, "{took_us} us, seed {seed:#x}");
                    dropped += 1;
                }
            }
        }
        assert!(dropped > 0, "CONTROL: one found the batch in front of it");
        assert_eq!(lost() - before, dropped, "seed {seed:#x}");
        sim.drain_datagrams_of(SESSION_HOST);
        assert_eq!(client.batch_all(BatchStep::Stop), 1);
        sim.rest(&client);
        assert_eq!(heard(&router), sent, "seed {seed:#x}");
        SessionDrive::close(&*client);
    });
}

/// A flush and a stop of a window whose socket is full wait as a put of what it holds does: until the
/// socket has room, and the window is heard, or for the whole of that wait, and it is counted lost and
/// the call answered as not written. A window that holds one put that may not be dropped waits as that
/// put, whatever else it holds. Turned red by a window sent with no wait, or by one waited for past it.
#[cfg(feature = "session-counts")]
#[test]
fn a_flush_and_a_stop_wait_for_the_room_of_what_the_window_holds() {
    use wz_capi_port::BatchStep;
    use CongestionControl::{Block, Drop};
    for (holds, wait_us) in [
        (&[Drop][..], DROP_WAIT),
        (&[Block], CLOSE_WAIT),
        (&[Block, Drop], CLOSE_WAIT),
    ] {
        for step in [BatchStep::Flush, BatchStep::Stop] {
            for full_us in [wait_us / 2, u64::MAX] {
                each_seed(|seed| {
                    let case = format!("{holds:?}, {step:?}, {full_us} us, seed {seed:#x}");
                    let sim = Sim::new(seed);
                    let (router, client) = opened(&sim);
                    let clock = sim.clock();
                    let lost = || {
                        client
                            .session_counts()
                            .map_or(0, |counts| counts.messages_lost)
                    };
                    assert_eq!(client.batch_all(BatchStep::Start), 1, "the link's window");
                    let mut sent = Vec::new();
                    for (value, congestion) in (1..).zip(holds) {
                        // Of a byte each, so one batch holds them.
                        let put = put(&sim, &client, value, *congestion);
                        assert_eq!(put, (Ok(0), 0), "CONTROL: {case}");
                        sent.push(value);
                    }
                    let before = lost();
                    let left = full_us < wait_us;
                    sim.fill_datagrams_for(SESSION_HOST, full_us);
                    let began_us = clock.now_us();
                    let stepped = client.batch_step(step);
                    let took_us = clock.now_us() - began_us;
                    let least_us = full_us.min(wait_us);
                    assert!(
                        (least_us..least_us + LOOKS).contains(&took_us),
                        "{took_us} us, {case}"
                    );
                    assert_eq!(stepped.written, left, "{case}");
                    let gone = if left { 0 } else { sent.len() as u64 };
                    assert_eq!(lost() - before, gone, "{case}");
                    sim.drain_datagrams_of(SESSION_HOST);
                    assert_eq!(client.batch_all(BatchStep::Stop), 1);
                    sim.rest(&client);
                    let heard = heard(&router);
                    assert_eq!(heard, if left { sent } else { Vec::new() }, "{case}");
                    SessionDrive::close(&*client);
                });
            }
        }
    }
}

/// The close of a session whose window is open waits for the room of what the window holds, no longer
/// than the session's own wait for it: the peer hears it where the room comes. Turned red by a close
/// whose window its socket refused is lost with no wait.
#[test]
fn a_close_waits_for_the_room_of_what_its_window_holds() {
    use wz_capi_port::BatchStep;
    for full_us in [CLOSE_WAIT / 2, u64::MAX] {
        each_seed(|seed| {
            let case = format!("full for {full_us} us, seed {seed:#x}");
            let sim = Sim::new(seed);
            let (router, client) = opened(&sim);
            let clock = sim.clock();
            assert_eq!(client.batch_all(BatchStep::Start), 1, "the link's window");
            let put = put_in_window(&sim, &client, 1, CongestionControl::Block);
            assert_eq!(put, (Ok(0), 0), "CONTROL: {case}");
            sim.fill_datagrams_for(SESSION_HOST, full_us);
            let began_us = clock.now_us();
            SessionDrive::close(&*client);
            let took_us = clock.now_us() - began_us;
            let most_us = CLOSE_WAIT.max(wz_session_core::caps::LINK_CLOSE_LINGER_US as u64);
            assert!(took_us < most_us + LOOKS, "{took_us} us, {case}");
            sim.turns_to_rest();
            let left = full_us < CLOSE_WAIT;
            assert_eq!(
                heard(&router),
                if left { vec![1] } else { Vec::new() },
                "{case}"
            );
        });
    }
}

/// A flush and a stop inside a callback of the session's read wait for no room, as no send there does, and
/// a window that holds a message that may not be dropped is late there and not lost: the call answers as
/// sent, and what the window held is heard once, behind the next put of its conduit or by the session's
/// close, which waits for its room as for a window's that is open. Only where that room never comes is it
/// lost, and counted. A window whose every message may be dropped is dropped there, as a put of one is:
/// the call answers that it was not written, the loss is counted, and no room that comes has it heard.
/// The CONTROLs are the callback, made once, and that it waited for nothing. Turned red by a step that
/// answers a window it keeps as one not written, and by a close that passes what a closed window left.
#[cfg(all(wz_windows_wait, feature = "declare", feature = "send-wait"))]
#[test]
fn a_window_a_callback_finds_no_room_for_is_late_or_dropped_as_its_messages_are() {
    use std::sync::Arc;
    use wz_capi_port::{BatchStep, ListenerAsk, SubscriberSink};
    use wz_host_sync::Mutex;
    use wz_session_core::sink::SampleRef;

    /// How what the callback left goes.
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    enum Then {
        /// Behind the next put, made once the socket has room.
        Put,
        /// By the close, whose wait the room comes within.
        Close,
        /// Nowhere: the close's wait ends with no room.
        Lost,
    }
    let scene = |congestion: CongestionControl, step: BatchStep, then: Then, seed: u64| {
        let case = format!("{congestion:?}, {step:?}, {then:?}, seed {seed:#x}");
        let sim = Sim::new(seed);
        let (router, client) = opened(&sim);
        let told = Arc::new(Mutex::new(Vec::new()));
        let (session, clock, tells) = (
            EngineHold::downgrade(&client),
            sim.clock(),
            Arc::clone(&told),
        );
        client
            .declare_entity_on_wire(
                "demo/call",
                WireKey::literal(),
                None,
                ListenerAsk::subscriber(
                    Locality::Any,
                    SubscriberSink::shared(move |_: &SampleRef<'_>| {
                        let client = session.upgrade().expect("the session calls");
                        let began_us = clock.now_us();
                        let written = client.batch_step(step).written;
                        let took_us = clock.now_us() - began_us;
                        tells.lock().push((written, took_us));
                    }),
                ),
            )
            .expect("an open session declares a subscriber");
        sim.rest(&client);
        assert_eq!(client.batch_all(BatchStep::Start), 1, "the link's window");
        let held = put_in_window(&sim, &client, 1, congestion);
        assert_eq!(held, (Ok(0), 0), "CONTROL: the window holds it, {case}");
        let lost = client.messages_lost();
        sim.fill_datagrams_of(SESSION_HOST);
        router.push("demo/call", b"call");
        sim.turn();
        SessionDrive::step_once(&*client, 0).expect("the session is stepped");
        let late = congestion == CongestionControl::Block;
        assert_eq!(*told.lock(), [(late, 0)], "{case}");
        let dropped = lost.map(|lost| lost + u64::from(!late));
        assert_eq!(client.messages_lost(), dropped, "{case}");
        assert_eq!(heard(&router), [], "CONTROL: {case}");

        let mut sent = if late { vec![1] } else { Vec::new() };
        match then {
            Then::Put => {
                sim.drain_datagrams_of(SESSION_HOST);
                assert_eq!(put(&sim, &client, 2, congestion).0, Ok(0), "{case}");
                assert_eq!(client.batch_all(BatchStep::Stop), 1, "{case}");
                sim.rest(&client);
                sent.push(2);
            }
            Then::Close => sim.fill_datagrams_for(SESSION_HOST, wait_of(congestion) / 2),
            Then::Lost => sent.clear(),
        }
        SessionDrive::close(&*client);
        sim.turns_to_rest();
        assert_eq!(heard(&router), sent, "{case}");
        let gone = u64::from(!late || then == Then::Lost);
        assert_eq!(
            client.messages_lost(),
            lost.map(|lost| lost + gone),
            "{case}"
        );
    };
    for step in [BatchStep::Flush, BatchStep::Stop] {
        for congestion in [CongestionControl::Drop, CongestionControl::Block] {
            each_seed(|seed| scene(congestion, step, Then::Put, seed));
        }
        // The looks of a close's whole wait are many, and no seed moves one of them.
        let seed = wz_host_test_support::seeds::SEEDS[0];
        scene(CongestionControl::Block, step, Then::Close, seed);
    }
    let seed = wz_host_test_support::seeds::SEEDS[0];
    scene(CongestionControl::Block, BatchStep::Stop, Then::Lost, seed);
}

/// A declaration its host refuses the datagram of is one thing to its program and its peer both. One the
/// socket had no room for is late and not lost: it is answered as taken, and its peer hears it once and no
/// retraction of it. One the link lost is refused, and its peer hears nothing of it, then or later.
///
/// Turned red by a declaration refused at its write and left owed to its peer until it is taken back
/// (`Session::planned_told`), which the undeclaration that took it back then told first.
#[cfg(all(
    feature = "declare",
    feature = "interest-answer",
    feature = "listen",
    feature = "query",
    feature = "queryable",
    feature = "liveliness",
    any(
        all(
            any(feature = "threads", feature = "link-facts"),
            feature = "udp-listen"
        ),
        all(feature = "declaration-refusal-excludes", not(wz_told_at_once))
    )
))]
#[test]
fn a_declaration_its_host_refuses_is_taken_and_heard_or_refused_and_never_heard() {
    use wz_capi_port::{ListenerAsk, QueryableSink, SubscriberSink};
    /// What the host makes of the datagrams of the declarations, by `errno`: each of the first so many
    /// refused, and whether that is for want of room.
    const REFUSALS: [(i32, usize, bool); 6] = [
        (libc::ENOBUFS, 1, true),
        (libc::EAGAIN, usize::MAX, true),
        (libc::EPERM, 1, false),
        (libc::EPERM, usize::MAX, false),
        (libc::ENETUNREACH, 1, false),
        (libc::ECONNREFUSED, 1, false),
    ];
    for (errno, times, late) in REFUSALS {
        for kind in 0..3 {
            let sim = Sim::new(wz_host_test_support::seeds::SEEDS[0]);
            let (router, client) = opened(&sim);
            let heard = || {
                router.seen(|seen| match kind {
                    0 => (seen.declares, seen.undeclared_subscribers.len()),
                    1 => (seen.queryables.len(), seen.undeclared_queryables.len()),
                    _ => {
                        let came = seen.token_changes.iter().filter(|(told, _)| *told).count();
                        (came, seen.token_changes.len() - came)
                    }
                })
            };
            let before = heard();
            sim.refuse_datagrams_of(SESSION_HOST, 0, (0, times), errno);
            let answers: Vec<bool> = (0..3)
                .map(|nth| {
                    let ask = match kind {
                        0 => ListenerAsk::subscriber(Locality::Any, SubscriberSink::shared(|_| ())),
                        1 => ListenerAsk::queryable(
                            Locality::Any,
                            false,
                            false,
                            QueryableSink::shared(|_, _, _| ()),
                        ),
                        _ => ListenerAsk::token(()),
                    };
                    let key = format!("demo/declared/{nth}");
                    client
                        .declare_entity_on_wire(&key, WireKey::literal(), None, ask)
                        .is_ok()
                })
                .collect();
            let taken: Vec<bool> = (0..3).map(|nth| late || nth >= times).collect();
            // No datagram is longer: the host takes each from here on.
            sim.refuse_datagrams_of(SESSION_HOST, usize::MAX, (0, 1), errno);
            sim.rest(&client);
            sim.spend_idle_waits();
            sim.rest(&client);
            let after = heard();
            let (came, went) = (after.0 - before.0, after.1 - before.1);
            let stood = taken.iter().filter(|taken| **taken).count();
            assert_eq!(
                (answers, came, went),
                (taken, stood, 0),
                "kind {kind}, {times} refused for {errno}: answered, heard, retracted"
            );
            SessionDrive::close(&*client);
        }
    }
}

/// A subscriber of the tokens whose host refuses the datagram of its key, or the one of its ask, leaves
/// nothing: its callback is let go of with the answer, its key is held by no row, and its peer is left
/// holding neither. It hands its history between the two, so its key goes before it asks.
///
/// Turned red by a refusal of the key that takes back the key's row in place of the subscriber's, or
/// that ends an ask held back for the history as one the peer was sent (`Declarations::not_told`).
#[cfg(all(
    feature = "declare",
    feature = "interest-answer",
    feature = "listen",
    feature = "query",
    feature = "queryable",
    feature = "liveliness",
    any(
        all(
            any(feature = "threads", feature = "link-facts"),
            feature = "udp-listen"
        ),
        all(feature = "declaration-refusal-excludes", not(wz_told_at_once))
    )
))]
#[test]
fn a_subscriber_of_tokens_its_host_refuses_leaves_no_row_and_no_key() {
    use std::sync::Arc;
    use wz_capi_port::{ListenerAsk, LivelinessSink, OwnPrefix};
    use wz_session_core::declare::liveliness_sample::LivelinessSample;
    use wz_session_core::link_restriction::EntityLinks;
    use wz_session_core::session_tables::own_key::RowAsk;
    const KEY: &str = "demo/declared/alive";
    // Which of its datagrams is refused, the key's, the ask's or none, and how often its key is heard.
    for (refused, keys) in [(Some(0), 0), (Some(1), 1), (None, 1)] {
        let sim = Sim::new(wz_host_test_support::seeds::SEEDS[0]);
        let (router, client) = opened(&sim);
        router.send(super::Command::DeclareToken(9, KEY));
        sim.rest(&client);
        let heard = || {
            router.seen(|seen| {
                (
                    seen.keyexprs.len(),
                    seen.undeclared_keyexprs.len(),
                    seen.interests,
                )
            })
        };
        let before = heard();
        if let Some(nth) = refused {
            sim.refuse_datagrams_of(SESSION_HOST, 0, (nth, 1), libc::ECONNREFUSED);
        }
        let held = Arc::new(());
        let callback = Arc::clone(&held);
        let sink = LivelinessSink::shared(move |_: LivelinessSample<'_>| {
            let _ = &callback;
        });
        let answer = client.declare_row(
            KEY,
            super::own_key(OwnPrefix::Whole, None),
            EntityLinks::ANY,
            RowAsk::Listener(&mut Some(ListenerAsk::liveliness_subscriber(true, sink))),
        );
        let stands = refused.is_none();
        assert_eq!(answer.is_ok(), stands, "{refused:?}: answered");
        // No datagram is longer: the host takes each from here on.
        sim.refuse_datagrams_of(SESSION_HOST, usize::MAX, (0, 1), libc::ECONNREFUSED);
        sim.rest(&client);
        sim.spend_idle_waits();
        sim.rest(&client);
        assert_eq!(
            (
                Arc::strong_count(&held),
                client.keyexpr_declarations().len()
            ),
            (1 + usize::from(stands), usize::from(stands)),
            "{refused:?}: the callbacks held and the keys declared"
        );
        let after = heard();
        assert_eq!(
            (after.0 - before.0, after.1 - before.1, after.2 - before.2),
            (keys, keys - usize::from(stands), usize::from(stands)),
            "{refused:?}: the key heard, its end and the ask"
        );
        SessionDrive::close(&*client);
    }
}

/// A declaration its link lost is heard by no one though another thread reads the session meanwhile, whose
/// read writes what the faces are owed: in every order of the two threads what was answered as taken is heard
/// once, what was refused never is, and nothing is retracted. CONTROL: some order refuses it. Turned red by a
/// refused declaration taken back in a take of its own (`Session::planned_in`), which a read goes before.
#[cfg(all(
    feature = "declare",
    feature = "interest-answer",
    feature = "listen",
    feature = "liveliness",
    feature = "model",
    feature = "query",
    feature = "queryable",
    feature = "threads",
    feature = "udp-listen"
))]
#[test]
fn a_declaration_its_host_refuses_beside_a_read_is_never_heard() {
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;
    use wz_capi_port::ListenerAsk;

    let refused = Arc::new(AtomicUsize::new(0));
    let seen = Arc::clone(&refused);
    super::sim::every_schedule(move |sim| {
        let (router, client) = opened(sim);
        let session: &IpEngine = &client;
        sim.refuse_datagrams_of(SESSION_HOST, 0, (0, 1), libc::ECONNREFUSED);
        let taken = wz_host_sync::model::scope(|threads| {
            let reads = threads.spawn(|| {
                for _ in 0..2 {
                    let _ = SessionDrive::read(session, false);
                }
            });
            let own = session.declare_entity_on_wire(
                "demo/declared/beside",
                WireKey::literal(),
                None,
                ListenerAsk::token(()),
            );
            reads.join();
            own.is_ok()
        });
        seen.fetch_add(usize::from(!taken), Ordering::SeqCst);
        // No datagram is longer: the host takes each from here on.
        sim.refuse_datagrams_of(SESSION_HOST, usize::MAX, (0, 1), libc::ECONNREFUSED);
        sim.rest(session);
        let (came, went) = router.seen(|seen| {
            let came = seen.token_changes.iter().filter(|(told, _)| *told).count();
            (came, seen.token_changes.len() - came)
        });
        assert_eq!((came, went), (usize::from(taken), 0), "answered {taken}");
        SessionDrive::close(session);
    });
    assert!(refused.load(Ordering::SeqCst) > 0, "CONTROL: one refused");
}

/// A `udp/` link whose puts the host refuses one after another, for longer than its lease and each
/// well inside it, stands at both its ends: its KeepAlives go on beside them, as nothing of a refused
/// put reaches the line, and the first put the host takes is heard. However it paces its keep-alives.
/// The CONTROLs are that each put met its refusal and was told so, and the put before, heard. Turned red
/// by a frame its link did not take that counts as the line speaking (`TransportTx::told`,
/// `TxRoute::emit`).
#[cfg(all(
    feature = "connectivity",
    feature = "query",
    feature = "queryable",
    feature = "udp-listen"
))]
#[test]
fn a_link_whose_puts_the_host_refuses_is_kept_by_both_its_ends() {
    use super::sim::{host, world_listener_under};
    use std::sync::Arc;
    use wz_capi_port::{ListenerAsk, SubscriberSink};
    use wz_host_sync::Mutex;
    use wz_session_core::policy::KeepAlivePace;
    use wz_session_core::sink::SampleRef;

    const KEY: &str = "demo/full";
    const LEASE_MS: u64 = 1_000;
    const APART_MS: u64 = LEASE_MS / 5;
    /// EPERM, as Linux numbers it: a filter of the host's, which takes the next datagram or not.
    const FILTERED: i32 = 1;
    #[cfg(feature = "keep-alive-after-send")]
    const PACES: &[KeepAlivePace] = &[KeepAlivePace::Tick, KeepAlivePace::AfterLastSend];
    #[cfg(not(feature = "keep-alive-after-send"))]
    const PACES: &[KeepAlivePace] = &[KeepAlivePace::Tick];

    each_seed(|seed| {
        for &pace in PACES {
            let case = format!("{pace:?}, seed {seed:#x}");
            let sim = Sim::new(seed);
            let tune = |config: &mut crate::tests::Stated| {
                config.set_listen(vec![format!("udp/{SESSION_HOST}:0")]);
                config.lease_ms = LEASE_MS;
            };
            let (listener, endpoint) =
                world_listener_under(&sim, SESSION_HOST, tune, crate::engine::resolve_policy);
            let config = crate::tests::client_config()
                .with(|config| CoopConfig {
                    lease_ms: LEASE_MS,
                    ..config
                })
                .asking(|asks| crate::OpenAsks {
                    zid: crate::tests::config_zid(0xc1),
                    ..asks
                })
                .dial(vec![endpoint]);
            let mut policy = crate::engine::resolve_policy(&config);
            policy
                .select_keep_alive_pace(pace)
                .expect("a pace this build holds");
            let listener_turned = sim.beside(&listener);
            let client = sim
                .open_ip_keyed(host(3), config, policy, crate::OpenKeyIds::none())
                .expect("the session opens");
            let client_turned = sim.beside(&client);
            sim.turns_until("the client's face", || {
                listener.faces_up() == 1 && client.faces_up() == 1
            });
            let heard: Arc<Mutex<Vec<u8>>> = Arc::default();
            let into = Arc::clone(&heard);
            let sink = SubscriberSink::shared(move |sample: &SampleRef<'_>| {
                into.lock().extend(sample.payload.first());
            });
            listener
                .declare_entity_on_wire(
                    KEY,
                    WireKey::literal(),
                    None,
                    ListenerAsk::subscriber(Locality::Any, sink),
                )
                .expect("the subscriber is declared");
            sim.turns_to_rest();
            let put = |value| put(&sim, &client, value, CongestionControl::Drop).0;
            assert_eq!(put(1), Ok(0), "CONTROL: {case}");
            sim.turns_to_rest();
            for nth in 0..3 * LEASE_MS / APART_MS {
                sim.refuse_next_datagram_of(host(3), 0, FILTERED);
                assert!(put(2).is_err(), "CONTROL: put {nth}, {case}");
                assert!(!sim.owes_a_refusal(host(3)), "CONTROL: {nth}, {case}");
                for _ in 0..APART_MS / 10 {
                    sim.advance_ms(10);
                    sim.turns_to_rest();
                }
                assert_eq!(
                    (listener.faces_up(), client.faces_up()),
                    (1, 1),
                    "after put {nth}, {case}"
                );
            }
            assert_eq!(put(3), Ok(0), "{case}");
            sim.turns_to_rest();
            assert_eq!(*heard.lock(), [1, 3], "{case}");
            drop((listener_turned, client_turned));
            SessionDrive::close(&*client);
            SessionDrive::close(&*listener);
        }
    });
}
