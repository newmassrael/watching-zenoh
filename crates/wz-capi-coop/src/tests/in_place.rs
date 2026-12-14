// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The session reads each inbound datagram where its link holds it: a Push reaches the subscriber,
//! and a Response the get that asked for it, from the frame's own bytes, each record lent for its
//! dispatch. The session's links are the engine's own over the simulated world's sockets
//! (`Sim::open_ip`), which lend the buffers of its arena as a host's links do.

use std::sync::{Arc, Mutex, OnceLock};

use wz_capi_port::{SubscriberSink, WireKey};
use wz_session_core::locality::Locality;
use wz_session_core::sink::SampleRef;

use super::sim::{each_seed, IpEngine, Sim};
use super::{CatchAll, Command};
use crate::{EngineHandle, EngineHold};

/// A Push the router sends is read in place and reaches the subscriber with its key and payload.
#[test]
fn a_push_read_in_place_reaches_the_subscriber() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = sim.stand_in(CatchAll::None);
        let engine = sim.open_ip(sim.config());
        let got = Arc::new(Mutex::new(Vec::new()));
        let into = got.clone();
        engine
            .declare_entity_on_wire(
                "demo/**",
                WireKey::literal(),
                None,
                wz_capi_port::EntityOrder::subscriber(Locality::Any, {
                    let into = into.clone();
                    SubscriberSink::shared(move |sample: &SampleRef<'_>| {
                        into.lock()
                            .unwrap()
                            .push((sample.keyexpr.to_owned(), sample.payload.to_vec()));
                    })
                }),
            )
            .expect("the session declares the subscriber");
        sim.reads_until(&engine, "the router to see the subscriber", || {
            router.seen(|s| s.declares >= 1)
        });
        router.send(Command::Push("demo/in-place", b"lent"));
        sim.reads_until(&engine, "the sample", || !got.lock().unwrap().is_empty());
        assert_eq!(
            *got.lock().unwrap(),
            [("demo/in-place".to_owned(), b"lent".to_vec())]
        );
    });
}

/// A Push naming the router's alias of a key with no suffix is handed its key where the session's
/// key arena keeps the alias. The router undeclares the alias in the same frame, after the Push;
/// the read hands each record out where it lies, so the callback runs before the undeclaration is
/// applied and reads the key with the arena holding the alias's block, and once the undeclaration
/// is applied the arena is back to what it held before the alias. The CONTROL is the Push after
/// the undeclaration, which the session can no longer resolve and drops: one sample reaches the
/// callback. Turned red by a read that applies the undeclaration before the Push's callback, or
/// one that never lets go of the alias's block.
#[test]
fn a_key_named_by_an_alias_the_peer_undeclares_is_read_where_the_alias_kept_it() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = sim.stand_in(CatchAll::None);
        let engine = sim.open_ip(sim.config());
        let watched: Arc<OnceLock<EngineHandle<IpEngine>>> = Arc::default();
        let got = Arc::new(Mutex::new(Vec::new()));
        let sink = {
            let (watched, got) = (watched.clone(), got.clone());
            SubscriberSink::shared(move |sample: &SampleRef<'_>| {
                // Called with no lock of the session held (decision D8), so the arena can be read.
                let used = watched
                    .get()
                    .and_then(EngineHandle::upgrade)
                    .map(|engine| engine.key_counts().used);
                got.lock().unwrap().push((
                    sample.keyexpr.to_owned(),
                    sample.payload.to_vec(),
                    used,
                ));
            })
        };
        let _ = watched.set(EngineHold::downgrade(&engine));
        engine
            .declare_entity_on_wire(
                "demo/**",
                WireKey::literal(),
                None,
                wz_capi_port::EntityOrder::subscriber(Locality::Any, sink),
            )
            .expect("the session declares the subscriber");
        sim.reads_until(&engine, "the router to see the subscriber", || {
            router.seen(|s| s.declares >= 1)
        });
        let before = engine.key_counts().used;
        router.send(Command::DeclareKeyexpr(9, "demo/alias"));
        sim.reads_until(&engine, "the alias in the session's key arena", || {
            engine.key_counts().used > before
        });
        let declared = engine.key_counts().used;
        router.send(Command::PushAliasThenUndeclare(9, b"v"));
        sim.reads_until(&engine, "the sample", || !got.lock().unwrap().is_empty());
        sim.reads_until(&engine, "the alias's block back", || {
            engine.key_counts().used == before
        });
        assert_eq!(
            *got.lock().unwrap(),
            [("demo/alias".to_owned(), b"v".to_vec(), Some(declared))],
            "the key read where the alias kept it, after the alias was undeclared"
        );
    });
}

