// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The set of links a door hands the body it shares with its upstream twin: what the `links`
//! bundle of a door's options stated (rule N1 of `docs/design/zext-conventions.md`) and the
//! session's policy admitted, or the code its refusal answers, which the shared body answers once
//! it has consumed what the call moved in. Every upstream door hands [`DoorLinks::NONE`]. A build
//! without `switch-doors` keeps no byte of it, and every body reads no set. A publish's retry, the
//! `retry` bundle, is handed the same way ([`DoorRetry`]); a build without `publish-retry` keeps no
//! byte of the retry.

use wz_session_core::admission_retry::AdmissionRetry;
use wz_session_core::link_restriction::{EntityLinks, LinkRestriction};

use crate::result::ZResult;

/// The set of links a door stated, with the rule it is read by where the door states one
/// (`entity-link-rules`), admitted, or the code of its refusal.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct DoorLinks {
    #[cfg(feature = "switch-doors")]
    stated: Result<EntityLinks, ZResult>,
}

impl DoorLinks {
    /// No set: what every upstream door hands, which every link admits.
    pub(crate) const NONE: Self = Self {
        #[cfg(feature = "switch-doors")]
        stated: Ok(EntityLinks::ANY),
    };

    /// What a door's `links` admitted (`crate::link_sets::links_on`), or the code it was refused
    /// with.
    #[cfg(feature = "switch-doors")]
    pub(crate) const fn of(stated: Result<LinkRestriction, ZResult>) -> Self {
        Self {
            stated: match stated {
                Ok(set) => Ok(EntityLinks::of(set)),
                Err(code) => Err(code),
            },
        }
    }

    /// What a declaring door's `links` and `link_rule` admitted together
    /// (`crate::link_sets::stated_on`), or the code either was refused with.
    #[cfg(feature = "entity-link-rules")]
    pub(crate) const fn ruled(stated: Result<EntityLinks, ZResult>) -> Self {
        Self { stated }
    }

    /// The set the call is made on, or the code the door answers, before anything is declared or
    /// sent: every link in a build without `switch-doors`, whose doors state none.
    pub(crate) const fn admitted(self) -> Result<LinkRestriction, ZResult> {
        match self.admitted_links() {
            Ok(links) => Ok(links.set()),
            Err(code) => Err(code),
        }
    }

    /// [`Self::admitted`] with the rule the set is read by, which an entity's declaration hands the
    /// engine: none from every door but those whose options state one.
    pub(crate) const fn admitted_links(self) -> Result<EntityLinks, ZResult> {
        #[cfg(feature = "switch-doors")]
        {
            self.stated
        }
        #[cfg(not(feature = "switch-doors"))]
        {
            let _ = self;
            Ok(EntityLinks::ANY)
        }
    }
}

/// The retry a write door's `retry` stated and the session's policy admitted
/// (`crate::publish_retry`), or the code of its refusal, handed to the body the door shares with
/// its upstream twin as [`DoorLinks`] is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct DoorRetry {
    #[cfg(feature = "publish-retry")]
    stated: Result<Option<AdmissionRetry>, ZResult>,
}

impl DoorRetry {
    /// No retry: what every upstream door hands.
    pub(crate) const NONE: Self = Self {
        #[cfg(feature = "publish-retry")]
        stated: Ok(None),
    };

    /// What a door's `retry` admitted, or the code it was refused with.
    #[cfg(feature = "publish-retry")]
    pub(crate) const fn of(stated: Result<Option<AdmissionRetry>, ZResult>) -> Self {
        Self { stated }
    }

    /// The retry the publish is made with, or the code the door answers, before anything is
    /// sent: none in a build without `publish-retry`, whose doors state none.
    pub(crate) const fn admitted(self) -> Result<Option<AdmissionRetry>, ZResult> {
        #[cfg(feature = "publish-retry")]
        {
            self.stated
        }
        #[cfg(not(feature = "publish-retry"))]
        {
            let _ = self;
            Ok(None)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// An upstream door states no retry. Turned red by a `NONE` that holds a retry or a refusal.
    #[test]
    fn an_upstream_door_states_no_retry() {
        assert_eq!(DoorRetry::NONE.admitted(), Ok(None));
    }

    /// A door's admitted retry and its refusal are handed on as they were made. Turned red by an
    /// `of` that drops either.
    #[cfg(feature = "publish-retry")]
    #[test]
    fn a_doors_retry_and_its_refusal_are_handed_on() {
        let retry = AdmissionRetry::new(2, 5).expect("a retry with both numbers set");
        assert_eq!(DoorRetry::of(Ok(Some(retry))).admitted(), Ok(Some(retry)));
        assert_eq!(
            DoorRetry::of(Err(crate::result::ZEXT_ERR_POLICY_OFF)).admitted(),
            Err(crate::result::ZEXT_ERR_POLICY_OFF)
        );
    }

    /// An upstream door states no set, which every link admits. Turned red by a `NONE` that holds
    /// a set or a refusal.
    #[test]
    fn an_upstream_door_states_no_set() {
        assert_eq!(DoorLinks::NONE.admitted(), Ok(LinkRestriction::Any));
    }

    /// A door's set and its rule are handed on together, and a refusal of either as its code.
    /// Turned red by a `ruled` that drops the rule, or an `admitted` that reads a rule into the
    /// set.
    #[cfg(feature = "entity-link-rules")]
    #[test]
    fn a_doors_rule_is_handed_on_with_its_set() {
        use wz_session_core::link_restriction::LinkRule;
        let one = LinkRestriction::only([1]).expect("one slot");
        let rule = LinkRule::of_bits(LinkRule::PATH_AND_PEERS, false).expect("a rule");
        let ruled = DoorLinks::ruled(Ok(EntityLinks::ruled(one, rule)));
        assert_eq!(ruled.admitted(), Ok(one));
        assert_eq!(
            ruled.admitted_links().map(EntityLinks::rule),
            Ok(rule),
            "the rule goes with the set"
        );
        assert_eq!(
            DoorLinks::of(Ok(one)).admitted_links(),
            Ok(EntityLinks::of(one)),
            "a door that states no rule hands none"
        );
        assert_eq!(
            DoorLinks::ruled(Err(crate::result::Z_EINVAL)).admitted(),
            Err(crate::result::Z_EINVAL)
        );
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
