// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A session's judge of the samples it receives (`sample-verdict`) is asked once for each sample,
//! before any subscriber is handed it, and every subscriber its key reaches reads that one verdict.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use wz_capi_port::{SubscriberSink, WireKey};
use wz_session_core::frame_verdict::{ProtectRefused, Status, Verdict};
use wz_session_core::kept::Shared;
use wz_session_core::locality::Locality;
use wz_session_core::publish_options::PublishOptions;
use wz_session_core::sink::{SampleJudge, SampleRef};

use super::listen::{world_client, world_listening};
use super::sim::{each_seed, Sim, STAND_IN_AT};
use crate::SessionSampleJudge;

/// A judge of the keys under `demo/e2e/` that numbers the samples it judged, from 0, as their
/// counter, and judges no other key.
#[derive(Default)]
struct Numbering {
    asked: AtomicU64,
}

impl SampleJudge for Numbering {
    fn judge(&self, sample: &SampleRef<'_>) -> Option<Verdict> {
        if !sample.keyexpr.starts_with("demo/e2e/") {
            return None;
        }
        let counter = self.asked.fetch_add(1, Ordering::Relaxed);
        Some(Verdict {
            status: if counter == 0 {
                Status::First
            } else {
                Status::Ok
            },
            failed: 0,
            unslotted: None,
            stream: Some(0),
            counter: Some(counter),
            step: None,
            kind: None,
            result: None,
            sender: None,
            timeout: false,
            silence_ms: None,
            payload_offset: 0,
            payload_bytes: sample.payload.len(),
        })
    }

    // The tests put payloads as they are: only what the session hands out is judged here.
    fn protect(
        &self,
        _keyexpr: &str,
        payload: &[u8],
        send: &mut dyn FnMut(&[u8]),
    ) -> Result<(), ProtectRefused> {
        send(payload);
        Ok(())
    }
}

/// What a subscriber of the test read of each sample's verdict, in the order it was handed them.
type Seen = Arc<Mutex<Vec<Option<Verdict>>>>;

/// A subscriber of `session` on `key` that keeps the verdict each sample carries.
fn subscribing(session: &wz_capi_port::PortEngine, key: &str) -> Seen {
    let seen = Seen::default();
    let into = seen.clone();
    session
        .declare_entity_on_wire(
            key,
            WireKey::literal(),
            None,
            wz_capi_port::ListenerAsk::subscriber(
                Locality::Any,
                SubscriberSink::shared(move |sample: &SampleRef<'_>| {
                    into.lock().unwrap().push(sample.verdict.cloned());
                }),
            ),
        )
        .expect("the session declares the subscriber");
    seen
}

/// The counters of the verdicts `seen` holds, `None` for a sample handed with none.
fn counters(seen: &Seen) -> Vec<Option<u64>> {
    seen.lock()
        .unwrap()
        .iter()
        .map(|verdict| verdict.as_ref().and_then(|verdict| verdict.counter))
        .collect()
}

/// Two puts of a client on one protected key, reaching a wildcard subscriber and a literal one of
/// the listener, are judged once each: both subscribers read counters 0 and 1, and the judge was
/// asked twice. A key the judge does not judge reaches its subscriber with no verdict. Run under
/// each seed of `SEEDS`. Turned red by a judge asked inside the walk of the calls rather than once
/// before it (`call_pinned`), whose second subscriber would read the next counter, or by a call
/// handed the record without the verdict.
#[test]
fn every_subscriber_of_a_sample_reads_the_one_verdict() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let Ok(judge) = Shared::try_boxed(Numbering::default()) else {
            panic!("the heap has room for the judge");
        };
        let held = judge.clone();
        let (listener, at) = world_listening(&sim, move |config| {
            let judge = SessionSampleJudge::of(held).expect("room for the session's share of it");
            config.asks.sample_judge = Some(judge);
        });
        let client = world_client(&sim, &at, 3, 0xc1);
        sim.turns_until("the node to hold the face", || listener.faces_up() == 1);
        let wildcard = subscribing(&*listener, "demo/e2e/**");
        let literal = subscribing(&*listener, "demo/e2e/one");
        let plain = subscribing(&*listener, "demo/plain");
        sim.turns_to_rest();
        let put = |key: &str| {
            client
                .publish_on_wire_all(
                    key,
                    &WireKey::literal(),
                    b"p",
                    &PublishOptions::put().with_locality(Locality::Remote),
                )
                .expect("a put the link carries");
        };
        put("demo/e2e/one");
        put("demo/e2e/one");
        put("demo/plain");
        sim.turns_until("the samples to arrive", || {
            literal.lock().unwrap().len() == 2 && plain.lock().unwrap().len() == 1
        });
        sim.turns_to_rest();
        assert_eq!(
            counters(&wildcard),
            vec![Some(0), Some(1)],
            "the wildcard's"
        );
        assert_eq!(counters(&literal), vec![Some(0), Some(1)], "the literal's");
        assert_eq!(
            *wildcard.lock().unwrap(),
            *literal.lock().unwrap(),
            "the two read one verdict"
        );
        assert_eq!(judge.asked.load(Ordering::Relaxed), 2, "judged once each");
        assert_eq!(*plain.lock().unwrap(), vec![None], "a key no judge judges");
        #[cfg(wz_push_runs)]
        assert_eq!(
            listener.takes.repeats.load(Ordering::SeqCst),
            2,
            "CONTROL: each Push after the first was known by its bytes, and judged"
        );
    });
}

