// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What one frame of a face costs the sharing of the router's tables: the declarations of a frame
//! are one write of them and its puts one read (`docs/router-table-snapshots.md`).
//!
//! The instruments of that document are `benches`: what one thread pays, and what the faces' threads
//! and the writers of the tables cost each other. That a Put is routed once and delivered beside other
//! threads is `schedule_tests`'s, under every schedule.

use super::test_session::SessionLinkActions;
use super::test_session::TestRouter as RouterForwarder;
use super::*;
use std::sync::atomic::{AtomicUsize, Ordering};
use wz_session_core::link::{BoxedLinkDriver, LinkSendOutcome};
use wz_session_core::reliability::Reliability;

mod benches;

fn zid(b: u8) -> Zid {
    Zid::from_slice(&[b, b, b, b])
}

/// A link that counts the frames it is handed and keeps none of them.
///
/// The instruments ask a face's link one question, how many frames it was given. A recorder that
/// keeps each frame's bytes answers it too, but it also allocates and keeps every frame, some 18
/// million of them in one window at a million and a half Puts a second to four subscribers, each
/// behind its subscriber's one lock. Over that recorder the Puts routed fell from window to window
/// and stayed fallen once every idle face had left; over this link they do not fall
/// (`docs/router-table-snapshots.md`, section 6.6). What the router does with a frame ends where
/// the link is handed it, so the link here does nothing else.
#[derive(Default)]
struct CountingLinkDriver {
    frames: AtomicUsize,
}

impl CountingLinkDriver {
    /// The frames handed over since the last [`reset`](Self::reset).
    fn frame_count(&self) -> usize {
        self.frames.load(Ordering::Acquire)
    }

    fn reset(&self) {
        self.frames.store(0, Ordering::Release);
    }
}

impl BoxedLinkDriver for CountingLinkDriver {
    fn send_blocking(&self, _bytes: &[u8], _reliability: Reliability) -> LinkSendOutcome {
        self.frames.fetch_add(1, Ordering::AcqRel);
        LinkSendOutcome::Sent
    }
    fn open_blocking(&self) {}
    fn close(&self, _: wz_session_core::link::CloseWait) {}
}

/// A client face whose remote is `peer`, and the count of what its link was given.
fn client(peer: Zid) -> (Arc<SessionLinkActions>, Arc<CountingLinkDriver>) {
    let sink = Arc::new(CountingLinkDriver::default());
    (
        super::egress_tests::established_face(sink.clone(), peer),
        sink,
    )
}

/// `message` brought by `face`, as the face's drive hands a frame to the router.
fn bring(fwd: &RouterForwarder, face: FaceId, message: NetworkMessage) {
    bring_frame(fwd, face, vec![message]);
}

/// `messages` brought by `face` in one frame, in their order.
fn bring_frame(fwd: &RouterForwarder, face: FaceId, messages: Vec<NetworkMessage>) {
    super::route_frame_lent(fwd, face, &messages, true, Priority::DEFAULT);
}

/// `messages` brought by `face` as its receive reads one frame: each record handed as it is read,
/// then the frame's end, through the read the router makes of the face's link
/// (`RouterInbound::read_unit`). Every frame's records reach the router so (`bring_frame`).
fn bring_records(fwd: &RouterForwarder, face: FaceId, messages: Vec<NetworkMessage>) {
    bring_frame(fwd, face, messages);
}

fn declare_sub(keyexpr: &str) -> NetworkMessage {
    NetworkMessage::Declare(Box::new(
        wz_session_core::lent_control::LentDeclaration::Subscriber {
            id: 0,
            mapping_id: 0,
            suffix: Some(keyexpr),
        }
        .written_as(wz_session_core::policy::DeclareQosExt::Stamped)
        .read_back()
        .expect("build declare"),
    ))
}

/// The face that subscribes in the tests of a frame's writes.
const SUBSCRIBER: FaceId = FaceId(1);

/// The face that puts in the tests of a frame's writes.
const PUBLISHER: FaceId = FaceId(2);

