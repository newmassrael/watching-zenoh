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
const PUTS_COUNT_THEIR_REFUSALS: bool = cfg!(all(wz_face_places, wz_send_waits, wz_counts_refused));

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
