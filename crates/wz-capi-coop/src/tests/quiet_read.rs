// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What a listener's read task counts of itself while its faces are quiet: the turns of its faces,
//! its waits past a look and its readings of the faces' dues over a run of puts or gets, and the
//! look its step owes a link that ends. The listener is read as its read task reads it, on the
//! test's thread, its waits blocking as a host's (`Sim::read_task_at_each_rest`), its clients
//! handed to the world, and each message is made inside a wait of the read at rest, so a count is
//! the work the messages caused and nothing a schedule of the host's threads added. Each test runs
//! under each seed of `SEEDS`. A connection that arrives during a quiet read is a dial a hook
//! begins inside the read's wait (`Sim::dialler`), reads of input held already are counted down
//! by the reads themselves (`Takes::input_held_for`), and a pass's walk held after a quiet face's
//! turn runs the test's hook on the reading thread (`engine::hold_walk_with`). What the read task
//! does on a thread of its own is `tests::listen_host`'s.

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use wz_capi_port::WireKey;
use wz_runtime_coop::ClockSource;
use wz_session_core::locality::Locality;
use wz_session_core::policy::SessionPolicy;
use wz_session_core::query_sink::AnswerParts;
#[cfg(not(wz_owners))]
use wz_session_core::WhatAmI;

use super::get::{ask, remote_get, settle, Leg};
use super::listen::{
    arrived, counting, host, known_at_peer, put, read_until_quiet, world_listener_under,
};
#[cfg(not(wz_owners))]
use super::sim::Dialler;
use super::sim::StandIn;
use super::sim::{each_seed, IpEngine, Sim, SESSION_HOST};
#[cfg(all(feature = "group", feature = "multicast-beside-unicast"))]
use super::world_group::open_member;
use super::{client_config, config_zid, CatchAll, Command};
use crate::{CoopConfig, EngineHold};
#[cfg(all(feature = "group", feature = "multicast-beside-unicast"))]
use wz_capi_port::PeerLists;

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
                lease_ms: 60_000,
                ..config
            })
            .asking(|asks| crate::OpenAsks {
                zid: config_zid(id),
                ..asks
            })
            .dial(vec![endpoint.to_owned()]),
    )
}

/// The listener of the world [`listener_under`] makes, its wait bound `idle_wait_ms`, under
/// the policies its config states.
fn listener_of(sim: &Sim, scheme: &str, clients: u8, idle_wait_ms: u32) -> Listening {
    listener_under(
        sim,
        scheme,
        clients,
        |config| config.idle_wait_ms = idle_wait_ms,
        crate::engine::resolve_policy,
    )
}

/// A listener of the world, its clients in the order they dialled, each handed to the world, and
/// the count of what its subscriber on `demo/quiet/**` heard.
type Listening = (
    EngineHold<IpEngine>,
    Vec<EngineHold<IpEngine>>,
    Vec<super::sim::Beside>,
    Arc<AtomicUsize>,
);

/// A listener of the world on a `scheme` (`tcp` or `udp`) port that holds `clients` clients'
/// faces, its lease long, read on the test's thread, `tune` stating what a test changes of its
/// config and `policy` making its policies of it.
fn listener_under(
    sim: &Sim,
    scheme: &str,
    clients: u8,
    tune: impl FnOnce(&mut crate::tests::Stated),
    policy: impl FnOnce(&CoopConfig) -> SessionPolicy,
) -> Listening {
    let listen = format!("{scheme}/{SESSION_HOST}:0");
    let (listener, endpoint) = world_listener_under(
        sim,
        SESSION_HOST,
        |config| {
            config.set_listen(vec![listen]);
            config.max_faces = usize::from(clients);
            config.lease_ms = 60_000;
            tune(config);
        },
        policy,
    );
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
/// no face with no look where a second face does not rest (`Session::pump`), or a wait that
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

/// A cause that makes a face due on another thread as its step leaves the due, past the step's read of
/// what the face owes, has the face due at once after the step: the step's own due, of the keep-alive,
/// takes its place nowhere. The CONTROLs are the same step with no such cause, which leaves the face
/// due later, and each put heard. Turned red by a step that writes the due it read over what came
/// meanwhile (`Session::settle_pump`).
#[test]
fn a_cause_that_comes_as_a_step_leaves_its_due_has_the_face_turned_at_once() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (listener, peers, _handed, heard) = listener_of(&sim, "tcp", 1, 1_000);
        {
            let _listener = sim.beside(&listener);
            known_at_peer(&sim, &peers[0], KEY);
        }
        sim.spend_idle_waits();
        read_until_quiet(&listener, 1);
        for (puts, comes) in [false, true].into_iter().enumerate() {
            if comes {
                let beside = listener.clone();
                crate::engine::hold_debts_with(move || beside.wake_faces_up());
            }
            put(&peers[0], KEY, b"q");
            wz_capi_port::SessionDrive::step_once(&*listener, 0).expect("the session is open");
            assert_eq!(
                load(&heard),
                puts + 1,
                "CONTROL: seed {seed:#x}: the step read the put"
            );
            let due_us = listener.row_dues().into_iter().min();
            assert_eq!(
                due_us == Some(0),
                comes,
                "seed {seed:#x}: due at {due_us:?} with a cause beside the step: {comes}"
            );
        }
    });
}

