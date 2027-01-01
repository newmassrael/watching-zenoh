// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! R311y784 / R311y787 — the multicast departure observer surface:
//! who left the group, and which of the two ways.
//!
//! These types ride `crate::driver_loop::IterationEvent`, which is
//! where they were first authored (R311y784) — but they cannot LIVE there.
//! `driver_loop` is `alloc`-gated (its outcome envelope carries `Vec`), while
//! the producer of every departure is the multicast Router in
//! `crate::multicast_dispatch`, which compiles on the no-alloc MCU profile
//! (`--no-default-features --features session-multicast,no_std`, run-ci Layer
//! G.12). An import of an `alloc`-gated module from an alloc-free one is an
//! E0432 on exactly that profile, and it is what R311y787 pays off.
//!
//! So the types live here, ungated and allocation-free — the zid the member's
//! row held and field-less enum arms — and `driver_loop` re-exports them for
//! the alloc-side consumers that already name them through that path. The
//! split is the same one the crate already draws for
//! `crate::reassembly_dispatch`: the layer an MCU build keeps is the layer
//! that owns the type.
//!
//! The two dispatchers are named as code spans rather than intra-doc links
//! because both are feature-gated (`session-multicast` / `reassembly`) and so
//! do not exist in the default-feature rustdoc run Layer C1bz measures.

use crate::session_zid::SessionZid;

/// R311y784 — why a multicast group peer left, surfaced on
/// `crate::driver_loop::IterationEvent::MulticastPeerLost`.
///
/// The two arms are zenoh's two `del_peer` reasons, which is where the
/// distinction is load-bearing rather than decorative: an inbound Close is the
/// peer SAYING it left (`multicast/rx.rs:310-313`, forwarding the Close's own
/// reason byte), while a lease expiry is this node INFERRING it from silence
/// (`multicast/transport.rs:401`, hard-coded `close::reason::EXPIRED`). An
/// application that treats a graceful departure and an unreachable peer alike
/// cannot tell a clean shutdown from a dead link. zenoh-pico keeps them apart
/// the same way, by call site (`multicast/rx.c:513-536` vs
/// `multicast/lease.c:110-133`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MulticastPeerLostReason {
    /// The peer multicast a Close. Its own announcement, not an inference.
    Closed,
    /// The peer's lease elapsed with no inbound message. An inference from
    /// silence: the peer may be gone, partitioned, or merely wedged.
    LeaseExpired,
    /// R2379 — an admitted peer re-announced with capabilities this node
    /// cannot speak, so it was dropped rather than held to its lease.
    ///
    /// A THIRD cause, not a third name for one of the two above, which is why
    /// it is a variant rather than a reuse. The peer neither announced a
    /// departure (it is still on the group, beaconing) nor went silent (its
    /// JOIN arrived and was read) — it changed the terms mid-session. An
    /// application told `Closed` would report a clean shutdown that never
    /// happened; one told `LeaseExpired` would report a dead link that is
    /// carrying traffic. Both are the exact conflation this enum's own doc
    /// calls load-bearing.
    ///
    /// Given where the group's `known-peer-mismatch` is `forget-peer` and its
    /// rule reads the member's JOIN as one it can no longer read the member by:
    /// zenoh-pico's when `_seq_num_res` / `_req_id_res` / `_batch_size`
    /// differ from its own constants (`src/transport/multicast/rx.c`), zenoh's
    /// when the role, lease or offer of conduits differ from the admission's
    /// (see `GroupJoinRule`).
    CapabilitiesChanged,
    /// Another node's JOIN came from the member's address, which is one node's
    /// at a time: the member has gone without a word, and what took its place
    /// is admitted as a member of its own.
    Replaced,
}

/// R311y784 — one peer's departure from the multicast group: who left and
/// which of the two ways.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MulticastPeerLost {
    /// The departing peer's zid, learned from the JOIN that admitted it.
    pub peer: SessionZid,
    /// Announced departure vs inferred silence.
    pub reason: MulticastPeerLostReason,
    /// The tag the peer's records reached the observer under
    /// (`crate::driver_loop::InPlaceRecord::sender`), by which the observer finds what the peer
    /// declared among the rows of its group's session: 0 where the group's members are not kept
    /// apart.
    pub sender: u64,
    /// The row of the group's member table the address it left stood in, of which a node may have more
    /// than one: what the holder keeps beside that address is found by it.
    pub row: u16,
    /// The number the peer's node had among those that stand
    /// (`crate::multicast_dispatch::MulticastDispatcher::node_tag`), which it has no more: what it owed is
    /// kept by it, and the next node met may have it. 0 where the node stands at another address still.
    pub node: u16,
}

#[cfg(test)]
mod tests {
    use super::*;

    /// R311y787 — the departure surface is usable with no allocator at all.
    /// The build-side half of this claim is run-ci Layer G.12 (the no-alloc
    /// MCU cross-compile that E0432'd for two rounds); this is the value-side
    /// half, and it is deliberately in THIS module rather than `driver_loop`
    /// so it is compiled by the same feature set the MCU profile selects.
    #[test]
    fn departure_round_trips_without_alloc() {
        let lost = MulticastPeerLost {
            peer: SessionZid::from_array([0xAA, 0xBB, 0xCC]),
            reason: MulticastPeerLostReason::Closed,
            sender: 0,
            row: 0,
            node: 0,
        };
        assert_eq!(lost.peer.as_slice(), &[0xAA, 0xBB, 0xCC]);
        assert_eq!(lost.reason, MulticastPeerLostReason::Closed);
        // `Copy` by contract — one observer callback fans the same event to
        // several consumers without reconstructing it.
        let fanned = lost;
        assert_eq!(fanned, lost);
    }
}
