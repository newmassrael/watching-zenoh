// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What the program lets go of on a session a step ended, before its close: the ended session holds
//! its rows until the close lets them go, but each undeclaration takes its row out of the tables
//! and lets go of the program's callback then, as on a session that goes on, with nothing sent on
//! the links, which are down; a query the program keeps is let go of there the same way. Each test
//! ends its session by its link's end, which the session dials no more, and holds a CONTROL: what
//! the ended session still holds before the undeclaration. Each is turned red by its kind's
//! undeclaration reaching a live session alone (`Session::live` where
//! `Session::unreleased` is taken), which leaves the row and the callback to the close.
//!
//! Each test runs in the simulated world (`tests::sim`) under each seed of its list: the router
//! is the world's stand-in, and the session's reads bring the end of its link about.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Weak};

use wz_capi_port::{
    EntityRow, FilterPlane, ListenerAsk, MatchingSink, SessionApi, SessionDrive, SubscriberSink,
    WireKey,
};
use wz_session_core::locality::Locality;
use wz_session_core::sink::SampleRef;

use super::sim::{each_seed, Sim, SimEngine, StandIn};
use super::{CatchAll, Command};
use crate::{AfterStart, CoopConfig, EngineHold, OpenUntil, StartRefused};

/// Counts its own drop: held by a callback, so the callback's drop is read off the count.
struct Dropped(Arc<AtomicUsize>);

impl Drop for Dropped {
    fn drop(&mut self) {
        self.0.fetch_add(1, Ordering::SeqCst);
    }
}

/// How many drops `dropped` counted.
fn drops(dropped: &AtomicUsize) -> usize {
    dropped.load(Ordering::SeqCst)
}

/// A session of `sim` dialling the world's stand-in, which redials none.
fn opened(sim: &Sim) -> (StandIn, EngineHold<SimEngine>) {
    let router = sim.stand_in(CatchAll::None);
    let engine = sim.open(sim.config());
    (router, engine)
}

/// [`opened`] under the policy that delivers the session's own get to its own queryables
/// (`super::delivering_locally`): what a get answered by a kept query of the session asks.
#[cfg(feature = "local-queryable")]
fn opened_delivering(sim: &Sim) -> (StandIn, EngineHold<SimEngine>) {
    let router = sim.stand_in(CatchAll::None);
    let config = sim.config();
    let policy = super::delivering_locally(&config);
    let engine = sim.open_under(config, policy);
    (router, engine)
}

/// End `engine`'s session by a step: `router` ends the link and goes, and the session, which
/// dials no router again, is ended by the read that reads the end.
fn end_by_a_step(sim: &Sim, router: StandIn, engine: &SimEngine) {
    router.send(Command::Close);
    drop(router);
    sim.reads_until(engine, "the link's end to end the session", || {
        SessionDrive::is_closed(engine)
    });
}

/// A peer whose dialled link its node closes goes on without it: the session stays open and a
/// put on it is answered as sent, to no link, as zenoh-pico's peer drops that peer alone
/// (`vendor/zenoh-pico/src/transport/unicast/rx.c` @ `// Peer will be dropped thanks to the error`)
/// and answers a send to no peer with success. The CONTROL is a client, whose session the same
/// close ends. Turned red by a peer's dial role that ends the session at the loss of its link.
#[test]
#[cfg(feature = "push")]
fn a_peer_goes_on_when_the_node_it_dialled_closes_the_link() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (router, client) = opened(&sim);
        end_by_a_step(&sim, router, &client);
        assert!(
            SessionDrive::is_closed(&*client),
            "CONTROL: seed {seed:#x}: the close ends a client"
        );
        SessionDrive::close(&*client);

        let sim = Sim::new(seed);
        let router = sim.stand_in(CatchAll::None);
        let peer = sim.open(sim.config().with(|config| CoopConfig {
            whatami: wz_session_core::WhatAmI::Peer,
            ..config
        }));
        assert_eq!(peer.faces_up(), 1, "CONTROL: the peer's link is up");
        router.send(Command::Close);
        drop(router);
        sim.reads_until(&peer, "the peer's link to go", || peer.faces_up() == 0);
        assert!(
            !SessionDrive::is_closed(&*peer),
            "the peer's session goes on"
        );
        let sent = peer.publish_on_wire_all(
            "demo/ended/peer",
            &WireKey::literal(),
            b"v",
            &wz_session_core::publish_options::PublishOptions::put(),
        );
        assert!(sent.is_ok(), "a put to no link is sent: {sent:?}");
        SessionDrive::close(&*peer);
    });
}

