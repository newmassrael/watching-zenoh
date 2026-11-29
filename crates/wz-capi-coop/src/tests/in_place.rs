// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The session that reads each inbound datagram where its link holds it (`rx-in-place`): a Push
//! reaches the subscriber, and a Response the get that asked for it, from the frame's own bytes,
//! each record lent for its dispatch, as the copying receive delivers them.

use std::sync::{Arc, Mutex, OnceLock};

use wz_capi_port::{SessionEngine, SubscriberSink, WireKey};
use wz_session_core::limit_binding::Quota;
use wz_session_core::locality::Locality;
use wz_session_core::sink::SampleView;

use super::entity_tables::lowered;
use super::{open, open_under, until, CatchAll, Command, Engine, Router};
use crate::{EngineHandle, EngineHold};

/// A Push the router sends is read in place and reaches the subscriber with its key and payload.
#[test]
fn a_push_read_in_place_reaches_the_subscriber() {
    let router = Router::start(CatchAll::None);
    let engine = open(&router);
    let got = Arc::new(Mutex::new(Vec::new()));
    let into = got.clone();
    engine
        .declare_entity_on_wire(
            "demo/**",
            WireKey::literal(),
            None,
            wz_capi_port::EntityOrder::Subscriber {
                allowed_origin: Locality::Any,
                sink: {
                    let into = into.clone();
                    SubscriberSink::shared(move |sample: &dyn SampleView| {
                        into.lock()
                            .unwrap()
                            .push((sample.keyexpr().to_owned(), sample.payload().to_vec()));
                    })
                },
            },
        )
        .expect("the session declares the subscriber");
    until(&engine, "the router to see the subscriber", || {
        router.seen(|s| s.declares >= 1)
    });
    router.send(Command::Push("demo/in-place", b"lent"));
    until(&engine, "the sample", || !got.lock().unwrap().is_empty());
    assert_eq!(
        *got.lock().unwrap(),
        [("demo/in-place".to_owned(), b"lent".to_vec())]
    );
}

