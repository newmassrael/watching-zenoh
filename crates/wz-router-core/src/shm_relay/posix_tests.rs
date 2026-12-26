// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The relay against real chunks: segments of the POSIX client, whose header's reference count says
//! what a pass took and what it gave back.

use super::*;
use crate::host_router::HostRouter;
use wz_session_core::metadata::PushMetadata;
use wz_session_core::push_build::build_push_shm_literal;
use wz_shm_host::shm_buffer::{reference_state, IssuedBuffer, ReferenceState};

/// The relay of a router run on a host's locks.
type ShmRelay = super::ShmRelay<HostRouter>;

/// A relay over the process's reader, whose storage holds the POSIX client: the one a node runs.
fn posix() -> ShmRelay {
    ShmRelay::new(Arc::new(
        wz_shm_host::shm_reader::ShmReaderResolver::global(),
    ))
}

/// A chunk sent the way a publisher or a getter sends one: a reference taken for the receiver, the
/// owner then letting go of its own, so the one reference left is the receiver's.
fn a_chunk_in_flight(len: usize) -> ShmDescriptor {
    let payload = IssuedBuffer::alloc(len).expect("alloc");
    let wire = payload.wire_reference();
    let descriptor = wire.descriptor();
    wire.commit();
    descriptor
}

/// A chunk in flight, and the Push that names it.
fn sent_by_a_publisher(len: usize) -> (ShmDescriptor, PushOwned) {
    let descriptor = a_chunk_in_flight(len);
    let push = build_push_shm_literal("demo/relay", &descriptor, &PushMetadata::default())
        .expect("a Push that carries the descriptor");
    (descriptor, push)
}

/// The references the chunk's header holds. A chunk the provider has already collected has
/// none: its collector runs on its own clock and may take the chunk home the moment the last
/// holder lets go, so `Reclaimed` and `Held(0)` are the same fact and a test must not depend on
/// which of them it happens to see. A count above zero is never read as reclaimed, so a
/// reference given back too early still shows.
fn held_count(descriptor: &ShmDescriptor) -> u32 {
    match reference_state(descriptor).expect("the provider's segment is open") {
        ReferenceState::Held(count) => count,
        ReferenceState::Reclaimed => 0,
    }
}

/// The message carries exactly the slices it was built with, and a message that carries none
/// opens an empty pass.
#[test]
fn a_pass_counts_the_shared_memory_slices_of_its_message() {
    let (_, push) = sent_by_a_publisher(64);
    let relay = posix();
    let pass = relay.open(&push, || true).expect("opened");
    assert_eq!(pass.slices(), 1, "one chunk, one slice");

    let inline = wz_session_core::push_build::build_push_literal_with_meta(
        "demo/relay",
        b"bytes",
        &PushMetadata::default(),
    )
    .expect("an inline Push");
    assert_eq!(
        relay
            .open(&inline, || panic!("an inline Push asks nobody"))
            .expect("opened")
            .slices(),
        0,
        "an inline Push holds nothing"
    );
}

/// A pass holds the chunk its message names for as long as it lives, and answers `None` for it
/// before and after.
#[test]
fn a_chunk_is_held_exactly_while_its_pass_lives() {
    let (descriptor, push) = sent_by_a_publisher(64);
    let relay = posix();
    assert!(relay.held(&descriptor).is_none(), "no pass is open yet");
    {
        let _pass = relay.open(&push, || true).expect("opened");
        assert!(
            relay.held(&descriptor).is_some(),
            "the pass holds the chunk"
        );
    }
    assert!(relay.held(&descriptor).is_none(), "the pass has ended");
}

/// A Push relayed to two receivers is two references and no more.
#[test]
fn a_chunk_relayed_to_two_receivers_ends_with_exactly_two_references() {
    let (descriptor, push) = sent_by_a_publisher(64);
    assert_a_message_relayed_to_two_receivers_ends_with_exactly_two_references(
        descriptor,
        Routed::Push(&push),
    );
}

