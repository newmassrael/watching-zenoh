// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! Which faces and groups a write, or a querier's get, is sent to (policies
//! `entity-link-restriction` and `write-filter-scope`): the one test every send of a put and every
//! walk of a get's legs makes of a face's row and of a group.
//!
//! Under `write-filter-scope = session` and `off` a write of a filtered entity goes to every face
//! and group its set of links reaches, as the filter's one answer for the session lets it. Under
//! `link` ([`FilterMatch`]) it goes to a face only where the face's peer declared what the filter
//! counts on its key, or is still to say it told all it holds, and to every group, as under
//! `session`, without its sending the write to the faces as well: no member speaks for a group,
//! whose declarations may be lost unseen as a datagram link's are. Under `peer-told` it goes where
//! `session` sends it but to a face whose peer, met as the peer hat's other north-bound end, ended
//! its initial declarations and holds no subscriber its key meets, and so does a put no filter
//! names: a peer hat's face tells all its peer holds, so what is not told is not there, and before
//! the end it may be on its way.
//!
//! A link may state a rule of its own (`link-write-filter`, `FaceRow::write_filter`): each face of
//! such a session is asked by what its link says, and by the session's scope where it says nothing
//! ([`EachLink`]). A group is sent every write under each, as no member speaks for the others.
//!
//! A peer on a link that may lose a message unseen, a datagram's, has under no value told all it
//! holds (`FaceRow::loses_unseen`), so no write is held back from it; a matching status counts what
//! was declared alone, over every link.

#[cfg(feature = "group")]
use wz_session_core::link_restriction::FaceLink;
use wz_session_core::link_restriction::RowLinks;
#[cfg(feature = "publish-targets")]
use wz_session_core::peer_target::{Target, TargetNodes};
use wz_session_core::policy::WriteFilterScope;
#[cfg(feature = "push")]
use wz_session_core::publish_options::PublishOptions;
#[cfg(feature = "query")]
use wz_session_core::query_parts::QueryAsk;
#[cfg(wz_row_reaches)]
use wz_session_core::session_tables::told::ToldAll;
use wz_session_core::session_tables::Plane;
#[cfg(any(
    feature = "push",
    feature = "publish-target",
    feature = "get-to-peer",
    feature = "group",
    feature = "publish-fallback",
    wz_reach_asks_peer
))]
use wz_session_core::session_zid::SessionZid;

#[cfg(feature = "link-history-gate")]
use super::history_gates::GatedBy;
use super::link_sets;
#[cfg(wz_row_reaches)]
use super::registry::face_told_all;
use super::registry::FaceRow;

/// The places of the session's groups a write goes to, where it does not go to every group
/// ([`Reach::groups`]).
#[cfg(feature = "group")]
pub(super) type GroupPlaces = wz_session_core::handed::FaceSlots<{ crate::arena::FACE_SLOT_WORDS }>;

/// Whether the build's domain of `write-filter-scope` holds `link`: where it does not, no get is
/// asked by what its querier's filter counts, and none of it is in the image.
#[cfg(feature = "query")]
pub(super) const LINK_SCOPE_ALLOWED: bool = allows(WriteFilterScope::Link);

/// Whether the build's domain of `write-filter-scope` holds a value under which a write asks what
/// a face's peer declared, or a link of the build may state that it does. Where it holds none, a reach reads no matching ([`Reach::asked`]), and
/// none of what it would ask is in the image.
const ASKS_FACES: bool = allows(WriteFilterScope::Link)
    || allows(WriteFilterScope::PeerTold)
    || cfg!(feature = "link-write-filter");

/// Whether the build's domain of `write-filter-scope` holds `scope`.
const fn allows(scope: WriteFilterScope) -> bool {
    <WriteFilterScope as wz_session_core::policy_binding::PolicyValue>::DOMAIN
        .contains_index(scope as usize)
}

/// What says that a face's peer told all it holds, without which a match it did not declare may be on
/// its way and the write goes to it.
#[derive(Clone, Copy, Debug)]
enum HeardOut {
    /// The end of its initial declarations, of a peer met as the peer hat's other end (`peer-told`).
    #[cfg(wz_filter_matches)]
    PeerHat,
    /// What the write filter of the write's entity is told by (`SessionTables::told_all`).
    #[cfg(wz_row_reaches)]
    Filter(ToldAll),
    /// What each face's own link states, and the session's scope where it states nothing: of a
    /// session a link of which states a rule.
    #[cfg(all(feature = "link-write-filter", wz_row_reaches))]
    EachLink(EachLink),
}

/// What a write asks the faces of a session a link of which states a rule for the write filters
/// (`FaceRow::write_filter`): each is asked what its own link says.
#[cfg(all(feature = "link-write-filter", wz_row_reaches))]
#[derive(Clone, Copy, Debug)]
pub(super) struct EachLink {
    /// The session's `write-filter-scope`, which a face whose link states nothing goes by:
    /// `peer-told` only where this node meets its peers as the peer hat does.
    pub(super) scope: WriteFilterScope,
    /// Whether the session's one answer lets the write through, read without the links that open
    /// the filter for themselves alone (`SessionTables::session_lets_through`).
    pub(super) open: bool,
    /// What the write filter of the write's entity is told by, `None` for a write no filter may
    /// hold back.
    pub(super) told_all: Option<ToldAll>,
}

