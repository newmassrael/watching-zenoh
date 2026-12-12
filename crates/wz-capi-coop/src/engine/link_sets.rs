// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! Which faces an entity's set of links reaches (policy `entity-link-restriction`): the slot each
//! face of the session is numbered by, kept in the face's peer half from the face's making
//! ([`set_face_link`]), and the test every send to a face or a group, and every walk of the faces,
//! makes of a set.
//!
//! # The numbering
//!
//! The dial role's face is slot 0. A face taken off a port is slot 1 and the port's row in the list
//! the session listens on: the order the session was opened with, so a port that breaks renumbers
//! none of the others, and the faces one port takes share its slot. A port past `PORT_SLOTS` names
//! no slot, the slots after them being the groups'. A group's face is slot 32 and the group's row
//! in the list of groups the session joins, so the same set names the same group across a rejoin;
//! a group past `GROUP_SLOTS` names none. A face the program attaches names none yet
//! (`attached`). Only an entity that states no set reaches a face that names no slot.
//!
//! A build without `link-sets` keeps no slot: every face is unnamed, every row admits it, and the
//! engine refuses a set by name.

use wz_capi_port::StatementNotHonoured;
#[cfg(feature = "link-sets")]
use wz_session_core::link_restriction::{peer_slot_of, LinkSlot, PeerSlotRow};
use wz_session_core::link_restriction::{EntityLinks, FaceLink, LinkRestriction, RowLinks};
use wz_session_core::publish_options::PublishOptions;
#[cfg(feature = "query")]
use wz_session_core::query_parts::QueryAsk;

use super::registry::FaceRow;

/// How many ports of the session's list name a slot of their own: slots 1 to 31, the slots past
/// them being left to the groups.
#[cfg(all(feature = "listen", feature = "link-sets"))]
pub(super) const PORT_SLOTS: usize = 31;

/// The link of the dial role's face: slot 0.
pub(super) fn dialled() -> FaceLink {
    #[cfg(feature = "link-sets")]
    {
        FaceLink::of(LinkSlot::new(0))
    }
    #[cfg(not(feature = "link-sets"))]
    {
        FaceLink::UNNAMED
    }
}

/// The link of a face taken off the port in `row` of the list the session listens on: slot
/// `row + 1`, and none for a port past `PORT_SLOTS`.
#[cfg(feature = "listen")]
pub(super) fn taken(row: usize) -> FaceLink {
    #[cfg(feature = "link-sets")]
    {
        let slot = u8::try_from(row)
            .ok()
            .filter(|_| row < PORT_SLOTS)
            .and_then(|row| row.checked_add(1))
            .and_then(LinkSlot::new);
        FaceLink::of(slot)
    }
    #[cfg(not(feature = "link-sets"))]
    {
        let _ = row;
        FaceLink::UNNAMED
    }
}

/// The first slot of the groups: the group in row `k` of the session's list of groups is slot
/// `FIRST_GROUP_SLOT + k`.
#[cfg(all(feature = "group", feature = "link-sets"))]
const FIRST_GROUP_SLOT: u8 = 32;

/// How many rows of the session's list of groups name a slot of their own: slots 32 to 63, the
/// last a set can name.
#[cfg(all(feature = "group", feature = "link-sets"))]
const GROUP_SLOTS: usize = 32;

/// The link of the face of the group in `row` of the list of groups the session joins: slot
/// `FIRST_GROUP_SLOT + row`, and none for a group past `GROUP_SLOTS`.
#[cfg(feature = "group")]
pub(super) fn group(row: usize) -> FaceLink {
    #[cfg(feature = "link-sets")]
    {
        let slot = u8::try_from(row)
            .ok()
            .filter(|_| row < GROUP_SLOTS)
            .and_then(|row| FIRST_GROUP_SLOT.checked_add(row))
            .and_then(LinkSlot::new);
        FaceLink::of(slot)
    }
    #[cfg(not(feature = "link-sets"))]
    {
        let _ = row;
        FaceLink::UNNAMED
    }
}

