// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The delivery of a peer's reply to the get it answers, in a session whose read steps its one
//! link itself (`direct`).
//!
//! The Response is read into its reply under the session's lock, where its frame lies (or into its
//! owned projection, for one the lent form does not represent); the face's key gate admits it, the
//! get its id names is read off the id in one look, and the tables admit it to that get's row (its
//! standing, its gate, its consolidation), beginning a call of the get's callback for a reply they
//! let through. The lock is let go of, the call is made, and ended with no lock held. A request id
//! names one get's row, so a reply reaches one get at most.
//!
//! The reply's key is the frame's, a text of the face's peer, or this walk's own room's. The peer
//! is written only by the dispatch of the face's records, which the read makes one at a time and
//! which waits for this delivery; a read from a callback reads nothing; and the frame is the
//! pump's, which the read holds through the delivery (`pinned`).

use super::*;
use wz_capi_port::EngineCallbacks;

#[cfg(feature = "liveliness-get")]
use wz_session_core::declare::liveliness_get::token_reply;

impl<L: CoopLinks + 'static, C: ClockSource + Clone + 'static, Abi: EngineCallbacks>
    Session<L, C, Abi>
{
    /// Hand `reply`, read under `held` for face `face`, to the get it answers: admitted to the
    /// get's row under the lock, and handed to its callback by the call that admission began once
    /// the lock is let go of.
    pub(super) fn hand_reply(
        &self,
        mut held: LiveCore<'_, L, C, Abi>,
        face: HeldFace,
        #[cfg(wz_group_senders)] sender: Option<
            wz_session_core::multicast_peer_lost::MulticastPeerId,
        >,
        reply: &ReplyRef<'_>,
    ) {
        // Named before the admission, which may hold the reply for its get's consolidation and
        // hand it out at the get's end, with what it held.
        #[cfg(feature = "link-peer")]
        let linked = ReplyRef {
            link_peer: link_peer_of(&held.0.faces, face),
            ..*reply
        };
        #[cfg(feature = "link-peer")]
        let reply = &linked;
        // Completed before the admission, which holds a reply it holds back with the stack it
        // was admitted with.
        #[cfg(feature = "pubsub-ts-stack")]
        let arrived = held.0.hand().arrived_stack(reply);
        #[cfg(feature = "pubsub-ts-stack")]
        let completed = ReplyRef {
            ts_stack: arrived.as_ref().or(reply.ts_stack),
            ..*reply
        };
        #[cfg(feature = "pubsub-ts-stack")]
        let reply = &completed;
        let call = held.0.hand().admit_reply(
            face,
            #[cfg(wz_group_senders)]
            sender,
            reply,
        );
        self.hand_admitted(held, call, reply);
    }

    /// Let `held` go, then hand `reply` to the get its admission under `held` began `call` on:
    /// the one hand-off of a peer's reply and of a token that answers a liveliness get, a reply
    /// reaching one get's row at most. Nothing for a reply its get held back or dropped.
    // Out of line: both kinds of reply a get is handed reach it through this one body.
    #[inline(never)]
    fn hand_admitted(
        &self,
        held: LiveCore<'_, L, C, Abi>,
        call: Option<GetCall<Abi::Reply>>,
        reply: &ReplyRef<'_>,
    ) {
        drop(held);
        if let Some(call) = call {
            // A read a callback makes reads nothing, so no record is handed out inside the call.
            self.make_get_call(call, reply);
            #[cfg(test)]
            self.takes.pinned_replies.fetch_add(1, Ordering::Relaxed);
        }
    }

    /// Hand the alive token at `keyexpr`, claimed under `held` for the pending liveliness get
    /// `interest_id` of face `face`, to that get, as a peer's reply is handed
    /// (`Self::hand_reply`): admitted to the snapshot's row under the lock, and handed to its
    /// callback by the call that admission began once the lock is let go of.
    #[cfg(feature = "liveliness-get")]
    pub(super) fn hand_token(
        &self,
        mut held: LiveCore<'_, L, C, Abi>,
        face: HeldFace,
        interest_id: u64,
        keyexpr: &str,
    ) {
        let reply = token_reply(interest_id, keyexpr);
        #[cfg(feature = "link-peer")]
        let reply = ReplyRef {
            link_peer: link_peer_of(&held.0.faces, face),
            ..reply
        };
        let call = held.0.hand().admit_token(face, interest_id, &reply);
        self.hand_admitted(held, call, &reply);
    }
}