/// As [`a_cause_that_comes_as_a_step_leaves_its_due_has_the_face_turned_at_once`], of a group's row: a
/// cause that comes past the step's read of what the row owes and its link keeps, as a send of another
/// thread whose frame the link keeps is one (`direct::RowWake::arm`), has the row due at once after the
/// step. The CONTROLs are the same step with no such cause, whose row is due later, and each put heard. Turned red by a group's step that writes the due it read over what came
/// meanwhile (`Session::group_step`).
#[cfg(all(feature = "group", feature = "multicast-beside-unicast"))]
#[test]
fn a_cause_that_comes_as_a_groups_step_leaves_its_due_has_the_row_turned_at_once() {
    /// The most steps the member makes until its row owes none.
    const STEPS: usize = 64;
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let member = open_member(&sim, SESSION_HOST, 0xa1, |_| {});
        let heard = counting(&member, "demo/quiet/**");
        let other = open_member(&sim, host(4), 0xb2, |_| {});
        let _other = sim.beside(&other);
        {
            let _member = sim.beside(&member);
            sim.turns_with_time(10, "the members to list each other", || {
                member.group_member_zids() == [vec![0xb2; 4]]
                    && other.group_member_zids() == [vec![0xa1; 4]]
            });
        }
        let step = || {
            wz_capi_port::SessionDrive::step_once(&*member, 0).expect("the session is open");
            member.row_dues().into_iter().min()
        };
        for (puts, comes) in [false, true].into_iter().enumerate() {
            assert!(
                (0..STEPS).any(|_| step() != Some(0)),
                "CONTROL: seed {seed:#x}: the row at rest"
            );
            if comes {
                let beside = member.clone();
                crate::engine::hold_debts_with(move || beside.wake_faces_up());
            }
            put(&other, KEY, b"q");
            let due_us = step();
            assert_eq!(
                load(&heard),
                puts + 1,
                "CONTROL: seed {seed:#x}: the step read the put"
            );
            assert_eq!(
                due_us == Some(0),
                comes,
                "seed {seed:#x}: due at {due_us:?} with a cause beside the step: {comes}"
            );
        }
    });
}