/// The link of a face the program attaches beside the dial role's: none, so only an entity that
/// states no set reaches it.
#[cfg(feature = "listen")]
pub(super) fn attached() -> FaceLink {
    FaceLink::UNNAMED
}

/// What a row and a send keep of `links`: the set itself where the build keeps sets, every link
/// otherwise, which is all a build that refuses a set ever holds.
pub(super) fn of_set(links: LinkRestriction) -> RowLinks {
    #[cfg(feature = "link-sets")]
    {
        RowLinks::of(links)
    }
    #[cfg(not(feature = "link-sets"))]
    {
        let _ = links;
        RowLinks::ANY
    }
}

/// The row an entity's statement `links` makes on a session whose table of peers gives the slots
/// `table` holds: its set, split once into the links the session numbers and the peers the table
/// names, and read by its rule (`RowLinks::ruled`).
#[cfg(feature = "entity-link-rules")]
pub(super) fn of_entity(links: EntityLinks, table: u64) -> RowLinks {
    RowLinks::ruled(links.set(), links.rule(), table)
}

/// The slots the rows of a table of peers give, one bit each.
#[cfg(feature = "entity-link-rules")]
pub(super) fn table_of(rows: &[PeerSlotRow]) -> u64 {
    rows.iter()
        .filter_map(|row| LinkSlot::new(row.slot))
        .fold(0, |table, slot| table | (1u64 << slot.get()))
}

/// Whether this build refuses the rule `links` states: one that reads no rule refuses every
/// rule by name, which another crate of the build may let the statement carry.
pub(super) fn refuses_rule(links: EntityLinks) -> bool {
    #[cfg(feature = "entity-link-rules")]
    {
        let _ = links;
        false
    }
    #[cfg(not(feature = "entity-link-rules"))]
    {
        links.states_rule()
    }
}

/// Whether `links` reaches the group in `row` of the session's list of groups: whether it names
/// the group's slot, as a face's is tested.
#[cfg(feature = "group")]
pub(super) fn reaches_group(links: RowLinks, row: usize) -> bool {
    links.admits(group(row))
}

/// Whether `links` states no set: every link and every group, one no slot names among them.
pub(super) fn states_no_set(links: RowLinks) -> bool {
    links.admits(FaceLink::UNNAMED)
}

/// The links a put goes to: the set it states itself, else the set its publisher's write filter
/// keeps (`WriteFilterRow::links`), every link for a publisher limited to none.
pub(super) fn of_put(stated: RowLinks, publisher: RowLinks) -> RowLinks {
    if states_no_set(stated) {
        publisher
    } else {
        stated
    }
}

/// Whether `links` may reach any group at all: every link, or a set that names a group's slot. A
/// get whose set names none ends with its links' legs, and walks no group.
#[cfg(all(feature = "query", feature = "group"))]
pub(super) fn may_reach_a_group(links: RowLinks) -> bool {
    #[cfg(feature = "link-sets")]
    {
        match links.restriction() {
            LinkRestriction::Any => true,
            LinkRestriction::Only(mask) => mask >> FIRST_GROUP_SLOT != 0,
        }
    }
    #[cfg(not(feature = "link-sets"))]
    {
        let _ = links;
        true
    }
}

/// Whether `slot` is one the session numbers a link of its own by, as this module numbers them:
/// the dial role's, a port's of the `ports` it listens on, a group's of the `groups` it joins. A
/// table of peers may give a node no such slot (`Session::name_peers`), so that one bit of a set
/// never names two kinds of link.
#[cfg(feature = "link-sets")]
pub(super) fn numbered_by_session(slot: LinkSlot, ports: usize, groups: usize) -> bool {
    let link = Some(slot);
    if dialled().slot() == link {
        return true;
    }
    #[cfg(feature = "listen")]
    if (0..ports.min(PORT_SLOTS)).any(|row| taken(row).slot() == link) {
        return true;
    }
    #[cfg(not(feature = "listen"))]
    let _ = ports;
    #[cfg(feature = "group")]
    if (0..groups.min(GROUP_SLOTS)).any(|row| group(row).slot() == link) {
        return true;
    }
    #[cfg(not(feature = "group"))]
    let _ = groups;
    false
}