/// What the faces' peers are asked on a write's or a get's key (`Self::under`).
#[derive(Clone, Copy, Debug)]
pub(super) struct FilterMatch<'k> {
    plane: Plane,
    keyexpr: &'k str,
    heard_out: HeardOut,
}

impl<'k> FilterMatch<'k> {
    /// What a write on `keyexpr` that `plane` receives asks the faces' peers under `scope`:
    /// under `link` what its filter counts, where it has one that holds its writes back, told as
    /// `filter` says; under
    /// `peer-told` whether a peer said it wants no put; `None` where the write goes to every face
    /// and group.
    #[cfg(wz_filter_matches)]
    #[inline(always)]
    pub(super) fn under(
        scope: WriteFilterScope,
        plane: Plane,
        keyexpr: &'k str,
        filter: impl FnOnce() -> Option<ToldAll>,
    ) -> Option<Self> {
        let heard_out = match wz_session_core::policy_binding::in_build(scope) {
            WriteFilterScope::Link => HeardOut::Filter(filter()?),
            WriteFilterScope::PeerTold if plane == Plane::Subscribers => HeardOut::PeerHat,
            _ => return None,
        };
        Some(Self {
            plane,
            keyexpr,
            heard_out,
        })
    }

    /// Whether this asks a peer only where it is met as the peer hat's other end (`peer-told`).
    #[cfg(wz_filter_matches)]
    #[inline(always)]
    pub(super) fn asks_peer_hat(self) -> bool {
        match self.heard_out {
            #[cfg(wz_filter_matches)]
            HeardOut::PeerHat => true,
            #[cfg(wz_row_reaches)]
            HeardOut::Filter(_) => false,
            #[cfg(all(feature = "link-write-filter", wz_row_reaches))]
            HeardOut::EachLink(_) => false,
        }
    }

    /// What a filter on `plane`, told as `told_all` says, counts on `keyexpr`, whatever the session's
    /// scope: a querier's
    /// get the caller asks under `link` (`wz_capi_port::GetOrder::filter`), and the answer of
    /// a filter link by link (`wz_capi_port::SessionApi::write_filter_links`).
    #[cfg(any(feature = "query", feature = "filter-links"))]
    pub(super) fn counting(plane: Plane, keyexpr: &'k str, told_all: ToldAll) -> Self {
        Self {
            plane,
            keyexpr,
            heard_out: HeardOut::Filter(told_all),
        }
    }

    /// What a write on `keyexpr` that `plane` receives asks each face by its own link, in a session a
    /// link of which states a rule.
    #[cfg(all(feature = "link-write-filter", wz_row_reaches))]
    pub(super) fn each_link(plane: Plane, keyexpr: &'k str, asks: EachLink) -> Self {
        Self {
            plane,
            keyexpr,
            heard_out: HeardOut::EachLink(asks),
        }
    }

    /// This of a get the session's one answer does not hold back.
    #[cfg(all(feature = "link-write-filter", feature = "query"))]
    pub(super) fn let_through(self) -> Self {
        match self.heard_out {
            HeardOut::EachLink(asks) => Self {
                heard_out: HeardOut::EachLink(EachLink { open: true, ..asks }),
                ..self
            },
            _ => self,
        }
    }

    /// Whether a write that asks each face by its own link goes to the face at place `at`, whose row
    /// is `row`: always on a link that states no write is held back from it; by what its own peer
    /// declared on one that states so, as every face is asked under `link`; else as the session's
    /// scope says.
    // Out of line: a session no link of which states a rule never enters it.
    #[cfg(all(feature = "link-write-filter", wz_row_reaches))]
    #[inline(never)]
    fn link_takes(
        self,
        asks: EachLink,
        row: &FaceRow,
        at: usize,
        peer_hat: impl FnOnce() -> bool,
    ) -> bool {
        use wz_session_core::link_settings::LinkWriteFilter;
        let by_own_peer = |told_all: Option<ToldAll>| {
            told_all
                .is_none_or(|told_all| !face_told_all(row, at, told_all) || self.declared_on(row))
        };
        match row.write_filter {
            Some(LinkWriteFilter::Off) => true,
            Some(LinkWriteFilter::On) => by_own_peer(asks.told_all),
            None => match wz_session_core::policy_binding::in_build(asks.scope) {
                WriteFilterScope::Off => true,
                WriteFilterScope::Link => by_own_peer(asks.told_all),
                WriteFilterScope::PeerTold if self.plane == Plane::Subscribers => {
                    asks.open && (!peer_hat() || by_own_peer(Some(ToldAll::Initial)))
                }
                _ => asks.open,
            },
        }
    }

    /// Whether a write goes to the face at place `at`, whose row is `row`: where its peer declared what
    /// the write is received by, or did not say it told all it holds.
    /// `peer_hat` reads whether this node and that peer meet as the peer hat's two north-bound
    /// ends, which tell each other all they hold.
    #[inline(always)]
    fn takes(self, row: &FaceRow, at: usize, peer_hat: impl FnOnce() -> bool) -> bool {
        #[cfg(all(feature = "link-write-filter", wz_row_reaches))]
        if let HeardOut::EachLink(asks) = self.heard_out {
            return self.link_takes(asks, row, at, peer_hat);
        }
        !self.told_all(row, at, peer_hat) || self.declared_on(row)
    }

