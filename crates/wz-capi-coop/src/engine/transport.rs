// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The transport's part of a session is the runtime's (`wz_runtime_coop::transport`), over this
//! engine's records of a face and of a group: what each names of them is here. What a link coming
//! up or going does to the session's tables, its replay and its watchers is the session's to carry
//! out (the engine's state, `EngineState`).

use super::*;
use wz_capi_port::EngineCallbacks;

/// The transport's part of the engine's state (`EngineHalf::transport`): the session's links and what their handshakes and
/// receives are handed, over this engine's faces and groups.
pub(super) type TransportState<L, C, Abi> =
    wz_runtime_coop::transport::TransportState<Face<C, L, Abi>>;

/// A face of this engine names the transport's types: its clock, its network, its link's session
/// and the group a session joins (`group`).
impl<C: ClockSource + 'static, L: CoopLinks + 'static, Abi: EngineCallbacks> TransportFaces
    for Face<C, L, Abi>
{
    type Clock = C;
    type Lock = SessionLock;
    type Links = L;
    type Session = LinkSession<C, SinkOf<L>>;
    type Face = Self;
    // The session's one table of its faces, each place holding the face's record beside its
    // row: the table the session's state owns (`SessionParts::Faces`).
    type Places = registry::FaceTable<FaceRec<C, L, Abi>>;
    #[cfg(feature = "group")]
    type Group = group::GroupFace<SinkOf<L>, C, GroupOf<L>, Abi>;
    type Peers = RouterPeers;
    type LinkStage = super::LinkStage;
    // The Router lies beside the one link the read steps itself, apart from the session's state
    // (`super::direct`).
    type Router = ();
    type Policy = crate::StatePolicy;
}

impl<L: CoopLinks + 'static, C: ClockSource + Clone + 'static, Abi: EngineCallbacks>
    CoopEngine<L, C, Abi>
{
    /// The bytes of one place of the session's table of faces: the face's row, its told column and
    /// this engine's record of the face beside them, as the open lays the places out in the
    /// arena (`crate::arena::ArenaPlan::lay_face_rows`), each before its set's span.
    #[cfg(wz_face_spans)]
    pub(crate) const FACE_ROW_BYTES: usize =
        core::mem::size_of::<registry::FacePlace<FaceRec<C, L, Abi>>>();

    /// The bytes of the head of the session's image: its count, its state (the region, which
    /// holds this engine's record of each face beside the face's row, or the session's own state
    /// where the tables take their memory on use) and the place the engine lies in. Where the build
    /// fixes the session's shape, the rows of its application's half follow it, ahead of the arena
    /// (`crate::image::take_with_arena`). Read by the host's tests alone (`crate::tests`), which
    /// are built with `std`.
    #[cfg(all(test, feature = "std"))]
    pub(crate) const IMAGE_BYTES: usize =
        core::mem::size_of::<crate::image::ImageHead<StateLayout<FaceRec<C, L, Abi>, Abi>, Self>>();
}