/// A session whose config names no judge hands every sample with no verdict. Turned red by a
/// record that carries a verdict no judge gave.
#[test]
fn a_session_with_no_judge_hands_no_verdict() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (listener, at) = world_listening(&sim, |_| {});
        let client = world_client(&sim, &at, 3, 0xc1);
        sim.turns_until("the node to hold the face", || listener.faces_up() == 1);
        let heard = subscribing(&*listener, "demo/e2e/**");
        sim.turns_to_rest();
        client
            .publish_on_wire_all(
                "demo/e2e/one",
                &WireKey::literal(),
                b"p",
                &PublishOptions::put().with_locality(Locality::Remote),
            )
            .expect("a put the link carries");
        sim.turns_until("the sample to arrive", || !heard.lock().unwrap().is_empty());
        assert_eq!(*heard.lock().unwrap(), vec![None]);
    });
}

/// A judge of no key, which counts in what it holds that it was let go of.
struct LetGo(Arc<AtomicU64>);

impl SampleJudge for LetGo {
    fn judge(&self, _sample: &SampleRef<'_>) -> Option<Verdict> {
        None
    }

    fn protect(
        &self,
        _keyexpr: &str,
        payload: &[u8],
        send: &mut dyn FnMut(&[u8]),
    ) -> Result<(), ProtectRefused> {
        send(payload);
        Ok(())
    }
}

impl Drop for LetGo {
    fn drop(&mut self) {
        self.0.fetch_add(1, Ordering::Relaxed);
    }
}

/// What an open asks is let go of once, whichever way the open ends: an open refused by a text it
/// cannot read, before anything is prepared, and one whose peer never answers, refused with its
/// engine made, both let go of the judge they were handed; an open that stands holds it as long as
/// its session does. Turned red by an open that moves the judge to its engine and drops the input
/// that held it too, by one that ends the input without its asks, and by an engine that keeps none.
#[test]
fn what_an_open_asks_is_let_go_of_once_however_it_ends() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        // The open that no peer answers waits its time out.
        sim.spend_idle_waits();
        let let_go = Arc::new(AtomicU64::new(0));
        let config = || {
            let judge = SessionSampleJudge::of(LetGo(let_go.clone())).expect("room for the judge");
            sim.config().asking(|asks| crate::OpenAsks {
                sample_judge: Some(judge),
                ..asks
            })
        };
        let refused = |config: super::Stated| {
            sim.try_open_made_in(
                sim.entropy(),
                config,
                wz_session_core::policy::SessionPolicy::defaults(),
                crate::arena::OpenStorage {
                    memory: crate::arena::AnyMemory::of(&crate::arena::AllocatorMemory),
                    plan: crate::arena::PlanFrom::config(),
                },
            )
            .err()
        };
        let let_go = || let_go.load(Ordering::Relaxed);

        let unread = refused(config().dial(["no-scheme"]));
        assert!(
            matches!(unread, Some(crate::OpenError::Unreachable(_))),
            "CONTROL: refused by the text it names: {unread:?}"
        );
        assert_eq!(sim.addressed_to(STAND_IN_AT), 0, "CONTROL: nothing dialled");
        assert_eq!(let_go(), 1, "by the open that read no endpoint");

        let unanswered = refused(config());
        assert!(unanswered.is_some(), "CONTROL: no peer answers");
        assert!(sim.addressed_to(STAND_IN_AT) > 0, "CONTROL: it dialled");
        assert_eq!(let_go(), 2, "by the open that was not answered");

        let _router = sim.stand_in(super::CatchAll::None);
        let engine = sim.open(config());
        assert_eq!(let_go(), 2, "the session holds its judge");
        drop(engine);
        assert_eq!(let_go(), 3, "with the session");
    });
}