/// A peer that lost the only link it held keeps its transport until its close, as zenoh-pico's
/// peer keeps its unicast transport with no peer in it, which its batch doors and its writes take
/// (`vendor/zenoh-pico/src/transport/common/tx.c` @
/// `z_result_t _z_send_n_msg(_z_session_t *zn, const _z_network_message_t *z_msg, z_reliability_t reliability,` and `vendor/zenoh-pico/src/transport/common/tx.c` @
/// `z_result_t _z_send_n_batch(_z_session_t *zn, z_congestion_control_t cong_ctrl) {`, each of which passes over an empty list of peers):
/// the session holds a transport after the loss, its close holds none, and a session its program
/// drives takes a write after the loss. The CONTROL is the transport while the link is up, and the
/// driven session's write refused before its link first came up, counted once. Turned red by a
/// transport read off the links up alone (`Session::has_transport`), which a peer that dials and
/// listens on no port has none of once its link is lost.
#[test]
fn a_peer_keeps_its_transport_past_the_loss_of_its_only_link() {
    each_seed(|seed| {
        let peer_config = |sim: &Sim| {
            sim.config().with(|config| CoopConfig {
                whatami: wz_session_core::WhatAmI::Peer,
                ..config
            })
        };

        let sim = Sim::new(seed);
        let router = sim.stand_in(CatchAll::None);
        let peer = sim.open(peer_config(&sim));
        assert!(
            peer.has_transport(),
            "CONTROL: seed {seed:#x}: the peer's link is up"
        );
        router.send(Command::Close);
        drop(router);
        sim.reads_until(&peer, "the peer's link to go", || peer.faces_up() == 0);
        assert!(
            !SessionDrive::is_closed(&*peer),
            "seed {seed:#x}: the peer's session goes on"
        );
        assert!(
            peer.has_transport(),
            "seed {seed:#x}: the peer's transport stands with no link in it"
        );
        SessionDrive::close(&*peer);
        assert!(
            !peer.has_transport(),
            "seed {seed:#x}: a closed session holds no transport"
        );

        let sim = Sim::new(seed);
        let router = sim.stand_in(CatchAll::None);
        let driven = sim.open_begun(peer_config(&sim));
        assert!(
            driven.write_unlinked(),
            "CONTROL: seed {seed:#x}: a write before the link first came up is refused"
        );
        sim.steps_until(&driven, 0, "the driven peer's link to come up", || {
            driven.faces_up() == 1
        });
        router.send(Command::Close);
        drop(router);
        sim.steps_until(&driven, 0, "the driven peer's link to go", || {
            driven.faces_up() == 0
        });
        assert!(
            !SessionDrive::is_closed(&*driven),
            "seed {seed:#x}: the driven peer's session goes on"
        );
        assert!(
            !driven.write_unlinked(),
            "seed {seed:#x}: a write once the transport stood is taken"
        );
        assert_eq!(
            driven.take_writes_not_sent(),
            1,
            "seed {seed:#x}: only the write before the link came up is counted"
        );
        SessionDrive::close(&*driven);
    });
}

/// A batch start the door refuses, made on a session that holds no transport yet, leaves the
/// window closed, so the link that comes up after it is not batched: a put on that link reaches
/// the router with no flush, as zenoh-pico's start on a session with no transport opens no window.
/// The door refuses every step of a closed session. CONTROL: the session whose link is up takes
/// the start and the stop. Turned red by a refused start that leaves the session's window word
/// open (`Session::refuses_unlinked_step`), which the link's bring-up opens its own window by, or
/// a door that answers a step no link took as taken (`Session::batch_door`).
#[test]
fn a_start_refused_before_the_first_link_leaves_that_link_unbatched() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = sim.stand_in(CatchAll::Held);
        let driven = sim.open_begun(sim.config().with(|config| CoopConfig {
            whatami: wz_session_core::WhatAmI::Peer,
            ..config
        }));
        assert_eq!(
            driven.batch_door(wz_capi_port::BatchStep::Start),
            Err(crate::BatchRefused::NoTransport),
            "seed {seed:#x}: a start with no transport is refused"
        );
        sim.steps_until(&driven, 0, "the driven peer's link to come up", || {
            driven.faces_up() == 1
        });
        let late = "demo/window/late";
        let sent = driven.publish_on_wire_all(
            late,
            &WireKey::literal(),
            b"direct",
            &wz_session_core::publish_options::PublishOptions::put(),
        );
        assert!(sent.is_ok(), "seed {seed:#x}: the put is taken: {sent:?}");
        sim.steps_until(&driven, 0, "the put to reach the router unbatched", || {
            router.seen(|seen| seen.samples.iter().any(|(key, _)| key == late))
        });
        for step in [
            wz_capi_port::BatchStep::Start,
            wz_capi_port::BatchStep::Stop,
        ] {
            assert_eq!(
                driven.batch_door(step),
                Ok(true),
                "CONTROL: seed {seed:#x}: the session with its link up takes the step"
            );
        }
        SessionDrive::close(&*driven);
        for step in [
            wz_capi_port::BatchStep::Start,
            wz_capi_port::BatchStep::Flush,
            wz_capi_port::BatchStep::Stop,
        ] {
            assert_eq!(
                driven.batch_door(step),
                Err(crate::BatchRefused::NoTransport),
                "seed {seed:#x}: a closed session's door refuses the step"
            );
        }
    });
}