    /// Whether the peer of the face at place `at`, whose row is `row`, told all it holds, as what
    /// this asks is told. No build without `wz_row_reaches` makes a match, so it tells of none.
    #[inline(always)]
    fn told_all(self, row: &FaceRow, at: usize, peer_hat: impl FnOnce() -> bool) -> bool {
        #[cfg(not(wz_filter_matches))]
        let _ = peer_hat;
        #[cfg(not(wz_row_reaches))]
        let _ = (row, at);
        match self.heard_out {
            #[cfg(wz_filter_matches)]
            HeardOut::PeerHat => peer_hat() && face_told_all(row, at, ToldAll::Initial),
            #[cfg(wz_row_reaches)]
            HeardOut::Filter(told_all) => face_told_all(row, at, told_all),
            // Each asked by `Self::takes` before this.
            #[cfg(all(feature = "link-write-filter", wz_row_reaches))]
            HeardOut::EachLink(asks) => asks
                .told_all
                .is_some_and(|told_all| face_told_all(row, at, told_all)),
        }
    }

    /// Whether the peers of the face whose row is `row` declared what the filter counts on its key:
    /// a subscriber, or a queryable (a complete one where the plane requires it), as the filter's
    /// own answer reads them. A group's face holds what its members declared.
    pub(super) fn declared_on(self, row: &FaceRow) -> bool {
        match self.plane {
            Plane::Subscribers => row.peer.remote_subscribers().has_matching(self.keyexpr),
            #[cfg(any(feature = "query", feature = "queryable"))]
            Plane::Queryables { complete_required } => row
                .peer
                .remote_queryables()
                .answers_query(self.keyexpr, complete_required),
            // A build without a querier or a queryable holds no queryable a peer declared.
            #[cfg(not(any(feature = "query", feature = "queryable")))]
            Plane::Queryables { .. } => false,
        }
    }
}

/// The faces and groups one write or one get goes to: those its entity's set of links reaches,
/// and of them those its `write-filter-scope` sends it to ([`FilterMatch`]); of a write addressed
/// to one node, that node's face alone, and of one addressed to a set of nodes, the face of each
/// of them.
#[derive(Clone, Copy)]
pub(super) struct Reach<'k> {
    links: RowLinks,
    matching: Option<FilterMatch<'k>>,
    /// The identity of the one node the write or the get is addressed to, `None` for every node.
    #[cfg(any(feature = "publish-target", feature = "get-to-peer"))]
    node: Option<SessionZid>,
    /// The nodes a write is addressed to, all of them or none; read before `node`, which a set
    /// the write states replaces as a node of its own does.
    #[cfg(feature = "publish-targets")]
    nodes: Option<TargetNodes<'k>>,
    /// Whether a get addressed to `node` is asked of the groups that hold it where no link reaches
    /// it, and whose answers it then takes: its node's alone or every member's (`NodeFallback`).
    #[cfg(all(feature = "get-to-peer", feature = "group"))]
    fallback: wz_session_core::peer_target::NodeFallback,
    /// What the put read of its publisher's gates as it was decided (`link-history-gate`): a
    /// face whose link's gate was closed then is passed over. `None` for a put no gate holds and
    /// for a get; no group is gated.
    #[cfg(feature = "link-history-gate")]
    gate: Option<GatedBy>,
    /// Whether a write addressed to `node` is sent on one group that holds it where no face reaches
    /// it (`NodeFallback::Groups`, `wz_session_core::peer_target::fallback_leg`).
    #[cfg(feature = "publish-fallback")]
    writes_fall_back: bool,
}

