// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What the router holds for a group that another send has: the egress of a multicast group, as
//! `router_forward`'s egress holds what a face's link has no room for.
//!
//! The thread that routes to a group waits for no other sender of it: it may be the one that reads
//! the node's links and its other groups, and a group's socket loses what comes in while that waits.
//! What it hands a group meanwhile lies here, oldest first, until the engine's next holder of the
//! group sends it. A group holds what one destination of the router does ([`EgressBudget`]), counted
//! as a face's is, in the bytes a held message occupies. It has no one source to gate, so what comes
//! past that is dropped, and counted.

use std::collections::VecDeque;

use wz_host_sync::atomic::{AtomicBool, Ordering};
use wz_host_sync::Mutex;
use wz_session_core::owned_send::{with_send, OwnedSend};
use wz_session_core::policy::DeclareQosExt;
use wz_session_core::tx_buf::encoded_len;

use crate::router_forward::EgressBudget;

/// What the router holds for one group; see the module.
pub struct GroupHeld {
    /// Whether anything is held: read by each send on the group ahead of its own.
    any: AtomicBool,
    held: Mutex<HeldSends>,
}

/// What [`GroupHeld::take`] hands the holder of the group that sends it.
#[derive(Default)]
pub struct HeldSends {
    /// The sends, oldest first.
    pub sends: VecDeque<OwnedSend>,
    bytes: usize,
    /// How many were dropped since the last were taken.
    pub dropped: usize,
}

impl Default for GroupHeld {
    fn default() -> Self {
        Self::new()
    }
}

impl GroupHeld {
    /// Nothing held.
    pub fn new() -> Self {
        Self {
            any: AtomicBool::new(false),
            held: Mutex::new(HeldSends::default()),
        }
    }

    /// Whether anything is held.
    #[inline(always)]
    pub fn any(&self) -> bool {
        self.any.load(Ordering::Acquire)
    }

    /// Hold `send` behind what is held: whether it is. One larger than the whole budget is held where
    /// nothing else is, as it could never be sent otherwise.
    pub fn hold(&self, send: OwnedSend) -> bool {
        let cost = Self::cost_of(&send);
        let mut held = self.held.lock();
        let bytes = held.bytes.saturating_add(cost);
        if !held.sends.is_empty() && bytes > EgressBudget::DEFAULT_PER_DESTINATION_BYTES {
            held.dropped = held.dropped.saturating_add(1);
            return false;
        }
        held.bytes = bytes;
        held.sends.push_back(send);
        self.any.store(true, Ordering::Release);
        true
    }

    /// Take all of it.
    pub fn take(&self) -> HeldSends {
        let mut held = self.held.lock();
        self.any.store(false, Ordering::Release);
        core::mem::take(&mut *held)
    }

    /// The bytes `send` is held in: the entry and the message it carries.
    fn cost_of(send: &OwnedSend) -> usize {
        let message = with_send(send, DeclareQosExt::Stamped, |message| {
            encoded_len(message.body)
        });
        core::mem::size_of::<OwnedSend>().saturating_add(message.unwrap_or(0))
    }
}

#[cfg(test)]
mod tests {
    use wz_session_core::push_build::build_push_literal;
    use wz_session_core::qos::Priority;

    use super::*;

    fn put(value: &[u8]) -> OwnedSend {
        let push =
            build_push_literal("held/group", value).expect("a put of a value the codec takes");
        OwnedSend::publication(push, true, Priority::DEFAULT)
    }

    /// What is held is handed whole, in the order it came, and none of it twice. Told apart by their
    /// lengths. Turned red by a take that leaves some (`GroupHeld::take`).
    #[test]
    fn what_is_held_is_taken_once_and_in_order() {
        let held = GroupHeld::new();
        assert!(!held.any(), "CONTROL: nothing was routed");
        let puts = || [&b"1"[..], b"222", b"22"].map(put);
        for send in puts() {
            assert!(held.hold(send));
        }
        assert!(held.any());
        let taken = held.take();
        let costs = taken.sends.iter().map(GroupHeld::cost_of);
        assert!(costs.eq(puts().iter().map(GroupHeld::cost_of)));
        assert_eq!(taken.dropped, 0);
        assert!(!held.any());
        assert!(held.take().sends.is_empty());
    }

    /// A put larger than the whole budget is held where nothing is, and one behind it is dropped and
    /// counted, until what is held is taken. Turned red by a queue with no bound, by one that takes
    /// nothing past it, and by a drop no one is told of (`GroupHeld::hold`).
    #[test]
    fn what_comes_past_the_budget_is_dropped_and_counted() {
        let held = GroupHeld::new();
        let whole = vec![0_u8; EgressBudget::DEFAULT_PER_DESTINATION_BYTES];
        assert!(held.hold(put(&whole)));
        assert!(!held.hold(put(b"behind")));
        let taken = held.take();
        assert_eq!((taken.sends.len(), taken.dropped), (1, 1));
        assert!(held.hold(put(b"behind")));
        assert_eq!(held.take().dropped, 0, "counted once");
    }
}