/// Where the build keeps the receive key plans, the count of moves the plans are read under turns
/// at its last value, and every face's plans are forgotten before a plan is read under the count
/// started again: a Push by the router's alias whose plan was read at the count's first value, a
/// subscriber declared since, is handed to that subscriber after the turn. The CONTROL is the
/// first Push, which reaches the one subscriber then declared, and, where a link's read hands a
/// Push with nothing of the session held over what it kept of its peer's naming
/// (`wz_pushes_apart`), the second Push read with the session held, the router's record before
/// it having forgotten what was kept. Turned red by a turn that leaves a plan kept
/// (`Dispatch::lend_push` not forgetting every face's plans), or no turn at all.
#[cfg(feature = "rx-key-plans")]
#[test]
fn a_turn_of_the_count_of_moves_forgets_the_plans_of_the_peers_aliases() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = sim.stand_in(CatchAll::None);
        let engine = sim.open_ip(sim.config());
        let got = Arc::new(Mutex::new(Vec::new()));
        let subscribe = |key: &'static str, mark: u8| {
            let into = got.clone();
            engine
                .declare_entity_on_wire(
                    key,
                    WireKey::literal(),
                    None,
                    wz_capi_port::EntityOrder::subscriber(
                        Locality::Any,
                        SubscriberSink::shared(move |sample: &SampleRef<'_>| {
                            into.lock().unwrap().push((mark, sample.payload.to_vec()));
                        }),
                    ),
                )
                .expect("the session declares the subscriber");
        };
        subscribe("demo/**", 1);
        sim.reads_until(&engine, "the router to see the subscriber", || {
            router.seen(|s| s.declares >= 1)
        });
        let before = engine.key_counts().used;
        router.send(Command::DeclareKeyexpr(9, "demo/alias"));
        sim.reads_until(&engine, "the alias in the session's key arena", || {
            engine.key_counts().used > before
        });
        engine.plan_moves_at(1);
        router.send(Command::PushAlias(9, b"a"));
        sim.reads_until(&engine, "the first sample", || {
            got.lock().unwrap().len() == 1
        });
        assert_eq!(
            *got.lock().unwrap(),
            [(1, b"a".to_vec())],
            "CONTROL: the one subscriber"
        );
        subscribe("demo/alias", 2);
        sim.reads_until(&engine, "the router to see the second subscriber", || {
            router.seen(|s| s.declares >= 2)
        });
        // A Push handed with nothing of the session held reads no plan, and so turns no count: a
        // record of the link that is no Push has the next one read with the session held.
        let aliased = engine.key_counts().used;
        router.send(Command::DeclareKeyexpr(10, "demo/other"));
        sim.reads_until(
            &engine,
            "the second alias in the session's key arena",
            || engine.key_counts().used > aliased,
        );
        #[cfg(wz_pushes_apart)]
        let apart = engine
            .takes
            .pushes_apart
            .load(std::sync::atomic::Ordering::SeqCst);
        engine.plan_moves_at(u32::MAX);
        router.send(Command::PushAlias(9, b"b"));
        sim.reads_until(&engine, "the second sample to both", || {
            got.lock().unwrap().len() >= 3
        });
        #[cfg(wz_pushes_apart)]
        assert_eq!(
            engine
                .takes
                .pushes_apart
                .load(std::sync::atomic::Ordering::SeqCst),
            apart,
            "CONTROL: the Push after the turn was read with the session held"
        );
        let mut after = got.lock().unwrap()[1..].to_vec();
        after.sort();
        assert_eq!(
            after,
            [(1, b"b".to_vec()), (2, b"b".to_vec())],
            "the plan read before the turn is forgotten"
        );
        assert!(
            !engine.read_tables(|tables| tables.plans_turn_due()),
            "the count was turned"
        );
    });
}

