// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! transport-shm -- what a node that FORWARDS a message holds while it routes it.
//!
//! A router that receives a Put whose payload is a shared-memory descriptor does not own the
//! chunk; the publisher's provider does, and the descriptor carries ONE reference taken for the
//! router as its receiver. Upstream's router maps the buffer when the message arrives, writes it
//! again to each link it routes it to (a descriptor with a reference of its own for a link whose
//! peer reads the chunk's protocol, the bytes for any other), and lets the buffer go when the
//! message has been routed
//! (`io/zenoh-transport/src/common/shm/interop.rs` @ `pub fn map_zmsg_to_shmbuf(` on the way in
//! and `pub fn map_zmsg_to_partner<` on the way out).
//!
//! [`ShmRelay`] is that, split where wz's pieces are: [`ShmRelay::open`] holds the chunk of every
//! shared-memory slice of the message about to be routed and returns a [`RelayPass`]; for as long
//! as the pass lives the faces the message is routed to ask [`ShmRelayHolds::held`] for the chunk
//! a descriptor names and send it on by
//! `SessionActions::send_network_message_relayed`; when the pass drops, the references the
//! message arrived with go back, once each. Every descriptor a face sent on carries a reference
//! of its own, so the count a chunk ends a routing pass with is the number of receivers it was
//! sent to, which is what each of them releases.
//!
//! A forwarder that sent the received descriptor on as it came would be sending a reference
//! nobody took: with one receiver the count balances by luck, and with two the second release
//! wraps upstream's plain `fetch_sub` (`commons/zenoh-shm/src/lib.rs` @
//! `unsafe fn dec_ref_count(&self) {`) and the chunk never returns to its provider's pool.

use std::sync::{Arc, Mutex};

use wz_session_core::extshm::{
    decode_shm_descriptor, ShmDescriptor, ShmRelayHolds, ShmReservation, ShmResolver, ShmSendHandle,
};
#[cfg(feature = "routing-router-hat")]
use wz_session_core::network_message::NetworkMessage;
#[cfg(feature = "routing-router-hat")]
use wz_session_core::qos::Priority;
use wz_session_core::wire::{PushOwned, PushOwnedVariant};

#[cfg(feature = "routing-router-hat")]
use wz_router_core::face_io::FaceIo;
use wz_shm_host::shm_reader::ShmReaderResolver;

/// A message a forwarder routes whose payload may be a buffer of shared memory: the payload of a
/// Push, the value of a Request's query and the payload of a Response's reply. Upstream maps all
/// three with one function, so a forwarder holds and sends all three the same way.
#[derive(Clone, Copy)]
pub enum Routed<'a> {
    /// A Push whose body is a Put.
    Push(&'a PushOwned),
    /// A Request whose body is a Query with a value.
    #[cfg(feature = "codec-request")]
    Request(&'a wz_session_core::wire::RequestOwned),
    /// A Response whose body is a reply with a Put.
    #[cfg(feature = "codec-response")]
    Response(&'a wz_session_core::wire::ResponseOwned),
}

impl<'a> Routed<'a> {
    /// The serialized descriptor of every shared-memory slice of the message, in order. Empty for
    /// a message that carries none, which is nearly every message.
    pub fn shm_slices(&self) -> Vec<&'a [u8]> {
        match *self {
            Routed::Push(push) => match &push.body {
                PushOwnedVariant::CodecZenohMsgPut(put) => {
                    wz_session_core::put_payload::shm_descriptors(put)
                }
                _ => Vec::new(),
            },
            #[cfg(feature = "codec-request")]
            Routed::Request(request) => match &request.body {
                wz_session_core::wire::RequestOwnedVariant::CodecZenohQuery(query) => {
                    wz_session_core::request_build::query_value_shm_descriptors(query)
                }
                _ => Vec::new(),
            },
            #[cfg(feature = "codec-response")]
            Routed::Response(response) => {
                wz_session_core::response_build::response_shm_descriptors(response)
            }
        }
    }

    /// The extension chain the message's QoS is read from, which names the band its slices are
    /// acknowledged at.
    #[cfg(all(feature = "session-extshm", feature = "routing-router-hat"))]
    fn extensions(
        &self,
    ) -> &'a [wz_codecs::ext_entry::ExtEntryOwned<wz_session_core::wire::WireStorage>] {
        use wz_session_core::held_list::HeldList;
        match *self {
            Routed::Push(push) => push.extensions.entries().unwrap_or(&[]),
            #[cfg(feature = "codec-request")]
            Routed::Request(request) => request.extensions.entries().unwrap_or(&[]),
            #[cfg(feature = "codec-response")]
            Routed::Response(response) => response.extensions.entries().unwrap_or(&[]),
        }
    }
}