/// A router with two client faces, [`SUBSCRIBER`] and [`PUBLISHER`]; the subscriber's link, and
/// both faces' sessions, which the test holds for as long as the router.
fn subscriber_and_publisher() -> (
    RouterForwarder,
    Arc<CountingLinkDriver>,
    [Arc<SessionLinkActions>; 2],
) {
    let fwd = RouterForwarder::new(zid(0x01));
    let (subscriber, sink) = client(zid(0xC1));
    let (publisher, _) = client(zid(0xC2));
    fwd.register(SUBSCRIBER, &subscriber);
    fwd.register(PUBLISHER, &publisher);
    (fwd, sink, [subscriber, publisher])
}

/// Declarations, withdrawals by id and a redeclaration, in an order whose result depends on it:
/// `demo/b` (id 2) and `demo/a` (id 4, declared again after id 1 withdrew it) stand at the end,
/// and `demo/c` came and went.
fn declarations_in_order() -> Vec<NetworkMessage> {
    let declare = |id: u64, keyexpr: &str| {
        NetworkMessage::Declare(Box::new(
            wz_session_core::lent_control::LentDeclaration::Subscriber {
                id,
                mapping_id: 0,
                suffix: Some(keyexpr),
            }
            .written_as(wz_session_core::policy::DeclareQosExt::Stamped)
            .read_back()
            .expect("build declare"),
        ))
    };
    let undeclare = |id: u64| {
        NetworkMessage::Declare(Box::new(
            wz_session_core::lent_control::LentDeclaration::UndeclareSubscriber { id, key: None }
                .written_as(wz_session_core::policy::DeclareQosExt::Stamped)
                .read_back()
                .expect("a retraction"),
        ))
    };
    vec![
        declare(1, "demo/a"),
        declare(2, "demo/b"),
        undeclare(1),
        declare(3, "demo/c"),
        undeclare(3),
        declare(4, "demo/a"),
    ]
}

/// For each of `keys`, the frames a Put of it from [`PUBLISHER`] gives the subscriber's link.
fn delivered(fwd: &RouterForwarder, sink: &CountingLinkDriver, keys: &[&str]) -> Vec<usize> {
    keys.iter()
        .map(|key| {
            sink.reset();
            let put =
                wz_session_core::push_build::build_push_literal(key, b"x").expect("build push");
            bring(fwd, PUBLISHER, NetworkMessage::Push(Box::new(put)));
            sink.frame_count()
        })
        .collect()
}

/// The declarations of one frame leave the tables as the same declarations brought one frame
/// each do, withdrawals and a redeclaration among them, and are published once and not once each.
#[test]
fn a_frame_of_declarations_leaves_the_tables_as_one_frame_each_does_and_is_published_once() {
    const KEYS: [&str; 3] = ["demo/a", "demo/b", "demo/c"];

    let (one_each, one_each_sink, _one_each_faces) = subscriber_and_publisher();
    let before = one_each.tables.writes_published();
    for message in declarations_in_order() {
        bring(&one_each, SUBSCRIBER, message);
    }
    let one_each_writes = one_each.tables.writes_published() - before;

    let (one_frame, one_frame_sink, _one_frame_faces) = subscriber_and_publisher();
    let before = one_frame.tables.writes_published();
    bring_frame(&one_frame, SUBSCRIBER, declarations_in_order());
    let one_frame_writes = one_frame.tables.writes_published() - before;

    assert_eq!(
        one_each_writes, 6,
        "a frame of one declaration is one write"
    );
    assert_eq!(
        one_frame_writes, 1,
        "the declarations of one frame share one write, published once"
    );
    assert_eq!(
        one_each.client_subs_seen(),
        2,
        "demo/b and demo/a declared again stand"
    );
    assert_eq!(
        one_frame.client_subs_seen(),
        one_each.client_subs_seen(),
        "one frame holds what one frame each holds"
    );
    assert_eq!(
        delivered(&one_each, &one_each_sink, &KEYS),
        [1, 1, 0],
        "one frame each: demo/a and demo/b reach the subscriber, demo/c does not"
    );
    assert_eq!(
        delivered(&one_frame, &one_frame_sink, &KEYS),
        [1, 1, 0],
        "one frame: the same, so the frame's order was kept"
    );
}

