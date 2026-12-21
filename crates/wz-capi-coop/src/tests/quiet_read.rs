// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What a listener's read task counts of itself while its faces are quiet: the turns of its faces,
//! its waits past a look and its readings of the faces' dues over a run of puts or gets, and the
//! look its step owes a link that ends. The listener is read as its read task reads it, on the
//! test's thread, its waits blocking as a host's (`Sim::read_task_at_each_rest`), its clients
//! handed to the world, and each message is made inside a wait of the read at rest, so a count is
//! the work the messages caused and nothing a schedule of the host's threads added. Each test runs
//! under each seed of `SEEDS`. What the read task does on a thread of its own is
//! `tests::listen_host`'s.

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use wz_capi_port::WireKey;
use wz_session_core::locality::Locality;
use wz_session_core::query_sink::AnswerParts;

use super::get::{ask, remote_get, Leg};
use super::listen::{
    arrived, counting, host, known_at_peer, put, read_until_quiet, world_listener_on,
};
use super::sim::{each_seed, IpEngine, Sim, SESSION_HOST};
use super::{client_config, config_zid};
use crate::{CoopConfig, EngineHold};

/// The key the clients put on, under the listener's subscriber on `demo/quiet/**`.
const KEY: &str = "demo/quiet/x";

/// The messages of a run, each its own batch.
const RUN: usize = 40;

/// What `count` reads now.
fn load(count: &AtomicUsize) -> usize {
    count.load(Ordering::SeqCst)
}

/// What each of `last`'s counts grew by since `first`.
fn since<const N: usize>(last: [usize; N], first: [usize; N]) -> [usize; N] {
    core::array::from_fn(|at| last[at] - first[at])
}

/// A client of the world on the host `10.0.0.{at}` that dials `endpoint`, its lease long.
fn client_of(sim: &Sim, endpoint: &str, at: u8, id: u8) -> EngineHold<IpEngine> {
    sim.open_ip_on(
        host(at),
        client_config()
            .with(|config| CoopConfig {
                zid: config_zid(id),
                lease_ms: 60_000,
                ..config
            })
            .dial(vec![endpoint.to_owned()]),
    )
}

/// A listener of the world on a `scheme` (`tcp` or `udp`) port that holds `clients` clients'
/// faces, its wait bound `idle_wait_ms` and its lease long, read on the test's thread: the
/// listener and its endpoint, its clients in the order they dialled, each handed to the world, and
/// the count of what its subscriber on `demo/quiet/**` heard.
fn listener_of(
    sim: &Sim,
    scheme: &str,
    clients: u8,
    idle_wait_ms: u32,
) -> (
    EngineHold<IpEngine>,
    Vec<EngineHold<IpEngine>>,
    Vec<super::sim::Beside>,
    Arc<AtomicUsize>,
) {
    let listen = format!("{scheme}/{SESSION_HOST}:0");
    let (listener, endpoint) = world_listener_on(sim, SESSION_HOST, |config| {
        config.set_listen(vec![listen]);
        config.max_faces = usize::from(clients);
        config.idle_wait_ms = idle_wait_ms;
        config.lease_ms = 60_000;
    });
    let heard = counting(&listener, "demo/quiet/**");
    let peers: Vec<EngineHold<IpEngine>> = (0..clients)
        .map(|n| {
            arrived(sim, &listener, usize::from(n) + 1, || {
                client_of(sim, &endpoint, 3 + n, 0xc1 + n)
            })
        })
        .collect();
    let handed = peers.iter().map(|peer| sim.beside(peer)).collect();
    (listener, peers, handed, heard)
}