/// A reservation whose frame never left gives its reference back, and the hold is unharmed.
#[test]
fn a_reservation_that_is_not_committed_gives_its_reference_back() {
    let (descriptor, push) = sent_by_a_publisher(64);
    let relay = posix();
    let pass = relay.open(&push, || true).expect("opened");
    let chunk = relay.held(&descriptor).expect("held");
    let reservation = chunk.reserve_for_receiver();
    assert_eq!(held_count(&descriptor), 2);
    drop(reservation);
    assert_eq!(held_count(&descriptor), 1, "the send was refused");
    drop(chunk);
    drop(pass);
    assert_eq!(
        held_count(&descriptor),
        0,
        "nothing was relayed, nothing is owed"
    );
}

/// A message with no receivers at all still gives back the reference it arrived with: a router
/// that routes a Put to nobody must not pin the publisher's chunk.
#[test]
fn a_message_routed_to_nobody_releases_what_it_arrived_with() {
    let (descriptor, push) = sent_by_a_publisher(64);
    let relay = posix();
    drop(relay.open(&push, || true));
    assert_eq!(held_count(&descriptor), 0);
}

/// A descriptor naming a chunk that is not held is not in the pass.
#[test]
fn a_descriptor_whose_chunk_cannot_be_held_is_not_in_the_pass() {
    let (mut descriptor, push) = sent_by_a_publisher(64);
    let relay = posix();
    let pass = relay.open(&push, || true).expect("opened");
    descriptor.generation = descriptor.generation.wrapping_add(1);
    assert!(
        relay.held(&descriptor).is_none(),
        "another generation is another chunk"
    );
    drop(pass);
}

/// For an egress whose receivers cannot read a chunk (a group that is not a shared-memory
/// one), the Push carries the chunk's bytes, in the plain layout, and the pass takes no
/// reference for it.
#[test]
fn a_push_for_a_receiver_that_cannot_read_chunks_carries_the_chunks_bytes() {
    let mut payload = IssuedBuffer::alloc(11).expect("alloc");
    payload.write(b"hello relay");
    let wire = payload.wire_reference();
    let descriptor = wire.descriptor();
    wire.commit();
    let mut push = build_push_shm_literal("demo/relay", &descriptor, &PushMetadata::default())
        .expect("a Push that carries the descriptor");
    drop(payload);

    let relay = posix();
    let pass = relay.open(&push, || true).expect("opened");
    relay
        .into_plain_bytes(&mut push)
        .expect("the chunk is held");
    let PushOwnedVariant::CodecZenohMsgPut(put) = &push.body else {
        panic!("a Put");
    };
    assert_eq!(
        wz_session_core::put_payload::inline_bytes(put),
        Some(&b"hello relay"[..]),
        "the receiver is sent what the chunk holds, with no marker"
    );
    assert!(
        ShmRelay::shm_slices(&push).is_empty(),
        "nothing in the Push names the chunk any more"
    );
    assert_eq!(held_count(&descriptor), 1, "no reference was taken for it");
    drop(pass);
    assert_eq!(
        held_count(&descriptor),
        0,
        "and the one it arrived with went back"
    );
}

/// For a group that reads shared memory the Push keeps the slice as a descriptor of the same
/// chunk, with ONE reference taken for the group whatever its members, which stays only once
/// it is committed: the frame was handed to the group.
#[test]
fn a_push_for_a_shared_memory_group_names_the_chunk_with_one_reference_for_the_group() {
    let (descriptor, mut push) = sent_by_a_publisher(64);
    let relay = posix();
    let pass = relay.open(&push, || true).expect("opened");
    let reservations = relay.for_group(&mut push, true).expect("the chunk is held");
    assert_eq!(reservations.len(), 1, "one reference for the group");
    assert_eq!(
        held_count(&descriptor),
        2,
        "the arrived one and the group's"
    );
    let slices = ShmRelay::shm_slices(&push);
    assert_eq!(slices.len(), 1, "the slice is still a descriptor");
    assert_eq!(
        decode_shm_descriptor(slices[0]),
        Some(descriptor),
        "of the same chunk"
    );
    for reservation in reservations {
        reservation.commit();
    }
    drop(pass);
    assert_eq!(held_count(&descriptor), 1, "the group's reference stays");
    assert!(wz_shm_host::shm_reader::ShmReaderResolver::of_default_set()
        .resolve(&descriptor)
        .is_some());
    assert_eq!(held_count(&descriptor), 0, "a member released it");
}

