// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The shared-memory handoff of a link, as this engine's session actions lease and keep it: the
//! counters a link declares in its Open message, kept by the link and not by the session, and the
//! link a publish leaves on counted against its own. The authenticator and its segment are
//! `wz_shm_host`'s; what is tested here is the session's use of them, over this engine's runtime.

use std::sync::Arc;

use wz_shm_host::shm_auth_segment::PosixShmAuthenticator;
#[cfg(feature = "transport-multilink")]
use wz_shm_host::shm_buffer::IssuedBuffer;

/// The serialized descriptor of a buffer a receiver is about to be sent: the reference is taken
/// for it, as production takes it when it serializes the descriptor.
#[cfg(feature = "transport-multilink")]
fn sent_descriptor(buffer: &IssuedBuffer) -> Vec<u8> {
    let wire = buffer.wire_reference();
    let descriptor = wire.descriptor();
    wire.commit();
    wz_session_core::extshm::encode_shm_descriptor(&descriptor)
}

/// R3111 -- what a session declares in its OpenAck is decided by the link it will leave on,
/// read off the driver: counters on a stream and none on a datagram link, whose lost message
/// no peer would ever acknowledge. The same session, the same authenticator, only the kind of
/// link differs.
#[test]
fn a_session_declares_counters_on_a_stream_link_and_none_on_a_datagram_link() {
    use wz_session_core::extshm::{
        decode_shm_open_ack_body, peer_shm_zbuf_body, ShmHandoffCounters,
    };
    use wz_session_core::link::LinkKind;

    for (kind, declares) in [(LinkKind::Tcp, true), (LinkKind::Udp, false)] {
        let (actions, _driver) = crate::test_fixtures::recording_actions_over(kind);
        actions.install_shm_auth(Box::new(
            PosixShmAuthenticator::new().expect("create an authenticator"),
        ));
        actions.set_shm_offer(true);
        actions.negotiate_shm_against_peer(true);
        let ack = actions
            .shm_send_open_ack()
            .expect("negotiated, so the acceptor acknowledges");
        let body = peer_shm_zbuf_body(core::slice::from_ref(&ack)).expect("a body");
        let counters = decode_shm_open_ack_body(body).expect("a counter block");
        assert_eq!(
            matches!(counters, ShmHandoffCounters::PerPriority(_)),
            declares,
            "a {kind:?} link declared {counters:?}"
        );
    }
}

/// R3122 -- a SECOND LINK of a session opening must leave alone the chunks the first link is
/// still owed. Upstream's handoff belongs to a link (`LinkShmHandoffConfig` holds one
/// transmit channel and one receive channel per link), so the second link's establishment
/// leases counters of its own and the first keeps what it has. Before R3122 both links
/// shared the session's one handoff, and the second link's Open message declared its
/// counters again, which zeroed them and forgot what the first link was owed.
#[cfg(feature = "transport-multilink")]
#[test]
fn a_second_link_opening_leaves_the_chunks_the_first_link_is_owed_alone() {
    use crate::multilink::{join_link, JoinOutcome};
    use crate::runtime_impl::TokioRuntime;
    use wz_runtime_core::Runtime;
    use wz_session_core::link::LinkKind;

    let (primary, _) = crate::test_fixtures::recording_actions_over(LinkKind::Tcp);
    let (secondary, _) = crate::test_fixtures::recording_actions_over(LinkKind::Tcp);
    let key = vec![0x0Au8, 0x0B, 0x0C, 0x0D];
    primary
        .core
        .fact_multilink_pubkey(|s| *s = Some(key.clone()));
    secondary.core.fact_multilink_pubkey(|s| *s = Some(key));
    let JoinOutcome::Joined(second_link) = join_link(&primary, &secondary, 2) else {
        panic!("the second link joins the shared core");
    };
    let authenticator = PosixShmAuthenticator::new().expect("create an authenticator");
    let segment = Arc::clone(authenticator.segment());
    primary.install_shm_auth(Box::new(authenticator));
    primary.set_shm_offer(true);
    primary.negotiate_shm_against_peer(true);

    primary
        .shm_send_open_ack()
        .expect("the first link's Open declares the counters");
    let first = TokioRuntime::with_mutex_mut(&primary.link.tx.shm_tx, |slot| slot.clone())
        .expect("the first link keeps the handoff its Open declared");
    let payload = IssuedBuffer::alloc(16).expect("alloc");
    let chunk = sent_descriptor(&payload);
    let mut transaction = first.begin(0);
    transaction.on_tx(&chunk);
    transaction.commit();
    let counter = first.counters()[0];
    assert_eq!(
        segment.owed(counter),
        1,
        "the chunk is owed by the first link's peer"
    );

    second_link
        .shm_send_open_ack()
        .expect("the second link's Open");
    assert_eq!(
        segment.owed(counter),
        1,
        "and the second link's Open does not zero what the first link's peer was told of"
    );
    let second = TokioRuntime::with_mutex_mut(&second_link.link.tx.shm_tx, |slot| slot.clone())
        .expect("the second link keeps a handoff of its own");
    assert_ne!(
        first.counters(),
        second.counters(),
        "with counters of its own, which the first link's peer does not lower"
    );
    assert_eq!(
        TokioRuntime::with_mutex_mut(&primary.link.tx.shm_tx, |slot| slot
            .as_ref()
            .map(|kept| kept.counters())),
        Some(first.counters()),
        "while the first link still holds the counters its peer was told of"
    );
}

