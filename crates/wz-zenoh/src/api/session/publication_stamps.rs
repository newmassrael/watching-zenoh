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
// Modified by newmassrael in 2026 for watching-zenoh. Derived from zenoh 1.10.2, file
// src/api/session.rs (https://github.com/eclipse-zenoh/zenoh, tag 1.10.2). This is a partial
// derivative and a modified one, a module of this crate's `session.rs`: the tests of the
// timestamps a stamping session gives what it publishes and receives, on either engine.

//! The timestamps either engine gives what a session publishes and what it receives, held to
//! upstream's where the session's role stamps (`timestamping/enabled`): a put or a delete of the
//! session takes the node's time unless the caller gave one
//! (`zenoh/src/api/session.rs` @ `let timestamp = timestamp.or_else(|| self.0.runtime.new_timestamp());`),
//! and a Put the node receives is stamped where it is bare and kept where it is not
//! (`zenoh/src/net/routing/dispatcher/pubsub.rs` @ `macro_rules! treat_timestamp {`).

use std::sync::mpsc::Receiver;
use std::time::{Duration, Instant};

use zenoh_core::Wait;

use crate::api::config::Config;
use crate::api::sample::{Sample, SampleKind};

/// What a subscriber is handed: its kind, its payload and the timestamp it carries.
type Heard = (SampleKind, String, Option<uhlc::Timestamp>);

/// A loopback port nothing holds, below every platform's ephemeral range, so a session that
/// listens on it is never handed another between the choice and the use; each number is handed
/// out once, as the tests of a process run side by side.
fn free_port() -> u16 {
    use std::sync::atomic::{AtomicU16, Ordering};

    static HANDED_OUT: AtomicU16 = AtomicU16::new(0);
    let start = 34_000 + (std::process::id() % 2_000) as u16;
    (0..2_000)
        .map(|_| start + HANDED_OUT.fetch_add(1, Ordering::Relaxed) % 2_000)
        .find(|port| std::net::TcpListener::bind(("127.0.0.1", *port)).is_ok())
        .expect("a free port below the ephemeral range")
}

/// A peer that looks for nobody, listening on `listen` and dialling `connect`, whose role
/// stamps where `stamps`.
fn peer(listen: &str, connect: &str, stamps: bool) -> Config {
    Config::from_json5(&format!(
        r#"{{ mode: "peer",
              listen: {{ endpoints: [{listen}] }},
              connect: {{ endpoints: [{connect}] }},
              timestamping: {{ enabled: {stamps} }},
              scouting: {{ multicast: {{ enabled: false }} }} }}"#
    ))
    .expect("a configuration zenoh reads")
}

/// The session `config` opens as a program opens it: the tokio engine opens a peer that fits its
/// node as one everywhere but in the other tests of this crate.
fn open(config: Config) -> crate::Session {
    #[cfg(feature = "engine-tokio")]
    let opened = super::with_the_node(|| crate::open(config).wait());
    #[cfg(not(feature = "engine-tokio"))]
    let opened = crate::open(config).wait();
    opened.expect("the peer opens")
}

/// A subscriber's callback that sends what it is handed, and the receiver it is sent to.
fn heard() -> (impl Fn(Sample) + Send + Sync + 'static, Receiver<Heard>) {
    let (sender, received) = std::sync::mpsc::channel();
    let sender = std::sync::Mutex::new(sender);
    (
        move |sample: Sample| {
            let payload = String::from_utf8_lossy(&sample.payload().to_bytes()).into_owned();
            let _ = sender
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .send((sample.kind(), payload, sample.timestamp().copied()));
        },
        received,
    )
}

/// The first thing `received` hears that is `wanted`, within five seconds.
fn next_where(received: &Receiver<Heard>, wanted: impl Fn(&Heard) -> bool) -> Option<Heard> {
    let deadline = Instant::now() + Duration::from_secs(5);
    while let Some(left) = deadline.checked_duration_since(Instant::now()) {
        match received.recv_timeout(left) {
            Ok(heard) if wanted(&heard) => return Some(heard),
            Ok(_) => {}
            Err(_) => return None,
        }
    }
    None
}