/// A Push naming the router's alias of a key with no suffix is handed its key where the session's
/// key arena keeps the alias. The router undeclares the alias in the same frame, after the Push,
/// so the alias is gone before the callback runs: the callback still reads the key, and the arena
/// holds as much as it did with the alias declared, the round holding the alias's block. The
/// round lets go of the block at the session's next step, and the arena is back to what it held
/// before the alias. The CONTROL is the Push after the undeclaration, which the session can no
/// longer resolve and drops: one sample reaches the callback. Turned red by a round that copies
/// the key (the arena smaller while the callback runs) or never lets go of the block.
#[test]
fn a_key_named_by_an_alias_the_peer_undeclares_is_read_where_the_alias_kept_it() {
    let router = Router::start(CatchAll::None);
    let engine = open(&router);
    let watched: Arc<OnceLock<EngineHandle<Engine>>> = Arc::default();
    let got = Arc::new(Mutex::new(Vec::new()));
    let sink = {
        let (watched, got) = (watched.clone(), got.clone());
        SubscriberSink::shared(move |sample: &dyn SampleView| {
            // Called with no lock of the session held (decision D8), so the arena can be read.
            let used = watched
                .get()
                .and_then(EngineHandle::upgrade)
                .map(|engine| engine.key_counts().used);
            got.lock().unwrap().push((
                sample.keyexpr().to_owned(),
                sample.payload().to_vec(),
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
            wz_capi_port::EntityOrder::Subscriber {
                allowed_origin: Locality::Any,
                sink,
            },
        )
        .expect("the session declares the subscriber");
    until(&engine, "the router to see the subscriber", || {
        router.seen(|s| s.declares >= 1)
    });
    let before = engine.key_counts().used;
    router.send(Command::DeclareKeyexpr(9, "demo/alias"));
    until(&engine, "the alias in the session's key arena", || {
        engine.key_counts().used > before
    });
    let declared = engine.key_counts().used;
    router.send(Command::PushAliasThenUndeclare(9, b"v"));
    until(&engine, "the sample", || !got.lock().unwrap().is_empty());
    until(&engine, "the alias's block back", || {
        engine.key_counts().used == before
    });
    assert_eq!(
        *got.lock().unwrap(),
        [("demo/alias".to_owned(), b"v".to_vec(), Some(declared))],
        "the key read where the alias kept it, after the alias was undeclared"
    );
}

/// A batch that carries more samples than the session's round holds reaches the subscriber whole
/// and in order, each sample once and with the session free, however the read hands them out:
/// where the round fills, the rest of the batch waits in the link while the round is handed out,
/// and the read goes on from the next sample, losing none (decision Q4). The CONTROL is the
/// session's count of the samples it handed out.
#[test]
fn a_batch_of_more_samples_than_the_round_holds_reaches_the_subscriber_in_order() {
    const SAMPLES: u8 = 24;
    const RECORDS: usize = 4;
    let router = Router::start(CatchAll::None);
    let engine = open_under(
        &router,
        lowered(|l| l.select_delivery_lane_events(Quota::at_most(RECORDS))),
    );
    let got = Arc::new(Mutex::new(Vec::new()));
    let into = got.clone();
    let session = EngineHold::downgrade(&engine);
    engine
        .declare_entity_on_wire(
            "demo/**",
            WireKey::literal(),
            None,
            wz_capi_port::EntityOrder::Subscriber {
                allowed_origin: Locality::Any,
                sink: SubscriberSink::shared(move |sample: &dyn SampleView| {
                    let free = session.upgrade().map(|engine| engine.session_is_free());
                    into.lock().unwrap().push((sample.payload().to_vec(), free));
                }),
            },
        )
        .expect("the session declares the subscriber");
    until(&engine, "the router to see the subscriber", || {
        router.seen(|s| s.declares >= 1)
    });
    let handed = engine.samples_handed();
    router.send(Command::PushBatch("demo/batch", SAMPLES));
    until(&engine, "every sample", || {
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
}

/// A get the router's queryable answers ends with its reply, read in place, and its Final.
#[cfg(feature = "query")]
#[test]
fn a_reply_read_in_place_answers_its_get() {
    use super::get::{ask, remote_get};
    use super::settle;
    use wz_session_core::reply_sink::ReplyKind;

    let router = Router::start(CatchAll::None);
    let engine = open(&router);
    settle(&router, &engine, Command::Answer("demo/g/**", b"r"));
    let (issued, leg) = ask(&engine, "demo/g/a", &remote_get(), None, None);
    assert_eq!(issued, Ok(1), "one leg: the link's peer");
    until(&engine, "the leg to end", || leg.lock().unwrap().ended);
    assert_eq!(
        leg.lock().unwrap().replies,
        vec![(ReplyKind::Put, "demo/g/a".to_owned(), b"r".to_vec())]
    );
}

/// The engine's tables are handed an owned record only where its receive projects one: the build
/// whose session core lends only (`RX_LENT_ONLY`), with no counter that reads owned messages, hands
/// them none, so their readers of owned messages are left out of its text; any other build hands
/// them the batch it was given.
#[test]
fn the_tables_take_owned_records_only_where_the_engine_projects_them() {
    use wz_session_core::driver_loop::{owned_records, OWNED_RECORDS, RX_LENT_ONLY};
    let lends_only = RX_LENT_ONLY && !cfg!(feature = "transport-stats");
    assert_eq!(OWNED_RECORDS, !lends_only);
    assert_eq!(
        owned_records(&[]).is_some(),
        !lends_only,
        "an empty batch is read only where owned records are"
    );
}

/// The walk of a frame this engine reads in place lends every record (`rx-lent-control`): in the
/// build whose tables take no owned record (the C library's, `rx-lent-only` with no counters), the
/// walk's one-record buffer is a marker of no size too, so the build links no drop of an owned
/// message for a list that is always empty. Run with `--features wz-session-core/rx-lent-only` to
/// build that form.
#[test]
fn the_walk_holds_a_record_buffer_of_no_size_where_the_tables_take_no_owned_record() {
    use wz_session_core::driver_loop::OWNED_RECORDS;
    use wz_session_core::network_message::{new_record_buf, RecordBuf};
    let mut record = new_record_buf();
    record.clear();
    const {
        assert!(
            OWNED_RECORDS || core::mem::size_of::<RecordBuf>() == 0,
            "a build that lends every record holds a buffer of no size"
        );
    }
}

/// The records an outcome carries are a list of no size in the build whose tables take no owned
/// record, so an outcome dropped there links no drop of an owned message; in either form a frame
/// with no record reads as an empty batch, and the tables are handed it only where they read owned
/// records. Run with `--features wz-session-core/rx-lent-only` to build the form of no size.
#[test]
fn an_outcome_holds_a_batch_of_no_size_where_the_tables_take_no_owned_record() {
    use wz_session_core::driver_loop::{
        frame_records, owned_records, DriverLoopOutcome, FrameRecords, OWNED_RECORDS,
    };
    const {
        assert!(
            OWNED_RECORDS == (core::mem::size_of::<FrameRecords>() != 0),
            "the batch is owned exactly where the tables read owned records"
        );
    }
    let outcome = DriverLoopOutcome::FramePayload {
        reliable: true,
        sn: 0,
        messages: frame_records(Vec::new()),
        has_ext: false,
        extensions: Vec::new(),
        priority: wz_session_core::qos::Priority::DEFAULT,
    };
    let DriverLoopOutcome::FramePayload { messages, .. } = &outcome else {
        panic!("built as a frame's payload, got {outcome:?}");
    };
    assert!(messages.is_empty());
    assert_eq!(owned_records(messages).is_some(), OWNED_RECORDS);
    assert!(FrameRecords::new().is_empty());
}