/// A run of [`RUN`] puts on [`KEY`] in the world of `seed`, made by the `clients` clients of a
/// listener on a `scheme` port in turn, one inside each wait of the listener's read at rest once
/// its faces were found quiet: what the listener's subscriber had heard at each rest, and what
/// `count` read of the listener at the first rest and at the last.
fn quiet_puts<const N: usize>(
    seed: u64,
    scheme: &str,
    clients: u8,
    count: fn(&IpEngine) -> [usize; N],
) -> (Vec<usize>, [usize; N], [usize; N]) {
    let sim = Sim::new(seed);
    let (listener, peers, _handed, heard) = listener_of(&sim, scheme, clients, 1_000);
    {
        let _listener = sim.beside(&listener);
        for peer in &peers {
            known_at_peer(&sim, peer, KEY);
        }
    }
    sim.spend_idle_waits();
    read_until_quiet(&listener, usize::from(clients));
    let marks = Rc::new(RefCell::new((Vec::new(), [0; N], [0; N])));
    let (read, record) = (listener.clone(), marks.clone());
    sim.read_task_at_each_rest(&listener, move |rest| {
        let mut marks = record.borrow_mut();
        marks.0.push(heard.load(Ordering::SeqCst));
        if rest == 0 {
            marks.1 = count(&read);
        }
        if rest == RUN {
            marks.2 = count(&read);
            return false;
        }
        put(&peers[rest % peers.len()], KEY, b"q");
        true
    });
    marks.replace((Vec::new(), [0; N], [0; N]))
}

/// The CONTROL of a run of puts: each put heard by the rest after it.
fn each_heard(seed: u64, heard_at: &[usize]) {
    assert_eq!(
        heard_at,
        (0..=RUN).collect::<Vec<_>>(),
        "CONTROL: seed {seed:#x}: each put heard by the rest after it"
    );
}

/// The turns of a session's faces and the takes of its pump.
fn turns_and_takes(session: &IpEngine) -> [usize; 2] {
    [
        load(&session.takes.face_turns),
        load(&session.takes.pump_reads),
    ]
}

/// A listener's read task reads its two quiet client faces in one run to the looks' deadline: puts
/// from each client in turn, each its own batch, are each read by a step of its own face in that
/// run, and cost the faces a few turns between them, not one a batch. The CONTROL is each put
/// heard by the rest after it, and the takes, one a put at least. Turned red by a pass that steps
/// no face with no look where a second face does not rest (`Session::turn_rows`), or a wait that
/// leaves a face's link out (`put_face_entries`), whose puts would then wait for the deadline.
#[test]
fn a_quiet_read_of_two_faces_turns_them_once_a_deadline_not_once_a_batch() {
    each_seed(|seed| {
        let (heard_at, first, last) = quiet_puts(seed, "tcp", 2, turns_and_takes);
        each_heard(seed, &heard_at);
        let [turns, takes] = since(last, first);
        assert!(
            takes >= RUN,
            "CONTROL: seed {seed:#x}: one take a put at least, {takes}"
        );
        assert!(
            turns * 4 < RUN,
            "seed {seed:#x}: the faces were turned {turns} times for {RUN} batches"
        );
    });
}

/// A listener's read task reads its one quiet client face alone to the look's deadline: a run of
/// puts, each its own batch, each read in a take of its own, costs the face a few turns, not one
/// a batch. The CONTROL is each put heard by the rest after it, and the takes, one a put at least.
/// Turned red by a read that never steps a quiet face with no look (`Session::row_turn`), or a
/// look that never marks its face quiet.
#[test]
fn a_quiet_read_turns_its_face_once_a_deadline_not_once_a_batch() {
    each_seed(|seed| {
        let (heard_at, first, last) = quiet_puts(seed, "tcp", 1, turns_and_takes);
        each_heard(seed, &heard_at);
        let [turns, takes] = since(last, first);
        assert!(
            takes >= RUN,
            "CONTROL: seed {seed:#x}: one take a put at least, {takes}"
        );
        assert!(
            turns * 4 < RUN,
            "seed {seed:#x}: the face was turned {turns} times for {RUN} batches"
        );
    });
}

/// A session's waits past a look and the takes of its pump.
// The seat's quiet read of an established face, which no read makes where the team's threads
// own the faces (`owners`).
#[cfg(not(wz_owners))]
fn waits_and_takes(session: &IpEngine) -> [usize; 2] {
    [
        load(&session.takes.waits_past_look),
        load(&session.takes.pump_reads),
    ]
}