/// A start the program's close overtook, the close begun but its session not yet marked closed, is
/// refused as one on a closed session, so the program reads its own close and not a session that
/// was never prepared, and the start takes nothing of the hold. The CONTROL is the same start on a
/// session whose close has not begun, taken. Turned red by a start that reads the close's end
/// alone (`Session::has_ended`), which takes the hold of a session whose close began and dials.
#[test]
fn a_start_the_close_overtook_is_refused_as_closed() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let _router = sim.stand_in(CatchAll::None);
        let control = sim.assembled(sim.config());
        control.hold_links_to_start(AfterStart::Open(OpenUntil::DialBegun));
        assert_eq!(
            control.start_held_links(),
            Ok(()),
            "CONTROL: seed {seed:#x}: a start with no close begun"
        );
        SessionDrive::close(&*control);

        let sim = Sim::new(seed);
        let _router = sim.stand_in(CatchAll::None);
        let engine = sim.assembled(sim.config());
        engine.hold_links_to_start(AfterStart::Open(OpenUntil::DialBegun));
        engine.mark_closing();
        assert_eq!(
            engine.start_held_links(),
            Err(StartRefused::Closed),
            "seed {seed:#x}: a start once the close began"
        );
        assert_eq!(
            engine.start_held_links(),
            Err(StartRefused::Closed),
            "seed {seed:#x}: and again, nothing taken by the first"
        );
        SessionDrive::close(&*engine);
    });
}

/// A start of the read task on a closed session is refused as closed and makes no thread. The
/// CONTROL is the same start on the open session, which asks the system for one. Turned red by a
/// start that answers a closed session as started.
#[cfg(feature = "threads")]
#[test]
fn a_start_of_the_read_task_on_a_closed_session_is_refused_as_closed() {
    use wz_capi_port::ReadTaskStartRefused;

    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (_router, engine) = opened(&sim);
        assert_eq!(
            engine.start_reader(false, |_| Err(ReadTaskStartRefused::NoThread)),
            Err(ReadTaskStartRefused::NoThread),
            "CONTROL: seed {seed:#x}: the open session asks for a thread"
        );
        SessionDrive::close(&*engine);
        assert_eq!(
            engine.start_reader(false, |_| Err(ReadTaskStartRefused::NoThread)),
            Err(ReadTaskStartRefused::Closed),
            "seed {seed:#x}: the closed session asks for none"
        );
        assert!(!SessionDrive::read_task_is_running(&*engine));
    });
}

/// A read task the program armed on a session that ended before its run began runs nothing and says
/// so, whatever ended it: the end of its links leaves the run of the read tasks where it was. The
/// CONTROL is that the task was still the program's to run, as one run already is not armed.
/// Turned red by a run that asks for the run alone and not for the session (`Session::runs_in` in
/// `Session::run_program_reader`).
#[cfg(feature = "threads")]
#[test]
fn a_read_task_run_on_a_session_that_ended_since_its_arm_is_refused() {
    use crate::ProgramTaskRefused;

    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (router, engine) = opened(&sim);
        engine.arm_program_reader().expect("no read task runs");
        end_by_a_step(&sim, router, &engine);
        assert_eq!(
            engine.run_program_reader(),
            Err(ProgramTaskRefused::Stopped),
            "seed {seed:#x}: the session ended before the run began"
        );
        assert_eq!(
            engine.run_program_reader(),
            Err(ProgramTaskRefused::NotArmed),
            "CONTROL: seed {seed:#x}: the refused run took the arm"
        );
        SessionDrive::close(&*engine);
    });
}

/// Where a session stands in its life, as a write's door reads it once (`Session::life`): a
/// prepared session waits for its start until the start takes it, a client its link's end ended
/// reads closed before its close, and so does a session whose close has begun. The CONTROL is the
/// open session, neither. Turned red by a reading that leaves out the end of the links
/// (`Session::is_closed`) or the close begun (`Session::is_closing`), which a door reads as an
/// open session.
#[test]
fn a_door_reads_the_start_the_end_and_the_close_in_one_reading() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (router, client) = opened(&sim);
        let open = client.life();
        assert!(
            !open.is_closed(),
            "CONTROL: seed {seed:#x}: the open session"
        );
        assert!(
            !open.waits_for_start(),
            "CONTROL: seed {seed:#x}: the started session"
        );
        end_by_a_step(&sim, router, &client);
        assert!(
            client.life().is_closed(),
            "seed {seed:#x}: the client its link's end ended"
        );
        SessionDrive::close(&*client);
        assert!(client.life().is_closed(), "seed {seed:#x}: closed");

        let sim = Sim::new(seed);
        let _router = sim.stand_in(CatchAll::None);
        let engine = sim.assembled(sim.config());
        engine.hold_links_to_start(AfterStart::Open(OpenUntil::DialBegun));
        let prepared = engine.life();
        assert!(
            prepared.waits_for_start() && !prepared.is_closed(),
            "seed {seed:#x}: the prepared session"
        );
        assert_eq!(engine.start_held_links(), Ok(()));
        assert!(
            !engine.life().waits_for_start(),
            "seed {seed:#x}: the started session"
        );
        engine.mark_closing();
        assert!(
            engine.life().is_closed(),
            "seed {seed:#x}: the session whose close began"
        );
        SessionDrive::close(&*engine);
    });
}

