// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What the router's tables take of the heap, by what is put in them: the router, a face, a
//! declaration of each plane, an alias and a route it keeps. The readings are the figures of
//! `docs/design/node-on-first-client.md`, which plans the rows that replace these blocks.

use core::mem::size_of;

use super::test_engine::TestLocks;
use super::test_session::TestRouter as RouterForwarder;
use super::test_session::{recording_actions, RecordingLinkDriver, SessionLinkActions, TestFace};
use super::*;
use crate::persistent_map::PersistentMap;
use crate::test_heap::kept_by;

/// How many of a kind the readings are taken at: the first of a table pays for the table, and the
/// largest shows what one more costs.
const COUNTS: [u64; 4] = [1, 8, 64, 512];

/// The most blocks a client face takes beside the first of its region: its facts in the table's
/// entry, its session's state, its marks and the routes of its aliases.
const FACE_BLOCKS: i64 = 4;

/// The number of the client whose tables are read, and of the client that publishes to it.
const DECLARING: FaceId = FaceId(0);
const PUBLISHING: FaceId = FaceId(1);

fn zid(b: u8) -> Zid {
    Zid::from_slice(&[b, b, b, b])
}

/// The key of the declaration numbered `n`: 15 bytes, whatever the number.
fn key(n: u64) -> String {
    format!("demo/key/{n:06}")
}

/// A client face whose remote is `peer`, and what its link was given.
fn client(peer: Zid) -> (Arc<SessionLinkActions>, Arc<RecordingLinkDriver>) {
    let (actions, sink) = recording_actions();
    actions.fact_remote_peer_zid(|s| {
        *s = Some(
            wz_session_core::session_zid::SessionZid::new(peer.as_slice())
                .expect("a 1 to 16 byte zid, not all zero"),
        )
    });
    actions.fact_peer_whatami(|s| *s = Some(0b10));
    (actions, sink)
}

/// The message that declares `what`.
fn declared(what: LentDeclaration<'_>) -> NetworkMessage {
    NetworkMessage::Declare(Box::new(
        what.written_as(DeclareQosExt::Stamped)
            .read_back()
            .expect("build declare"),
    ))
}

/// The message that publishes one byte to `keyexpr`.
fn put(keyexpr: &str) -> NetworkMessage {
    NetworkMessage::Push(Box::new(
        wz_session_core::push_build::build_push_literal(keyexpr, b"x").expect("build push"),
    ))
}

/// `message` brought by `face`, as the face's drive hands a frame to the router.
fn bring(node: &RouterForwarder, face: FaceId, message: NetworkMessage) {
    super::route_frame_lent(node, face, &[message], true, Priority::DEFAULT);
}

/// A peer node with two clients south of it, and what the first one's link was given.
fn node_with_two_clients() -> (
    RouterForwarder,
    [Arc<SessionLinkActions>; 2],
    Arc<RecordingLinkDriver>,
) {
    let node = RouterForwarder::peer(zid(0x05));
    let (declaring, sink) = client(zid(0xC0));
    let (publishing, _) = client(zid(0xC1));
    node.register(DECLARING, &declaring);
    node.register(PUBLISHING, &publishing);
    (node, [declaring, publishing], sink)
}

/// The blocks and the bytes `count` messages of `make` leave in the tables of a node with two
/// clients, brought by the first of them. The messages are made outside the reading.
fn kept_by_declarations(count: u64, make: impl Fn(u64) -> NetworkMessage) -> (i64, i64) {
    let (node, _faces, sink) = node_with_two_clients();
    let messages: Vec<NetworkMessage> = (0..count).map(make).collect();
    let mut kept = (0, 0);
    for message in messages {
        // The frame is lent, so its message is given back by this function and not by the call.
        let frame = [message];
        let ((), (blocks, bytes)) = kept_by(|| {
            super::route_frame_lent(&node, DECLARING, &frame, true, Priority::DEFAULT);
        });
        kept = (kept.0 + blocks, kept.1 + bytes);
        sink.reset();
    }
    kept
}

