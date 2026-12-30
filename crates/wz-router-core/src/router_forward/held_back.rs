// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The faces a publication of the node's own session is held back from (`link-history-gate`): its
//! publisher sends nothing on a link until the link's peer has read the publisher's history. The
//! engine keeps the gates and answers for each face; a route asks it of a face as it picks the face,
//! so a face held back is no destination of the route: nothing is sent it now, and nothing is owed
//! it later. A multicast group is held back from nothing.

use super::*;

/// What a route asks of each face it picks, for a publication of the node's own session.
#[derive(Clone, Copy)]
pub(super) struct HeldBack<'a> {
    /// Whether the publication goes to the face; `None` for one no gate holds.
    #[cfg(feature = "link-history-gate")]
    goes: Option<&'a dyn Fn(FaceId) -> bool>,
    #[cfg(not(feature = "link-history-gate"))]
    goes: core::marker::PhantomData<&'a ()>,
}

impl<'a> HeldBack<'a> {
    /// A message no gate holds: one the node relays, and a publication of a publisher with none.
    pub(super) const fn from_none() -> Self {
        Self {
            #[cfg(feature = "link-history-gate")]
            goes: None,
            #[cfg(not(feature = "link-history-gate"))]
            goes: core::marker::PhantomData,
        }
    }

    /// The faces a publication sent as `own` says goes to.
    pub(super) fn of<F: FaceIo>(own: &OwnSends<'a, F>) -> Self {
        #[cfg(not(feature = "link-history-gate"))]
        let _ = own;
        Self {
            #[cfg(feature = "link-history-gate")]
            goes: own.goes,
            #[cfg(not(feature = "link-history-gate"))]
            goes: core::marker::PhantomData,
        }
    }

    /// Whether the message goes to the face `id`.
    #[inline(always)]
    pub(super) fn admits(self, id: FaceId) -> bool {
        #[cfg(feature = "link-history-gate")]
        {
            self.goes.is_none_or(|goes| goes(id))
        }
        #[cfg(not(feature = "link-history-gate"))]
        {
            let _ = id;
            true
        }
    }
}