/// The chunks a forwarder holds for the message it is routing, and the means of holding them.
pub struct ShmRelay {
    resolver: Arc<dyn ShmResolver + Send + Sync>,
    /// The chunks of the passes in progress, oldest first. A pass owns the tail it added.
    held: Mutex<Vec<(ShmDescriptor, ShmSendHandle)>>,
}

impl ShmRelay {
    /// A relay that holds chunks through `resolver`.
    pub fn new(resolver: Arc<dyn ShmResolver + Send + Sync>) -> Self {
        Self {
            resolver,
            held: Mutex::new(Vec::new()),
        }
    }

    /// A relay over the process's reader, whose storage holds the default client set (the
    /// POSIX client) unless the application replaced it: the one a node runs.
    pub fn posix() -> Self {
        Self::new(Arc::new(ShmReaderResolver::global()))
    }

    /// The serialized descriptor of every shared-memory slice of `push`'s payload, in order. Empty
    /// for a message that carries none, which is nearly every message.
    pub fn shm_slices(push: &PushOwned) -> Vec<&[u8]> {
        Routed::Push(push).shm_slices()
    }

    /// Open a routing pass for `push`: hold the chunk each of its shared-memory slices names.
    ///
    /// `may_hold` is asked ONCE, and only when the message carries a shared-memory slice, whether
    /// the link it arrived on negotiated shared memory; `false` refuses the message (`None`) and
    /// opens nothing, because a descriptor from a link that never negotiated is a peer naming a
    /// segment it had no right to name. A message with no such slice opens an empty pass without
    /// asking and without taking the lock, which is nearly every message.
    ///
    /// EVERY slice is offered to the resolver, in order, whatever became of the ones before it,
    /// because a slice that is not offered is a reference nobody gives back. A slice whose chunk
    /// cannot be held (a descriptor that does not parse, a stale or foreign segment) is simply not
    /// in the pass, and a face that is asked for it is answered `None`, which is how the message
    /// comes to be dropped and not sent on as bytes of a descriptor.
    pub fn open(&self, push: &PushOwned, may_hold: impl FnOnce() -> bool) -> Option<RelayPass<'_>> {
        self.open_message(Routed::Push(push), may_hold)
    }

    /// The pass of a message that carries no shared-memory slice: it holds nothing, asks nothing
    /// and takes no lock, and owes nothing to the face the message came from.
    pub fn unheld(&self) -> RelayPass<'_> {
        RelayPass {
            relay: self,
            start: 0,
            slices: 0,
        }
    }

    /// [`Self::open`] for a message of any kind a forwarder routes.
    pub fn open_message(
        &self,
        message: Routed<'_>,
        may_hold: impl FnOnce() -> bool,
    ) -> Option<RelayPass<'_>> {
        let slices = message.shm_slices();
        if slices.is_empty() {
            return Some(self.unheld());
        }
        if !may_hold() {
            return None;
        }
        let mut held = self.held.lock().unwrap_or_else(|e| e.into_inner());
        let start = held.len();
        for bytes in &slices {
            if let Some(descriptor) = decode_shm_descriptor(bytes) {
                if let Some(chunk) = self.resolver.hold(&descriptor) {
                    held.push((descriptor, chunk));
                }
            }
        }
        Some(RelayPass {
            relay: self,
            start,
            slices: slices.len(),
        })
    }
}

impl ShmRelay {
    /// Rewrite `push` so that no slice of its payload is a descriptor: each becomes the bytes of
    /// the chunk the pass holds for it, and a Put left with no shared-memory slice is the plain
    /// layout without the marker. For an egress whose receivers cannot read a chunk, such as a
    /// multicast group of a node that holds no shared memory. Takes no reference: nothing is sent
    /// that names the chunk.
    ///
    /// `Err` when a descriptor names a chunk the pass holds nothing for; `push` is then untouched
    /// and is not to be sent.
    pub fn into_plain_bytes(
        &self,
        push: &mut PushOwned,
    ) -> Result<(), wz_session_core::put_payload::RelayFault> {
        self.for_group(push, false).map(drop)
    }

