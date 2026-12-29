// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What a peer that routes, or a client that keeps a south, tells its faces under
//! `interest-answer = off`: it answers no Interest but a liveliness get, and tells
//! each face what the node holds once, ended by the `DeclareFinal` of the initial interest, and
//! each later declaration as it comes, as zenoh-pico's session does.
//!
//! A peer north of the node is told so whatever the policy says
//! ([`OnTables::replay_declarations_to_new_face`]). A client, and a peer of a region south of the
//! node, is otherwise told what it asks for: here it is held as one that asked for everything as it
//! came up, so what it is told, when it is told the end of it, and what a gateway is asked for it
//! are those of an interest in every key.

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

    /// Whether the node reads `interest`, sent by one of its faces. One that answers none reads a
    /// liveliness get all the same: it asks for the tokens alive now and ends with the answer, and
    /// nothing told unasked ends it, while an interest in what is declared asks for what the face
    /// is told already.
    pub(super) fn reads_interest(&self, interest: &InterestOwned) -> bool {
        self.answers_interests()
            || (interest.c()
                && !interest.f()
                && wz_session_core::interest_build::interest_body(&interest.header_c_or_f)
                    .is_some_and(|asked| asked.to() && !asked.su() && !asked.qu()))
    }

    /// Whether what `face` is told answers what it asked: of the node's own session, which asks the
    /// tables itself, always, and of any other face as the node answers the Interests its links bring.
    fn answers(&self, face: FaceId) -> bool {
        face == LOCAL_FACE || self.answers_interests()
    }

    /// The interest a declaration told `face` as the current half of the interest `id` names: none
    /// where the node answers the face none ([`Self::answers`]), whose declarations answer nothing.
    pub(super) fn in_answer_to(&self, face: FaceId, id: u64) -> Option<u64> {
        self.answers(face).then_some(id)
    }

    /// Tell `face` everything the node holds, and hold it as one told all that is declared later,
    /// where the node answers no Interest and the face is one told what it asks for. What a face
    /// taken over from the node's session was told by it is not told again, nor its end where it was
    /// `ended`.
    pub(super) fn tell_unasked(&mut self, face: FaceId, ended: bool)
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
            ask: FaceAsk {
                kinds: InterestKinds::SUBSCRIBERS
                    | InterestKinds::QUERYABLES
                    | InterestKinds::TOKENS,
                aggregate: false,
                target: None,
            },
            future: true,
        };
        if self.tell_asked(face, &everything) && !ended {
            self.end_answer(face, INITIAL_INTEREST_ID);
        }
    }

    /// Of the keys `held` a face is about to be told, and to be told the end of where `future`,
    /// those `store` says it was told already, with the value each has, left out where the node
    /// answers the face no Interest ([`Self::answers`]): nothing asked for them again.
    pub(super) fn leave_told_out<V: Copy + PartialEq>(
        &self,
        store: &FutureInterestStore<V>,
        face: FaceId,
        future: bool,
        held: &mut HashMap<String, V>,
    ) {
        if future && !self.answers(face) {
            held.retain(|key, value| !store.told_as(&self.tables.keys, face, key, *value));
        }
    }
}