/// A batch of many samples reaches the subscriber whole and in order, each sample once and with
/// the session free: the read hands each sample out as it reads it, the rest of the batch waiting
/// in the link meanwhile, and goes on from the next sample, losing none (decision Q4). The CONTROL
/// is the session's count of the samples it handed out.
#[test]
fn a_batch_of_many_samples_reaches_the_subscriber_in_order() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        const SAMPLES: u8 = 24;
        let router = sim.stand_in(CatchAll::None);
        let engine = sim.open_ip(sim.config());
        let got = Arc::new(Mutex::new(Vec::new()));
        let into = got.clone();
        let session = EngineHold::downgrade(&engine);
        engine
            .declare_entity_on_wire(
                "demo/**",
                WireKey::literal(),
                None,
                wz_capi_port::EntityOrder::subscriber(
                    Locality::Any,
                    SubscriberSink::shared(move |sample: &SampleRef<'_>| {
                        let free = session.upgrade().map(|engine| engine.session_is_free());
                        into.lock().unwrap().push((sample.payload.to_vec(), free));
                    }),
                ),
            )
            .expect("the session declares the subscriber");
        sim.reads_until(&engine, "the router to see the subscriber", || {
            router.seen(|s| s.declares >= 1)
        });
        let handed = engine.samples_handed();
        router.send(Command::PushBatch("demo/batch", SAMPLES));
        sim.reads_until(&engine, "every sample", || {
            got.lock().unwrap().len() >= usize::from(SAMPLES)
        });
        let sent: Vec<(Vec<u8>, Option<bool>)> = (0..SAMPLES)
            .map(|index| (vec![index], Some(true)))
            .collect();
        assert_eq!(
            *got.lock().unwrap(),
            sent,
            "each sample once, in the order sent, to a callback that found the session free"
        );
        assert_eq!(
            engine.samples_handed() - handed,
            usize::from(SAMPLES),
            "the session handed each sample of the batch once"
        );
    });
}

/// A get the router's queryable answers ends with its reply, read in place, and its Final.
#[cfg(feature = "query")]
#[test]
fn a_reply_read_in_place_answers_its_get() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        use super::get::{ask, remote_get, settle};
        use wz_session_core::reply_sink::ReplyKind;

        let router = sim.stand_in(CatchAll::None);
        let engine = sim.open_ip(sim.config());
        settle(&sim, &router, &engine, Command::Answer("demo/g/**", b"r"));
        let (issued, leg) = ask(&engine, "demo/g/a", &remote_get(), None);
        assert_eq!(issued, Ok(1), "one leg: the link's peer");
        sim.reads_until(&engine, "the leg to end", || leg.lock().unwrap().ended);
        assert_eq!(
            leg.lock().unwrap().replies,
            vec![(ReplyKind::Put, "demo/g/a".to_owned(), b"r".to_vec())]
        );
    });
}

/// The records a frame's outcome carries are a list of no size in every build that is not the
/// session core's own test, since every receive lends a frame's records, so an outcome dropped
/// links no drop of an owned message, and a frame with no record reads as an empty batch.
#[test]
fn an_outcome_holds_a_batch_of_no_size() {
    use wz_session_core::driver_loop::{DriverLoopOutcome, FrameRecords};
    const {
        assert!(
            core::mem::size_of::<FrameRecords>() == 0,
            "an outcome holds no owned record"
        );
    }
    let outcome = DriverLoopOutcome::FramePayload {
        reliable: true,
        sn: 0,
        messages: FrameRecords::new(),
        has_ext: false,
        priority: wz_session_core::qos::Priority::DEFAULT,
    };
    let DriverLoopOutcome::FramePayload { messages, .. } = &outcome else {
        panic!("built as a frame's payload, got {outcome:?}");
    };
    assert!(messages.is_empty());
}
