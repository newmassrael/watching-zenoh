// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The set of links a door hands the body it shares with its upstream twin: what a `*_on_links`
//! door of `switch-doors` stated and the session's policy admitted, or the code its refusal
//! answers, which the shared body answers once it has consumed what the call moved in. Every
//! upstream door hands [`DoorLinks::NONE`]. A build without `switch-doors` keeps no byte of it,
//! and every body reads no set.

use wz_session_core::link_restriction::LinkRestriction;

use crate::result::ZResult;

/// The set of links a door stated, admitted, or the code of its refusal.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct DoorLinks {
    #[cfg(feature = "switch-doors")]
    stated: Result<LinkRestriction, ZResult>,
}

impl DoorLinks {
    /// No set: what every upstream door hands, which every link admits.
    pub(crate) const NONE: Self = Self {
        #[cfg(feature = "switch-doors")]
        stated: Ok(LinkRestriction::Any),
    };

    /// What a `*_on_links` door admitted (`crate::link_sets`), or the code it was refused with.
    #[cfg(feature = "switch-doors")]
    pub(crate) const fn of(stated: Result<LinkRestriction, ZResult>) -> Self {
        Self { stated }
    }

    /// The set the call is made on, or the code the door answers, before anything is declared or
    /// sent: every link in a build without `switch-doors`, whose doors state none.
    pub(crate) const fn admitted(self) -> Result<LinkRestriction, ZResult> {
        #[cfg(feature = "switch-doors")]
        {
            self.stated
        }
        #[cfg(not(feature = "switch-doors"))]
        {
            let _ = self;
            Ok(LinkRestriction::Any)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// An upstream door states no set, which every link admits. Turned red by a `NONE` that holds
    /// a set or a refusal.
    #[test]
    fn an_upstream_door_states_no_set() {
        assert_eq!(DoorLinks::NONE.admitted(), Ok(LinkRestriction::Any));
    }

    /// A door's admitted set and its refusal are handed on as they were made. Turned red by an
    /// `of` that drops either.
    #[cfg(feature = "switch-doors")]
    #[test]
    fn a_doors_set_and_its_refusal_are_handed_on() {
        let one = LinkRestriction::only([32]).expect("one slot");
        assert_eq!(DoorLinks::of(Ok(one)).admitted(), Ok(one));
        assert_eq!(
            DoorLinks::of(Err(crate::result::ZEXT_ERR_POLICY_OFF)).admitted(),
            Err(crate::result::ZEXT_ERR_POLICY_OFF)
        );
    }
}