/// A session its links ended is closed and not let go of until its close
/// (`SessionApi::is_let_go`), by which a child in its places reaches it. The CONTROL is the open
/// session, one whose close has begun and closed nothing yet among them. Turned red by an end of the
/// links read as the close, which leaves the child what it held for an answer, or by a close read as
/// that end.
#[test]
fn a_session_its_links_ended_is_let_go_of_at_its_close() {
    each_seed(|seed| {
        let marks = |engine: &SimEngine| {
            let closed = SessionApi::is_closed(engine);
            (closed, SessionApi::is_let_go(engine))
        };
        let sim = Sim::new(seed);
        let (router, client) = opened(&sim);
        assert_eq!(marks(&client), (false, false), "CONTROL: seed {seed:#x}");
        end_by_a_step(&sim, router, &client);
        assert_eq!(marks(&client), (true, false), "seed {seed:#x}: ended");
        SessionDrive::close(&*client);
        assert_eq!(marks(&client), (true, true), "seed {seed:#x}: closed");

        let sim = Sim::new(seed);
        let (_router, client) = opened(&sim);
        client.mark_closing();
        assert_eq!(marks(&client), (false, false), "CONTROL: seed {seed:#x}");
        SessionDrive::close(&*client);
        assert_eq!(marks(&client), (true, true), "seed {seed:#x}: closed whole");
    });
}

/// A session whose close was called and waits still reads closed to its program and closing by its
/// phase, while nothing of it has ended: what it holds is not let go of, and what of it runs goes
/// on, a step of it among them, until the close is past its waits. The CONTROL is the open session.
/// Turned red by a session that reads closed only as it ends (`Session::is_closed` read as
/// `Session::has_ended`), one that ends as its close is called (`Session::has_ended` read as
/// `Session::is_closed`), or a phase that says the session ended while its close waits
/// (`Session::phase` reading `Session::is_closed`).
#[test]
fn a_session_whose_close_waits_reads_closed_and_has_not_ended() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (_router, client) = opened(&sim);
        let marks = || {
            let closed = SessionDrive::is_closed(&*client) && SessionApi::is_closed(&*client);
            let refuses = client.life().is_closed();
            (
                closed,
                refuses,
                client.has_ended(),
                SessionApi::is_let_go(&*client),
            )
        };
        assert_eq!(
            marks(),
            (false, false, false, false),
            "CONTROL: seed {seed:#x}: open"
        );
        client.mark_closed_to_the_program();
        assert_eq!(
            marks(),
            (true, true, false, false),
            "seed {seed:#x}: its close called"
        );
        #[cfg(feature = "session-state")]
        assert_eq!(
            client.phase(),
            crate::SessionPhase::Closing,
            "seed {seed:#x}: what of it runs may run still"
        );
        assert!(
            SessionDrive::step_once(&*client, 0).is_ok(),
            "seed {seed:#x}: what of it runs goes on"
        );
        SessionDrive::close(&*client);
        assert_eq!(
            marks(),
            (true, true, true, true),
            "seed {seed:#x}: past its waits"
        );
        #[cfg(feature = "session-state")]
        assert_eq!(
            client.phase(),
            crate::SessionPhase::Closed,
            "seed {seed:#x}: ended"
        );
        assert!(
            SessionDrive::step_once(&*client, 0).is_err(),
            "seed {seed:#x}: and nothing of it runs"
        );
    });
}

/// A query a callback is in as its session's close is called is kept past that callback and ended by
/// its Final once the program lets go of it, for as long as the close waits. The CONTROL is the kept
/// query, no Final sent. Turned red by a keep that is refused from the close's call on
/// (`Session::keep_row`), or a Final owed no more from then on (`Session::hand_query`), which leaves
/// the peer that asked waiting for its timeout.
#[cfg(feature = "queryable")]
#[test]
fn a_query_kept_as_the_close_waits_is_ended_by_its_final() {
    use std::sync::Mutex;

    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (router, engine) = opened(&sim);
        let kept: Arc<Mutex<Option<wz_capi_port::QueryRow>>> = Arc::default();
        let slot = kept.clone();
        super::queryable::declare(&engine, "demo/closing/**", move |engine, _query, row| {
            engine.mark_closed_to_the_program();
            *slot.lock().unwrap() = engine
                .keep_query(row)
                .expect("a query is kept while its close waits");
        });
        sim.steps_until(&engine, 0, "the router to see the queryable", || {
            router.seen(|s| s.declares) >= 1
        });
        router.send(Command::Query(9, "demo/closing/a"));
        sim.steps_until(&engine, 0, "the callback to keep the query", || {
            kept.lock().unwrap().is_some()
        });
        assert!(
            router.seen(|s| s.answers.is_empty()),
            "CONTROL: seed {seed:#x}: no Final while it is kept"
        );
        let held = kept.lock().unwrap().take().expect("the kept query");
        engine.release_query(held);
        sim.steps_until(&engine, 0, "the Final", || {
            router.seen(|s| s.answers.len()) == 1
        });
        assert_eq!(
            router.seen(|s| s.answers.clone()),
            ["final"],
            "seed {seed:#x}"
        );
        SessionDrive::close(&*engine);
    });
}

