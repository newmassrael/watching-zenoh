//
// Copyright (c) 2023 ZettaScale Technology
//
// This program and the accompanying materials are made available under the
// terms of the Eclipse Public License 2.0 which is available at
// http://www.eclipse.org/legal/epl-2.0, or the Apache License, Version 2.0
// which is available at https://www.apache.org/licenses/LICENSE-2.0.
//
// SPDX-License-Identifier: EPL-2.0 OR Apache-2.0
//
// Contributors:
//   ZettaScale Zenoh Team, <zenoh@zettascale.tech>
//
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
// Modified by newmassrael in 2026 for watching-zenoh. Derived from zenoh-ext 1.10.2, file
// src/querying_subscriber.rs (https://github.com/eclipse-zenoh/zenoh, tag 1.10.2). This is a
// partial derivative and a modified one, the module of that file's tests: this crate's own tests
// of the merge it makes; none of them is upstream's.

//! The merge a fetching subscriber makes of what its fetches brought with what was published
//! meanwhile: the order the queue hands its samples on in, the one sample it keeps of a timestamp,
//! the moment the last pending fetch hands them on, and a reply that is an error.

#![allow(deprecated)]

use std::{
    sync::{Arc, Mutex},
    time::Duration,
};

use zenoh::{
    handlers::Callback,
    internal::zerror,
    key_expr::KeyExpr,
    sample::{Sample, SampleBuilder},
    time::{Timestamp, TimestampId, NTP64},
    Result as ZResult,
};

use super::{
    register_handler, run_fetch, ExtractSample, InnerState, KeySpace, LivelinessSpace, MergeQueue,
    UserSpace,
};

fn key() -> KeyExpr<'static> {
    KeyExpr::try_from("zext/merge/key").expect("a key expression")
}

fn unstamped(payload: &str) -> Sample {
    SampleBuilder::put(key(), payload).into()
}

/// A sample stamped `seconds` after the epoch by one clock.
fn stamped(seconds: u64, payload: &str) -> Sample {
    let clock = TimestampId::try_from([1u8]).expect("a clock's id");
    SampleBuilder::put(key(), payload)
        .timestamp(Timestamp::new(
            NTP64::from(Duration::from_secs(seconds)),
            clock,
        ))
        .into()
}

fn text(sample: &Sample) -> String {
    sample.payload().try_to_string().expect("text").into_owned()
}

/// A subscriber's state, shared with the fetches that complete it.
type SharedState = Arc<Mutex<InnerState>>;

/// The payloads a receiver's callback was handed, in the order it was handed them.
type Payloads = Arc<Mutex<Vec<String>>>;

/// A subscriber's state with no fetch pending, and the callback of its receiver beside the
/// payloads that callback was handed.
fn subscriber() -> (SharedState, Callback<Sample>, Payloads) {
    let state = Arc::new(Mutex::new(InnerState {
        pending_fetches: 0,
        merge_queue: MergeQueue::new(),
    }));
    let handed = Arc::new(Mutex::new(Vec::new()));
    let sink = handed.clone();
    let callback = Callback::from(move |sample: Sample| {
        sink.lock().expect("the payloads").push(text(&sample));
    });
    (state, callback, handed)
}

/// What a test's fetch hands on: a sample, or the error a reply may be.
struct Fetched(Option<Sample>);

impl ExtractSample for Fetched {
    fn extract(self) -> ZResult<Sample> {
        self.0
            .ok_or_else(|| zerror!("the reply is an error").into())
    }
}

#[test]
fn the_queue_hands_on_unstamped_samples_first_and_stamped_ones_by_their_time() {
    let mut queue = MergeQueue::new();
    queue.push(stamped(3, "c"));
    queue.push(unstamped("u1"));
    queue.push(stamped(1, "a"));
    queue.push(unstamped("u2"));
    queue.push(stamped(2, "b"));
    assert_eq!(queue.len(), 5);
    let order: Vec<String> = queue.drain().map(|sample| text(&sample)).collect();
    assert_eq!(order, ["u1", "u2", "a", "b", "c"]);
    assert_eq!(queue.len(), 0, "a drained queue holds nothing");
}

#[test]
fn the_queue_keeps_the_first_sample_of_a_timestamp() {
    let mut queue = MergeQueue::new();
    queue.push(stamped(1, "first"));
    queue.push(stamped(1, "again"));
    assert_eq!(queue.len(), 1);
    let kept: Vec<String> = queue.drain().map(|sample| text(&sample)).collect();
    assert_eq!(kept, ["first"]);
}

#[test]
fn each_space_names_its_key_space() {
    assert!(matches!(KeySpace::from(UserSpace), KeySpace::User));
    assert!(matches!(
        KeySpace::from(LivelinessSpace),
        KeySpace::Liveliness
    ));
}

#[test]
fn what_fetches_brought_is_handed_on_when_the_last_of_them_ends() {
    let (state, callback, handed) = subscriber();
    let first = register_handler(state.clone(), callback.clone());
    let second = register_handler(state.clone(), callback);
    assert_eq!(state.lock().expect("the state").pending_fetches, 2);
    for sample in [stamped(2, "late"), stamped(1, "early")] {
        state.lock().expect("the state").merge_queue.push(sample);
    }
    drop(first);
    assert!(
        handed.lock().expect("the payloads").is_empty(),
        "a fetch is still pending"
    );
    assert_eq!(state.lock().expect("the state").pending_fetches, 1);
    drop(second);
    assert_eq!(*handed.lock().expect("the payloads"), ["early", "late"]);
    assert_eq!(state.lock().expect("the state").pending_fetches, 0);
    assert_eq!(state.lock().expect("the state").merge_queue.len(), 0);
}

#[test]
fn a_fetch_merges_the_samples_it_brought_and_leaves_out_an_error() {
    let (state, callback, handed) = subscriber();
    let handler = register_handler(state.clone(), callback);
    run_fetch(
        |hand: Box<dyn Fn(Fetched) + Send + Sync>| {
            hand(Fetched(Some(stamped(2, "b"))));
            hand(Fetched(None));
            hand(Fetched(Some(stamped(1, "a"))));
            assert_eq!(
                state.lock().expect("the state").merge_queue.len(),
                2,
                "the samples wait for the fetch to end"
            );
            Ok(())
        },
        handler,
    )
    .expect("the fetch's function answered no error");
    // The fetch's function let go of what it was handed, the last holder of the pending fetch.
    assert_eq!(*handed.lock().expect("the payloads"), ["a", "b"]);
    assert_eq!(state.lock().expect("the state").pending_fetches, 0);
}

#[test]
fn a_fetch_that_fails_answers_its_error_and_holds_nothing_back() {
    let (state, callback, handed) = subscriber();
    let handler = register_handler(state.clone(), callback);
    state
        .lock()
        .expect("the state")
        .merge_queue
        .push(unstamped("published meanwhile"));
    let failed = run_fetch(
        |_hand: Box<dyn Fn(Fetched) + Send + Sync>| -> ZResult<()> {
            Err(zerror!("no route").into())
        },
        handler,
    )
    .expect_err("the fetch's function answered an error");
    assert!(failed.to_string().contains("no route"), "{failed}");
    assert_eq!(state.lock().expect("the state").pending_fetches, 0);
    assert_eq!(
        *handed.lock().expect("the payloads"),
        ["published meanwhile"]
    );
}
