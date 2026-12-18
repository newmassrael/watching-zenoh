// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

use std::time::{Duration, Instant};

use wz_storage::storage_config::StorageConfig;
use zenoh::Config;

use super::*;
use wz_host_test_support::free_port;

/// A peer of this process that listens on the loopback and scouts nothing.
pub(crate) fn open_peer() -> Session {
    open_peer_on(free_port(), None)
}

/// Two peers of this process, the second connected to the first.
#[cfg(feature = "storage-replication")]
pub(crate) fn open_peer_pair() -> (Session, Session) {
    let first_port = free_port();
    let first = open_peer_on(first_port, None);
    let second = open_peer_on(free_port(), Some(first_port));
    (first, second)
}

/// A peer that listens on the loopback's `port`, connects to the loopback's `connect` if one is
/// named, and scouts nothing.
fn open_peer_on(port: u16, connect: Option<u16>) -> Session {
    let mut config = Config::default();
    let mut keys = vec![
        ("mode", "\"peer\"".to_string()),
        ("listen/endpoints", format!("[\"tcp/127.0.0.1:{port}\"]")),
        ("scouting/multicast/enabled", "false".to_string()),
    ];
    if let Some(connect) = connect {
        keys.push((
            "connect/endpoints",
            format!("[\"tcp/127.0.0.1:{connect}\"]"),
        ));
    }
    for (key, value) in keys {
        config.insert_json5(key, &value).expect("a peer's key");
    }
    zenoh::open(config).wait().expect("the peer opens")
}

/// A storage of `key_expr` hosted on `session`.
fn host(session: &Session, key_expr: &str) -> HostedStorage {
    HostedStorage::declare(
        &SessionHost::new(session),
        &StorageConfig::new("demo", key_expr, "memory"),
        SessionZid::from([0x5A; 4]),
    )
    .expect("the session hosts the storage")
}

/// One reply as the getter reads it.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Answer {
    pub(crate) key: String,
    pub(crate) payload: Vec<u8>,
    encoding: Encoding,
    timestamp: Option<Timestamp>,
}

/// Every reply `session`'s get of `selector` is given, sorted by key.
pub(crate) fn answers(session: &Session, selector: &str) -> Vec<Answer> {
    let replies = session
        .get(selector)
        .timeout(Duration::from_secs(2))
        .wait()
        .expect("asks");
    let mut answers = Vec::new();
    while let Ok(reply) = replies.recv() {
        let sample = reply.result().expect("a sample, not an error");
        answers.push(Answer {
            key: sample.key_expr().as_str().to_string(),
            payload: sample.payload().to_bytes().into_owned(),
            encoding: sample.encoding().clone(),
            timestamp: sample.timestamp().cloned(),
        });
    }
    answers.sort_by(|a, b| a.key.cmp(&b.key));
    answers
}