/// Declare the entity `order` makes on `key` of `engine`.
fn declare(
    engine: &SimEngine,
    key: &str,
    order: ListenerAsk<wz_capi_port::OrderCallback>,
) -> EntityRow {
    engine
        .declare_entity_on_wire(key, WireKey::literal(), None, order)
        .expect("a row is free")
        .id
}

/// A matching listener's sink, and what reads whether it is still held: the sink holds the one
/// strong count of the value the weak one reads.
fn watched() -> (MatchingSink, Weak<()>) {
    let token = Arc::new(());
    let alive = Arc::downgrade(&token);
    (
        MatchingSink::shared(move |_matching: bool| {
            let _ = &token;
        }),
        alive,
    )
}

/// The entity `order` makes of a [`Dropped`] for its callback, declared on `key`, undeclared
/// once a step ended its session: its row leaves the table `rows` counts and its callback is let
/// go of by the undeclaration, and a second undeclaration and the close let go of nothing more.
fn let_go_of_after_the_end(
    key: &str,
    order: impl Fn(Dropped) -> ListenerAsk<wz_capi_port::OrderCallback>,
    rows: impl Fn(&SimEngine) -> usize,
) {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (router, engine) = opened(&sim);
        let dropped = Arc::new(AtomicUsize::new(0));
        let id = declare(&engine, key, order(Dropped(dropped.clone())));
        end_by_a_step(&sim, router, &engine);
        assert_eq!(rows(&engine), 1, "CONTROL: the ended session holds the row");
        assert_eq!(drops(&dropped), 0, "CONTROL: and its callback");
        engine.undeclare_entity(id);
        assert_eq!(rows(&engine), 0, "the row left its table");
        assert_eq!(
            drops(&dropped),
            1,
            "the undeclaration let go of the callback"
        );
        engine.undeclare_entity(id);
        SessionDrive::close(&*engine);
        assert_eq!(
            drops(&dropped),
            1,
            "nothing more, by a second undeclaration or the close"
        );
    });
}

#[test]
fn a_subscriber_undeclared_after_a_step_ended_the_session_is_let_go_of_then() {
    let_go_of_after_the_end(
        "demo/ended/s",
        |guard| {
            ListenerAsk::subscriber(
                Locality::Any,
                SubscriberSink::shared(move |_sample: &SampleRef<'_>| {
                    let _held = &guard;
                }),
            )
        },
        |engine| engine.subscriber_rows(),
    );
}

#[cfg(feature = "queryable")]
#[test]
fn a_queryable_undeclared_after_a_step_ended_the_session_is_let_go_of_then() {
    use wz_capi_port::QueryableSink;
    use wz_session_core::query_sink::QueryRef;

    let_go_of_after_the_end(
        "demo/ended/q",
        |guard| {
            ListenerAsk::queryable(
                Locality::Any,
                false,
                false,
                QueryableSink::shared(
                    move |_query: &QueryRef<'_>,
                          _row: wz_capi_port::QueryRow,
                          _queryable: wz_capi_port::QblId| {
                        let _held = &guard;
                    },
                ),
            )
        },
        |engine| engine.read_tables(|tables| tables.queryables().iter().count()),
    );
}

#[cfg(feature = "liveliness")]
#[test]
fn a_liveliness_subscriber_undeclared_after_a_step_ended_the_session_is_let_go_of_then() {
    use wz_capi_port::LivelinessSink;
    use wz_session_core::declare::liveliness_sample::LivelinessSample;

    let_go_of_after_the_end(
        "demo/ended/l",
        |guard| {
            ListenerAsk::liveliness_subscriber(
                false,
                LivelinessSink::shared(move |_sample: LivelinessSample<'_>| {
                    let _held = &guard;
                }),
            )
        },
        |engine| engine.read_tables(|tables| tables.liveliness_subscribers().iter().count()),
    );
}