impl<'k> Reach<'k> {
    /// Every face and every group: a write that states no set and no filter decides per link.
    /// Asked by the walk of every face that is up (`EngineState::up_wires_at`), built where it is.
    #[cfg(any(
        wz_walks_up_wires,
        all(test, feature = "std"),
        all(
            test,
            feature = "push",
            any(feature = "publish-target", feature = "publish-targets")
        ),
        all(test, any(feature = "get-to-peer", feature = "publish-fallback"))
    ))]
    pub(super) const fn every() -> Self {
        Self {
            links: RowLinks::ANY,
            matching: None,
            #[cfg(any(feature = "publish-target", feature = "get-to-peer"))]
            node: None,
            #[cfg(feature = "publish-targets")]
            nodes: None,
            #[cfg(all(feature = "get-to-peer", feature = "group"))]
            fallback: wz_session_core::peer_target::NodeFallback::Nothing,
            #[cfg(feature = "link-history-gate")]
            gate: None,
            #[cfg(feature = "publish-fallback")]
            writes_fall_back: false,
        }
    }

    /// Whether the set of links the get states holds a slot of the groups
    /// ([`super::link_sets::may_reach_a_group`]).
    #[cfg(all(feature = "query", feature = "group"))]
    pub(super) fn may_reach_a_group(&self) -> bool {
        super::link_sets::may_reach_a_group(self.links)
    }

    /// The faces and groups `links` reaches, narrowed by `matching` where it is `Some`.
    #[cfg(wz_row_reaches)]
    pub(super) const fn new(links: RowLinks, matching: Option<FilterMatch<'k>>) -> Self {
        Self {
            links,
            matching,
            #[cfg(any(feature = "publish-target", feature = "get-to-peer"))]
            node: None,
            #[cfg(feature = "publish-targets")]
            nodes: None,
            #[cfg(all(feature = "get-to-peer", feature = "group"))]
            fallback: wz_session_core::peer_target::NodeFallback::Nothing,
            #[cfg(feature = "link-history-gate")]
            gate: None,
            #[cfg(feature = "publish-fallback")]
            writes_fall_back: false,
        }
    }

    /// This reach of a put whose publisher's gates read `gate` as it was decided
    /// (`link-history-gate`): narrowed to the faces whose link's gate was not closed then; as it
    /// is for a put no gate holds.
    #[cfg(all(
        feature = "link-history-gate",
        any(feature = "push", feature = "filter-links")
    ))]
    pub(super) fn gated(self, gate: Option<GatedBy>) -> Self {
        Self { gate, ..self }
    }

    /// What the put read of its publisher's gates as it was decided, `None` for none.
    #[cfg(feature = "link-history-gate")]
    pub(super) fn gate(self) -> Option<GatedBy> {
        self.gate
    }

    /// This reach of a write made with `opts`: narrowed to the face of the node they address, and
    /// to no group, since no group is one node's link, where they address one, unless they fall
    /// back to a group that holds the node where no face reaches it (`Self::write_fallback_node`);
    /// to the faces of the nodes of the set they address, and to no group, where they address a
    /// set; as it is otherwise, and in a build that sends no addressed write.
    #[cfg(feature = "push")]
    pub(super) fn of_publish(self, opts: &'k PublishOptions<'_>) -> Self {
        #[cfg(feature = "publish-target")]
        {
            Self {
                node: opts.target_peer.or(self.node),
                #[cfg(feature = "publish-targets")]
                nodes: opts.target_nodes(),
                #[cfg(feature = "publish-fallback")]
                writes_fall_back: opts.node_fallback().falls_back(),
                ..self
            }
        }
        #[cfg(not(feature = "publish-target"))]
        {
            let _ = opts;
            self
        }
    }

    /// This reach of a write of an entity whose write filter's row is addressed to `node`
    /// from its declaration: narrowed as [`Self::of_publish`] narrows a write addressed to it, unless the write names a node of its own, which it goes to instead. As it
    /// is for a row addressed to no node, and in a build that sends no addressed write, whose rows
    /// are addressed to none.
    #[cfg(feature = "push")]
    pub(super) fn of_row(self, node: Option<SessionZid>) -> Self {
        #[cfg(feature = "publish-target")]
        {
            Self {
                node: self.node.or(node),
                ..self
            }
        }
        #[cfg(not(feature = "publish-target"))]
        {
            let _ = node;
            self
        }
    }

    /// This reach of a get that asks `query`: narrowed to the face of the node it addresses, to
    /// no group, unless it falls back to the groups that hold it (`Self::fallback_node`), and
    /// to none of the session's own queryables, where it addresses one; as it is otherwise, and in
    /// a build that asks no addressed get. A target is a zid by its type, so none is read here as
    /// every node.
    #[cfg(feature = "query")]
    pub(super) fn of_query(self, query: &QueryAsk<'_>) -> Self {
        #[cfg(feature = "get-to-peer")]
        {
            Self {
                node: query.target_peer.or(self.node),
                #[cfg(feature = "group")]
                fallback: query.node_fallback,
                ..self
            }
        }
        #[cfg(not(feature = "get-to-peer"))]
        {
            let _ = query;
            self
        }
    }

    /// This reach of a snapshot of the tokens that asks `of`: narrowed to the face of the node it
    /// addresses, as [`Self::of_query`] narrows a query; as it is where it addresses none.
    #[cfg(feature = "get-to-peer")]
    pub(super) fn of_snapshot(self, of: &wz_capi_port::GetOf<'_>) -> Self {
        Self {
            node: of.tokens_node().copied().or(self.node),
            ..self
        }
    }

    /// Whether a snapshot this reach is of takes the tokens of the session itself, the node `own`:
    /// one addressed to no node, or to it.
    #[cfg(wz_own_snapshot)]
    pub(super) fn takes_own(self, own: &[u8]) -> bool {
        #[cfg(feature = "get-to-peer")]
        {
            self.node.is_none_or(|node| node.as_slice() == own)
        }
        #[cfg(not(feature = "get-to-peer"))]
        {
            let _ = (self, own);
            true
        }
    }

    /// Whether this reach is addressed to one node or to a set of nodes: a write or a get that
    /// goes to those nodes' faces alone. Never in a build that addresses neither.
    #[cfg(any(feature = "group", feature = "local-queryable", feature = "query"))]
    pub(super) fn addresses_a_node(self) -> bool {
        #[cfg(feature = "publish-targets")]
        if self.nodes.is_some() {
            return true;
        }
        #[cfg(any(feature = "publish-target", feature = "get-to-peer"))]
        {
            self.node.is_some()
        }
        #[cfg(not(any(feature = "publish-target", feature = "get-to-peer")))]
        {
            let _ = self;
            false
        }
    }

    /// The node a get addressed to it is asked of the groups holding it for, where no link reaches
    /// it (`NodeFallback::Groups`); `None` for a reach that asks no group for one node, and in a
    /// build that asks no addressed get.
    #[cfg(feature = "group")]
    pub(super) fn fallback_node(self) -> Option<SessionZid> {
        #[cfg(feature = "get-to-peer")]
        {
            self.node.filter(|_| self.fallback.falls_back())
        }
        #[cfg(not(feature = "get-to-peer"))]
        {
            let _ = self;
            None
        }
    }

    /// The node whose answers alone a get that falls back to the groups holding it takes
    /// (`NodeFallback::Groups`): its fallback node (`Self::fallback_node`), `None` where it takes
    /// every member's answers (`NodeFallback::GroupsEveryMember`) or falls back to no group.
    #[cfg(all(feature = "group", feature = "query"))]
    pub(super) fn answers_only_of(self) -> Option<SessionZid> {
        #[cfg(feature = "get-to-peer")]
        {
            self.fallback_node()
                .filter(|_| !self.fallback.takes_every_member())
        }
        #[cfg(not(feature = "get-to-peer"))]
        {
            let _ = self;
            None
        }
    }

    /// The node a write addressed to it is sent on one group that holds it for, where no face
    /// reaches it (`NodeFallback::Groups`, `wz_session_core::peer_target::fallback_leg`); `None`
    /// for a reach that sends no write to a group for one node.
    #[cfg(feature = "publish-fallback")]
    pub(super) fn write_fallback_node(self) -> Option<SessionZid> {
        self.node.filter(|_| self.writes_fall_back)
    }

    /// This reach narrowed to the faces of `nodes`, and to no group.
    #[cfg(all(feature = "publish-targets", feature = "push"))]
    pub(super) fn to_nodes(self, nodes: TargetNodes<'k>) -> Self {
        Self {
            nodes: Some(nodes),
            ..self
        }
    }

    /// This reach with the nodes its write names put aside: every face its entity's writes go to,
    /// which a take that sends the write to some of them keeps its entity's puts for.
    #[cfg(wz_kept_lists)]
    pub(super) fn to_every_node(self) -> Option<Self> {
        self.nodes.is_some().then_some(Self {
            nodes: None,
            ..self
        })
    }

    /// Whether which face the write goes to turns on the node at the face's far end: the write is
    /// addressed to a node or a set, or a gate of its publisher's holds it. Where it does not, no
    /// face's peer is read for it (`FaceWires::reaches_node`).
    #[cfg(wz_reach_asks_peer)]
    #[inline(always)]
    pub(super) fn asks_peer(&self) -> bool {
        self.names_nodes() || self.is_gated()
    }

    /// Whether the write is addressed to a node or a set of them.
    #[cfg(wz_reach_asks_peer)]
    #[inline(always)]
    fn names_nodes(&self) -> bool {
        #[cfg(feature = "publish-targets")]
        {
            self.nodes.is_some() || self.node.is_some()
        }
        #[cfg(all(
            any(feature = "publish-target", feature = "get-to-peer"),
            not(feature = "publish-targets")
        ))]
        {
            self.node.is_some()
        }
        #[cfg(not(any(feature = "publish-target", feature = "get-to-peer")))]
        {
            false
        }
    }

    /// Whether a gate of the write's publisher holds it.
    #[cfg(wz_reach_asks_peer)]
    #[inline(always)]
    fn is_gated(&self) -> bool {
        #[cfg(feature = "link-history-gate")]
        {
            self.gate.is_some()
        }
        #[cfg(not(feature = "link-history-gate"))]
        {
            false
        }
    }

    /// Whether the write goes to a face whose peer announced the identity `peer` reads: always
    /// where it is addressed to no node, and `peer` is then not read; only to that node's face
    /// where it is, and only to the face of a node of the set where it is addressed to a set. A
    /// face whose peer announced no identity is no node's.
    #[cfg(wz_reach_asks_peer)]
    pub(super) fn reaches_peer<'p>(self, peer: impl FnOnce() -> Option<&'p SessionZid>) -> bool {
        #[cfg(feature = "publish-targets")]
        if let Some(nodes) = self.nodes {
            return Target::Nodes(nodes).takes_peer(peer().map(SessionZid::as_slice));
        }
        #[cfg(any(feature = "publish-target", feature = "get-to-peer"))]
        {
            self.node.is_none_or(|node| {
                peer().is_some_and(|zid| {
                    wz_session_core::peer_target::names_node(node.as_slice(), zid)
                })
            })
        }
        #[cfg(not(any(feature = "publish-target", feature = "get-to-peer")))]
        {
            let _ = (self, peer);
            true
        }
    }

    /// What the faces' peers are asked of the write's key: nothing in a build none of whose
    /// `write-filter-scope` values asks it, whose reach the optimizer cannot tell is given none.
    #[inline(always)]
    const fn asked(&self) -> Option<FilterMatch<'k>> {
        if ASKS_FACES {
            self.matching
        } else {
            None
        }
    }

    /// Whether the reach takes every face whose link is up: no set leaves a link out, no filter
    /// asks what a peer declared, and no node or gate reads a face's peer, so the faces up are the
    /// faces it reaches and none of them is read (`Session::faces_reached`). A set that admits a
    /// face no slot names admits every face.
    #[cfg(wz_reached_faces)]
    pub(super) fn takes_every_face(&self) -> bool {
        #[cfg(wz_reach_asks_peer)]
        if self.asks_peer() {
            return false;
        }
        self.asked().is_none()
            && self
                .links
                .admits(wz_session_core::link_restriction::FaceLink::UNNAMED)
    }

    /// Whether the write goes to the face at place `at`, whose row is `row`, `peer_hat` read as
    /// [`FilterMatch::takes`] reads it.
    #[inline(always)]
    pub(super) fn face(self, at: usize, row: &FaceRow, peer_hat: impl FnOnce() -> bool) -> bool {
        self.links.admits(link_sets::face_link(row))
            && self
                .asked()
                .is_none_or(|matching| matching.takes(row, at, peer_hat))
    }

    /// Whether the write may use the link of the face whose row is `row`, whatever its peer
    /// declared: a node whose face is up on such a link is reached there, so a write to it falls
    /// back to no group even where the filter sends it no copy.
    #[cfg(feature = "publish-fallback")]
    pub(super) fn uses_link(self, row: &FaceRow) -> bool {
        self.links.admits(link_sets::face_link(row))
    }

    /// Whether the write goes to a group whose face's row is `row`, whatever its filter counts: one
    /// whose slot (`link_sets::group`, which the face's row keeps) its set names, as a face's
    /// is tested; a group whose row is not there names no slot.
    #[cfg(feature = "group")]
    pub(super) fn group(self, row: Option<&FaceRow>) -> bool {
        self.links
            .admits(row.map_or(FaceLink::UNNAMED, link_sets::face_link))
    }

    /// The places of the groups of `groups` (each its place and its face's row) the write goes to;
    /// `None` for every group, where no set leaves one out, so a write of a session that states none
    /// walks no group to ask.
    #[cfg(feature = "group")]
    pub(super) fn groups<'r>(
        &self,
        groups: impl Iterator<Item = (usize, Option<&'r FaceRow>)>,
    ) -> Option<GroupPlaces> {
        // A write or a get addressed to one node goes to no group, unless it falls back to those
        // that hold the node: a get's walk of its legs asks each of them alone, and a write goes to
        // the one of these its fallback picks (`Groups::groups_reached`), which are always named.
        #[cfg(feature = "publish-fallback")]
        let names_each = self.write_fallback_node().is_some();
        #[cfg(not(feature = "publish-fallback"))]
        let names_each = false;
        if self.addresses_a_node() && !names_each && self.fallback_node().is_none() {
            return Some(GroupPlaces::none(0));
        }
        if !names_each && link_sets::states_no_set(self.links) {
            return None;
        }
        let mut reached = GroupPlaces::none(0);
        for (at, row) in groups {
            if self.group(row) {
                reached.insert(at);
            }
        }
        Some(reached)
    }
}