/// `link` named besides by the slot `rows` gives the node `peer` names, the zid the face's
/// handshake read; its second name taken away where no row names the node, or no node is named.
#[cfg(feature = "link-sets")]
pub(super) fn named_by_peer(link: FaceLink, rows: &[PeerSlotRow], peer: Option<&[u8]>) -> FaceLink {
    let slot = peer.and_then(|zid| peer_slot_of(rows, zid));
    // A node the handshake named that no row names is told apart from no node named at all,
    // which a rule reads apart (`RowLinks::ruled`).
    #[cfg(feature = "entity-link-rules")]
    if slot.is_none() && peer.is_some_and(|zid| !zid.is_empty()) {
        return link.with_unregistered_peer();
    }
    link.with_peer(slot)
}

/// The link of the face whose row is `row`, as its making said it ([`set_face_link`]).
pub(super) fn face_link(row: &FaceRow) -> FaceLink {
    row.peer.face_link()
}

/// Say the link of the face whose row is `row`: what its peer's messages are heard through and
/// what it is told by. Nothing in a build that keeps no slot.
pub(super) fn set_face_link(row: &mut FaceRow, link: FaceLink) {
    #[cfg(feature = "link-sets")]
    row.peer.set_face_link(link);
    #[cfg(not(feature = "link-sets"))]
    let _ = (row, link);
}

/// The set of links `opts` limits a publish to; every link in a build that reads none.
pub(super) fn of_publish(opts: &PublishOptions<'_>) -> LinkRestriction {
    #[cfg(feature = "link-sets")]
    {
        opts.links
    }
    #[cfg(not(feature = "link-sets"))]
    {
        let _ = opts;
        LinkRestriction::Any
    }
}

/// What this engine refuses of a publish's statements, by name: a set of links where
/// `refuses_links` says the session does not honour one (a build without `link-sets`, or a
/// session whose `entity-link-restriction` is off), a retry where `refuses_retry` says the
/// session does not carry one out (a build or an arm that cannot, or a session whose
/// `publisher-admission-retry` is off), the all-or-none form where `refuses_atomic` says the
/// session does not carry it out (a build or an arm that cannot, a session whose
/// `multi-route-atomic-tx` is off or that joins a group), each asked only of a publish that
/// states it, a target node in a build without `publish-target`, and a set of nodes in a build
/// without `publish-targets`, whose options can hold one where another crate of the graph builds
/// the session core's `publish-targets`. The first statement refused, in
/// the order [`StatementNotHonoured::of_publish`] names them. A build that reads none of the
/// statements refuses every statement by that order.
pub(super) fn refused_of_publish(
    opts: &PublishOptions<'_>,
    refuses_links: impl FnOnce() -> bool,
    refuses_retry: impl FnOnce() -> bool,
    refuses_atomic: impl FnOnce() -> bool,
) -> Result<(), StatementNotHonoured> {
    #[cfg(any(
        feature = "link-sets",
        feature = "admission-retry",
        feature = "publish-target",
        feature = "atomic-tx"
    ))]
    {
        #[cfg(feature = "link-sets")]
        let links_refused = opts.links.is_restricted() && refuses_links();
        #[cfg(not(feature = "link-sets"))]
        let links_refused = {
            let _ = refuses_links;
            opts.links.is_restricted()
        };
        if links_refused {
            return Err(StatementNotHonoured::Links);
        }
        if opts.admission_retry.is_some() && refuses_retry() {
            return Err(StatementNotHonoured::AdmissionRetry);
        }
        if opts.atomic_tx && refuses_atomic() {
            return Err(StatementNotHonoured::AtomicTx);
        }
        #[cfg(not(feature = "publish-target"))]
        if opts.target_peer().is_some() {
            return Err(StatementNotHonoured::TargetPeer);
        }
        #[cfg(not(feature = "publish-targets"))]
        StatementNotHonoured::of_nodes(opts)?;
        Ok(())
    }
    #[cfg(not(any(
        feature = "link-sets",
        feature = "admission-retry",
        feature = "publish-target",
        feature = "atomic-tx"
    )))]
    {
        let _ = (refuses_links, refuses_retry, refuses_atomic);
        StatementNotHonoured::of_publish(opts)
    }
}

