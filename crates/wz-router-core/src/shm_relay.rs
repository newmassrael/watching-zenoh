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

//!
//! The relay is the router's; the resolver it holds chunks through is the engine's
//! ([`RouterEngine::shm_resolver`]), as is the
//! lock its passes are kept under.

use alloc::boxed::Box;
use alloc::sync::Arc;
use alloc::vec::Vec;

use wz_session_core::extshm::{
    decode_shm_descriptor, ShmDescriptor, ShmRelayHolds, ShmReservation, ShmResolver, ShmSendHandle,
};
use wz_session_core::network_message::NetworkMessage;
use wz_session_core::qos::Priority;
use wz_session_core::wire::{PushOwned, PushOwnedVariant};

use crate::face_io::FaceIo;
use crate::router_engine::RouterEngine;
use crate::router_locks::RouterLocks;

/// The reader of an engine whose sessions offer no shared memory, in a build another crate asked a
/// relay of ([`RouterEngine::shm_resolver`]): no face of that engine negotiates any, so a
/// descriptor its router is handed names no segment the node reads, and holds none.
#[derive(Clone, Copy, Debug)]
pub struct NoSharedMemory;

impl ShmResolver for NoSharedMemory {
    fn resolve(&self, _: &ShmDescriptor) -> Option<Vec<u8>> {
        None
    }
}

/// A message a forwarder routes whose payload may be a buffer of shared memory: the payload of a
/// Push, the value of a Request's query and the payload of a Response's reply. Upstream maps all
/// three with one function, so a forwarder holds and sends all three the same way.
#[derive(Clone, Copy)]
pub enum Routed<'a> {
    /// A Push whose body is a Put.
    Push(&'a PushOwned),
    /// A Request whose body is a Query with a value.
    Request(&'a wz_session_core::wire::RequestOwned),
    /// A Response whose body is a reply with a Put.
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
            Routed::Request(request) => match &request.body {
                wz_session_core::wire::RequestOwnedVariant::CodecZenohQuery(query) => {
                    wz_session_core::request_build::query_value_shm_descriptors(query)
                }
                _ => Vec::new(),
            },
            Routed::Response(response) => {
                wz_session_core::response_build::response_shm_descriptors(response)
            }
        }
    }

    /// The priority band the message's slices are acknowledged at, which its QoS extension names.
    #[cfg(feature = "session-extshm")]
    fn band(&self) -> usize {
        use wz_session_core::held_list::HeldList;
        use wz_session_core::put_payload::priority_band;
        match *self {
            Routed::Push(push) => priority_band(push.extensions.entries().unwrap_or(&[])),
            Routed::Request(request) => priority_band(request.extensions.entries().unwrap_or(&[])),
            Routed::Response(response) => {
                priority_band(response.extensions.entries().unwrap_or(&[]))
            }
        }
    }
}

/// The chunks a forwarder holds for the message it is routing, and the means of holding them.
pub struct ShmRelay<L: RouterLocks> {
    resolver: Arc<dyn ShmResolver + Send + Sync>,
    /// The chunks of the passes in progress, oldest first. A pass owns the tail it added.
    held: L::Lock<Vec<(ShmDescriptor, ShmSendHandle)>>,
}

impl<L: RouterLocks> ShmRelay<L> {
    /// A relay that holds chunks through `resolver`.
    pub fn new(resolver: Arc<dyn ShmResolver + Send + Sync>) -> Self {
        Self {
            resolver,
            held: L::mutex(Vec::new()),
        }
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
    pub fn open(
        &self,
        push: &PushOwned,
        may_hold: impl FnOnce() -> bool,
    ) -> Option<RelayPass<'_, L>> {
        self.open_message(Routed::Push(push), may_hold)
    }

    /// The pass of a message that carries no shared-memory slice: it holds nothing, asks nothing
    /// and takes no lock, and owes nothing to the face the message came from.
    pub fn unheld(&self) -> RelayPass<'_, L> {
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
    ) -> Option<RelayPass<'_, L>> {
        let slices = message.shm_slices();
        if slices.is_empty() {
            return Some(self.unheld());
        }
        if !may_hold() {
            return None;
        }
        let start = L::with(&self.held, |held| {
            let start = held.len();
            for bytes in &slices {
                if let Some(descriptor) = decode_shm_descriptor(bytes) {
                    if let Some(chunk) = self.resolver.hold(&descriptor) {
                        held.push((descriptor, chunk));
                    }
                }
            }
            start
        });
        Some(RelayPass {
            relay: self,
            start,
            slices: slices.len(),
        })
    }
}

