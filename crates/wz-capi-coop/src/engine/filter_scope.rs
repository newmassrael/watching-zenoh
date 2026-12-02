// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! Which faces and groups a write, or a querier's get, is sent to (policies
//! `entity-link-restriction` and `write-filter-scope`): the one test every send of a put and every
//! walk of a get's legs makes of a face's row and of a group.
//!
//! Under `write-filter-scope = session` and `off` a write of a filtered entity goes to every face
//! and group its set of links reaches, as the filter's one answer for the session lets it. Under
//! `link` ([`FilterMatch`]) it goes to a face only where the face's peer declared what the filter
//! counts on its key, and to a group the filters ask (`GroupDeclarations::Mapped`) only where a
//! member of that group declared it, read off the group's own face, whose peers are its members;
//! a group the filters do not ask, whose members declare nothing to the session, is sent every
//! write, as under `session`, without its sending the write to the faces as well.

#[cfg(feature = "group")]
use wz_capi_port::group::GroupDeclarations;
#[cfg(feature = "group")]
use wz_session_core::link_restriction::FaceLink;
use wz_session_core::link_restriction::RowLinks;
use wz_session_core::policy::WriteFilterScope;
use wz_session_core::session_tables::Plane;

use super::link_sets;
use super::registry::FaceRow;

/// The places of the session's groups a write goes to, where it does not go to every group
/// ([`Reach::groups`]).
#[cfg(feature = "group")]
pub(super) type GroupPlaces = wz_session_core::handed::FaceSlots<{ crate::arena::FACE_SLOT_WORDS }>;

/// What a write filter counts on its key, which a write of its entity, or a get of the querier
/// holding it, is sent by under `write-filter-scope = link`.
#[derive(Clone, Copy, Debug)]
pub(super) struct FilterMatch<'k> {
    plane: Plane,
    keyexpr: &'k str,
}

impl<'k> FilterMatch<'k> {
    /// What a filter on `plane` counts on `keyexpr`, when the session's scope is `link`; `None`
    /// under `session` and `off`, which send to every face and group.
    pub(super) fn under(scope: WriteFilterScope, plane: Plane, keyexpr: &'k str) -> Option<Self> {
        (scope == WriteFilterScope::Link).then_some(Self { plane, keyexpr })
    }

    /// What a filter on `plane` counts on `keyexpr`, whatever the session's scope: a querier's
    /// get the caller asks under `link` (`SessionEngine::get_through_filter`), and the answer of
    /// a filter link by link (`SessionEngine::write_filter_links`).
    #[cfg(any(feature = "query", feature = "link-sets"))]
    pub(super) fn counting(plane: Plane, keyexpr: &'k str) -> Self {
        Self { plane, keyexpr }
    }

    /// Whether the peers of the face whose row is `row` declared what the filter counts on its key:
    /// a subscriber, or a queryable (a complete one where the plane requires it), as the filter's
    /// own answer reads them. A group's face holds what its members declared.
    pub(super) fn declared_on(self, row: &FaceRow) -> bool {
        match self.plane {
            Plane::Subscribers => row.peer.remote_subscribers.has_matching(self.keyexpr),
            #[cfg(any(feature = "query", feature = "queryable"))]
            Plane::Queryables { complete_required } => row
                .peer
                .remote_queryables
                .answers_query(self.keyexpr, complete_required),
            // A build without a querier or a queryable holds no queryable a peer declared.
            #[cfg(not(any(feature = "query", feature = "queryable")))]
            Plane::Queryables { .. } => false,
        }
    }

    /// Whether a write goes to a group told as `declarations` says, whose face's row is `row`:
    /// always to one the filters do not ask, to one they ask when a member declared a match.
    #[cfg(feature = "group")]
    fn group(self, declarations: GroupDeclarations, row: Option<&FaceRow>) -> bool {
        !declarations.asks_for_filters() || row.is_some_and(|row| self.declared_on(row))
    }
}

/// The faces and groups one write or one get goes to: those its entity's set of links reaches,
/// and of them, under `write-filter-scope = link`, those its write filter sends it to.
#[derive(Clone, Copy)]
pub(super) struct Reach<'k> {
    links: RowLinks,
    matching: Option<FilterMatch<'k>>,
}

impl<'k> Reach<'k> {
    /// Every face and every group: a write that states no set and no filter decides per link.
    pub(super) const fn every() -> Self {
        Self {
            links: RowLinks::ANY,
            matching: None,
        }
    }

    /// The faces and groups `links` reaches, narrowed by `matching` where it is `Some`.
    pub(super) const fn new(links: RowLinks, matching: Option<FilterMatch<'k>>) -> Self {
        Self { links, matching }
    }

    /// Whether the write goes to the face whose row is `row`.
    pub(super) fn face(self, row: &FaceRow) -> bool {
        self.links.admits(link_sets::face_link(row))
            && self
                .matching
                .is_none_or(|matching| matching.declared_on(row))
    }

    /// Whether the write goes to a group told as `declarations` says, whose face's row is `row`:
    /// one whose slot (`link_sets::group`, which the face's row keeps) its set names, as a face's
    /// is tested; a group whose row is not there names no slot.
    #[cfg(feature = "group")]
    pub(super) fn group(self, declarations: GroupDeclarations, row: Option<&FaceRow>) -> bool {
        self.links
            .admits(row.map_or(FaceLink::UNNAMED, link_sets::face_link))
            && self
                .matching
                .is_none_or(|matching| matching.group(declarations, row))
    }

    /// The places of the groups of `groups` (each its place, how it is told and its face's row)
    /// the write goes to; `None` for every group, where neither a set nor the filter leaves one
    /// out, so a write of a session that states neither walks no group to ask.
    #[cfg(feature = "group")]
    pub(super) fn groups<'r>(
        self,
        groups: impl Iterator<Item = (usize, GroupDeclarations, Option<&'r FaceRow>)>,
    ) -> Option<GroupPlaces> {
        if self.matching.is_none() && link_sets::states_no_set(self.links) {
            return None;
        }
        let mut reached = GroupPlaces::none(0);
        for (at, declarations, row) in groups {
            if self.group(declarations, row) {
                reached.insert(at);
            }
        }
        Some(reached)
    }
}