/// What this engine refuses of a query's statements, by name, in the order
/// [`StatementNotHonoured::of_query`] names them: a set of links where `refuses_links` says the
/// session does not honour one (a build without `link-sets` always), asked only of a query that
/// states a set; then a target node in a build without `get-to-peer`, and a target's fallback to
/// its groups in a build that joins none; then a report of the sends link by link in a build
/// without `link-report`, whose asks can hold one where another crate of the graph builds the
/// session core's `link-report`. A target is a zid by its type, so one that names no node's
/// identity cannot be stated.
#[cfg(feature = "query")]
pub(super) fn refused_of_query(
    query: &QueryAsk<'_>,
    refuses_links: impl FnOnce() -> bool,
) -> Result<(), StatementNotHonoured> {
    let stated = query.link_statement();
    #[cfg(feature = "link-sets")]
    let links_refused = stated.is_restricted() && refuses_links();
    #[cfg(not(feature = "link-sets"))]
    let links_refused = {
        let _ = refuses_links;
        stated.is_restricted()
    };
    if links_refused || refuses_rule(stated) {
        return Err(StatementNotHonoured::Links);
    }
    if cfg!(not(feature = "get-to-peer")) && query.target_peer.is_some() {
        return Err(StatementNotHonoured::TargetPeer);
    }
    // A node no link reaches is asked of its groups only where the session joins groups: a build
    // without them would ask nobody, which is not what the call stated.
    if cfg!(not(feature = "group"))
        && query.target_peer.is_some()
        && query.node_fallback == wz_session_core::peer_target::NodeFallback::Groups
    {
        return Err(StatementNotHonoured::TargetPeer);
    }
    if cfg!(not(feature = "link-report")) && query.states_link_report() {
        return Err(StatementNotHonoured::LinkReport);
    }
    Ok(())
}

#[cfg(all(test, feature = "link-sets"))]
mod tests {
    use super::*;

    fn slot(n: u8) -> Option<LinkSlot> {
        LinkSlot::new(n)
    }

    /// The dial role's face is slot 0, a port's faces slot 1 and its row, and a port past the
    /// slots and a face the program attaches name none. Turned red by a numbering that counts the
    /// ports from 0, or that names a slot past the ports' for a port.
    #[cfg(feature = "listen")]
    #[test]
    fn the_faces_are_numbered_dial_first_then_by_the_ports_row() {
        assert_eq!(dialled().slot(), slot(0));
        assert_eq!(taken(0).slot(), slot(1));
        assert_eq!(taken(1).slot(), slot(2));
        assert_eq!(taken(30).slot(), slot(31));
        assert_eq!(taken(31).slot(), None, "a port past the slots names none");
        assert_eq!(taken(usize::MAX).slot(), None);
        assert_eq!(attached(), FaceLink::UNNAMED);
    }

    /// The slots the session numbers its own links by are the dial role's, those of the ports it
    /// listens on and those of the groups it joins, and no other: a slot past its ports, or past
    /// its groups, is free for a peer. Turned red by a judge that numbers more ports or groups than
    /// the session has, or that forgets the dial role's.
    #[cfg(all(feature = "listen", feature = "group"))]
    #[test]
    fn the_session_numbers_the_dial_role_its_ports_and_its_groups_alone() {
        let numbered = |n: u8| numbered_by_session(LinkSlot::new(n).expect("a slot"), 2, 1);
        assert!(numbered(0), "the dial role's");
        assert!(numbered(1) && numbered(2), "the two ports'");
        assert!(!numbered(3), "past the ports");
        assert!(numbered(32), "the group's");
        assert!(!numbered(33), "past the groups");
        assert!(!numbered(63));
        assert!(!numbered_by_session(
            LinkSlot::new(1).expect("a slot"),
            0,
            0
        ));
    }

