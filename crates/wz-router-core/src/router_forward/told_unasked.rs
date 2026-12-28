// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What a peer that routes, or a client that keeps a south, tells its faces under
//! `interest-answer = off`: it answers no Interest, and tells
//! each face what the node holds once, ended by the `DeclareFinal` of the initial interest, and
//! each later declaration as it comes, as zenoh-pico's session does.
//!
//! A peer north of the node is told so whatever the policy says
//! ([`OnTables::replay_declarations_to_new_face`]). A client, and a peer of a region south of the
//! node, is otherwise told what it asks for: here it is held as one that asked for everything as it
//! came up, so what it is told, when it is told the end of it, and what a gateway is asked for it
//! are those of an interest in every key.

use super::answer_once::{AskedNow, InterestAsk};
use super::*;
use crate::future_interest::FutureInterestStore;

impl<T, F, L, C> OnTables<'_, T, F, L, C>
where
    T: std::ops::Deref<Target = Tables<F, L>>,
    F: FaceIo,
    L: RouterEngine,
    C: TablesHold<Tables<F, L>>,
{
    /// Whether the node answers the Interests its faces send: a router does whatever the policy
    /// says, as what is attached to one asks it (zenoh-pico, whose value `off` is, has none).
    pub(super) fn answers_interests(&self) -> bool {
        self.tables.node_mode == WhatAmI::Router || self.policy.interest_answer()
    }

    /// The interest a declaration told as the current half of the interest `id` names: none where
    /// the node answers none, whose declarations answer nothing.
    pub(super) fn in_answer_to(&self, id: u64) -> Option<u64> {
        self.answers_interests().then_some(id)
    }

    /// Tell `face` everything the node holds, and hold it as one told all that is declared later,
    /// where the node answers no Interest and the face is one told what it asks for. What a face
    /// taken over from the node's session was told by it is not told again.
    pub(super) fn tell_unasked(&mut self, face: FaceId)
    where
        T: std::ops::DerefMut,
    {
        if self.answers_interests() {
            return;
        }
        let origin = if self.is_client_face(face) {
            InterestOrigin::Client
        } else if self.asks_for_declarations(face) {
            InterestOrigin::PeerHat
        } else {
            return;
        };
        self.tables
            .future_subs_mut()
            .0
            .ask_for_everything(face, origin);
        self.tables
            .future_qabls_mut()
            .0
            .ask_for_everything(face, origin);
        #[cfg(feature = "routing-token-tables")]
        self.tables
            .future_tokens_mut()
            .0
            .ask_for_everything(face, origin);
        let everything = AskedNow {
            interest_id: INITIAL_INTEREST_ID,
            ask: InterestAsk {
                subscribers: true,
                queryables: true,
                tokens: true,
                aggregate: false,
                target: None,
            },
            future: true,
        };
        self.answer_now(face, &everything);
    }

    /// Of the keys `held` a face is about to be told, those `store` says it was told already, with
    /// the value each has, left out where the node answers no Interest: nothing asked for them
    /// again.
    pub(super) fn leave_told_out<V: Copy + PartialEq>(
        &self,
        store: &FutureInterestStore<V>,
        face: FaceId,
        held: &mut HashMap<String, V>,
    ) {
        if !self.answers_interests() {
            held.retain(|key, value| !store.told_as(&self.tables.keys, face, key, *value));
        }
    }
}