/// What `session`'s get of `selector` is answered once `settled` holds of it: a sample reaches
/// the storage's subscriber after the put returns.
pub(crate) fn answers_once(
    session: &Session,
    selector: &str,
    settled: impl Fn(&[Answer]) -> bool,
) -> Vec<Answer> {
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        let got = answers(session, selector);
        if settled(&got) {
            return got;
        }
        assert!(
            Instant::now() < deadline,
            "{selector} was never answered as expected; last answered {got:?}"
        );
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// Turned red by a capture that does not hand the sample to the storage, or an answer that does
/// not reply what it holds under the key it holds it.
#[test]
fn a_hosted_storage_answers_what_was_put_under_its_key() {
    let session = open_peer();
    let _storage = host(&session, "demo/**");
    session.put("demo/a", "one").wait().expect("puts");
    session.put("demo/b", "two").wait().expect("puts");

    let got = answers_once(&session, "demo/**", |got| got.len() == 2);
    assert_eq!(got[0].key, "demo/a");
    assert_eq!(got[0].payload, b"one");
    assert_eq!(got[1].key, "demo/b");
    assert_eq!(got[1].payload, b"two");
}

/// A client of the loopback's `port` that scouts nothing.
fn open_client_of(port: u16) -> Session {
    let mut config = Config::default();
    for (key, value) in [
        ("mode", "\"client\"".to_string()),
        ("connect/endpoints", format!("[\"tcp/127.0.0.1:{port}\"]")),
        ("scouting/multicast/enabled", "false".to_string()),
    ] {
        config.insert_json5(key, &value).expect("a client's key");
    }
    zenoh::open(config).wait().expect("the client opens")
}

/// A put of a client that dialled the storage's peer, unstamped as a client's put is, is stored
/// and versioned by the peer's clock though the client closes right after it, as zenoh-pico's
/// `z_put` example does. Turned red by a capture of a remote sample that does not reach the
/// storage, or by a fallback stamp that cannot be read from within the capture.
#[test]
fn a_clients_unstamped_put_is_stored_though_the_client_closes_at_once() {
    let port = free_port();
    let session = open_peer_on(port, None);
    let _storage = host(&session, "demo/**");
    let client = open_client_of(port);
    client.put("demo/client", "v").wait().expect("puts");
    client.close().wait().expect("closes");

    let got = answers_once(&session, "demo/client", |got| got.len() == 1);
    assert_eq!(got[0].payload, b"v");
    assert_eq!(
        got[0].timestamp.map(|stamp| *stamp.get_id()),
        Some(session.new_timestamp().get_id().to_owned()),
        "the peer's clock versions the unstamped put"
    );
}

/// Turned red by a fallback stamp that is not the session's clock (`fallback_stamp`), or a reply
/// that drops the stored timestamp (`send`).
#[test]
fn an_unstamped_put_is_versioned_by_the_sessions_clock() {
    let session = open_peer();
    let _storage = host(&session, "demo/**");
    let before = session.new_timestamp();
    session.put("demo/stamped", "v").wait().expect("puts");

    let got = answers_once(&session, "demo/stamped", |got| got.len() == 1);
    let stamp = got[0]
        .timestamp
        .expect("the stored value is answered with its version");
    assert_eq!(
        stamp.get_id(),
        before.get_id(),
        "the session's clock names it"
    );
    assert!(
        stamp.get_time() >= before.get_time(),
        "{stamp} after {before}"
    );
}

/// Turned red by a capture that reads a sample's encoding (`encoding_hint_of`) or a reply that
/// writes it (`encoding_of_parts`) wrong.
#[test]
fn a_stored_value_is_answered_with_its_encoding() {
    let session = open_peer();
    let _storage = host(&session, "demo/**");
    session
        .put("demo/typed", "text")
        .encoding(Encoding::TEXT_PLAIN)
        .wait()
        .expect("puts");

    let got = answers_once(&session, "demo/typed", |got| got.len() == 1);
    assert_eq!(got[0].encoding, Encoding::TEXT_PLAIN);
}

/// Turned red by a capture that hands a delete to the storage as a put of nothing.
#[test]
fn a_delete_removes_what_the_storage_held() {
    let session = open_peer();
    let _storage = host(&session, "demo/**");
    session.put("demo/gone", "v").wait().expect("puts");
    answers_once(&session, "demo/gone", |got| got.len() == 1);

    session.delete("demo/gone").wait().expect("deletes");
    answers_once(&session, "demo/gone", <[Answer]>::is_empty);
}

/// Turned red by a host whose declarations outlive the storage that holds them.
#[test]
fn dropping_the_storage_undeclares_it() {
    let session = open_peer();
    let storage = host(&session, "demo/**");
    session.put("demo/held", "v").wait().expect("puts");
    answers_once(&session, "demo/held", |got| got.len() == 1);

    drop(storage);
    assert!(
        answers(&session, "demo/held").is_empty(),
        "nothing answers for a storage that is dropped"
    );
}

/// A refusal the session's engine made is read back by its type, through any error that carries
/// it. Turned red by a reading that stops at the outer error.
#[test]
fn a_refused_reply_is_read_back_by_its_type() {
    #[derive(Debug)]
    struct Carrying(ReplyError);
    impl std::fmt::Display for Carrying {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            write!(f, "the reply was refused: {}", self.0)
        }
    }
    impl std::error::Error for Carrying {
        fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
            Some(&self.0)
        }
    }

    let carried: zenoh::Error = Box::new(Carrying(ReplyError::NoRoom));
    assert_eq!(refusal_of(&carried), ReplyError::NoRoom);
    let direct: zenoh::Error = Box::new(ReplyError::StagingFull);
    assert_eq!(refusal_of(&direct), ReplyError::StagingFull);
}