    /// A face is named by the slot the table gives its peer, and by none for a peer no row names or
    /// no peer; its own slot is kept. Turned red by a naming that drops the face's own slot, or
    /// that compares the zid as given.
    #[test]
    fn a_face_is_named_by_its_peers_row() {
        let mut row = PeerSlotRow {
            zid_len: 4,
            slot: 9,
            ..PeerSlotRow::default()
        };
        row.zid[..4].copy_from_slice(&[0xc1; 4]);
        let rows = [row];
        let port = FaceLink::of(slot(1));
        let named = named_by_peer(port, &rows, Some(&[0xc1, 0xc1, 0xc1, 0xc1, 0][..]));
        assert_eq!((named.slot(), named.peer_slot()), (slot(1), slot(9)));
        assert_eq!(named_by_peer(named, &rows, None), port);
        #[cfg(not(feature = "entity-link-rules"))]
        {
            assert_eq!(named_by_peer(named, &rows, Some(&[0xc2][..])), port);
            assert_eq!(named_by_peer(port, &[], Some(&[0xc1; 4][..])), port);
        }
        #[cfg(feature = "entity-link-rules")]
        {
            let unregistered = named_by_peer(named, &rows, Some(&[0xc2][..]));
            assert!(unregistered.names_unregistered_peer());
            assert_eq!(
                (unregistered.slot(), unregistered.peer_slot()),
                (slot(1), None)
            );
            assert!(named_by_peer(port, &[], Some(&[0xc1; 4][..])).names_unregistered_peer());
            assert_eq!(
                named_by_peer(named, &rows, Some(&[][..])),
                port,
                "an empty zid names no node"
            );
        }
    }

    /// The row an entity's statement makes splits its set against the session's table of peers
    /// once: a set of a port and a registered peer under the two conditions admits that peer on
    /// that port and no other registered one, and the table's slots are read off its rows. Turned
    /// red by `table_of` that reads no row, or `of_entity` that drops the rule.
    #[cfg(feature = "entity-link-rules")]
    #[test]
    fn an_entitys_row_reads_its_set_by_its_rule_against_the_table() {
        use wz_session_core::link_restriction::LinkRule;
        let row = |byte: u8, at: u8| {
            let mut row = PeerSlotRow {
                zid_len: 1,
                slot: at,
                ..PeerSlotRow::default()
            };
            row.zid[0] = byte;
            row
        };
        let rows = [row(0xc1, 9), row(0xc2, 10)];
        assert_eq!(table_of(&rows), (1 << 9) | (1 << 10));
        assert_eq!(table_of(&[]), 0);
        let rule = LinkRule::of_bits(LinkRule::PATH_AND_PEERS, false).expect("a rule");
        let set = LinkRestriction::only([1, 9]).expect("two slots");
        let made = of_entity(EntityLinks::ruled(set, rule), table_of(&rows));
        let port = FaceLink::of(slot(1));
        assert!(made.admits(port.with_peer(slot(9))));
        assert!(
            !made.admits(port.with_peer(slot(10))),
            "another registered peer"
        );
        assert!(made.admits(port.with_unregistered_peer()));
        assert!(
            !made.admits(FaceLink::of(slot(2)).with_peer(slot(9))),
            "another port"
        );
        assert!(
            of_set(set).admits(FaceLink::of(slot(2)).with_peer(slot(9))),
            "CONTROL: read with no rule, the peer's name alone admits it"
        );
        assert!(!refuses_rule(EntityLinks::ruled(set, rule)));
    }

    /// A set reaches the faces of its slots and no other; no set reaches every face. Turned red by
    /// a set kept as every link (`of_set`).
    #[test]
    fn a_set_reaches_the_faces_of_its_slots_alone() {
        let one = of_set(LinkRestriction::only([0]).expect("one slot"));
        assert!(one.admits(dialled()));
        assert!(!one.admits(FaceLink::of(slot(1))));
        assert!(!one.admits(FaceLink::UNNAMED));
        assert!(of_set(LinkRestriction::Any).admits(FaceLink::of(slot(1))));
    }