/// A token, which holds no callback, undeclared once a step ended its session leaves its table.
#[cfg(feature = "liveliness")]
#[test]
fn a_token_undeclared_after_a_step_ended_the_session_leaves_its_table() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (router, engine) = opened(&sim);
        let id = declare(&engine, "demo/ended/t", ListenerAsk::token(()));
        let tokens =
            |engine: &SimEngine| engine.read_tables(|tables| tables.tokens().iter().count());
        end_by_a_step(&sim, router, &engine);
        assert_eq!(
            tokens(&engine),
            1,
            "CONTROL: the ended session holds the token"
        );
        engine.undeclare_entity(id);
        assert_eq!(tokens(&engine), 0, "the token left its table");
        SessionDrive::close(&*engine);
    });
}

/// How many matching listeners and write filters the session's tables hold.
fn watching(engine: &SimEngine) -> (usize, usize) {
    engine.read_tables(|tables| {
        (
            tables.matching_listeners().iter().count(),
            tables.write_filters().iter().count(),
        )
    })
}

/// A matching listener on a key undeclared once a step ended its session leaves its table with
/// the filter it owns, and its sink is let go of by the undeclaration.
#[cfg(feature = "key-matching-listener")]
#[test]
fn a_matching_listener_undeclared_after_a_step_ended_the_session_is_let_go_of_then() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (router, engine) = opened(&sim);
        let (sink, alive) = watched();
        let id = engine
            .declare_matching_listener(FilterPlane::Subscribers, "demo/ended/m", sink, false)
            .expect("a row is free");
        end_by_a_step(&sim, router, &engine);
        assert!(
            alive.upgrade().is_some(),
            "CONTROL: the ended session holds the sink"
        );
        assert_eq!(
            watching(&engine),
            (1, 1),
            "CONTROL: in its row, with its filter"
        );
        engine.undeclare_matching_listener(id);
        assert!(
            alive.upgrade().is_none(),
            "the undeclaration let go of the sink"
        );
        assert_eq!(watching(&engine), (0, 0), "the row left with its filter");
        SessionDrive::close(&*engine);
    });
}

/// A write filter undeclared once a step ended its session leaves its table with the listener
/// declared on it, whose sink is let go of by the undeclaration, as the listener's own
/// undeclaration would.
#[test]
fn a_write_filter_undeclared_after_a_step_ended_the_session_lets_go_of_its_listener() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (router, engine) = opened(&sim);
        let filter = engine
            .declare_write_filter(
                FilterPlane::Subscribers,
                "demo/ended/f",
                &WireKey::literal(),
                None,
                Locality::Remote,
                None,
            )
            .expect("a row is free")
            .id;
        let (sink, alive) = watched();
        engine
            .declare_filter_matching_listener(filter, sink)
            .expect("a row is free");
        end_by_a_step(&sim, router, &engine);
        assert!(
            alive.upgrade().is_some(),
            "CONTROL: the ended session holds the listener's sink"
        );
        assert_eq!(
            watching(&engine),
            (1, 1),
            "CONTROL: the listener and the filter"
        );
        engine.undeclare_write_filter(filter);
        assert!(
            alive.upgrade().is_none(),
            "the filter's undeclaration let go of its listener's sink"
        );
        assert_eq!(watching(&engine), (0, 0), "both left their tables");
        SessionDrive::close(&*engine);
    });
}

/// A publisher's write filter, whose row holds the declaration of its key, undeclared once a step
/// ended its session leaves its table and gives that declaration back with it, through the body a
/// live session's undeclaration runs (`Declarations::unwatch_filter`). Turned red by that body's give-back
/// of the filter's key (`Declarations::let_go_of_keyexpr`) left out, which leaves the declaration held.
#[test]
fn an_ended_sessions_filter_goes_with_its_key_given_back() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (router, engine) = opened(&sim);
        let (filter, _) = engine
            .declare_row(
                "demo/ended/p",
                super::filter_key(None),
                wz_session_core::link_restriction::EntityLinks::ANY,
                wz_session_core::session_tables::own_key::RowAsk::WriteFilter(
                    &mut super::publisher_ask(super::levels_to(Locality::Remote), false),
                ),
            )
            .expect("declared");
        end_by_a_step(&sim, router, &engine);
        let keys =
            |engine: &SimEngine| engine.read_tables(|tables| tables.keyexprs().iter().count());
        assert_eq!(
            keys(&engine),
            1,
            "CONTROL: the ended session holds the filter's key"
        );
        assert_eq!(watching(&engine), (0, 1), "CONTROL: and the filter");
        engine.undeclare_entity(filter);
        assert_eq!(watching(&engine), (0, 0), "the filter left its table");
        assert_eq!(keys(&engine), 0, "its key's declaration went with it");
        SessionDrive::close(&*engine);
    });
}