#[cfg(all(test, feature = "std", feature = "query", wz_reached_faces))]
mod every_face_tests {
    use super::*;

    /// A reach takes every face up, unread, only where it states no set, no filter and no node:
    /// one that states any of them has its faces judged. Turned red by a `takes_every_face` that
    /// passes over the filter, the set or the node.
    #[test]
    fn a_reach_takes_every_face_up_only_where_it_states_nothing() {
        assert!(Reach::every().takes_every_face());
        assert!(Reach::new(RowLinks::ANY, None).takes_every_face());
        let filtered = Reach::new(
            RowLinks::ANY,
            Some(FilterMatch::counting(
                Plane::Subscribers,
                "demo/a",
                ToldAll::Initial,
            )),
        );
        assert!(!filtered.takes_every_face());
        #[cfg(feature = "link-sets")]
        {
            let only = Reach::new(
                RowLinks::of(wz_session_core::link_restriction::LinkRestriction::Only(1)),
                None,
            );
            assert!(!only.takes_every_face());
        }
        #[cfg(all(feature = "push", feature = "publish-target"))]
        {
            let node = SessionZid::new(&[0xc7, 0xd1]).expect("a zid");
            let opts = PublishOptions::put().with_target_peer(node);
            assert!(!Reach::every().of_publish(&opts).takes_every_face());
        }
    }
}