/// A frame of more declarations than one write holds takes the tables once for each
/// [`TABLE_WRITES_PER_GUARD`] of them, and every declaration is taken.
#[test]
fn a_frame_of_more_declarations_than_a_write_holds_is_published_once_per_bound() {
    let (fwd, _sink, _faces) = subscriber_and_publisher();
    let count = 2 * TABLE_WRITES_PER_GUARD + 1;
    let frame = (1..=count as u64)
        .map(|id| {
            NetworkMessage::Declare(Box::new(
                wz_session_core::lent_control::LentDeclaration::Subscriber {
                    id,
                    mapping_id: 0,
                    suffix: Some(format!("demo/bound/{id}").as_str()),
                }
                .written_as(wz_session_core::policy::DeclareQosExt::Stamped)
                .read_back()
                .expect("build declare"),
            ))
        })
        .collect();
    let before = fwd.tables.writes_published();
    bring_frame(&fwd, SUBSCRIBER, frame);
    assert_eq!(
        fwd.tables.writes_published() - before,
        3,
        "two full writes and one for the declaration past them"
    );
    assert_eq!(
        fwd.client_subs_seen(),
        count,
        "every declaration of the frame was taken"
    );
}

/// A Put between declarations of one frame is routed by the declaration before it, which was
/// published first, and ends the write: the declaration after it takes the tables again.
#[test]
fn a_put_between_declarations_of_one_frame_is_routed_by_the_one_before_it() {
    let (fwd, sink, _faces) = subscriber_and_publisher();
    bring(&fwd, SUBSCRIBER, declare_sub("demo/a"));
    sink.reset();
    let alias = |id: wz_session_core::wire_id::ExprId, keyexpr: &str| {
        NetworkMessage::Declare(Box::new(
            wz_session_core::lent_control::LentDeclaration::Keyexpr {
                mapping_id: core::num::NonZero::new(id).expect("a keyexpr id"),
                suffix: keyexpr,
            }
            .written_as(wz_session_core::policy::DeclareQosExt::Stamped)
            .read_back()
            .expect("kexpr"),
        ))
    };
    let put =
        wz_session_core::push_build::build_push_aliased(5, None, b"x").expect("build aliased push");
    let before = fwd.tables.writes_published();
    bring_frame(
        &fwd,
        PUBLISHER,
        vec![
            alias(5, "demo/a"),
            NetworkMessage::Push(Box::new(put)),
            alias(6, "demo/b"),
        ],
    );
    assert_eq!(
        sink.frame_count(),
        1,
        "the Put named the alias the frame declared before it, and reached the subscriber"
    );
    assert_eq!(
        fwd.tables.writes_published() - before,
        2,
        "the Put ended the first write, and the declaration after it took a second"
    );
}

/// A Put of `keyexpr` that the router may drop.
fn put_of(keyexpr: &str) -> NetworkMessage {
    NetworkMessage::Push(Box::new(
        wz_session_core::push_build::build_push_literal(keyexpr, b"x").expect("build push"),
    ))
}

/// The Puts of one frame are routed under one read of the tables, and each reaches the subscriber.
/// Turned red by a frame that takes the tables again for each message it reads.
#[test]
fn the_puts_of_one_frame_are_routed_under_one_read_of_the_tables() {
    let (fwd, _sink, _faces) = subscriber_and_publisher();
    bring(&fwd, SUBSCRIBER, declare_sub("demo/a"));
    let (reads, sent) = (fwd.frame_table_reads(), fwd.data_sent());
    bring_frame(&fwd, PUBLISHER, (0..5).map(|_| put_of("demo/a")).collect());
    assert_eq!(
        fwd.frame_table_reads() - reads,
        1,
        "the frame's five Puts share one read"
    );
    assert_eq!(
        fwd.data_sent() - sent,
        5,
        "every Put reached the subscriber"
    );
}