/// R3122 -- a link that sends an Open message again (a new establishment on it) keeps the new
/// handoff and lets go of the old: its counters go back to the segment and what it kept is
/// released, because the peer they were declared to is gone.
#[test]
fn a_link_that_opens_again_lets_go_of_the_handoff_it_kept() {
    use crate::runtime_impl::TokioRuntime;
    use wz_runtime_core::Runtime;
    use wz_session_core::link::LinkKind;

    let (actions, _) = crate::test_fixtures::recording_actions_over(LinkKind::Tcp);
    actions.install_shm_auth(Box::new(
        PosixShmAuthenticator::new().expect("create an authenticator"),
    ));
    actions.set_shm_offer(true);
    actions.negotiate_shm_against_peer(true);

    actions.shm_send_open_ack().expect("the first Open");
    let first = TokioRuntime::with_mutex_mut(&actions.link.tx.shm_tx, |slot| slot.clone())
        .expect("the link keeps a handoff");
    let first_counters = first.counters();
    let watching_first = Arc::downgrade(&first);
    drop(first);
    assert!(
        watching_first.upgrade().is_some(),
        "the link still holds it"
    );

    actions.shm_send_open_ack().expect("the second Open");
    assert!(
        watching_first.upgrade().is_none(),
        "the second Open replaced it, and nothing else held it"
    );
    let second = TokioRuntime::with_mutex_mut(&actions.link.tx.shm_tx, |slot| slot.clone())
        .expect("and the link keeps the new one");
    assert_ne!(
        second.counters(),
        first_counters,
        "which was leased while the old one was still held, so it has counters of its own"
    );
}

/// R3122 -- the links of a session may differ in reliability, and each declares by its own:
/// a stream link keeps a handoff and a datagram link joined to the same session keeps none,
/// where before R3122 the last Open message decided for both.
#[cfg(feature = "transport-multilink")]
#[test]
fn the_links_of_a_session_declare_by_their_own_reliability() {
    use crate::multilink::{join_link, JoinOutcome};
    use crate::runtime_impl::TokioRuntime;
    use wz_runtime_core::Runtime;
    use wz_session_core::link::LinkKind;

    let (primary, _) = crate::test_fixtures::recording_actions_over(LinkKind::Tcp);
    let (secondary, _) = crate::test_fixtures::recording_actions_over(LinkKind::Udp);
    let key = vec![0x0Au8, 0x0B, 0x0C, 0x0D];
    primary
        .core
        .fact_multilink_pubkey(|s| *s = Some(key.clone()));
    secondary.core.fact_multilink_pubkey(|s| *s = Some(key));
    let JoinOutcome::Joined(datagram_link) = join_link(&primary, &secondary, 2) else {
        panic!("the second link joins the shared core");
    };
    primary.install_shm_auth(Box::new(
        PosixShmAuthenticator::new().expect("create an authenticator"),
    ));
    primary.set_shm_offer(true);
    primary.negotiate_shm_against_peer(true);

    primary.shm_send_open_ack().expect("the stream link's Open");
    datagram_link
        .shm_send_open_ack()
        .expect("the datagram link's Open");
    assert!(
        TokioRuntime::with_mutex_mut(&primary.link.tx.shm_tx, |slot| slot.is_some()),
        "the stream link keeps a handoff"
    );
    assert!(
        TokioRuntime::with_mutex_mut(&datagram_link.link.tx.shm_tx, |slot| slot.is_none()),
        "and the datagram link joined to the same session keeps none"
    );
}