/// The query's own refusal names no engine refusal: it is the refusal of the key. Turned red by
/// a reading that answers another refusal for it.
#[test]
fn a_refusal_that_carries_no_engine_refusal_is_the_keys() {
    let refused: zenoh::Error = "does not intersect the query".into();
    assert_eq!(refusal_of(&refused), ReplyError::KeyExprNotMatch);
}

/// Turned red by a host that reads a refused declaration of the API as one a later binding
/// repairs.
#[test]
fn no_refusal_of_the_api_hosts_the_storage_unbound() {
    let refused: zenoh::Error = "refused".into();
    assert!(!SessionHost::capture_unreachable(&refused));
    assert!(!SessionHost::answer_unreachable(&refused));
}

/// Turned red by a packed id that loses the schema flag, a schema that is read as text, or a
/// default encoding that is written as one.
#[test]
fn an_encoding_crosses_as_its_packed_id_and_schema_bytes() {
    assert_eq!(encoding_hint_of(&Encoding::default()), None);
    assert_eq!(encoding_of_parts(None), Encoding::default());

    let plain = encoding_hint_of(&Encoding::TEXT_PLAIN).expect("a named encoding");
    assert_eq!(plain.packed_id & 1, 0, "no schema");
    assert_eq!(
        encoding_of_parts(Some((plain.packed_id, None))),
        Encoding::TEXT_PLAIN
    );

    // A schema that is not UTF-8 crosses as its bytes.
    let schema = vec![0xFF, 0x00, 0x7F];
    let typed = Encoding::from(zenoh_protocol::core::Encoding {
        id: 7,
        schema: Some(zenoh_buffers::ZSlice::from(schema.clone())),
    });
    let hint = encoding_hint_of(&typed).expect("a named encoding");
    assert_eq!(hint.packed_id, (7 << 1) | 1);
    assert_eq!(hint.schema.as_deref(), Some(schema.as_slice()));
    assert_eq!(
        encoding_of_parts(Some((
            hint.packed_id,
            hint.schema.as_deref().map(ReplyRun::of)
        ))),
        typed
    );

    // A schema the packed id does not flag is not the encoding's.
    assert_eq!(
        encoding_of_parts(Some((7 << 1, Some(ReplyRun::of(&schema))))),
        Encoding::from(zenoh_protocol::core::Encoding {
            id: 7,
            schema: None
        })
    );
    // An id wider than an encoding's names none.
    assert_eq!(
        encoding_of_parts(Some(((u32::from(u16::MAX) + 1) << 1, None))),
        Encoding::default()
    );
}

/// Turned red by a hint that pads the clock's id, or a timestamp read back with another time.
#[test]
fn a_timestamp_crosses_as_its_time_and_the_bytes_of_its_clock() {
    let id = TimestampId::try_from(&[0x01, 0x02, 0x03][..]).expect("an id");
    let stamp = Timestamp::new(NTP64(42), id);
    let hint = timestamp_hint_of(&stamp);
    assert_eq!(hint.time, 42);
    assert_eq!(hint.zid.as_slice(), [0x01_u8, 0x02, 0x03]);
    assert_eq!(
        timestamp_of_parts(hint.time, hint.zid.as_slice()),
        Some(stamp)
    );
    assert_eq!(
        timestamp_of_parts(42, &[]),
        None,
        "an empty id names no clock"
    );
}