    /// A group's face is slot 32 and its row, and a group past the slots names none. Turned red
    /// by a numbering that counts the groups from another slot, or that names a slot past 63.
    #[cfg(feature = "group")]
    #[test]
    fn the_groups_are_numbered_from_slot_32_by_their_row() {
        assert_eq!(group(0).slot(), slot(32));
        assert_eq!(group(1).slot(), slot(33));
        assert_eq!(group(31).slot(), slot(63));
        assert_eq!(group(32).slot(), None, "a group past the slots names none");
        assert_eq!(group(usize::MAX).slot(), None);
    }

    /// A set reaches the groups whose slots it names and no other, and no set reaches every group,
    /// one past the slots too. Turned red by a group reached whatever its slot (`reaches_group`
    /// not asking the set), or by a group that names no slot reached by a set.
    #[cfg(feature = "group")]
    #[test]
    fn a_set_reaches_the_groups_whose_slots_it_names() {
        let first = of_set(LinkRestriction::only([32]).expect("one slot"));
        assert!(reaches_group(first, 0));
        assert!(!reaches_group(first, 1));
        assert!(!reaches_group(first, 32), "a group past the slots");
        let dial = of_set(LinkRestriction::only([0]).expect("one slot"));
        assert!(!reaches_group(dial, 0), "a unicast slot names no group");
        let any = of_set(LinkRestriction::Any);
        for row in [0, 1, 31, 32, usize::MAX] {
            assert!(reaches_group(any, row), "row {row}");
        }
    }

    /// A put that states a set goes by it, and one that states none by its publisher's set; no set
    /// on either side is every link. Turned red by a publisher's set that overrides the put's own,
    /// or one dropped for a put that states none.
    #[test]
    fn a_put_goes_by_its_own_set_else_by_its_publishers() {
        let dial = of_set(LinkRestriction::only([0]).expect("one slot"));
        let port = of_set(LinkRestriction::only([1]).expect("one slot"));
        let any = of_set(LinkRestriction::Any);
        assert_eq!(of_put(any, port), port, "the publisher's set");
        assert_eq!(of_put(dial, port), dial, "the put's own set");
        assert_eq!(of_put(dial, any), dial);
        assert!(states_no_set(of_put(any, any)));
        assert!(!states_no_set(dial));
    }

    /// A get walks the groups only where its set may reach one: every link, or a set that names a
    /// group's slot. Turned red by a test that reads the set's unicast slots as groups', or that
    /// never walks the groups for a set.
    #[cfg(all(feature = "query", feature = "group"))]
    #[test]
    fn a_get_walks_the_groups_only_where_its_set_names_one() {
        assert!(may_reach_a_group(of_set(LinkRestriction::Any)));
        let unicast = LinkRestriction::only([0, 1, 31]).expect("three slots");
        assert!(!may_reach_a_group(of_set(unicast)));
        for named in [32, 63] {
            let set = LinkRestriction::only([0, named]).expect("two slots");
            assert!(may_reach_a_group(of_set(set)), "slot {named}");
        }
    }

    /// A query's set is refused only where the session does not honour one, and a target node
    /// always. The CONTROL is the query that states nothing.
    #[cfg(feature = "query")]
    #[test]
    fn a_querys_set_is_refused_only_where_the_session_honours_none() {
        let one = LinkRestriction::only([1]).expect("one slot");
        assert_eq!(
            refused_of_query(&QueryAsk::PLAIN, || true),
            Ok(()),
            "CONTROL"
        );
        let limited = QueryAsk {
            links: one,
            ..QueryAsk::PLAIN
        };
        assert_eq!(refused_of_query(&limited, || false), Ok(()));
        assert_eq!(
            refused_of_query(&limited, || true),
            Err(StatementNotHonoured::Links)
        );
        #[cfg(not(feature = "get-to-peer"))]
        assert_eq!(
            refused_of_query(
                &QueryAsk {
                    target_peer: Some([0xc3].into()),
                    ..QueryAsk::PLAIN
                },
                || false
            ),
            Err(StatementNotHonoured::TargetPeer)
        );
    }
}