/// A listener's read task waits for its one quiet face's batches: a run of puts, each its own
/// batch, is waited for past a look at least once for every two puts. CONTROL: each put heard by
/// the rest after it, one take a put at least. Turned red by a read task whose wait owes the
/// session a look at every pass (a port asked at every step, or a due read anew at every hold,
/// `Timing::left_due_us`).
// The seat's quiet read of an established face, which no read makes where the team's threads
// own the faces (`owners`).
#[cfg(not(wz_owners))]
#[test]
fn a_quiet_faces_batches_are_waited_for_past_a_look() {
    each_seed(|seed| {
        let (heard_at, first, last) = quiet_puts(seed, "tcp", 1, waits_and_takes);
        each_heard(seed, &heard_at);
        let [seat, takes] = since(last, first);
        assert!(
            takes >= RUN,
            "CONTROL: seed {seed:#x}: one take a put at least, {takes}"
        );
        assert!(
            seat * 2 >= RUN,
            "seed {seed:#x}: {seat} waits past a look for {RUN} batches"
        );
    });
}

/// A `udp/` listener's read task waits for its quiet face's batches past a look: its port, with
/// no source waiting in its book, is asked once a wait finds its socket ready, so it owes the
/// session no look at each step. CONTROL: each put heard by the rest after it, one take a put at
/// least. Turned red by a datagram port asked at every step (`DatagramPort::asked_when_ready`
/// false), which bounds every read's wait at a look.
// The seat's quiet read of an established face, which no read makes where the team's threads
// own the faces (`owners`).
#[cfg(all(feature = "udp-listen", not(wz_owners)))]
#[test]
fn a_udp_listeners_quiet_face_is_waited_for_past_a_look() {
    each_seed(|seed| {
        let (heard_at, first, last) = quiet_puts(seed, "udp", 1, waits_and_takes);
        each_heard(seed, &heard_at);
        let [seat, takes] = since(last, first);
        assert!(
            takes >= RUN,
            "CONTROL: seed {seed:#x}: one take a put at least, {takes}"
        );
        assert!(
            seat > 0,
            "seed {seed:#x}: no wait past a look for {RUN} batches"
        );
    });
}

/// A listener's read task reads the faces' dues once a pass, for its wait: the passes of a run of
/// puts read them no more often than they gather a wait. CONTROL: each put heard by the rest after
/// it, and the run waited past a look once for every two puts at least. Turned red by a pump that
/// reads the faces' dues at each pass's end as well as for its wait (`Session::pump`), which a
/// received message paid in a walk of the face table.
// The seat's quiet read of an established face, which no read makes where the team's threads
// own the faces (`owners`).
#[cfg(not(wz_owners))]
#[test]
fn a_pass_reads_the_faces_dues_once() {
    fn waits_gathers_and_dues(session: &IpEngine) -> [usize; 3] {
        [
            load(&session.takes.waits_past_look),
            load(&session.takes.pass_gathers),
            load(&session.takes.pass_wait_dues),
        ]
    }
    each_seed(|seed| {
        let (heard_at, first, last) = quiet_puts(seed, "tcp", 1, waits_gathers_and_dues);
        each_heard(seed, &heard_at);
        let [seat, gathers, dues] = since(last, first);
        assert!(
            seat * 2 >= RUN,
            "CONTROL: seed {seed:#x}: {seat} waits past a look for {RUN} batches"
        );
        assert!(
            dues <= gathers,
            "seed {seed:#x}: {dues} readings of the faces' dues for {gathers} waits gathered"
        );
    });
}

/// What a listener's read made of a run of gets: each get's end and replies as the next rest found
/// them, and its faces' turns at the first rest and at the last.
type GetsRun = (Vec<(bool, usize)>, Option<Arc<Mutex<Leg>>>, [usize; 2]);