/// A group push that was not handed to the group gives the group's reference back, and a
/// group that does not read shared memory is sent the bytes and takes none.
#[test]
fn a_group_push_that_did_not_leave_takes_nothing_and_a_plain_group_is_sent_the_bytes() {
    let (descriptor, push) = sent_by_a_publisher(64);
    let relay = posix();
    let pass = relay.open(&push, || true).expect("opened");

    let mut refused = push.clone();
    drop(
        relay
            .for_group(&mut refused, true)
            .expect("the chunk is held"),
    );
    assert_eq!(
        held_count(&descriptor),
        1,
        "the group's reference went back"
    );

    let mut plain = push.clone();
    let reservations = relay
        .for_group(&mut plain, false)
        .expect("the chunk is held");
    assert!(reservations.is_empty(), "a plain group takes no reference");
    assert!(
        ShmRelay::shm_slices(&plain).is_empty(),
        "it is sent the bytes"
    );
    drop(pass);
    assert_eq!(held_count(&descriptor), 0);
}

/// A descriptor whose chunk no pass holds is not turned into bytes of anything: the Push is
/// refused and left as it was.
#[test]
fn a_push_whose_chunk_is_not_held_is_refused_and_left_alone() {
    let (descriptor, mut push) = sent_by_a_publisher(64);
    let relay = posix();
    assert!(relay.into_plain_bytes(&mut push).is_err());
    assert_eq!(
        ShmRelay::shm_slices(&push).len(),
        1,
        "the descriptor is still there"
    );
    drop(relay.open(&push, || true));
    assert_eq!(held_count(&descriptor), 0);
}

/// A link that never negotiated shared memory is refused before anything is opened: the pass is
/// not opened, the chunk is not held, and the reference the descriptor carried stays where it
/// was.
#[test]
fn a_message_from_a_link_that_never_negotiated_opens_nothing() {
    let (descriptor, push) = sent_by_a_publisher(64);
    let relay = posix();
    assert!(
        relay.open(&push, || false).is_none(),
        "the message is refused"
    );
    assert!(relay.held(&descriptor).is_none(), "no chunk was held");
    assert_eq!(held_count(&descriptor), 1, "nothing was touched");
}

/// A Request whose query carries `descriptor` as its value.
fn a_query_with_the_value(descriptor: &ShmDescriptor) -> wz_session_core::wire::RequestOwned {
    let mut request = wz_session_core::request_build::build_request_query(
        1,
        wz_session_core::wire_key::WireKey::literal("demo/relay").expect("a literal key"),
    )
    .expect("a Query");
    let wz_session_core::wire::RequestOwnedVariant::CodecZenohQuery(query) = &mut request.body
    else {
        panic!("a Query body");
    };
    let encoding = wz_session_core::sample::EncodingHint {
        packed_id: 0,
        schema: None,
    };
    wz_session_core::request_build::attach_query_value_shm(query, &encoding, descriptor)
        .expect("a value that names the chunk");
    request
}

/// A Response whose reply carries `descriptor` as its payload.
fn a_reply_with_the_payload(descriptor: &ShmDescriptor) -> wz_session_core::wire::ResponseOwned {
    wz_session_core::response_build::ResponseReplyBuilder::new(
        5,
        wz_session_core::wire_key::WireKey::literal("demo/relay").expect("a literal key"),
        &[],
    )
    .shm_descriptor(*descriptor)
    .build()
    .expect("a reply that names the chunk")
}

/// The account, for any kind of message: the descriptor carries one reference, the pass takes
/// it over, a reservation per receiver adds one, and after the pass the count is the number of
/// receivers; when each releases it, the chunk is back at zero for its provider to collect.
fn assert_a_message_relayed_to_two_receivers_ends_with_exactly_two_references(
    descriptor: ShmDescriptor,
    message: Routed<'_>,
) {
    assert_eq!(held_count(&descriptor), 1, "the descriptor's own reference");
    let relay = posix();
    let pass = relay.open_message(message, || true).expect("opened");
    assert_eq!(pass.slices(), 1, "one chunk, one slice");
    assert_eq!(
        held_count(&descriptor),
        1,
        "holding a chunk takes nothing from it"
    );
    let chunk = relay.held(&descriptor).expect("held");
    let first = chunk.reserve_for_receiver();
    let second = chunk.reserve_for_receiver();
    assert_eq!(held_count(&descriptor), 3, "one reference per reservation");
    first.commit();
    second.commit();
    drop(chunk);
    drop(pass);
    assert_eq!(
        held_count(&descriptor),
        2,
        "the pass gave back the reference the message arrived with; each receiver owns one"
    );
    for _ in 0..2 {
        assert!(wz_shm_host::shm_reader::ShmReaderResolver::of_default_set()
            .resolve(&descriptor)
            .is_some());
    }
    assert_eq!(held_count(&descriptor), 0, "both receivers released theirs");
}