/// What a query addressed to one node is refused by, in every build that asks queries.
#[cfg(all(test, feature = "query"))]
mod query_target_refusals {
    use super::*;

    /// A query addressed to a node is asked where the build addresses gets (`get-to-peer`) and
    /// refused by name where it does not. Turned red by a refusal of an addressed query
    /// `get-to-peer` honours, or one that lets it through a build that cannot address it.
    #[test]
    fn a_query_to_a_node_is_refused_only_where_the_build_cannot_address_it() {
        let named = QueryAsk {
            target_peer: Some([0xc3, 0x01].into()),
            ..QueryAsk::PLAIN
        };
        let honoured = refused_of_query(&named, || false);
        if cfg!(feature = "get-to-peer") {
            assert_eq!(honoured, Ok(()), "addressed where the build can");
        } else {
            assert_eq!(honoured, Err(StatementNotHonoured::TargetPeer));
        }
        assert_eq!(
            refused_of_query(&QueryAsk::PLAIN, || true),
            Ok(()),
            "CONTROL: a query to every node"
        );
    }

    /// A query to a node that falls back to its groups is asked where the build addresses gets
    /// and joins groups, and refused by name otherwise; a fallback with no node named states
    /// nothing and is asked. Turned red by a fallback let through a build that joins no group
    /// (`refused_of_query`), or one refused where the build can ask it.
    #[test]
    fn a_fallback_to_the_groups_is_refused_where_the_build_joins_none() {
        use wz_session_core::peer_target::NodeFallback;
        let falls_back = QueryAsk {
            target_peer: Some([0xc3, 0x01].into()),
            node_fallback: NodeFallback::Groups,
            ..QueryAsk::PLAIN
        };
        let honoured = refused_of_query(&falls_back, || false);
        if cfg!(all(feature = "get-to-peer", feature = "group")) {
            assert_eq!(honoured, Ok(()), "asked where the build can");
        } else {
            assert_eq!(honoured, Err(StatementNotHonoured::TargetPeer));
        }
        let unnamed = QueryAsk {
            node_fallback: NodeFallback::Groups,
            ..QueryAsk::PLAIN
        };
        assert_eq!(
            refused_of_query(&unnamed, || false),
            Ok(()),
            "CONTROL: no node, no fallback read"
        );
    }

    /// A report of the sends link by link is asked where the build reports links, whether or not
    /// the session honours a set of links: the report restricts no link. Turned red by a report
    /// refused in the build that fills it (`refused_of_query`).
    #[cfg(feature = "link-report")]
    #[test]
    fn a_report_of_the_links_is_asked_where_the_build_reports_them() {
        use wz_session_core::link_report::{LinkOutcome, LinkReport};
        use wz_session_core::link_restriction::LinkSlot;
        use wz_session_core::session_zid::SessionZid;

        #[derive(Debug)]
        struct Nothing;
        impl LinkReport for Nothing {
            fn note(
                &self,
                _: Option<LinkSlot>,
                _: Option<&SessionZid>,
                _: LinkOutcome,
            ) -> Option<usize> {
                None
            }
            fn settle(&self, _: usize, _: LinkOutcome) {}
        }

        let stated = QueryAsk {
            link_report: Some(&Nothing),
            ..QueryAsk::PLAIN
        };
        assert_eq!(refused_of_query(&stated, || true), Ok(()));
        assert_eq!(refused_of_query(&stated, || false), Ok(()));
    }
}

/// What a publish's statements are refused by, in every build: the test build states each one
/// (`wz-session-core`'s `publish-statements`), and a build that reads none refuses each.
#[cfg(test)]
mod publish_refusals {
    use super::*;