/// What the program undeclares on a session a step ended goes through legs that say, before any
/// send, that nothing they tell reaches a link (`Legs::untold`), as that undeclaration sends
/// nothing, though a face's link may stand until the close ends it. The CONTROL is an
/// operation's hold on the open session, which lends a link. Where the hold is not the dial role's
/// place, turned red by `Legs::lends_no_link` reading the hold alone.
#[test]
fn an_undeclaration_after_a_step_ended_the_session_tells_no_link() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (router, engine) = opened(&sim);
        assert_eq!(
            engine.hold_lends_no_link(),
            Some(false),
            "CONTROL: an operation's hold lends a link"
        );
        end_by_a_step(&sim, router, &engine);
        assert!(
            engine.untold_lends_no_link(),
            "the ended session's undeclaration lends none"
        );
        SessionDrive::close(&*engine);
    });
}

/// A key expression declaration whose last hold the program gives back once a step ended its
/// session leaves its table.
#[test]
fn a_key_released_after_a_step_ended_the_session_leaves_its_table() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (router, engine) = opened(&sim);
        let hold = engine
            .acquire_keyexpr("demo/ended/k")
            .expect("room for a declaration");
        let declared = |engine: &SimEngine| {
            engine.read_tables(|tables| {
                tables
                    .keyexprs()
                    .iter()
                    .any(|(_, row)| row.key() == "demo/ended/k")
            })
        };
        end_by_a_step(&sim, router, &engine);
        assert!(
            declared(&engine),
            "CONTROL: the ended session holds the declaration"
        );
        hold.release(&*engine);
        assert!(!declared(&engine), "the last hold took the row with it");
        SessionDrive::close(&*engine);
    });
}

/// Options of a get the session's own queryables alone answer.
#[cfg(feature = "local-queryable")]
fn local_get() -> wz_session_core::query_options::QueryOptions {
    wz_session_core::query_options::QueryOptions::get()
        .with_allowed_destination(Locality::SessionLocal)
}

/// A queryable of `engine` on `key` that keeps the query it is called on, which holds the get
/// that asked it open until the query is let go of: the kept query is left where this returns.
#[cfg(feature = "queryable")]
fn keeping(
    engine: &EngineHold<SimEngine>,
    key: &str,
) -> Arc<std::sync::Mutex<Option<wz_capi_port::QueryRow>>> {
    use wz_capi_port::{QueryRow, QueryableSink};
    use wz_session_core::query_sink::QueryRef;

    let kept = Arc::new(std::sync::Mutex::new(None));
    let slot = kept.clone();
    let reach = EngineHold::downgrade(engine);
    declare(
        engine,
        key,
        ListenerAsk::queryable(
            Locality::Any,
            false,
            false,
            QueryableSink::shared(
                move |_query: &QueryRef<'_>, row: QueryRow, _queryable: wz_capi_port::QblId| {
                    let engine = reach.upgrade().expect("the session answering its query");
                    *slot.lock().unwrap() = engine.keep_query(row).expect("room to keep the query");
                },
            ),
        ),
    );
    kept
}

/// A get a kept query holds open past a step that ended its session, cancelled by its token then,
/// is let go of at the cancel: its row, which holds its token link, is dropped, and the token
/// counts no link.
#[cfg(feature = "local-queryable")]
#[test]
fn a_get_cancelled_after_a_step_ended_the_session_is_let_go_of_then() {
    use wz_capi_port::cancellation::CancellationToken;

    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (router, engine) = opened_delivering(&sim);
        super::get::settle(&sim, &router, &engine, Command::Silence);
        let kept = keeping(&engine, "demo/ended/q/**");
        let token = CancellationToken::new().expect("a token place is free");
        let (issued, leg) = super::get::ask(
            &engine,
            "demo/ended/q/a",
            &local_get(),
            super::get::under(&token),
        );
        assert!(issued.is_ok(), "{issued:?}");
        let held = kept
            .lock()
            .unwrap()
            .take()
            .expect("the queryable kept the query");
        end_by_a_step(&sim, router, &engine);
        assert!(
            !leg.lock().unwrap().ended,
            "CONTROL: the kept query holds the get open past the end"
        );
        token.cancel_without_waiting();
        assert!(
            leg.lock().unwrap().ended,
            "the cancel let go of the get's callback"
        );
        assert_eq!(token.active(), 0, "and of the link it held");
        engine.release_query(held);
        SessionDrive::close(&*engine);
    });
}

/// The gets one owner asked: the tag each handed back at its end.
#[cfg(feature = "local-queryable")]
#[derive(Default)]
struct Owner {
    ended: std::sync::Mutex<Vec<u64>>,
}

/// An owner's get's call: the test reads no reply of it.
#[cfg(feature = "local-queryable")]
unsafe fn owner_reply(
    _owner: *mut core::ffi::c_void,
    _reply: &wz_session_core::reply_sink::ReplyRef<'_>,
) {
}

/// An owner's get's end: its tag kept on the owner.
#[cfg(feature = "local-queryable")]
unsafe fn owner_end(
    owner: *mut core::ffi::c_void,
    tag: u64,
    _end: wz_capi_port::GetOutcome,
    _: wz_capi_port::LegsLeft<'_>,
) {
    // SAFETY: the owner is an `Owner` the test leaked.
    unsafe { &*owner.cast::<Owner>() }
        .ended
        .lock()
        .unwrap()
        .push(tag);
}