/// A query whose value is a chunk is held while it is routed and let go after.
#[test]
fn the_chunk_of_a_query_value_is_held_exactly_while_its_pass_lives() {
    let descriptor = a_chunk_in_flight(64);
    let request = a_query_with_the_value(&descriptor);
    let relay = posix();
    {
        let _pass = relay
            .open_message(Routed::Request(&request), || true)
            .expect("opened");
        assert!(
            relay.held(&descriptor).is_some(),
            "the pass holds the chunk"
        );
    }
    assert!(relay.held(&descriptor).is_none(), "the pass has ended");
    assert_eq!(held_count(&descriptor), 0, "and the reference went back");
}

/// A query value relayed to two receivers is two references and no more.
#[test]
fn a_query_value_relayed_to_two_receivers_ends_with_exactly_two_references() {
    let descriptor = a_chunk_in_flight(64);
    let request = a_query_with_the_value(&descriptor);
    assert_a_message_relayed_to_two_receivers_ends_with_exactly_two_references(
        descriptor,
        Routed::Request(&request),
    );
}

/// A reply whose payload is a chunk is held while it is routed and let go after.
#[test]
fn the_chunk_of_a_reply_is_held_exactly_while_its_pass_lives() {
    let descriptor = a_chunk_in_flight(64);
    let response = a_reply_with_the_payload(&descriptor);
    let relay = posix();
    {
        let _pass = relay
            .open_message(Routed::Response(&response), || true)
            .expect("opened");
        assert!(
            relay.held(&descriptor).is_some(),
            "the pass holds the chunk"
        );
    }
    assert!(relay.held(&descriptor).is_none(), "the pass has ended");
    assert_eq!(held_count(&descriptor), 0, "and the reference went back");
}

/// A reply relayed to two receivers is two references and no more.
#[test]
fn a_reply_relayed_to_two_receivers_ends_with_exactly_two_references() {
    let descriptor = a_chunk_in_flight(64);
    let response = a_reply_with_the_payload(&descriptor);
    assert_a_message_relayed_to_two_receivers_ends_with_exactly_two_references(
        descriptor,
        Routed::Response(&response),
    );
}

/// A query or a reply from a link that never negotiated shared memory is refused before
/// anything is opened, as a Put is: the chunk is not held and its reference stays where it was.
#[test]
fn a_query_or_a_reply_from_a_link_that_never_negotiated_opens_nothing() {
    let relay = posix();
    let descriptor = a_chunk_in_flight(64);
    let request = a_query_with_the_value(&descriptor);
    assert!(relay
        .open_message(Routed::Request(&request), || false)
        .is_none());
    assert!(relay.held(&descriptor).is_none());
    assert_eq!(held_count(&descriptor), 1, "nothing was touched");

    let descriptor = a_chunk_in_flight(64);
    let response = a_reply_with_the_payload(&descriptor);
    assert!(relay
        .open_message(Routed::Response(&response), || false)
        .is_none());
    assert!(relay.held(&descriptor).is_none());
    assert_eq!(held_count(&descriptor), 1, "nothing was touched");
}

/// Nested passes release only what they added.
#[test]
fn a_pass_releases_only_the_chunks_it_added() {
    let (outer, outer_push) = sent_by_a_publisher(64);
    let (inner, inner_push) = sent_by_a_publisher(64);
    let relay = posix();
    let outer_pass = relay.open(&outer_push, || true).expect("opened");
    drop(relay.open(&inner_push, || true));
    assert!(
        relay.held(&outer).is_some(),
        "the outer pass still holds its chunk"
    );
    assert!(relay.held(&inner).is_none());
    drop(outer_pass);
}