/// R3122 -- THE TRANSACTION OPENS ON THE LINK THE MESSAGE LEAVES ON, through the real publish.
/// One session holds a stream link and a datagram link; a reliable publish takes the stream
/// link and counts its slice against that link's counters, and a best-effort publish takes the
/// datagram link, which keeps no handoff, and counts against nothing: the counters the stream
/// link's peer was told of are not touched by a message that never went to it.
#[cfg(all(feature = "transport-multilink", feature = "codec-push"))]
#[test]
fn a_shared_memory_publish_is_counted_on_the_link_it_leaves_on() {
    use crate::multilink::{join_link, JoinOutcome};
    use crate::observer::ApplicationLayerObserver;
    use crate::runtime_impl::{TokioRuntime, TokioTime};
    use crate::session::{PublishOptions, TokioSession};
    use wz_runtime_core::Runtime;
    use wz_session_core::link::LinkKind;
    use wz_session_core::reliability::Reliability;

    let (stream, stream_driver) = crate::test_fixtures::recording_actions_over(LinkKind::Tcp);
    let (datagram, datagram_driver) = crate::test_fixtures::recording_actions_over(LinkKind::Udp);
    let key = vec![0x0Au8, 0x0B, 0x0C, 0x0D];
    stream
        .core
        .fact_multilink_pubkey(|s| *s = Some(key.clone()));
    datagram.core.fact_multilink_pubkey(|s| *s = Some(key));
    let JoinOutcome::Joined(datagram_link) = join_link(&stream, &datagram, 2) else {
        panic!("the datagram link joins the shared core");
    };
    stream.enter_established();
    datagram_link.enter_established();

    let authenticator = PosixShmAuthenticator::new().expect("create an authenticator");
    let segment = Arc::clone(authenticator.segment());
    stream.install_shm_auth(Box::new(authenticator));
    stream.set_shm_offer(true);
    stream.negotiate_shm_against_peer(true);
    stream.shm_send_open_ack().expect("the stream link's Open");
    datagram_link
        .shm_send_open_ack()
        .expect("the datagram link's Open");
    let ids = TokioRuntime::with_mutex_mut(&stream.link.tx.shm_tx, |slot| slot.clone())
        .expect("the stream link keeps a handoff")
        .counters();
    let owed = || -> u32 { ids.iter().map(|&id| segment.owed(id)).sum() };

    let observer = Arc::new(crate::sync::PlainMutex::new(ApplicationLayerObserver::new()));
    let session = TokioSession::new(stream.clone(), observer, Arc::new(TokioTime::new()));
    let payload = IssuedBuffer::alloc(16).expect("alloc");

    session
        .publish_shm("home/stream", &payload, PublishOptions::default())
        .expect("a reliable publish");
    assert_eq!(stream_driver.frame_count(), 1, "it left on the stream link");
    assert_eq!(datagram_driver.frame_count(), 0);
    assert_eq!(owed(), 1, "and its slice is owed by the stream link's peer");

    session
        .publish_shm(
            "home/datagram",
            &payload,
            PublishOptions::default().with_reliability(Reliability::BestEffort),
        )
        .expect("a best-effort publish");
    assert_eq!(
        datagram_driver.frame_count(),
        1,
        "it left on the datagram link"
    );
    assert_eq!(stream_driver.frame_count(), 1);
    assert_eq!(
        owed(),
        1,
        "and is owed by nobody: the stream link's peer was never sent it"
    );
}