/// The gets of one owner a kept query holds open past a step that ended its session, cancelled by
/// the owner then, are ended at the cancellation, each handing back its tag once.
#[cfg(feature = "local-queryable")]
#[test]
fn an_owners_gets_cancelled_after_a_step_ended_the_session_are_ended_then() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (router, engine) = opened_delivering(&sim);
        super::get::settle(&sim, &router, &engine, Command::Silence);
        let kept = keeping(&engine, "demo/ended/o/**");
        let owner: &'static Owner = Box::leak(Box::default());
        let at = core::ptr::from_ref(owner)
            .cast_mut()
            .cast::<core::ffi::c_void>();
        // SAFETY: the owner stands for the process, and neither function holds a lock the engine
        // does.
        let callback =
            unsafe { wz_capi_port::ReplyCallback::of_owner(owner_reply, at, 7, owner_end) };
        let issued = engine.issue_get(
            &wz_capi_port::GetOrder::plain(
                "demo/ended/o/a",
                &WireKey::literal(),
                wz_capi_port::GetOf::Query(wz_session_core::query_parts::QueryAsk {
                    owner: Some(wz_capi_port::GetsOwner::of_place(at)),
                    ..local_get().ask()
                }),
            ),
            None,
            callback,
        );
        assert!(issued.is_ok(), "{issued:?}");
        let held = kept
            .lock()
            .unwrap()
            .take()
            .expect("the queryable kept the query");
        end_by_a_step(&sim, router, &engine);
        assert!(
            owner.ended.lock().unwrap().is_empty(),
            "CONTROL: the kept query holds the get open past the end"
        );
        wz_capi_port::SessionApi::cancel_gets_of(
            &*engine,
            wz_capi_port::GetsOwner::of_place(owner),
            true,
        );
        assert_eq!(
            *owner.ended.lock().unwrap(),
            [7],
            "the cancellation ended it"
        );
        engine.release_query(held);
        SessionDrive::close(&*engine);
        assert_eq!(*owner.ended.lock().unwrap(), [7], "once");
    });
}

/// A query the program keeps past a step that ended its session, which the router asked, lets go
/// of its row when the program lets go of it, with no Final sent on the link, which is down, and a
/// second release lets go of nothing more. Turned red by a release that reaches a live session
/// alone, which leaves the row and the kept answer to the close.
#[cfg(feature = "queryable")]
#[test]
fn a_kept_query_released_after_a_step_ended_the_session_lets_go_of_its_row() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (router, engine) = opened(&sim);
        let kept = keeping(&engine, "demo/ended/r/**");
        sim.steps_until(&engine, 0, "the router to see the queryable", || {
            router.seen(|s| s.declares) >= 1
        });
        router.send(Command::Query(9, "demo/ended/r/a"));
        sim.steps_until(&engine, 0, "the queryable to keep the query", || {
            kept.lock().unwrap().is_some()
        });
        let held = kept
            .lock()
            .unwrap()
            .take()
            .expect("the queryable kept the query");
        end_by_a_step(&sim, router, &engine);
        assert_eq!(
            engine.held_query(held),
            (true, 1),
            "CONTROL: the ended session holds the kept query's row"
        );
        engine.release_query(held);
        assert_eq!(
            engine.held_query(held),
            (false, 0),
            "the release let go of the keep and the row with it"
        );
        engine.release_query(held);
        assert_eq!(engine.held_query(held), (false, 0), "nothing more");
        SessionDrive::close(&*engine);
    });
}

/// A query of the session's own get the program keeps past a step that ended its session ends
/// that get when the program lets go of it, as on a session that goes on: the get's callback is
/// let go of then. Turned red by a release that reaches a live session alone, which leaves the get
/// open to the close.
#[cfg(feature = "local-queryable")]
#[test]
fn a_kept_query_released_after_a_step_ended_the_session_ends_the_get_it_held_open() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (router, engine) = opened_delivering(&sim);
        super::get::settle(&sim, &router, &engine, Command::Silence);
        let kept = keeping(&engine, "demo/ended/l/**");
        let (issued, leg) = super::get::ask(&engine, "demo/ended/l/a", &local_get(), None);
        assert!(issued.is_ok(), "{issued:?}");
        let held = kept
            .lock()
            .unwrap()
            .take()
            .expect("the queryable kept the query");
        end_by_a_step(&sim, router, &engine);
        assert!(
            !leg.lock().unwrap().ended,
            "CONTROL: the kept query holds the get open past the end"
        );
        assert!(
            engine.held_query(held).0,
            "CONTROL: and the ended session keeps the query"
        );
        engine.release_query(held);
        assert!(
            leg.lock().unwrap().ended,
            "the release ended the get and let go of its callback"
        );
        assert!(!engine.held_query(held).0, "and let go of the keep");
        SessionDrive::close(&*engine);
    });
}