#[cfg(all(test, feature = "publish-target", feature = "push"))]
mod tests {
    use super::*;

    /// A write addressed to one node reaches the face of that node and no other, nor a face whose
    /// peer said nothing of itself, and no group; a write addressed to none reads no peer and
    /// reaches every one. Turned red by a reach that drops the node (`of_publish`), or by one that
    /// sends an addressed write to the groups.
    #[test]
    fn a_reach_addressed_to_a_node_takes_its_face_alone() {
        let node = SessionZid::new(&[0xc7, 0xd1]).expect("a zid");
        let other = SessionZid::new(&[0xc7, 0xd2]).expect("a zid");
        let opts = PublishOptions::put().with_target_peer(node);
        let addressed = Reach::every().of_publish(&opts);
        assert!(addressed.reaches_peer(|| Some(&node)));
        assert!(!addressed.reaches_peer(|| Some(&other)));
        assert!(!addressed.reaches_peer(|| None));
        let plain = PublishOptions::put();
        let every = Reach::every().of_publish(&plain);
        assert!(every.reaches_peer(|| None));
        assert!(every.reaches_peer(|| unreachable!("no node is asked of a write to every node")));
        #[cfg(feature = "group")]
        {
            assert!(
                addressed.groups(core::iter::empty()).is_some(),
                "an addressed write names the groups it reaches: none"
            );
            assert!(every.groups(core::iter::empty()).is_none());
        }
    }