    /// Rewrite `push` for a multicast group, which negotiates nothing: for a group that reads
    /// shared memory (`reads_shm`) each slice stays a descriptor, of a reference taken for the
    /// group, whatever the chunk's protocol, as upstream's multicast transport admits every
    /// protocol (`io/zenoh-transport/src/common/shm/interop.rs` @
    /// `pub struct MulticastTransportShmConfig;`); for any other each becomes the chunk's bytes
    /// ([`Self::into_plain_bytes`]). One reference stands for every member, as one frame does
    /// upstream (`commons/zenoh-codec/src/core/zbuf.rs` @ `unsafe { shmb.inc_ref_count() };`).
    ///
    /// The references come back beside the push, to commit once the frame is handed to the group
    /// and to drop, which gives them back, if it is not. `Err` as for
    /// [`Self::into_plain_bytes`], with every reference taken given back.
    pub fn for_group(
        &self,
        push: &mut PushOwned,
        reads_shm: bool,
    ) -> Result<Vec<Box<dyn ShmReservation>>, wz_session_core::put_payload::RelayFault> {
        use wz_session_core::extshm::encode_shm_descriptor;
        use wz_session_core::put_payload::{relay_shm_slices, Relayed};
        let mut reservations: Vec<Box<dyn ShmReservation>> = Vec::new();
        let PushOwnedVariant::CodecZenohMsgPut(put) = &mut push.body else {
            return Ok(reservations);
        };
        relay_shm_slices(put, |descriptor| {
            let held = self.held(&decode_shm_descriptor(descriptor)?)?;
            Some(if reads_shm {
                let reservation = held.reserve_for_receiver();
                let bytes = encode_shm_descriptor(&reservation.descriptor());
                reservations.push(reservation);
                Relayed::Descriptor(bytes)
            } else {
                Relayed::Bytes(held.bytes().to_vec())
            })
        })?;
        Ok(reservations)
    }
}

impl ShmRelay {
    /// Open a pass over a chunk this node publishes itself: `handle` holds the chunk, and
    /// `descriptor` is what a message that names it carries. The faces the message is routed to
    /// are sent the descriptor with a reference of their own, or the bytes, exactly as for a
    /// chunk that arrived. The pass owns nothing the handle does not: nothing was received, so
    /// nothing is owed back when it ends.
    pub fn adopt(&self, descriptor: ShmDescriptor, handle: ShmSendHandle) -> RelayPass<'_> {
        let mut held = self.held.lock().unwrap_or_else(|e| e.into_inner());
        let start = held.len();
        held.push((descriptor, handle));
        RelayPass {
            relay: self,
            start,
            slices: 1,
        }
    }
}

/// What came of sending one message to one face through [`ShmRelay::send`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RelaySend {
    /// The message left for the face.
    Sent,
    /// A descriptor in the message names a chunk the pass holds nothing for, so nothing was sent:
    /// upstream drops such a message when it is received.
    Dropped,
    /// The face's link refused the message.
    Failed,
}

