// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What a face is at run time, apart from what the tables say about it.
//!
//! [`FaceRuntime`] is the state of a face that is not a version of the tables: the session behind
//! it, the messages held for its link, its marks, the numbers of the declarations sent to it, and
//! what is fixed from when it registers. The data path writes it under the read guard, each member
//! under a lock of the face's own, and a face has one of each whichever version of the tables
//! routed a message to it, so it lies in a seat every version shares
//! ([`face_seats`](super::face_seats); `docs/router-table-snapshots.md`, section 3 (b)).

use super::declaration_ids::DeclarationIds;
use super::egress::Queues;
#[cfg(feature = "shared-key-ids")]
use super::face_key_form::FaceKeyForm;
use super::face_table::FaceRowRef;
use super::handing_over::HandingOver;
use super::held_route::AliasRoutes;
use super::replay_turns::Replay;
use super::Zid;
use crate::face::FaceId;
use crate::face_io::FaceIo;
use crate::face_marks::FaceMark;
use crate::router_engine::RouterEngine;
use crate::rows::Place;
use wz_session_core::extbound::Region;

/// What one face is while it is up: what a send to it reads, and what the data path writes of it.
pub(super) struct FaceRuntime<F: FaceIo, L: RouterEngine> {
    /// The number the engine gave the face.
    pub(super) id: FaceId,
    /// Where the face's row lies in every version of the tables that holds it.
    row: Place,
    /// The region the face was placed in as it registered, whose hat owns it. A later flood or
    /// purge then reaches the net the face joined, whatever its handshake would say now.
    pub(super) tier: Region,
    /// The routing zid of the face's peer, of a client as of a node of a mesh, and `None` only
    /// where the handshake carried none. Read of the session once, as the face registers: the
    /// fan-outs hand it to their builders, and the session's own answer is behind its mutex.
    pub(super) peer_zid: Option<Zid>,
    /// The session behind the face: every message routed to it is sent through this.
    pub(super) actions: F,
    /// The messages this face, as a DESTINATION, has not taken yet: held in order until its link
    /// has room, so that a face that stopped reading costs the faces that do not feed it
    /// nothing (see [`egress`](super::egress)).
    pub(super) held: Queues<L>,
    /// What outlives a guard of the tables, and may outlive the face: its gate's wake, the chains
    /// being sent to it and the room its link told of.
    pub(super) marks: FaceMark<L::Wake>,
    /// The ids this node gave the declarations it sent to the face, when the face keeps them by
    /// id ([`declaration_ids`](super::declaration_ids)).
    pub(super) declaration_ids: L::Lock<DeclarationIds>,
    /// The client legs of the routes of this face's Puts that named one of its aliases with no
    /// suffix, by the alias.
    pub(super) alias_routes: AliasRoutes<L>,
    /// Where the face stands in a handing over to a new gateway
    /// ([`handing_over`](super::handing_over)).
    pub(super) handing_over: L::Lock<HandingOver>,
    /// The declarations the face is told in turns, while some wait
    /// ([`replay_turns`](super::replay_turns)).
    pub(super) replay: L::Lock<Option<Box<Replay>>>,
    /// The key ids the face's link holds, which of the peer's are read in them, and how a key sent to
    /// the face is named, read from the link and the peer's role as the face registers.
    #[cfg(feature = "shared-key-ids")]
    pub(super) key_form: FaceKeyForm,
    /// How the peer's ids of the build's key table are read, as the face's link's handshake left
    /// it, read once as the face registers (`FaceIo::key_table_reading`). Which are read in the
    /// dictionary is the key form's to say (`FaceKeyForm::read`).
    pub(super) key_table: wz_session_core::driver_loop::KeyTableReading,
}

impl<F: FaceIo, L: RouterEngine> FaceRuntime<F, L> {
    /// The face of `place`, which has just registered in `tier`, in the seat whose marks are
    /// `marks`: nothing held, no gate, no declaration numbered yet, no chain being sent.
    pub(super) fn new(
        place: FaceRowRef,
        tier: Region,
        actions: F,
        marks: FaceMark<L::Wake>,
    ) -> Self {
        let key_table = actions.key_table_reading();
        #[cfg(feature = "shared-key-ids")]
        let key_form = FaceKeyForm::of(
            actions.link_keys(),
            actions.peer_whatami_wire() == Some(wz_session_core::WhatAmI::Router.to_wire()),
        );
        Self {
            id: place.id,
            row: place.row,
            tier,
            peer_zid: super::peer_zid_routing(&actions),
            actions,
            held: Queues::default(),
            marks,
            declaration_ids: L::mutex(DeclarationIds::default()),
            alias_routes: AliasRoutes::default(),
            handing_over: L::mutex(HandingOver::default()),
            replay: L::mutex(None),
            #[cfg(feature = "shared-key-ids")]
            key_form,
            key_table,
        }
    }

    /// How an id the face's peer sent that no declaration names is read: in the build's key table as the
    /// link said when the face registered, and in the dictionary as it says now.
    pub(super) fn key_table_reading(&self) -> wz_session_core::driver_loop::KeyTableReading {
        #[cfg(feature = "shared-key-ids")]
        {
            self.key_table.with_dictionary(self.key_form.read())
        }
        #[cfg(not(feature = "shared-key-ids"))]
        {
            self.key_table
        }
    }

    /// Tell the face's link that the peer declared `key` under `id`, and read its ids from there on as
    /// the link answers.
    #[cfg(feature = "shared-key-ids")]
    pub(super) fn hear_key_declared(&self, id: wz_session_core::wire_id::ExprId, key: &str) {
        if let Some(reading) = self.actions.hear_key_declared(id, key) {
            self.key_form.take_against(reading);
        }
    }

    /// Tell the face's link that the peer named a key by `id`, which it was not heard to declare, on
    /// its `reliable` channel or not, and read its ids from there on as the link answers.
    #[cfg(feature = "shared-key-ids")]
    pub(super) fn hear_number(&self, id: wz_session_core::wire_id::ExprId, reliable: bool) {
        if let Some(reading) = self.actions.hear_number(id, reliable) {
            self.key_form.take(reading);
        }
    }

    /// The face's id and where its row lies, for whoever is to find it in the tables again.
    pub(super) fn place(&self) -> FaceRowRef {
        FaceRowRef {
            id: self.id,
            row: self.row,
        }
    }

    /// `msg` with its key named as this face is sent keys (`shared-key-ids`): by the dictionary
    /// where the face's link names keys by it, whole otherwise.
    #[cfg(feature = "shared-key-ids")]
    pub(super) fn name_keys(&self, msg: &mut wz_session_core::network_message::NetworkMessage) {
        self.key_form.name(msg);
    }

    /// A build without the key ids sends every key as the router built it.
    #[cfg(not(feature = "shared-key-ids"))]
    #[inline(always)]
    pub(super) fn name_keys(&self, _msg: &mut wz_session_core::network_message::NetworkMessage) {}
}