    /// A write of an entity whose filter's row is addressed to one node reaches that node's face
    /// alone and no group, whether it states no options or options naming no node; one that names
    /// a node of its own goes to that node instead; a row addressed to none narrows nothing.
    /// Turned red by a reach that drops the row's node (`of_row`), or one whose row's node wins
    /// over the write's own.
    #[test]
    fn a_reach_of_an_addressed_row_takes_its_nodes_face_alone() {
        let node = SessionZid::new(&[0xc7, 0xd1]).expect("a zid");
        let other = SessionZid::new(&[0xc7, 0xd2]).expect("a zid");
        let plain = PublishOptions::put();
        for addressed in [
            Reach::every().of_row(Some(node)),
            Reach::every().of_row(Some(node)).of_publish(&plain),
            Reach::every().of_publish(&plain).of_row(Some(node)),
        ] {
            assert!(addressed.reaches_peer(|| Some(&node)));
            assert!(!addressed.reaches_peer(|| Some(&other)));
            assert!(!addressed.reaches_peer(|| None));
            #[cfg(feature = "group")]
            assert!(addressed.groups(core::iter::empty()).is_some());
        }
        let own = PublishOptions::put().with_target_peer(other);
        for named in [
            Reach::every().of_row(Some(node)).of_publish(&own),
            Reach::every().of_publish(&own).of_row(Some(node)),
        ] {
            assert!(named.reaches_peer(|| Some(&other)), "the write's own node");
            assert!(!named.reaches_peer(|| Some(&node)));
        }
        let every = Reach::every().of_row(None);
        assert!(every.reaches_peer(|| unreachable!("no node is asked of a write to every node")));
    }
}

#[cfg(all(test, feature = "publish-targets", feature = "push"))]
mod nodes_tests {
    use super::*;

    fn padded(bytes: &[u8]) -> [u8; 16] {
        let mut node = [0u8; 16];
        node[..bytes.len()].copy_from_slice(bytes);
        node
    }

    /// A write addressed to a set of nodes reaches the face of each node of the set and no other,
    /// nor a face whose peer said nothing of itself, and no group; the set replaces the node of
    /// the row it is written by, as a node of the write's own does. Turned red by a reach that
    /// drops the set (`of_publish`), one that reads the row's node first, or one that sends the
    /// write to the groups.
    #[test]
    fn a_reach_addressed_to_a_set_of_nodes_takes_the_face_of_each() {
        let first = SessionZid::new(&[0xc1]).expect("a zid");
        let second = SessionZid::new(&[0xc2, 0x07]).expect("a zid");
        let other = SessionZid::new(&[0xc3]).expect("a zid");
        let ids = [padded(&[0xc1]), padded(&[0xc2, 0x07])];
        let nodes = TargetNodes::new(&ids).expect("two nodes");
        let opts = PublishOptions::put().with_target_nodes(nodes);
        for addressed in [
            Reach::every().of_publish(&opts),
            Reach::every().of_row(Some(other)).of_publish(&opts),
        ] {
            assert!(addressed.reaches_peer(|| Some(&first)));
            assert!(addressed.reaches_peer(|| Some(&second)));
            assert!(!addressed.reaches_peer(|| Some(&other)), "no other node");
            assert!(!addressed.reaches_peer(|| None));
            #[cfg(any(feature = "group", feature = "local-queryable"))]
            assert!(addressed.addresses_a_node());
            #[cfg(feature = "group")]
            assert!(
                addressed.groups(core::iter::empty()).is_some(),
                "a write to a set names the groups it reaches: none"
            );
        }
        let plain = PublishOptions::put();
        let every = Reach::every().of_publish(&plain);
        assert!(every.reaches_peer(|| Some(&other)), "CONTROL: every node");
    }
}

#[cfg(all(test, feature = "get-to-peer"))]
mod query_tests {
    use super::*;