/// What `received` hears of a bare put of `payload` on `key` from `from`, put again until the
/// subscriber is declared to it, within five seconds.
fn put_until_heard(
    from: &crate::Session,
    key: &str,
    payload: &str,
    received: &Receiver<Heard>,
) -> Option<Heard> {
    let deadline = Instant::now() + Duration::from_secs(5);
    while Instant::now() < deadline {
        from.put(key, payload).wait().expect("puts");
        if let Ok(heard) = received.recv_timeout(Duration::from_millis(100)) {
            return Some(heard);
        }
    }
    None
}

/// A session whose role stamps sends its bare put and its bare delete with its node's time, the
/// id its stamps carry being its own, and one whose role does not stamp sends both bare (the
/// control), to a peer that stamps nothing. Turned red by an engine that publishes a stamping
/// session's put or delete without the node's time, or stamps where the role does not.
#[test]
fn a_stamping_sessions_own_put_and_delete_carry_its_time_and_a_plain_ones_none() {
    let endpoint = format!(r#""tcp/127.0.0.1:{}""#, free_port());
    let reader = open(peer(&endpoint, "", false));
    for (stamps, key) in [(true, "lab/stamps/own/on"), (false, "lab/stamps/own/off")] {
        let writer = open(peer("", &endpoint, stamps));
        let (callback, received) = heard();
        let _subscriber = reader
            .declare_subscriber(key)
            .callback(callback)
            .wait()
            .expect("declares");
        let (_, _, put) =
            put_until_heard(&writer, key, "bare", &received).expect("the put reaches the reader");
        writer.delete(key).wait().expect("deletes");
        // The puts before it may still be arriving; the delete is the last thing sent.
        let (_, _, delete) = next_where(&received, |(kind, _, _)| *kind == SampleKind::Delete)
            .expect("the delete reaches the reader");
        let id: uhlc::ID = writer.zid().into();
        for (kind, timestamp) in [("put", put), ("delete", delete)] {
            if stamps {
                let timestamp = timestamp
                    .unwrap_or_else(|| panic!("a stamping session's {kind} carries its time"));
                assert_eq!(
                    *timestamp.get_id(),
                    id,
                    "the {kind} is stamped by its own clock"
                );
            } else {
                assert_eq!(timestamp, None, "a plain session's {kind} goes out bare");
            }
        }
    }
}

/// A session whose role stamps stamps a bare Put it receives with its own node's time, keeps the
/// time a Put came with, and leaves a delete as it came, as upstream's node treats only a Put.
/// Turned red by an engine that hands a stamping session's subscriber a bare Put bare, replaces a
/// Put's own time, or stamps a delete.
#[test]
fn a_stamping_session_stamps_a_bare_put_it_receives_and_keeps_what_came_stamped() {
    let endpoint = format!(r#""tcp/127.0.0.1:{}""#, free_port());
    let reader = open(peer(&endpoint, "", true));
    let writer = open(peer("", &endpoint, false));
    let key = "lab/stamps/received";
    let (callback, received) = heard();
    let _subscriber = reader
        .declare_subscriber(key)
        .callback(callback)
        .wait()
        .expect("declares");
    let (_, _, bare) =
        put_until_heard(&writer, key, "bare", &received).expect("the put reaches the reader");
    let bare = bare.expect("a bare put is stamped by the node that receives it");
    let reader_id: uhlc::ID = reader.zid().into();
    assert_eq!(
        *bare.get_id(),
        reader_id,
        "stamped by the receiving node's clock"
    );

    let given = writer.new_timestamp();
    writer
        .put(key, "given")
        .timestamp(given)
        .wait()
        .expect("puts");
    let (_, _, kept) = next_where(&received, |(_, payload, _)| payload == "given")
        .expect("the stamped put reaches the reader");
    assert_eq!(kept, Some(given), "a put's own time is kept");

    writer.delete(key).wait().expect("deletes");
    let (_, _, delete) = next_where(&received, |(kind, _, _)| *kind == SampleKind::Delete)
        .expect("the delete reaches the reader");
    assert_eq!(delete, None, "a delete is left as it came");
}