impl<L: RouterLocks> ShmRelay<L> {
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
            let held = self.chunk(&decode_shm_descriptor(descriptor)?)?;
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

impl<L: RouterLocks> ShmRelay<L> {
    /// Open a pass over a chunk this node publishes itself: `handle` holds the chunk, and
    /// `descriptor` is what a message that names it carries. The faces the message is routed to
    /// are sent the descriptor with a reference of their own, or the bytes, exactly as for a
    /// chunk that arrived. The pass owns nothing the handle does not: nothing was received, so
    /// nothing is owed back when it ends.
    pub fn adopt(&self, descriptor: ShmDescriptor, handle: ShmSendHandle) -> RelayPass<'_, L> {
        let start = L::with(&self.held, |held| {
            let start = held.len();
            held.push((descriptor, handle));
            start
        });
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
    Failed(wz_session_core::send_wire_error::SendWireError),
}

/// The references taken for the descriptors of a message mapped for one face and not sent yet
/// ([`ShmRelay::map_for`]). Dropped, they go back.
pub struct MappedRefs(Vec<Box<dyn ShmReservation>>);

impl MappedRefs {
    /// A link took the message: each reference is its receiver's.
    pub fn commit(self) {
        for reservation in self.0 {
            reservation.commit();
        }
    }
}

impl<L: RouterLocks> ShmRelay<L> {
    /// Map `msg` for the face `actions`, as [`Self::send`] does, for a send made once the pass has
    /// ended: the message names no chunk the relay holds from here on. `None` is a message not to
    /// be sent, which [`Self::send`] answers [`RelaySend::Dropped`].
    pub fn map_for<F: FaceIo>(&self, actions: &F, msg: &mut NetworkMessage) -> Option<MappedRefs>
    where
        L: RouterEngine,
    {
        actions
            .map_relayed(msg, L::relay_holds(self))
            .map(MappedRefs)
    }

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
    pub fn open_inbound<F: FaceIo>(
        &self,
        actions: Option<&F>,
        push: &PushOwned,
    ) -> Option<RelayPass<'_, L>> {
        self.open_inbound_message(actions, Routed::Push(push))
    }

    /// [`Self::open_inbound`] for a message of any kind a forwarder routes: a Request whose query
    /// carries its value in shared memory and a Response whose reply carries its payload there
    /// are owed the same hold and the same acknowledgements as a Push, because upstream maps the
    /// buffers of every one of them as it receives them
    /// (`io/zenoh-transport/src/common/shm/interop.rs` @ `pub fn map_zmsg_to_shmbuf(`).
    pub fn open_inbound_message<F: FaceIo>(
        &self,
        actions: Option<&F>,
        message: Routed<'_>,
    ) -> Option<RelayPass<'_, L>> {
        let pass =
            self.open_message(message, || actions.is_some_and(|actions| actions.is_shm()))?;
        #[cfg(feature = "session-extshm")]
        if let Some(actions) = actions {
            let band = message.band();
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
    pub fn send<F: FaceIo>(
        &self,
        actions: &F,
        msg: NetworkMessage,
        reliable: bool,
        express: bool,
        priority: Priority,
    ) -> RelaySend
    where
        L: RouterEngine,
    {
        let holds = L::relay_holds(self);
        match actions.send_network_message_relayed(msg, reliable, express, priority, holds) {
            Ok(true) => RelaySend::Sent,
            Ok(false) => RelaySend::Dropped,
            Err(error) => RelaySend::Failed(error),
        }
    }
}

/// Asked by the faces from the threads that route, so the relay is shared among them: a family
/// whose lock is not `Send` and `Sync` holds no relay a face can ask
/// ([`RouterEngine::relay_holds`]).
impl<L: RouterLocks> ShmRelayHolds for ShmRelay<L>
where
    Self: Send + Sync,
{
    fn held(&self, descriptor: &ShmDescriptor) -> Option<ShmSendHandle> {
        self.chunk(descriptor)
    }
}

impl<L: RouterLocks> ShmRelay<L> {
    /// The chunk `descriptor` names, of the most recent pass that holds it: what a face is
    /// answered ([`ShmRelayHolds::held`]), read by the router itself for the node's own session.
    pub fn chunk(&self, descriptor: &ShmDescriptor) -> Option<ShmSendHandle> {
        L::with(&self.held, |held| {
            held.iter()
                .rev()
                .find(|(held, _)| held == descriptor)
                .map(|(_, chunk)| chunk.clone())
        })
    }
}

/// A routing pass: the chunks of one message, held until it has been routed.
#[must_use = "a pass that is dropped at once holds nothing while the message is routed"]
pub struct RelayPass<'a, L: RouterLocks> {
    relay: &'a ShmRelay<L>,
    start: usize,
    slices: usize,
}

impl<L: RouterLocks> RelayPass<'_, L> {
    /// How many shared-memory slices the message carried, held or not: the number of
    /// acknowledgements its sender is owed.
    pub fn slices(&self) -> usize {
        self.slices
    }
}

impl<L: RouterLocks> Drop for RelayPass<'_, L> {
    fn drop(&mut self) {
        if self.slices == 0 {
            return;
        }
        // Take the chunks out under the lock and drop them outside it: a drop releases a
        // reference, which is a write to a header in another process's segment.
        let released = L::with(&self.relay.held, |held| {
            let start = self.start.min(held.len());
            held.split_off(start)
        });
        drop(released);
    }
}

#[cfg(all(test, feature = "std", target_os = "linux"))]
mod posix_tests;

#[cfg(test)]
mod tests {
    use super::*;

    /// An engine that reads no shared memory resolves and holds no chunk, so a relay that opens a
    /// message over it keeps nothing. Turned red by a reader that answers a chunk it was not sent.
    #[test]
    fn an_engine_without_shared_memory_reads_and_holds_no_chunk() {
        let descriptor = ShmDescriptor {
            data_len: 8,
            metadata_id: 1,
            metadata_index: 0,
            generation: 0,
        };
        assert_eq!(NoSharedMemory.resolve(&descriptor), None);
        assert!(NoSharedMemory.resolve_shared(&descriptor).is_none());
        assert!(NoSharedMemory.hold(&descriptor).is_none());
    }
}