    /// A publish's set is refused only where the session does not honour one, and only when it
    /// states one; the all-or-none form is refused where the session carries none out. The
    /// CONTROL is the publish that states nothing, never refused.
    #[test]
    fn a_publishs_set_is_refused_only_where_the_session_honours_none() {
        let one = LinkRestriction::only([1]).expect("one slot");
        let plain = PublishOptions::put();
        assert_eq!(
            refused_of_publish(&plain, || true, || true, || true),
            Ok(()),
            "CONTROL"
        );
        let limited = PublishOptions::put().with_links(one);
        #[cfg(feature = "link-sets")]
        assert_eq!(of_publish(&limited), one);
        assert_eq!(
            refused_of_publish(&limited, || true, || false, || false),
            Err(StatementNotHonoured::Links)
        );
        assert_eq!(
            refused_of_publish(
                &PublishOptions::put().with_atomic_tx(),
                || false,
                || false,
                || true
            ),
            Err(StatementNotHonoured::AtomicTx)
        );
    }

    /// The all-or-none form passes where the session carries it out, in a build that reads it;
    /// a build that reads none of the statements refuses it whatever the session says. Turned red
    /// by the form refused where the session carries it out.
    #[cfg(feature = "atomic-tx")]
    #[test]
    fn the_all_or_none_form_passes_where_the_session_carries_it_out() {
        let atomic = PublishOptions::put().with_atomic_tx();
        assert_eq!(
            refused_of_publish(&atomic, || true, || true, || false),
            Ok(())
        );
    }

    /// The set a session honours passes, as the retry a session carries out does, in a build that
    /// reads either statement; a build that reads neither refuses both whatever the session
    /// says. Turned red by a set or a retry refused where the session honours it.
    #[cfg(any(feature = "link-sets", feature = "admission-retry"))]
    #[test]
    fn a_statement_the_session_honours_passes() {
        // A build without `link-sets` refuses a set whatever the session says.
        #[cfg(feature = "link-sets")]
        {
            let one = LinkRestriction::only([1]).expect("one slot");
            let limited = PublishOptions::put().with_links(one);
            assert_eq!(
                refused_of_publish(&limited, || false, || true, || true),
                Ok(())
            );
        }
        let retried = PublishOptions::put().with_admission_retry(RETRY);
        assert_eq!(
            refused_of_publish(&retried, || true, || false, || true),
            Ok(())
        );
    }

    /// A retry is refused where the session does not carry one out, and a set of links the
    /// session refuses is named before it, in the order the statements are named. Turned red by a
    /// retry passed where the session refuses it, or by the order turned round.
    #[test]
    fn a_retry_is_refused_where_the_session_carries_none_out() {
        let retried = PublishOptions::put().with_admission_retry(RETRY);
        assert_eq!(
            refused_of_publish(&retried, || false, || true, || true),
            Err(StatementNotHonoured::AdmissionRetry)
        );
        let both = PublishOptions::put()
            .with_links(LinkRestriction::only([1]).expect("one slot"))
            .with_admission_retry(RETRY);
        assert_eq!(
            refused_of_publish(&both, || true, || true, || true),
            Err(StatementNotHonoured::Links)
        );
    }

    /// A bounded retry, as a publish states one.
    const RETRY: wz_session_core::admission_retry::AdmissionRetry =
        wz_session_core::admission_retry::AdmissionRetry {
            attempts: 2,
            delay_ms: 5,
        };
}

/// A publish addressed to one node, in every build that holds a publish's statements.
#[cfg(all(test, any(feature = "link-sets", feature = "publish-target")))]
mod target_tests {
    use super::*;

    /// A target is sent where the build carries one (`publish-target`) and refused by name where
    /// it does not; a publish that states nothing is refused nowhere. Turned red by a target a
    /// build without `publish-target` lets through to be sent to every face, or one a build with
    /// it refuses.
    #[test]
    fn a_target_is_refused_only_where_the_build_does_not_send_one() {
        let node = wz_session_core::session_zid::SessionZid::new(&[0xc7]).expect("a zid");
        let addressed = PublishOptions::put().with_target_peer(node);
        let answer = refused_of_publish(&addressed, || false, || false, || false);
        if cfg!(feature = "publish-target") {
            assert_eq!(answer, Ok(()));
        } else {
            assert_eq!(answer, Err(StatementNotHonoured::TargetPeer));
        }
        assert_eq!(
            refused_of_publish(&PublishOptions::put(), || true, || true, || true),
            Ok(()),
            "CONTROL"
        );
    }
}