/// A declaration and its withdrawal leave the tables what they were, whatever number of them came
/// before, once the log of the changed keys keeps all it keeps: a node that was told as many
/// queryables again, each declared under an id of its own and withdrawn, keeps nothing more.
/// Turned red by a log, a memo or a map that keeps an entry for each id it was told, by which one
/// more declaration costs more for every one before it.
#[test]
fn a_declaration_withdrawn_leaves_nothing_on_the_heap() {
    let (node, _faces, sink) = node_with_two_clients();
    let kept_by_queryables = |ids: core::ops::Range<u64>| {
        let mut kept = (0, 0);
        for id in ids {
            for what in [
                LentDeclaration::Queryable {
                    id,
                    mapping_id: 0,
                    suffix: Some("demo/beside/admin"),
                    info: QueryableInfo::default(),
                },
                LentDeclaration::UndeclareQueryable { id, key: None },
            ] {
                // The frame is lent, so its message is given back here and not by the call.
                let frame = [declared(what)];
                let ((), (blocks, bytes)) = kept_by(|| {
                    super::route_frame_lent(&node, DECLARING, &frame, true, Priority::DEFAULT);
                });
                kept = (kept.0 + blocks, kept.1 + bytes);
                sink.reset();
            }
        }
        kept
    };
    // Each queryable is two changes of its key, which share the key's text.
    let full = crate::client_store::LOG_CAPACITY as u64 / 2;
    let log = kept_by_queryables(0..full);
    assert!(
        log.0 >= full as i64,
        "CONTROL: {log:?}: the log keeps the text of each changed key"
    );
    assert_eq!(kept_by_queryables(full..2 * full), (0, 0));
}

/// The bytes of each record the tables keep, over the test's face. A face of an engine is a
/// field of [`face_runtime::FaceRuntime`] alone, so an engine's record differs from this one by
/// what its face takes beside [`TestFace`]'s bytes, printed with them.
#[test]
fn the_bytes_of_each_record_of_the_tables() {
    let records = [
        ("Tables", size_of::<Tables<TestFace, TestLocks>>()),
        ("Hat", size_of::<Hat<TestFace, TestLocks>>()),
        ("MeshHat", size_of::<MeshHat<TestLocks>>()),
        ("BrokerHat", size_of::<BrokerHat<TestFace, TestLocks>>()),
        ("LinkstateNetwork", size_of::<LinkstateNetwork>()),
        (
            "RouterFaceState",
            size_of::<RouterFaceState<TestFace, TestLocks>>(),
        ),
        (
            "FaceRuntime",
            size_of::<face_runtime::FaceRuntime<TestFace, TestLocks>>(),
        ),
        ("TestFace", size_of::<TestFace>()),
        ("AliasRoutes", size_of::<AliasRoutes<TestFace, TestLocks>>()),
        ("HeldFace", size_of::<HeldFace<TestFace, TestLocks>>()),
        ("PersistentMap", size_of::<PersistentMap<u64, Arc<str>>>()),
        ("FaceRouter", size_of::<RouterForwarder>()),
    ];
    for (name, bytes) in records {
        println!("record {name}: {bytes} bytes");
        assert_ne!(bytes, 0, "{name} is a record");
    }
}