impl ShmRelay {
    /// Open the pass for a Push that arrived on the face whose session is `actions` (`None` is a
    /// face this forwarder holds no session for, the multicast ingress among them), and
    /// acknowledge each of its shared-memory slices to the sender, as upstream's receiving
    /// transport does once it has mapped them.
    ///
    /// `None` is a Push that carries a descriptor and arrived on a face that never negotiated
    /// shared memory: it is not routed. The acknowledgement is the forwarder's to give because it
    /// has no registry to read the slices, and it goes through the face's own handoff, which holds
    /// none once a registry has taken it, so a slice is never acknowledged twice. A build with the
    /// chunks and no authenticator exchange (no `session-extshm`) has nothing to acknowledge
    /// through.
    #[cfg(feature = "routing-router-hat")]
    pub fn open_inbound<F: FaceIo>(
        &self,
        actions: Option<&F>,
        push: &PushOwned,
    ) -> Option<RelayPass<'_>> {
        self.open_inbound_message(actions, Routed::Push(push))
    }

    /// [`Self::open_inbound`] for a message of any kind a forwarder routes: a Request whose query
    /// carries its value in shared memory and a Response whose reply carries its payload there
    /// are owed the same hold and the same acknowledgements as a Push, because upstream maps the
    /// buffers of every one of them as it receives them
    /// (`io/zenoh-transport/src/common/shm/interop.rs` @ `pub fn map_zmsg_to_shmbuf(`).
    #[cfg(feature = "routing-router-hat")]
    pub fn open_inbound_message<F: FaceIo>(
        &self,
        actions: Option<&F>,
        message: Routed<'_>,
    ) -> Option<RelayPass<'_>> {
        let pass =
            self.open_message(message, || actions.is_some_and(|actions| actions.is_shm()))?;
        #[cfg(feature = "session-extshm")]
        if let Some(actions) = actions {
            let band = wz_session_core::put_payload::priority_band(message.extensions());
            for _ in 0..pass.slices() {
                actions.acknowledge_shm_slice(band);
            }
        }
        Some(pass)
    }

    /// Send `msg`, a message this forwarder is routing, to the face `actions`,
    /// with the shared-memory slices of its payload mapped for what that face's peer can read.
    /// The send of every forwarder's egress, so no message with a descriptor in it leaves without
    /// a reference taken for its receiver (see the module doc).
    #[cfg(feature = "routing-router-hat")]
    pub fn send<F: FaceIo>(
        &self,
        actions: &F,
        msg: NetworkMessage,
        reliable: bool,
        express: bool,
        priority: Priority,
    ) -> RelaySend {
        match actions.send_network_message_relayed(msg, reliable, express, priority, self) {
            Ok(true) => RelaySend::Sent,
            Ok(false) => RelaySend::Dropped,
            Err(_) => RelaySend::Failed,
        }
    }
}

impl ShmRelayHolds for ShmRelay {
    fn held(&self, descriptor: &ShmDescriptor) -> Option<ShmSendHandle> {
        let held = self.held.lock().unwrap_or_else(|e| e.into_inner());
        held.iter()
            .rev()
            .find(|(held, _)| held == descriptor)
            .map(|(_, chunk)| chunk.clone())
    }
}

/// A routing pass: the chunks of one message, held until it has been routed.
#[must_use = "a pass that is dropped at once holds nothing while the message is routed"]
pub struct RelayPass<'a> {
    relay: &'a ShmRelay,
    start: usize,
    slices: usize,
}

impl RelayPass<'_> {
    /// How many shared-memory slices the message carried, held or not: the number of
    /// acknowledgements its sender is owed.
    pub fn slices(&self) -> usize {
        self.slices
    }
}

