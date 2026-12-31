// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The faces a publication of the node's own session is held back from (`own-put-faces`): one its
//! publisher makes for some links alone, or keeps for a link that is answered, and one whose publisher
//! sends nothing on a link until the link's peer has read the publisher's history. The engine answers
//! for each face and for the node's groups; a route asks it of a face as it picks the face, so a face
//! held back is no destination of the route: nothing is sent it now, and nothing is owed it later.

use super::*;

/// What a route asks of each face it picks, for a publication of the node's own session.
#[derive(Clone, Copy)]
pub(super) struct HeldBack<'a> {
    /// Whether the publication goes there; `None` for one held back from nothing.
    #[cfg(feature = "own-put-faces")]
    goes: Option<&'a dyn Fn(OwnPutTo) -> bool>,
    #[cfg(not(feature = "own-put-faces"))]
    goes: core::marker::PhantomData<&'a ()>,
}

impl<'a> HeldBack<'a> {
    /// A message held back from nothing: one the node relays, and a publication its engine says
    /// nothing of.
    pub(super) const fn from_none() -> Self {
        Self {
            #[cfg(feature = "own-put-faces")]
            goes: None,
            #[cfg(not(feature = "own-put-faces"))]
            goes: core::marker::PhantomData,
        }
    }

    /// The faces a publication sent as `own` says goes to.
    pub(super) fn of<F: FaceIo>(own: &OwnSends<'a, F>) -> Self {
        #[cfg(not(feature = "own-put-faces"))]
        let _ = own;
        Self {
            #[cfg(feature = "own-put-faces")]
            goes: own.goes,
            #[cfg(not(feature = "own-put-faces"))]
            goes: core::marker::PhantomData,
        }
    }

    /// Whether the message goes to the face `id`.
    #[inline(always)]
    pub(super) fn admits(self, id: FaceId) -> bool {
        #[cfg(feature = "own-put-faces")]
        {
            self.goes.is_none_or(|goes| goes(OwnPutTo::Face(id)))
        }
        #[cfg(not(feature = "own-put-faces"))]
        {
            let _ = id;
            true
        }
    }

    /// Whether the message goes to the node's groups.
    #[cfg(feature = "router-multicast-faces")]
    #[inline(always)]
    pub(super) fn admits_groups(self) -> bool {
        #[cfg(feature = "own-put-faces")]
        {
            self.goes.is_none_or(|goes| goes(OwnPutTo::Groups))
        }
        #[cfg(not(feature = "own-put-faces"))]
        {
            true
        }
    }
}