/// The Puts of one frame its receive hands a record at a time are routed under one read of the
/// tables, as a frame handed whole is, and each reaches the subscriber. Turned red by a run of the
/// tables that ends with each record and not with the frame (`FaceRead`).
#[test]
fn the_puts_of_one_frame_read_a_record_at_a_time_share_one_read_of_the_tables() {
    let (fwd, _sink, _faces) = subscriber_and_publisher();
    bring(&fwd, SUBSCRIBER, declare_sub("demo/a"));
    let (reads, sent) = (fwd.frame_table_reads(), fwd.data_sent());
    bring_records(&fwd, PUBLISHER, (0..5).map(|_| put_of("demo/a")).collect());
    assert_eq!(
        fwd.frame_table_reads() - reads,
        1,
        "the frame's five Puts, read one at a time, share one read"
    );
    assert_eq!(
        fwd.data_sent() - sent,
        5,
        "every Put reached the subscriber"
    );
}

/// A declaration between the Puts of one frame ends the read: the Put after it is routed under a
/// read of its own, by the tables the declaration left. Turned red by a read kept across a write,
/// or by a Put routed by the tables from before the declaration.
#[test]
fn a_declaration_between_puts_of_one_frame_ends_the_read() {
    let (fwd, _sink, _faces) = subscriber_and_publisher();
    bring(&fwd, SUBSCRIBER, declare_sub("demo/a"));
    let (reads, sent) = (fwd.frame_table_reads(), fwd.data_sent());
    let alias = NetworkMessage::Declare(Box::new(
        wz_session_core::lent_control::LentDeclaration::Keyexpr {
            mapping_id: core::num::NonZero::new(5).expect("a keyexpr id"),
            suffix: "demo/a",
        }
        .written_as(wz_session_core::policy::DeclareQosExt::Stamped)
        .read_back()
        .expect("kexpr"),
    ));
    let aliased = NetworkMessage::Push(Box::new(
        wz_session_core::push_build::build_push_aliased(5, None, b"x").expect("aliased push"),
    ));
    bring_frame(
        &fwd,
        PUBLISHER,
        vec![put_of("demo/a"), alias, aliased, put_of("demo/a")],
    );
    assert_eq!(
        fwd.frame_table_reads() - reads,
        2,
        "one read before the declaration and one after it"
    );
    assert_eq!(
        fwd.data_sent() - sent,
        3,
        "every Put reached the subscriber, the aliased one by the alias the frame declared"
    );
}

/// A frame of more Puts than one read holds takes the tables once for each
/// [`TABLE_READS_PER_GUARD`] of them, and every Put is routed.
#[test]
fn a_frame_of_more_puts_than_a_read_holds_takes_the_tables_once_per_bound() {
    let (fwd, _sink, _faces) = subscriber_and_publisher();
    bring(&fwd, SUBSCRIBER, declare_sub("demo/a"));
    let count = 2 * TABLE_READS_PER_GUARD + 1;
    let (reads, sent) = (fwd.frame_table_reads(), fwd.data_sent());
    bring_frame(
        &fwd,
        PUBLISHER,
        (0..count).map(|_| put_of("demo/a")).collect(),
    );
    assert_eq!(
        fwd.frame_table_reads() - reads,
        3,
        "two full reads and one for the Put past them"
    );
    assert_eq!(
        fwd.data_sent() - sent,
        count,
        "every Put of the frame was routed"
    );
}

/// A Put that a subscriber of the node's own session is handed ends the read, so that the call is
/// made before the next message of the frame is routed, as it was when each message took the
/// tables alone. Turned red by a run that keeps the read across a call it owes. A build that reads
/// no Put hands the subscriber none, so no call is owed.
#[cfg(feature = "pubsub-put")]
#[test]
fn a_put_owed_to_the_nodes_own_subscriber_ends_the_read() {
    let (fwd, _sink, _faces) = subscriber_and_publisher();
    let heard = Arc::new(AtomicUsize::new(0));
    let kept = Arc::clone(&heard);
    fwd.host_subscriber(
        test_entity_id(),
        "demo/own",
        Box::new(move |_view: &SampleRef<'_>| {
            kept.fetch_add(1, Ordering::AcqRel);
        }),
    );
    let reads = fwd.frame_table_reads();
    bring_frame(
        &fwd,
        PUBLISHER,
        (0..3).map(|_| put_of("demo/own")).collect(),
    );
    assert_eq!(
        heard.load(Ordering::Acquire),
        3,
        "the subscriber heard every Put"
    );
    assert_eq!(
        fwd.frame_table_reads() - reads,
        3,
        "each Put owed a call, which ended its read"
    );
}