/// A session that listens and joins a group reads its quiet client face and the group in one run
/// of its read task: puts from its client and from another member of the group, in turn, each its
/// own batch, are each heard by the read's next rest, and cost the face a few turns between them,
/// not one a batch. The CONTROL is the face found quiet beside the group at the first rest, and
/// each put heard. Turned red by a look that refuses a face for a joined group
/// (`Session::row_turn`), or a wait that leaves the group's input out (`Timing::own_waits`), whose
/// datagrams would then wait for the face's deadline.
#[cfg(all(feature = "group", feature = "multicast-beside-unicast"))]
#[test]
fn a_quiet_read_reads_a_face_and_a_group_in_one_run() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let listener = open_member(&sim, SESSION_HOST, 0xa1, |config| {
            config.set_listen(vec![format!("tcp/{SESSION_HOST}:0")]);
            config.max_faces = 1;
            config.idle_wait_ms = 1_000;
            config.lease_ms = 60_000;
        });
        let endpoint = crate::tests::listened(&listener)
            .pop()
            .expect("one port is bound");
        let heard = counting(&listener, "demo/quiet/**");
        let client = arrived(&sim, &listener, 1, || client_of(&sim, &endpoint, 3, 0xc1));
        let member = open_member(&sim, host(4), 0xb2, |_| {});
        let _handed = (sim.beside(&client), sim.beside(&member));
        {
            let _listener = sim.beside(&listener);
            sim.turns_with_time(10, "the members to list each other", || {
                listener.group_member_zids() == [vec![0xb2; 4]]
                    && member.group_member_zids() == [vec![0xa1; 4]]
            });
            known_at_peer(&sim, &client, KEY);
            // The member asks its group for no write filter, so its put goes out whatever it knows
            // (`GroupDeclarations::asks_for_filters`).
        }
        sim.spend_idle_waits();
        read_until_quiet(&listener, 1);
        let marks = Rc::new(RefCell::new((Vec::new(), 0, 0, 0)));
        let (read, record) = (listener.clone(), marks.clone());
        sim.read_task_at_each_rest(&listener, move |rest| {
            let mut marks = record.borrow_mut();
            marks.0.push(load(&heard));
            if rest == 0 {
                marks.1 = read.quiet_faces();
                marks.2 = load(&read.takes.face_turns);
            }
            if rest == RUN {
                marks.3 = load(&read.takes.face_turns);
                return false;
            }
            if rest.is_multiple_of(2) {
                put(&client, KEY, b"q");
            } else {
                put(&member, KEY, b"q");
            }
            true
        });
        let (heard_at, quiet, first, last) = marks.take();
        assert_eq!(
            quiet, 1,
            "CONTROL: seed {seed:#x}: the face quiet beside the group"
        );
        each_heard(seed, &heard_at);
        let turns = last - first;
        assert!(
            turns * 4 < RUN,
            "seed {seed:#x}: the face was turned {turns} times for {RUN} batches beside the group"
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

/// A listener's read task reads its faces' entries once and waits on them from then on: a run of
/// puts of two clients, which moves neither what the links wait on nor how many stand, reads none.
/// A client that goes moves it, and the wait after its end reads them. CONTROL: each put heard by
/// the rest after it, and the run waited past a look once for every two puts at least. Turned red
/// by a wait that reads the entries at each gather (`wz_runtime_coop::faces::gather_faces`), which a
/// received message paid in an entry a face, or one that keeps those of a link that went.
// The seat's quiet read of an established face, which no read makes where the team's threads
// own the faces (`owners`). A stack that keeps timers of its own has them read at each wait.
#[cfg(not(any(wz_owners, feature = "quic")))]
#[test]
fn a_quiet_reads_waits_keep_the_faces_entries() {
    fn waits_and_entries(session: &IpEngine) -> [usize; 2] {
        [
            load(&session.takes.waits_past_look),
            load(&session.takes.faces_entries_read),
        ]
    }
    each_seed(|seed| {
        let (heard_at, first, last) = quiet_puts(seed, "tcp", 2, waits_and_entries);
        each_heard(seed, &heard_at);
        let [seat, entries] = since(last, first);
        assert!(
            seat * 2 >= RUN,
            "CONTROL: seed {seed:#x}: {seat} waits past a look for {RUN} batches"
        );
        assert_eq!(
            entries, 0,
            "seed {seed:#x}: the entries read again for {RUN} batches"
        );
        let sim = Sim::new(seed);
        let (listener, peers, _handed, _heard) = listener_of(&sim, "tcp", 2, 1_000);
        sim.spend_idle_waits();
        read_until_quiet(&listener, 2);
        let before = load(&listener.takes.faces_entries_read);
        peers[1].close();
        read_until_quiet(&listener, 1);
        // The read above ended on the step that took the close, with no wait after it.
        listener.read_as_task().expect("the session is open");
        assert!(
            load(&listener.takes.faces_entries_read) > before,
            "seed {seed:#x}: a link that went leaves the wait"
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
/// (`registry::GetColumn`).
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

/// The deadline of the gets [`ended_under_steady_traffic`] asks, in milliseconds.
const STEADY_DEADLINE_MS: u32 = 8;

/// How long after it was asked, in microseconds of the world's clock, the get `issue` asks ended
/// whose session is pushed a message each millisecond from then on, by a peer that carried out
/// `command` and so answers nothing. `issue` asks it of the session inside a wait of its read task
/// at rest and answers what tells whether it ended. The pushes go on until it did, so no wait of the
/// read runs to its bound: only a read that looks at the deadline between two messages ends it.
/// CONTROL: each push was heard by the rest after it.
fn ended_under_steady_traffic<E: Fn() -> bool + 'static>(
    seed: u64,
    command: Command,
    issue: impl Fn(&IpEngine) -> E + 'static,
) -> u64 {
    /// The pushes a get may go unended for before its test fails: well past its deadline.
    const PUSHES: usize = 4 * STEADY_DEADLINE_MS as usize;
    let sim = Sim::new(seed);
    let router: StandIn = sim.stand_in(CatchAll::None);
    let engine = sim.open_ip(sim.config());
    let heard = counting(&engine, "demo/quiet/**");
    settle(&sim, &router, &engine, command);
    sim.spend_idle_waits();
    read_until_quiet(&engine, 1);
    let ended_us = Rc::new(RefCell::new(None));
    let (asking, record, clock) = (engine.clone(), ended_us.clone(), sim.clock());
    let mut asked = None;
    sim.read_task_at_each_rest(&engine, move |rest| {
        assert_eq!(
            heard.load(Ordering::SeqCst),
            rest,
            "CONTROL: seed {seed:#x}: each push heard by the rest after it"
        );
        let (ended, asked_us) = asked.get_or_insert_with(|| (issue(&asking), clock.now_us()));
        if ended() {
            *record.borrow_mut() = Some(clock.now_us() - *asked_us);
            return false;
        }
        clock.advance_ms(1);
        router.push(KEY, b"q");
        rest < PUSHES
    });
    let ended = ended_us.take();
    ended.unwrap_or_else(|| panic!("seed {seed:#x}: open after {PUSHES} pushes"))
}

/// A get nobody answers ends at its deadline though its session is never without a message to read:
/// a peer that sends one each millisecond keeps every wait of the read task from running to the
/// deadline it was given. Turned red by a get whose leg does not lower the due the read's passes look
/// at (`Ledger::owe_leg_due`).
#[test]
fn a_get_under_steady_traffic_ends_at_its_deadline() {
    each_seed(|seed| {
        let ended = ended_under_steady_traffic(seed, Command::Silence, |engine| {
            let mut opts = remote_get();
            opts.timeout_ms = STEADY_DEADLINE_MS;
            let (issued, leg) = ask(engine, "demo/steady/get", &opts, None);
            assert_eq!(issued, Ok(1), "one leg, the peer's");
            move || leg.lock().unwrap().ended
        });
        assert_eq!(
            ended,
            u64::from(STEADY_DEADLINE_MS) * 1_000,
            "seed {seed:#x}"
        );
    });
}

/// The liveliness get under the same traffic, its Interest answered by nobody, ends at its deadline
/// too. Turned red as the get above it.
#[cfg(feature = "liveliness-get")]
#[test]
fn a_liveliness_get_under_steady_traffic_ends_at_its_deadline() {
    each_seed(|seed| {
        let ended = ended_under_steady_traffic(seed, Command::MuteInterests, |engine| {
            let (issued, leg) =
                super::snapshot::ask(engine, "demo/steady/token", STEADY_DEADLINE_MS, None);
            assert_eq!(issued, Ok(1), "one leg, the peer's");
            move || leg.lock().ended
        });
        assert_eq!(
            ended,
            u64::from(STEADY_DEADLINE_MS) * 1_000,
            "seed {seed:#x}"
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

/// What a listener's quiet reads count of how their waits ended: at their deadline with nothing
/// found, ready, and bounded at nothing (a poll), and its due words found to be read anew by a step
/// after a wait.
#[cfg(not(wz_owners))]
fn quiet_ends(session: &IpEngine) -> [usize; 4] {
    [
        load(&session.takes.quiet_ends_at_deadline),
        load(&session.takes.quiet_ends_ready),
        load(&session.takes.quiet_zero_waits),
        load(&session.takes.rearms_read),
    ]
}

/// The rests a second face's handshake may take.
#[cfg(not(wz_owners))]
const ARRIVAL_RESTS: usize = 8;

/// A second client dialling a listener on a `scheme` port whose one face is quiet, the dial begun
/// by `dial` inside a wait of the listener's read at rest, with what dials (`Sim::dialler`) and
/// the port's address: what the listener's quiet reads counted of how their waits ended
/// ([`quiet_ends`]) from that wait to the first rest with the second face up, and how many faces
/// were up then.
#[cfg(not(wz_owners))]
fn connection_arriving_during_a_quiet_read(
    seed: u64,
    scheme: &str,
    dial: fn(&Dialler, std::net::SocketAddr) -> StandIn,
) -> ([usize; 4], usize) {
    let sim = Sim::new(seed);
    let (listener, peers, _handed, _heard) = listener_under(
        &sim,
        scheme,
        1,
        |config| {
            config.max_faces = 2;
            config.idle_wait_ms = 10_000;
        },
        crate::engine::resolve_policy,
    );
    {
        let _listener = sim.beside(&listener);
        known_at_peer(&sim, &peers[0], KEY);
    }
    sim.spend_idle_waits();
    read_until_quiet(&listener, 1);
    let endpoint = crate::tests::listened(&listener)
        .pop()
        .expect("one port is bound");
    let at: std::net::SocketAddr = endpoint
        .split_once('/')
        .expect("an endpoint names its scheme")
        .1
        .parse()
        .expect("an endpoint names an address");
    let dialler = sim.dialler();
    let marks = Rc::new(RefCell::new(([0; 4], [0; 4], 0, None)));
    let (read, record) = (listener.clone(), marks.clone());
    sim.read_task_at_each_rest(&listener, move |rest| {
        let mut marks = record.borrow_mut();
        if rest == 0 {
            marks.0 = quiet_ends(&read);
            marks.3 = Some(dial(&dialler, at));
            return true;
        }
        if read.faces_up() < 2 && rest < ARRIVAL_RESTS {
            return true;
        }
        marks.1 = quiet_ends(&read);
        marks.2 = read.faces_up();
        false
    });
    let (first, last, faces, _second) = marks.replace(([0; 4], [0; 4], 0, None));
    (since(last, first), faces)
}

/// A connection that arrives while the listener reads its one face quietly ends that read at
/// once: the port is in what the quiet read waits on, so the quiet read under way when the client
/// dials, from inside the read's wait at rest, ends at a wait that found the port ready, and none
/// ends at its deadline before the second face stands. The first client's lease is long, so the
/// listener's keep-alive to it is due past that deadline too. No wait is bounded at nothing, and
/// none is spent on a due word only to read it ([`assert_polls_spent`]). CONTROL: the first face
/// was found quiet and the second came up. Turned red by a quiet pass's wait on its face's link
/// alone (`LinkSupervisor::put_session_waits` leaving the port out), which takes the connection
/// only at its deadline, a deadline the world's waits at rest spend.
// The seat's quiet read of an established face, which no read makes where the team's threads
// own the faces (`owners`).
#[cfg(not(wz_owners))]
#[test]
fn a_connection_arriving_during_a_quiet_read_is_taken_at_once() {
    each_seed(|seed| {
        let (ends, faces) = connection_arriving_during_a_quiet_read(seed, "tcp", |dialler, at| {
            dialler.tcp(host(4), at, 0xc2, WhatAmI::Client, super::CatchAll::None)
        });
        assert_eq!(faces, 2, "CONTROL: seed {seed:#x}: the second face came up");
        let [at_deadline, ready, ..] = ends;
        assert_eq!(
            at_deadline, 0,
            "seed {seed:#x}: a quiet read ran to its deadline before the connection was taken"
        );
        assert!(
            ready > 0,
            "seed {seed:#x}: the quiet read under way did not end at the port's readiness"
        );
        assert_polls_spent(seed, ends);
    });
}

/// No quiet wait of `ends` ([`quiet_ends`]) was spent on a link's due word only to read it, and
/// none was bounded at nothing: a word to be read anew is read where it lies (`LinkRecord::due_ms`)
/// as the wait is bounded (`DirectFace::held_word_due_us`); the deadlines a link's establishment
/// moved are served in the walk that took the establishing unit; and a pass whose rows brought the second face up binds its read anew where they end it,
/// so no step after a wait finds a word to be read anew and no wait is a poll. Turned red by a
/// wait that leaves an unread word to the pass after it, by an establishing walk that leaves its
/// deadlines to the face's wait, which finds them reached, and by any other wait bounded at
/// nothing, a spin.
#[cfg(not(wz_owners))]
fn assert_polls_spent(seed: u64, ends: [usize; 4]) {
    let [_, _, polls, rearms_read] = ends;
    assert_eq!(
        (rearms_read, polls),
        (0, 0),
        "seed {seed:#x}: due words found to be read anew by a step after a wait, and quiet waits \
         bounded at nothing"
    );
}

/// A `udp/` source arriving during a listener's quiet read is taken before that read's bound ends,
/// with no wake of the port's own: its first datagram comes on the socket the quiet read waits on,
/// which the port and the quiet face's link share, and the pass that found it asks the port. A
/// source the face's read sorts into the port's book with the port not asked after it is taken by
/// the next pass, as the port then names no wait and is asked at each step
/// (`DatagramPort::asked_when_ready`). CONTROL: the second face came up, and the quiet read under
/// way ended at the socket's readiness. Turned red by a pass that asks no port for its wait's find
/// (`Session::mark_found`) beside a port asked only once its socket is ready while it holds a
/// source (`DatagramPort::input_wait`, `DatagramPort::asked_when_ready`), each covering for the
/// other alone.
// The seat's quiet read of an established face, which no read makes where the team's threads
// own the faces (`owners`).
#[cfg(all(feature = "udp-listen", not(wz_owners)))]
#[test]
fn a_udp_source_arriving_during_a_quiet_read_is_taken_at_once() {
    each_seed(|seed| {
        let (ends, faces) = connection_arriving_during_a_quiet_read(seed, "udp", |dialler, at| {
            dialler.udp(host(4), at, 0xc2, WhatAmI::Client)
        });
        assert_eq!(faces, 2, "CONTROL: seed {seed:#x}: the second face came up");
        assert!(
            ends[1] > 0,
            "CONTROL: seed {seed:#x}: the quiet read under way ended at the socket's readiness"
        );
        assert_polls_spent(seed, ends);
    });
}

/// The quiet waits a session's read task began, those bounded at nothing, and its reads that found
/// their input held already.
#[cfg(not(wz_owners))]
fn waits_and_held(session: &IpEngine) -> [usize; 3] {
    [
        load(&session.takes.quiet_waits_begun),
        load(&session.takes.quiet_zero_waits),
        load(&session.takes.held_input_reads),
    ]
}

/// A read of a quiet face whose link holds input already makes no wait, so it is counted as none
/// and as no poll: the input is there to be read. A `udp/` port's accept reads the socket its
/// links share, so a peer's next datagram is held for its link before any wait finds it. The
/// reads of the input held count themselves down (`Takes::input_held_for`), set while the
/// listener is not reading, so the read task's read makes them first and then the one quiet wait
/// in which the world rests. The face is quiet all the while. CONTROL: each of the reads found the
/// input held, and the face stayed quiet. Turned red by a pass that notes a wait for a read that
/// found input held (`Session::pump_wait`).
// The seat's quiet read of an established face, which no read makes where the team's threads
// own the faces (`owners`).
#[cfg(not(wz_owners))]
#[test]
fn a_read_of_input_held_already_is_no_quiet_wait_and_no_poll() {
    const READS: usize = 16;
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (listener, _peers, _handed, _heard) = listener_of(&sim, "tcp", 1, 300);
        sim.spend_idle_waits();
        read_until_quiet(&listener, 1);
        let before = waits_and_held(&listener);
        listener.takes.input_held_for.store(READS, Ordering::SeqCst);
        let at_rest = Rc::new(RefCell::new(([0; 3], 0)));
        let (read, record) = (listener.clone(), at_rest.clone());
        sim.read_task_at_each_rest(&listener, move |_rest| {
            *record.borrow_mut() = (waits_and_held(&read), read.quiet_faces());
            false
        });
        let (after, quiet) = at_rest.take();
        let [begun, polls, held] = since(after, before);
        assert_eq!(
            held, READS,
            "CONTROL: seed {seed:#x}: each of the reads found the input held"
        );
        assert_eq!(quiet, 1, "CONTROL: seed {seed:#x}: the face stayed quiet");
        assert_eq!(
            (begun, polls),
            (1, 0),
            "seed {seed:#x}: quiet waits begun, and those bounded at nothing, by {READS} reads of \
             input held already and the wait after them"
        );
    });
}

/// What a pass's walk did with a datagram sorted behind it ([`sorted_behind_the_walk`]): the
/// sorts that landed behind the walk, the quiet waits bounded at nothing, whether the walk ran its
/// hold, and the puts heard, from the second put to the rest after it.
#[cfg(all(feature = "udp-listen", not(wz_owners)))]
type Sorted = ([usize; 2], [usize; 2], bool, usize);

/// Two clients of a listener on a `udp/` port, each a quiet face, `prepare` run on the listener
/// once they came; then a put of the second client inside the read's wait at rest, whose pass is
/// held after its turn of the first face (`engine::hold_walk_with`), where the first client puts,
/// and asks no port (`Takes::ports_kept_out`), so the second face's read alone takes that put off
/// the socket, behind the first face's turn: what the walk did ([`Sorted`]), read at the rest
/// after.
#[cfg(all(feature = "udp-listen", not(wz_owners)))]
fn sorted_behind_the_walk(
    seed: u64,
    policy: fn(&CoopConfig) -> SessionPolicy,
    prepare: fn(&IpEngine),
) -> Sorted {
    fn behind_and_polls(session: &IpEngine) -> [usize; 2] {
        [
            load(&session.takes.sorts_behind_walk),
            load(&session.takes.quiet_zero_waits),
        ]
    }
    let sim = Sim::new(seed);
    let (listener, peers, _handed, heard) = listener_under(
        &sim,
        "udp",
        2,
        |config| config.idle_wait_ms = 10_000,
        policy,
    );
    prepare(&listener);
    {
        let _listener = sim.beside(&listener);
        for peer in &peers {
            known_at_peer(&sim, peer, KEY);
        }
    }
    sim.spend_idle_waits();
    read_until_quiet(&listener, 2);
    let from = heard.load(Ordering::SeqCst);
    let marks: Rc<RefCell<Sorted>> = Rc::default();
    let (read, record) = (listener.clone(), marks.clone());
    sim.read_task_at_each_rest(&listener, move |rest| {
        let mut marks = record.borrow_mut();
        let takes = &read.takes;
        if rest == 0 {
            marks.0 = behind_and_polls(&read);
            takes.ports_kept_out.store(true, Ordering::SeqCst);
            let first = peers[0].clone();
            crate::engine::hold_walk_with(move || put(&first, KEY, b"q"));
            put(&peers[1], KEY, b"q");
            return true;
        }
        takes.ports_kept_out.store(false, Ordering::SeqCst);
        marks.1 = behind_and_polls(&read);
        marks.2 = takes.walk_held.load(Ordering::SeqCst);
        marks.3 = heard.load(Ordering::SeqCst) - from;
        false
    });
    marks.take()
}

/// The units a walk's run takes at most (`RUN_UNITS` of `wz_session_core::face_read::walk`).
#[cfg(all(feature = "udp-listen", not(wz_owners)))]
const WALK_UNITS: usize = 32;

/// Two peers of a listener on a `udp/` port, a pass held as [`sorted_behind_the_walk`] holds it: the
/// second's face, whose read takes all that waits off the socket, sorts behind the first's turn a
/// put whose callback outlasts the lease, and leaves its own last put for a turn of its own behind
/// that callback, in the pass that began before it. How many of the other puts were heard, the links
/// up at the rest after, and whether the walk was held.
#[cfg(all(feature = "udp-listen", not(wz_owners)))]
fn heard_behind_a_long_call(
    seed: u64,
    policy: fn(&CoopConfig) -> SessionPolicy,
    prepare: fn(&IpEngine),
) -> (usize, usize, bool) {
    /// The key whose value is taken for longer than the lease the peers state.
    const CALL: &str = "demo/call/x";
    let sim = Sim::new(seed);
    let (listener, endpoint) = world_listener_under(
        &sim,
        SESSION_HOST,
        |config| {
            config.set_listen(vec![format!("udp/{SESSION_HOST}:0")]);
            config.max_faces = 2;
            config.idle_wait_ms = 10_000;
        },
        policy,
    );
    let at = endpoint
        .strip_prefix("udp/")
        .and_then(|at| at.parse().ok())
        .expect("a udp/ address");
    let heard = counting(&listener, "demo/quiet/**");
    let clock = sim.clock();
    listener
        .declare_entity_on_wire(
            CALL,
            WireKey::literal(),
            None,
            wz_capi_port::ListenerAsk::subscriber(
                Locality::Any,
                wz_capi_port::SubscriberSink::shared(
                    move |_: &wz_session_core::sink::SampleRef<'_>| {
                        clock.advance_ms(super::ROUTER_LEASE_MS * 3 / 2);
                    },
                ),
            ),
        )
        .expect("the session declares the subscriber");
    let peers = [(3, 0xc1), (4, 0xc2)].map(|(last, zid)| {
        let peer = sim.udp_stand_in_dialling(host(last), at, zid, WhatAmI::Client);
        sim.reads_until(&listener, "the peer's link", || peer.established());
        Rc::new(peer)
    });
    sim.reads_until(&listener, "both links", || listener.faces_up() == 2);
    sim.rest(&listener);
    prepare(&listener);
    sim.spend_idle_waits();
    read_until_quiet(&listener, 2);
    for peer in &peers {
        peer.freeze();
    }
    let marks: Rc<RefCell<(usize, usize, bool)>> = Rc::default();
    let (read, record) = (listener.clone(), marks.clone());
    sim.read_task_at_each_rest(&listener, move |rest| {
        fn says(peer: &StandIn, key: &'static str) {
            peer.thaw();
            peer.push(key, b"q");
            peer.turn_alone();
            peer.freeze();
        }
        let takes = &read.takes;
        if rest == 0 {
            takes.ports_kept_out.store(true, Ordering::SeqCst);
            let [first, second] = peers.clone();
            says(&second, KEY);
            crate::engine::hold_walk_with(move || {
                says(&first, CALL);
                // So the first is heard behind the call as well.
                says(&first, KEY);
                for _ in 0..WALK_UNITS {
                    says(&second, KEY);
                }
            });
            return true;
        }
        takes.ports_kept_out.store(false, Ordering::SeqCst);
        *record.borrow_mut() = (
            heard.load(Ordering::SeqCst),
            read.faces_up(),
            takes.walk_held.load(Ordering::SeqCst),
        );
        false
    });
    marks.take()
}

/// What a face is turned for behind the pass's walk is stamped as it is read, though the pass began
/// before a callback that outlasted the lease ([`heard_behind_a_long_call`]): its link stands at the
/// next look, by the read in the seat and by one that leads. Turned red by the rows turned behind a
/// walk at the pass's own reading (`Session::turn_sorted`).
#[cfg(all(feature = "udp-listen", not(wz_owners)))]
#[test]
fn a_face_turned_behind_a_long_callback_is_heard_when_it_is_read() {
    let all = WALK_UNITS + 2;
    each_seed(|seed| {
        assert_eq!(
            heard_behind_a_long_call(seed, crate::engine::resolve_policy, |_| {}),
            (all, 2, true),
            "seed {seed:#x}: the puts heard and the links up"
        );
    });
    #[cfg(wz_leaders)]
    each_seed(|seed| {
        assert_eq!(
            heard_behind_a_long_call(seed, reading_concurrently, |listener| {
                listener.takes.owes_every_face.store(true, Ordering::SeqCst);
            }),
            (all, 2, true),
            "seed {seed:#x}: the puts heard and the links up, by a read that leads"
        );
    });
}

/// The verdict of a run of [`sorted_behind_the_walk`]: both puts heard by the rest after them, the
/// walk held, a sort landed behind it, and no quiet wait bounded at nothing after it.
#[cfg(all(feature = "udp-listen", not(wz_owners)))]
fn assert_read_in_its_pass(seed: u64, (first, last, held, heard): Sorted) {
    let [behind, polls] = since(last, first);
    assert_eq!(heard, 2, "CONTROL: seed {seed:#x}: both puts heard");
    assert!(
        held,
        "CONTROL: seed {seed:#x}: the walk held after a quiet face's turn"
    );
    assert!(
        behind > 0,
        "CONTROL: seed {seed:#x}: no sort landed behind the walk"
    );
    assert_eq!(
        polls, 0,
        "seed {seed:#x}: quiet waits bounded at nothing after the sort"
    );
}

/// A `udp/` listener whose walk steps a face whose read takes another face's datagram off the
/// socket they share, after the walk turned that other face, turns it again before the pass ends:
/// the datagram is heard in that pass and no wait after it is bounded at nothing
/// ([`sorted_behind_the_walk`]). Turned red by a pass that turns again only what its ports
/// sorted, or nothing (`Session::turn_sorted`, `Session::tell_sorted_behind`): the face then
/// holds the datagram into the next wait, which is bounded at nothing.
// The seat's walk of the faces, which no read makes where the team's threads own the faces
// (`owners`).
#[cfg(all(feature = "udp-listen", not(wz_owners)))]
#[test]
fn a_datagram_sorted_behind_the_walk_is_read_in_its_pass() {
    each_seed(|seed| {
        assert_read_in_its_pass(
            seed,
            sorted_behind_the_walk(seed, crate::engine::resolve_policy, |_| {}),
        );
    });
}

/// The policies of a session whose reads lead and follow each other.
#[cfg(all(wz_leaders, feature = "udp-listen", not(wz_owners)))]
fn reading_concurrently(_: &CoopConfig) -> SessionPolicy {
    let mut policy = SessionPolicy::defaults();
    policy
        .select_concurrent_reads(wz_session_core::policy::ConcurrentReads::On)
        .expect("a build carrying concurrent-reads admits it on");
    policy
}

/// [`a_datagram_sorted_behind_the_walk_is_read_in_its_pass`] where reads lead and follow each
/// other and the pass claims its faces, stepped once the read stood up from the seat
/// (`Session::step_lent`): the datagram the second face's step sorts for the first, which that
/// read stepped already, is turned before the next pass waits. The pass owes both faces a turn
/// (`Takes::owes_every_face`), so both are claimed. Turned red by a lead that waits with the tell
/// left (`Session::lead`), or a step of a claim that tells no sort behind it.
#[cfg(all(wz_leaders, feature = "udp-listen", not(wz_owners)))]
#[test]
fn a_datagram_sorted_behind_a_claimed_step_is_read_before_the_next_wait() {
    each_seed(|seed| {
        assert_read_in_its_pass(
            seed,
            sorted_behind_the_walk(seed, reading_concurrently, |listener| {
                listener.takes.owes_every_face.store(true, Ordering::SeqCst);
            }),
        );
    });
}