impl Drop for RelayPass<'_> {
    fn drop(&mut self) {
        if self.slices == 0 {
            return;
        }
        // Take the chunks out under the lock and drop them outside it: a drop releases a
        // reference, which is a write to a header in another process's segment.
        let released: Vec<_> = {
            let mut held = self.relay.held.lock().unwrap_or_else(|e| e.into_inner());
            let start = self.start.min(held.len());
            held.split_off(start)
        };
        drop(released);
    }
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::*;
    use wz_session_core::metadata::PushMetadata;
    use wz_session_core::push_build::build_push_shm_literal;
    use wz_shm_host::shm_buffer::{reference_state, IssuedBuffer, ReferenceState};

    /// A descriptor sent the way a publisher sends one: the reference is taken for the receiver and
    /// the owner then lets go of its own, so the one reference left is the receiver's.
    fn sent_by_a_publisher(len: usize) -> (ShmDescriptor, PushOwned) {
        let payload = IssuedBuffer::alloc(len).expect("alloc");
        let wire = payload.wire_reference();
        let descriptor = wire.descriptor();
        wire.commit();
        let push = build_push_shm_literal("demo/relay", &descriptor, &PushMetadata::default())
            .expect("a Push that carries the descriptor");
        drop(payload);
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
        let relay = ShmRelay::posix();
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
        let relay = ShmRelay::posix();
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

    /// THE ACCOUNT. The publisher's descriptor carries one reference; the pass takes it over and a
    /// reservation per receiver adds one. After the pass the count is the number of receivers, and
    /// when each releases it, the chunk is back at zero for its provider to collect.
    #[test]
    fn a_chunk_relayed_to_two_receivers_ends_with_exactly_two_references() {
        let (descriptor, push) = sent_by_a_publisher(64);
        assert_eq!(held_count(&descriptor), 1, "the descriptor's own reference");

        let relay = ShmRelay::posix();
        let pass = relay.open(&push, || true).expect("opened");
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

        assert!(wz_shm_host::shm_reader::ShmReaderResolver::of_default_set()
            .resolve(&descriptor)
            .is_some());
        assert!(wz_shm_host::shm_reader::ShmReaderResolver::of_default_set()
            .resolve(&descriptor)
            .is_some());
        assert_eq!(held_count(&descriptor), 0, "both receivers released theirs");
    }

    /// A reservation whose frame never left gives its reference back, and the hold is unharmed.
    #[test]
    fn a_reservation_that_is_not_committed_gives_its_reference_back() {
        let (descriptor, push) = sent_by_a_publisher(64);
        let relay = ShmRelay::posix();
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
        let relay = ShmRelay::posix();
        drop(relay.open(&push, || true));
        assert_eq!(held_count(&descriptor), 0);
    }

    /// A descriptor naming a chunk that is not held is not in the pass.
    #[test]
    fn a_descriptor_whose_chunk_cannot_be_held_is_not_in_the_pass() {
        let (mut descriptor, push) = sent_by_a_publisher(64);
        let relay = ShmRelay::posix();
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

        let relay = ShmRelay::posix();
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
        let relay = ShmRelay::posix();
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
        let relay = ShmRelay::posix();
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
        let relay = ShmRelay::posix();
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
        let relay = ShmRelay::posix();
        assert!(
            relay.open(&push, || false).is_none(),
            "the message is refused"
        );
        assert!(relay.held(&descriptor).is_none(), "no chunk was held");
        assert_eq!(held_count(&descriptor), 1, "nothing was touched");
    }

    // ---- the value of a query and the payload of a reply ---------------------------------------

    /// A chunk sent the way a getter sends one: a reference taken for the receiver, the owner then
    /// letting go of its own, so the one reference left is the receiver's.
    fn a_chunk_in_flight(len: usize) -> ShmDescriptor {
        let payload = IssuedBuffer::alloc(len).expect("alloc");
        let wire = payload.wire_reference();
        let descriptor = wire.descriptor();
        wire.commit();
        drop(payload);
        descriptor
    }

    /// A Request whose query carries `descriptor` as its value.
    #[cfg(feature = "codec-request")]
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
    #[cfg(feature = "codec-response")]
    fn a_reply_with_the_payload(
        descriptor: &ShmDescriptor,
    ) -> wz_session_core::wire::ResponseOwned {
        wz_session_core::response_build::ResponseReplyBuilder::new(
            5,
            wz_session_core::wire_key::WireKey::literal("demo/relay").expect("a literal key"),
            &[],
        )
        .shm_descriptor(*descriptor)
        .build()
        .expect("a reply that names the chunk")
    }

    /// THE ACCOUNT, for any kind of message: the descriptor carries one reference, the pass takes
    /// it over, a reservation per receiver adds one, and after the pass the count is the number of
    /// receivers; when each releases it, the chunk is back at zero for its provider to collect.
    fn assert_a_message_relayed_to_two_receivers_ends_with_exactly_two_references(
        descriptor: ShmDescriptor,
        message: Routed<'_>,
    ) {
        assert_eq!(held_count(&descriptor), 1, "the descriptor's own reference");
        let relay = ShmRelay::posix();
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
    #[cfg(feature = "codec-request")]
    #[test]
    fn the_chunk_of_a_query_value_is_held_exactly_while_its_pass_lives() {
        let descriptor = a_chunk_in_flight(64);
        let request = a_query_with_the_value(&descriptor);
        let relay = ShmRelay::posix();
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
    #[cfg(feature = "codec-request")]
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
    #[cfg(feature = "codec-response")]
    #[test]
    fn the_chunk_of_a_reply_is_held_exactly_while_its_pass_lives() {
        let descriptor = a_chunk_in_flight(64);
        let response = a_reply_with_the_payload(&descriptor);
        let relay = ShmRelay::posix();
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
    #[cfg(feature = "codec-response")]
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
    #[cfg(all(feature = "codec-request", feature = "codec-response"))]
    #[test]
    fn a_query_or_a_reply_from_a_link_that_never_negotiated_opens_nothing() {
        let relay = ShmRelay::posix();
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
        let relay = ShmRelay::posix();
        let outer_pass = relay.open(&outer_push, || true).expect("opened");
        drop(relay.open(&inner_push, || true));
        assert!(
            relay.held(&outer).is_some(),
            "the outer pass still holds its chunk"
        );
        assert!(relay.held(&inner).is_none());
        drop(outer_pass);
    }
}