/// A listener's read task reads the answers of a run of gets over its one quiet client face within
/// its quiet read: a get's leg held in the session's legs is no write of what the face's peer
/// declared, so neither the leg nor its answer owes the session's bookkeeping, which would end the
/// quiet read and turn the face once a get. Each get is asked inside a wait of the read at rest,
/// and its end is read at the next. The CONTROL is the gets, each asked of the client and answered
/// by the rest after it. Turned red by a leg held as a write of the face's tables
/// (`registry::leg_place`).
#[test]
fn a_run_of_answered_gets_turns_its_face_once_a_deadline_not_once_a_get() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (listener, peers, _handed, _heard) = listener_of(&sim, "tcp", 1, 1_000);
        peers[0]
            .declare_entity_on_wire(
                "demo/qg/**",
                WireKey::literal(),
                None,
                wz_capi_port::ListenerAsk::queryable(
                    Locality::Any,
                    false,
                    false,
                    crate::tests::answering(&peers[0], move |query, out| {
                        out.send(AnswerParts::keyed(query.keyexpr, b"a"))
                            .expect("a reply on the query's key");
                    }),
                ),
            )
            .expect("the engine has queryables in this build");
        {
            let _listener = sim.beside(&listener);
            sim.turns_to_rest();
            let (issued, first) = ask(&*listener, "demo/qg/x", &remote_get(), None);
            assert_eq!(
                issued,
                Ok(1),
                "CONTROL: seed {seed:#x}: one leg, the client's"
            );
            sim.turns_until("the first get to end", || first.lock().unwrap().ended);
        }
        sim.spend_idle_waits();
        read_until_quiet(&listener, 1);
        let run: Rc<RefCell<GetsRun>> = Rc::default();
        let (asking, record) = (listener.clone(), run.clone());
        sim.read_task_at_each_rest(&listener, move |rest| {
            let mut run = record.borrow_mut();
            if let Some(leg) = run.1.take() {
                let leg = leg.lock().unwrap();
                run.0.push((leg.ended, leg.replies.len()));
            }
            if rest == 0 {
                run.2[0] = load(&asking.takes.face_turns);
            }
            if rest == RUN {
                run.2[1] = load(&asking.takes.face_turns);
                return false;
            }
            let (issued, leg) = ask(&*asking, "demo/qg/x", &remote_get(), None);
            assert_eq!(issued, Ok(1), "get {rest}: one leg");
            run.1 = Some(leg);
            true
        });
        let (answered, _, [first, last]) = run.take();
        assert_eq!(
            answered,
            vec![(true, 1); RUN],
            "CONTROL: seed {seed:#x}: each get ended, answered once, by the rest after it"
        );
        let turns = last - first;
        assert!(
            turns * 4 < RUN,
            "seed {seed:#x}: the face was turned {turns} times for {RUN} gets"
        );
    });
}

/// A link whose peer ends it while its face is quiet is looked at in the turn whose step read the
/// end, not left to the next read: the client's stream ends between two reads of the listener's,
/// and by the first rest after it the face is down and a look after the step was counted.
/// CONTROL: the face was quiet before the end. Turned red by a step that ends the link and leaves its look
/// to the next read (`Session::row_turn` answering the face as stepped with no look, or its whole
/// turn without the look its step owes), which no look after a step counts (`walk_looks`).
#[test]
fn a_link_a_step_ends_is_looked_at_in_that_turn() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (listener, _peers, _handed, _heard) = listener_of(&sim, "tcp", 1, 60_000);
        let endpoint = crate::tests::listened(&listener)
            .pop()
            .expect("one port is bound");
        let at: std::net::SocketAddr = endpoint
            .trim_start_matches("tcp/")
            .parse()
            .expect("a tcp endpoint names an address");
        let stream = sim
            .dialled_from(host(3), at)
            .expect("the client dialled the listener");
        sim.spend_idle_waits();
        read_until_quiet(&listener, 1);
        let before = load(&listener.takes.walk_looks);
        sim.end_stream_at(stream);
        let after = Rc::new(RefCell::new(None));
        let (read, record) = (listener.clone(), after.clone());
        sim.read_task_at_each_rest(&listener, move |_rest| {
            *record.borrow_mut() = Some((read.faces_up(), load(&read.takes.walk_looks)));
            false
        });
        let (faces, after) = after.take().expect("the read waited at rest");
        assert_eq!(
            faces, 0,
            "seed {seed:#x}: the face went down before the world rested"
        );
        assert!(
            after > before,
            "seed {seed:#x}: the step that read the end was followed by no look in its turn"
        );
    });
}