/// The blocks and the bytes a node keeps for each kind of thing it is told, at each of
/// [`COUNTS`], and for a route its memo keeps. The CONTROL is a Put on a key whose route is kept,
/// which keeps nothing more: what a declaration or a first Put keeps is the tables', and not the
/// frame's or the link's. Turned red by a table that takes a block for a message it already
/// holds the route of, by a mark of a face in a block of its own, or by a declaration that takes
/// a block beside its key's text.
#[test]
fn what_the_tables_keep_of_the_heap_by_what_they_hold() {
    let (node, kept) = kept_by(|| RouterForwarder::peer(zid(0x05)));
    println!("a peer node: {} blocks, {} bytes", kept.0, kept.1);
    assert!(kept.0 > 0, "the router keeps its tables on the heap");
    for n in 0..4u8 {
        let (actions, _sink) = client(zid(0xC0 + n));
        let ((), kept) = kept_by(|| node.register(FaceId(u64::from(n)), &actions));
        println!("client face {n}: {} blocks, {} bytes", kept.0, kept.1);
        assert!(kept.0 > 0, "a face is held in blocks of its own");
        assert!(
            n == 0 || kept.0 <= FACE_BLOCKS,
            "face {n} takes {} blocks: what outlives it is in one",
            kept.0
        );
    }

    for count in COUNTS {
        let read = |plane: &str, kept: (i64, i64)| {
            println!("{count} {plane}: {} blocks, {} bytes", kept.0, kept.1);
            assert!(kept.0 > 0, "{plane}: a declaration is held in blocks");
            // What a mesh or a face was told of a key stands on the key's one text too.
            assert!(
                count < 512 || 2 * kept.0 <= 3 * count as i64,
                "{plane}: {} blocks for {count}: a declaration on a key of its own is its text and \
                 rows",
                kept.0
            );
        };
        read(
            "subscriber(s)",
            kept_by_declarations(count, |n| {
                declared(LentDeclaration::Subscriber {
                    id: n,
                    mapping_id: 0,
                    suffix: Some(&key(n)),
                })
            }),
        );
        read(
            "queryable(s)",
            kept_by_declarations(count, |n| {
                declared(LentDeclaration::Queryable {
                    id: n,
                    mapping_id: 0,
                    suffix: Some(&key(n)),
                    info: QueryableInfo::default(),
                })
            }),
        );
        // A build without the token tables drops a token's declaration and keeps nothing of it.
        #[cfg(feature = "routing-token-tables")]
        read(
            "token(s)",
            kept_by_declarations(count, |n| {
                declared(LentDeclaration::Token {
                    id: n,
                    mapping_id: 0,
                    suffix: Some(&key(n)),
                })
            }),
        );
        read(
            "future interest(s)",
            kept_by_declarations(count, |n| {
                NetworkMessage::Interest(
                    wz_session_core::interest_build::build_interest_subscribers(
                        n + 1,
                        false,
                        true,
                        0,
                        Some(&key(n)),
                    )
                    .expect("build interest"),
                )
            }),
        );
        read(
            "alias(es)",
            kept_by_declarations(count, |n| {
                let id = u16::try_from(n + 1).expect("the counts are below 65536");
                declared(LentDeclaration::Keyexpr {
                    mapping_id: core::num::NonZero::new(id).expect("one or more"),
                    suffix: &key(n),
                })
            }),
        );
    }

    // What a node of a mesh declared is told by the mesh and not by a face, so its table is read
    // alone, on a tree of its own.
    for count in COUNTS {
        let mut keys = KeyTree::new(RemoteKeyHasher::new(0x4ea9_0001, 0x4ea9_0002));
        let mut table: LinkstatepeerInterest<()> = LinkstatepeerInterest::new(&mut keys);
        let texts: Vec<String> = (0..count).map(key).collect();
        let ((), kept) = kept_by(|| {
            for text in &texts {
                assert!(table.register(&mut keys, text, zid(0x07), ()));
            }
        });
        println!(
            "{count} subscriber(s) of a mesh: {} blocks, {} bytes",
            kept.0, kept.1
        );
        assert!(
            count < 512 || 2 * kept.0 <= 3 * count as i64,
            "{} blocks for {count} of a mesh",
            kept.0
        );
    }

    let (node, _faces, sink) = node_with_two_clients();
    for n in 0..2 {
        bring(
            &node,
            DECLARING,
            declared(LentDeclaration::Subscriber {
                id: n,
                mapping_id: 0,
                suffix: Some(&key(n)),
            }),
        );
    }
    let published = |n: u64| {
        let frame = [put(&key(n))];
        sink.reset();
        kept_by(|| {
            super::route_frame_lent(&node, PUBLISHING, &frame, true, Priority::DEFAULT);
            sink.reset();
        })
        .1
    };
    // The link's own list and the frame it is written in are taken by the first message to the face.
    published(0);
    let first = published(1);
    let again = published(1);
    println!(
        "a kept route to one face: {} blocks, {} bytes",
        first.0, first.1
    );
    assert!(first.0 > 0, "the memo keeps the route of a key first seen");
    assert_eq!(
        again,
        (0, 0),
        "CONTROL: a kept route is read, not kept again"
    );
}