    /// A get addressed to one node reaches the face of that node and no other, nor a face whose
    /// peer said nothing of itself, and no group, and says it is addressed, which keeps it from
    /// the session's own queryables; a get addressed to none reads no peer and reaches every one.
    /// Turned red by a reach that drops the query's node (`of_query`), or one that sends an
    /// addressed get to the groups.
    #[test]
    fn a_reach_of_a_get_addressed_to_a_node_takes_its_face_alone() {
        let node = SessionZid::new(&[0xc7, 0xd1]).expect("a zid");
        let other = SessionZid::new(&[0xc7, 0xd2]).expect("a zid");
        let query = QueryAsk {
            target_peer: Some(node),
            ..QueryAsk::PLAIN
        };
        let addressed = Reach::every().of_query(&query);
        #[cfg(any(feature = "group", feature = "local-queryable"))]
        assert!(addressed.addresses_a_node());
        assert!(addressed.reaches_peer(|| Some(&node)));
        assert!(!addressed.reaches_peer(|| Some(&other)));
        assert!(!addressed.reaches_peer(|| None));
        #[cfg(feature = "liveliness-get")]
        {
            let tokens = |target_peer| {
                Reach::every().of_snapshot(&wz_capi_port::GetOf::Tokens {
                    timeout_ms: 0,
                    target_peer,
                })
            };
            assert!(tokens(Some(node)).reaches_peer(|| Some(&node)));
            assert!(!tokens(Some(node)).reaches_peer(|| Some(&other)));
            assert!(tokens(None).reaches_peer(|| unreachable!("a snapshot of every node")));
        }
        let every = Reach::every().of_query(&QueryAsk::PLAIN);
        #[cfg(any(feature = "group", feature = "local-queryable"))]
        assert!(!every.addresses_a_node(), "CONTROL");
        assert!(every.reaches_peer(|| unreachable!("no node is asked of a get to every node")));
        #[cfg(feature = "group")]
        {
            assert!(
                addressed.groups(core::iter::empty()).is_some(),
                "an addressed get names the groups it reaches: none"
            );
            assert!(every.groups(core::iter::empty()).is_none());
        }
    }
}

#[cfg(all(test, feature = "publish-fallback"))]
mod fallback_tests {
    use super::*;
    use wz_session_core::peer_target::NodeFallback;

    /// A write addressed to one node that falls back to its groups names that node as its
    /// fallback's, reaches that node's face alone and names each group it walks, those that hold
    /// the node, of which its fallback picks one; the same write with no fallback names none and
    /// reaches no group, and a write whose node is its row's states no fallback of its own. Turned
    /// red by a reach that drops the fallback (`of_publish`), or by `groups` answering it as a write with
    /// none or as one to every group.
    #[test]
    fn a_write_that_falls_back_names_its_node_and_walks_the_groups() {
        let node = SessionZid::new(&[0xc7, 0xd1]).expect("a zid");
        let other = SessionZid::new(&[0xc7, 0xd2]).expect("a zid");
        let opts = PublishOptions::put()
            .with_target_peer(node)
            .with_node_fallback(NodeFallback::Groups);
        let falls = Reach::every().of_publish(&opts);
        assert_eq!(falls.write_fallback_node(), Some(node));
        assert_eq!(falls.fallback_node(), None, "no get's fallback");
        assert!(falls.reaches_peer(|| Some(&node)));
        assert!(!falls.reaches_peer(|| Some(&other)));
        let holders = [3, 5].map(|at| (at, None));
        let named = falls.groups(holders.into_iter()).expect("each is named");
        assert_eq!((named.next_from(0), named.len()), (Some(3), 2));
        let held = PublishOptions::put().with_target_peer(node);
        let addressed = Reach::every().of_publish(&held);
        assert_eq!(addressed.write_fallback_node(), None, "CONTROL");
        assert!(addressed.groups(core::iter::empty()).is_some());
        let plain = PublishOptions::put().with_node_fallback(NodeFallback::Groups);
        let by_row = Reach::every().of_row(Some(node)).of_publish(&plain);
        assert_eq!(by_row.write_fallback_node(), None, "the row's node");
        let every = PublishOptions::put()
            .with_target_peer(node)
            .with_node_fallback(NodeFallback::GroupsEveryMember);
        assert_eq!(
            Reach::every().of_publish(&every).write_fallback_node(),
            Some(node),
            "a write that takes every member falls back as the groups' does"
        );
    }
}

#[cfg(all(test, feature = "get-to-peer", feature = "group"))]
mod query_fallback_tests {
    use super::*;
    use wz_session_core::peer_target::NodeFallback;
    use wz_session_core::query_parts::QueryAsk;

    /// A get to a node that falls back names that node as its fallback's under either fallback,
    /// and takes that node's answers alone under the groups' one only; with no fallback it names
    /// none. Turned red by a reach that drops the every-member fallback (`of_query`), or reads
    /// the groups' as it (`Reach::answers_only_of`).
    #[test]
    fn a_get_that_falls_back_says_whose_answers_it_takes() {
        let node = SessionZid::new(&[0xc7, 0xe1]).expect("a zid");
        let of = |node_fallback| {
            Reach::every().of_query(&QueryAsk {
                target_peer: Some(node),
                node_fallback,
                ..QueryAsk::PLAIN
            })
        };
        let none = of(NodeFallback::Nothing);
        assert_eq!(
            (none.fallback_node(), none.answers_only_of()),
            (None, None),
            "CONTROL: no fallback"
        );
        let groups = of(NodeFallback::Groups);
        assert_eq!(
            (groups.fallback_node(), groups.answers_only_of()),
            (Some(node), Some(node))
        );
        let every = of(NodeFallback::GroupsEveryMember);
        assert_eq!(
            (every.fallback_node(), every.answers_only_of()),
            (Some(node), None)
        );
    }
}
