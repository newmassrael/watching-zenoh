// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The transport's part of a session is the runtime's (`wz_runtime_coop::transport`), over this
//! engine's records of a face and of a group: what each names of them is here. What a link coming
//! up or going does to the session's tables, its replay and its watchers is the session's to carry
//! out ([`Core`]).

use super::*;

/// The transport's part of [`Core`]: the session's links and what their handshakes and
/// receives are handed, over this engine's faces and groups.
pub(super) type TransportState<L, C> = wz_runtime_coop::transport::TransportState<Face<C, L>>;

/// Where the places of the session's table of faces lie: in the read's rows of the faces where
/// the read steps each face itself and its rows are lent at the open (`super::direct::RowPlaces`),
/// reserved at the open where the build takes faces beside its dial role's otherwise, the one
/// place inline where it takes none.
#[cfg(all(any(feature = "listen", feature = "group"), any(wz_round, wz_on_use)))]
type FacePlaceRows<F, D> = wz_runtime_coop::faces::ReservedRows<F, D>;
#[cfg(not(any(feature = "listen", feature = "group")))]
type FacePlaceRows<F, D> = wz_runtime_coop::faces::OneRow<F, D>;

/// A face of this engine names the transport's types: its clock, its network, its link's session
/// and the group a session joins (`group`).
impl<C: ClockSource + 'static, L: CoopLinks + 'static> TransportFaces for Face<C, L> {
    type Clock = C;
    type Lock = SessionLock;
    type Links = L;
    type Session = LinkSession<C, SinkOf<L>>;
    type Wire = FaceLink<C, L>;
    type Face = Self;
    // One table of the faces in every build, its places where the build keeps them: one place
    // inline where the build takes no face beside its dial role's, so its walks over the faces
    // are one face and every place a constant (`crate::arena::TAKES_FACES`).
    #[cfg(not(all(
        any(feature = "listen", feature = "group"),
        not(wz_round),
        not(wz_on_use)
    )))]
    type Places = wz_runtime_coop::faces::FaceRows<FacePlaceRows<Self, L::Dial>>;
    // The record of each face is a column of the read's row of the face: one table of the faces.
    #[cfg(all(
        any(feature = "listen", feature = "group"),
        not(wz_round),
        not(wz_on_use)
    ))]
    type Places = wz_runtime_coop::faces::FaceRows<
        wz_runtime_coop::faces::LentRows<super::direct::RowPlaces<L, C>>,
    >;
    #[cfg(feature = "group")]
    type Group = GroupFace<SinkOf<L>, C>;
    type Peers = RouterPeers;
    type RouterPlace = super::RouterPlace;
    #[cfg(wz_round)]
    type Router = SessionReassembly;
    // The Router lies beside the one link the read steps itself, apart from the session's state
    // (`super::direct`).
    #[cfg(not(wz_round))]
    type Router = ();
    type Policy = crate::StatePolicy;
}
