// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! Which faces an entity's set of links reaches (policy `entity-link-restriction`): the slot each
//! face of the session is numbered by, kept in the face's peer half from the face's making
//! ([`set_face_link`]), and the test every send to a face or a group, and every walk of the faces,
//! makes of a set.
//!
//! # The numbering
//!
//! The session core's ([`LinkSlot`]): a face that walks the session's connect list, the dial
//! role's and one dialled beside it to its own endpoint, is the slot of the connect row its link
//! reached, named as the link comes up ([`dialled`]), so a link to another row of the list is
//! another slot. A face taken off a port is the slot of the port's row in the list the session
//! listens on: the order the session was opened with, so a port that breaks renumbers none of the
//! others, and the faces one port takes share its slot. A group's face is the slot of the group's
//! row in the list of groups the session joins, so the same set names the same group across a
//! rejoin. A row past the build's limit on its kind names no slot, and neither does a face the
//! program attaches to an endpoint of no row (`attached`). Only an entity that states no set
//! reaches a face that names no slot.
//!
//! A build without `link-sets` keeps no slot: every face is unnamed, every row admits it, and the
//! engine refuses a set by name.

#[cfg(feature = "query")]
use wz_capi_port::StatementNotHonoured;
#[cfg(feature = "link-sets")]
use wz_session_core::link_restriction::{peer_slot_of, LinkSlot, PeerSlotRow, SlotKind};
use wz_session_core::link_restriction::{EntityLinks, FaceLink, LinkRestriction, RowLinks};
#[cfg(feature = "query")]
use wz_session_core::query_parts::QueryAsk;
#[cfg(feature = "query")]
use wz_session_core::timestamp_visibility::HIDES;

#[cfg(feature = "group")]
use super::group::NthGroup;
use super::registry::FaceRow;

/// The link of a face whose walk of the session's connect list reached the endpoint in `row`:
/// that row's slot, and none for a row past the build's connect rows. Named as the link comes
/// up, the row being known only then.
#[cfg(feature = "link-sets")]
pub(super) fn dialled(row: usize) -> FaceLink {
    FaceLink::of(LinkSlot::dial(row))
}

/// The link of a face taken off the port in `row` of the list the session listens on: that
/// row's slot, and none for a port past the build's listen rows.
#[cfg(feature = "listen")]
pub(super) fn taken(row: usize) -> FaceLink {
    #[cfg(feature = "link-sets")]
    {
        FaceLink::of(LinkSlot::listener(row))
    }
    #[cfg(not(feature = "link-sets"))]
    {
        let _ = row;
        FaceLink::UNNAMED
    }
}

/// The link of the face of the session's group `nth`: the slot of its row in the list of groups the
/// session joins, and none for a group past the build's groups.
#[cfg(feature = "group")]
pub(super) fn group(nth: NthGroup) -> FaceLink {
    #[cfg(feature = "link-sets")]
    {
        FaceLink::of(LinkSlot::group(nth.row()))
    }
    #[cfg(not(feature = "link-sets"))]
    {
        let _ = nth;
        FaceLink::UNNAMED
    }
}

/// The link of the group whose face lies at place `at` of the face table, for a report that has the
/// place alone: none for a place that is no group's.
#[cfg(all(
    feature = "group",
    any(feature = "link-report", feature = "call-cause")
))]
pub(super) fn group_at(at: usize) -> FaceLink {
    NthGroup::at_place(at).map_or(FaceLink::UNNAMED, group)
}

/// The slot `link` is numbered by, as a write the link did not take names it
/// (`SessionLinkActions::name_link_slot`): none in a build that numbers no link.
#[cfg(feature = "call-cause")]
pub(super) fn slot_of(link: FaceLink) -> Option<u8> {
    #[cfg(feature = "link-sets")]
    {
        link.slot().map(LinkSlot::get)
    }
    #[cfg(not(feature = "link-sets"))]
    {
        let _ = link;
        None
    }
}

/// The link of a face the program attaches to an endpoint of no row of the session's: none, so
/// only an entity that states no set reaches it. One dialled to a row of the session's own takes
/// that row's slot as its link comes up (`dialled`).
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

/// Whether `links` reaches the session's group `nth`: whether it names the group's slot, as a
/// face's is tested.
#[cfg(feature = "group")]
pub(super) fn reaches_group(links: RowLinks, nth: NthGroup) -> bool {
    links.admits(group(nth))
}

/// Whether `links` states no set: every link and every group, one no slot names among them.
#[cfg(any(feature = "push", feature = "group"))]
pub(super) fn states_no_set(links: RowLinks) -> bool {
    links.admits(FaceLink::UNNAMED)
}

/// Whether `links` may reach any group at all: every link, or a set that names a group's slot. A
/// get whose set names none ends with its links' legs, and walks no group.
#[cfg(all(feature = "query", feature = "group"))]
pub(super) fn may_reach_a_group(links: RowLinks) -> bool {
    #[cfg(feature = "link-sets")]
    {
        match links.restriction() {
            LinkRestriction::Any => true,
            LinkRestriction::Only(mask) => {
                let groups = wz_session_core::link_restriction::GROUP_SLOTS;
                (groups.start..groups.end).any(|slot| mask & (1u64 << slot) != 0)
            }
        }
    }
    #[cfg(not(feature = "link-sets"))]
    {
        let _ = links;
        true
    }
}

/// Whether `slot` is one the session numbers a link of its own by: a connect row's of the
/// `dials` it walks, a port's of the `ports` it listens on, a group's of the `groups` it joins.
/// A table of peers may give a node no such slot (`CoopConfig::peer_slots`), so that one bit of a
/// set never names two kinds of link.
#[cfg(feature = "link-sets")]
pub(super) fn numbered_by_session(
    slot: LinkSlot,
    dials: usize,
    ports: usize,
    groups: usize,
) -> bool {
    match slot.kind() {
        SlotKind::Dial(row) => usize::from(row) < dials,
        SlotKind::Listener(row) => usize::from(row) < ports,
        SlotKind::Group(row) => usize::from(row) < groups,
        SlotKind::Unnumbered => false,
    }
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

/// The slot of a face's link where a put with nothing of the session held reads it (`face_link` is
/// read under the session's lock): told as the link comes up, and read beside the node the face's
/// facts tell (`Session::narrow_kept`), as by a write the link did not take
/// (`Session::note_unsent_at`), and why the face's last link ended, which such a write is told once
/// the link is gone. Holds no slot in a build that numbers no link.
#[cfg(any(wz_kept_reports, feature = "call-cause"))]
pub(super) struct SlotWord {
    /// `0` for a link of no slot, else the slot's number and one.
    #[cfg(feature = "link-sets")]
    code: crate::atomic::AtomicU8,
    /// The kind of the cause the face's last link ended for, by its number, `0` where none was told,
    /// and the number its stack gave, told before the kind.
    #[cfg(feature = "call-cause")]
    ended: crate::atomic::AtomicU8,
    #[cfg(feature = "call-cause")]
    native: crate::atomic::AtomicU32,
}

#[cfg(any(wz_kept_reports, feature = "call-cause"))]
impl SlotWord {
    /// Of no link yet.
    pub(super) const fn new() -> Self {
        Self {
            #[cfg(feature = "link-sets")]
            code: crate::atomic::AtomicU8::new(0),
            #[cfg(feature = "call-cause")]
            ended: crate::atomic::AtomicU8::new(0),
            #[cfg(feature = "call-cause")]
            native: crate::atomic::AtomicU32::new(0),
        }
    }

    /// Tell that the face's link ended for `cause`, here and to the session, whose last end it is.
    #[cfg(feature = "call-cause")]
    pub(super) fn tell_end(
        &self,
        session: &wz_session_core::write_failure::LastEnd,
        cause: wz_session_core::link::LinkCause,
    ) {
        session.tell(slot_of(self.link()), cause);
        let native = cause.native.cast_unsigned();
        (self.native).store(native, crate::atomic::Ordering::Relaxed);
        (self.ended).store(cause.kind.code(), crate::atomic::Ordering::Release);
    }

    /// Why the face's last link ended ([`Self::tell_end`]), unstated where none did.
    #[cfg(feature = "call-cause")]
    pub(super) fn end(&self) -> wz_session_core::link::LinkCause {
        use wz_session_core::link::{LinkCause, LinkCauseKind};
        let kind = LinkCauseKind::from_code(self.ended.load(crate::atomic::Ordering::Acquire));
        let native = self.native.load(crate::atomic::Ordering::Relaxed);
        kind.map_or(LinkCause::UNSTATED, |kind| {
            LinkCause::new(kind, native.cast_signed())
        })
    }

    /// Tell that the face's link is `link`, which came up: how the one before it ended is told no
    /// more.
    pub(super) fn tell(&self, link: FaceLink) {
        #[cfg(feature = "call-cause")]
        self.ended.store(0, crate::atomic::Ordering::Release);
        #[cfg(feature = "link-sets")]
        self.code.store(
            link.slot().map_or(0, |slot| slot.get().wrapping_add(1)),
            crate::atomic::Ordering::Release,
        );
        #[cfg(not(feature = "link-sets"))]
        let _ = link;
    }

    /// The face's link, by its slot alone.
    pub(super) fn link(&self) -> FaceLink {
        #[cfg(feature = "link-sets")]
        {
            let code = self.code.load(crate::atomic::Ordering::Acquire);
            FaceLink::of(code.checked_sub(1).and_then(LinkSlot::new))
        }
        #[cfg(not(feature = "link-sets"))]
        {
            FaceLink::UNNAMED
        }
    }
}

/// Say the link of the face whose row is `row`: what its peer's messages are heard through and
/// what it is told by. Nothing in a build that keeps no slot.
pub(super) fn set_face_link(row: &mut FaceRow, link: FaceLink) {
    #[cfg(feature = "link-sets")]
    row.peer.set_face_link(link);
    #[cfg(not(feature = "link-sets"))]
    let _ = (row, link);
}

/// What this engine refuses of a query's statements, by name, in the order
/// [`StatementNotHonoured::of_query`] names them: a set of links where `refuses_links` says the
/// session does not honour one (a build without `link-sets` always), asked only of a query that
/// states a set; then a target node in a build without `get-to-peer`, and a target's fallback to
/// its groups in a build that joins none; then a report of the sends link by link in a build
/// without `link-report`, whose asks can hold one where another crate of the graph builds the
/// session core's `link-report`; then a get that asks to see no timestamp in a build that hides
/// none (`HIDES`). A target is a zid by its type, so one that names no node's
/// identity cannot be stated.
#[cfg(feature = "query")]
pub(super) fn refused_of_query(
    query: &QueryAsk<'_>,
    refuses_links: impl FnOnce() -> bool,
) -> Result<(), StatementNotHonoured> {
    #[cfg(feature = "link-sets")]
    let links_refused = {
        let stated = query.link_statement();
        (stated.is_restricted() && refuses_links()) || refuses_rule(stated)
    };
    // A rule is read where the rows keep a set (`entity-link-rules` is `link-sets`'), so a build
    // that keeps none reads the set alone.
    #[cfg(not(feature = "link-sets"))]
    let links_refused = {
        let _ = refuses_links;
        query.links.is_restricted()
    };
    if links_refused {
        return Err(StatementNotHonoured::Links);
    }
    if cfg!(not(feature = "get-to-peer")) && query.target_peer.is_some() {
        return Err(StatementNotHonoured::TargetPeer);
    }
    // A node no link reaches is asked of its groups only where the session joins groups: a build
    // without them would ask nobody, which is not what the call stated.
    if cfg!(not(feature = "group"))
        && query.target_peer.is_some()
        && query.node_fallback.falls_back()
    {
        return Err(StatementNotHonoured::TargetPeer);
    }
    if cfg!(not(feature = "link-report")) && query.states_link_report() {
        return Err(StatementNotHonoured::LinkReport);
    }
    // Said by the Rust `QueryOptions` alone: no get options of the C ABIs state the choice, so no C
    // program meets this refusal.
    if !HIDES && query.expose_timestamp.chosen() == Some(false) {
        return Err(StatementNotHonoured::HiddenTimestamp);
    }
    Ok(())
}

/// What this engine refuses of the node a snapshot of the tokens is addressed to, by name: any
/// node in a build without `get-to-peer`, or where the session cannot ask one node's link alone
/// (`asks_one` false).
#[cfg(feature = "liveliness-get")]
pub(super) fn refused_of_snapshot(
    node: Option<&wz_session_core::session_zid::SessionZid>,
    asks_one: bool,
) -> Result<(), StatementNotHonoured> {
    if cfg!(feature = "get-to-peer") && asks_one {
        return Ok(());
    }
    StatementNotHonoured::of_tokens(node)
}

/// A snapshot's node is refused where the build addresses no get, or the session asks no link
/// apart, and a snapshot of every link never is. Turned red by a node let through where it would be
/// dropped (`refused_of_snapshot`), or refused where the build asks it.
#[cfg(all(test, feature = "liveliness-get"))]
#[test]
fn a_snapshots_node_is_refused_where_no_link_is_asked_apart() {
    let node = wz_session_core::session_zid::SessionZid::from([0xc3, 0x01]);
    let refused = Err(StatementNotHonoured::TargetPeer);
    let honoured = if cfg!(feature = "get-to-peer") {
        Ok(())
    } else {
        refused
    };
    assert_eq!(refused_of_snapshot(Some(&node), true), honoured);
    assert_eq!(refused_of_snapshot(Some(&node), false), refused);
    for asks_one in [false, true] {
        assert_eq!(refused_of_snapshot(None, asks_one), Ok(()));
    }
}

#[cfg(all(test, feature = "link-sets"))]
mod tests {
    use super::*;

    fn slot(n: u8) -> Option<LinkSlot> {
        LinkSlot::new(n)
    }

    fn listen_row(row: usize) -> Option<LinkSlot> {
        LinkSlot::listener(row)
    }

    /// A face that dialled is the slot of the connect row it reached, a port's faces the slot of
    /// the port's row, and a row past the build's and a face the program attaches name none.
    /// Turned red by one slot for every dialled face, or by a numbering of the session's own.
    #[cfg(feature = "listen")]
    #[test]
    fn the_faces_are_numbered_by_the_row_their_link_came_from() {
        use wz_session_core::caps::{MAX_ADMIN_LOCATORS, MAX_STATIC_CONNECT};
        assert_eq!(dialled(0).slot(), LinkSlot::dial(0));
        if MAX_STATIC_CONNECT > 1 {
            assert_eq!(dialled(1).slot(), LinkSlot::dial(1));
            assert_ne!(dialled(1).slot(), dialled(0).slot(), "a row of its own");
        }
        assert_eq!(
            dialled(MAX_STATIC_CONNECT).slot(),
            None,
            "past the connect rows"
        );
        assert_eq!(taken(0).slot(), listen_row(0));
        assert_eq!(
            taken(MAX_ADMIN_LOCATORS).slot(),
            None,
            "past the listen rows"
        );
        assert_eq!(taken(usize::MAX).slot(), None);
        assert_eq!(attached(), FaceLink::UNNAMED);
    }

    /// The slots the session numbers its own links by are those of the connect rows it walks, of
    /// the ports it listens on and of the groups it joins, and no other: a slot past its rows of
    /// a kind is free for a peer. Turned red by a judge that numbers more rows than the session
    /// has, or one connect row for every dial.
    #[cfg(all(feature = "listen", feature = "group"))]
    #[test]
    fn the_session_numbers_its_connect_rows_its_ports_and_its_groups_alone() {
        use wz_session_core::caps::{MAX_ADMIN_LOCATORS, MAX_STATIC_CONNECT};
        let numbered = |slot: Option<LinkSlot>| {
            numbered_by_session(slot.expect("a slot of the build"), 1, 1, 1)
        };
        assert!(numbered(LinkSlot::dial(0)), "the connect row's");
        assert!(numbered(listen_row(0)), "the port's");
        assert!(numbered(LinkSlot::group(0)), "the group's");
        if MAX_STATIC_CONNECT > 1 {
            assert!(!numbered(LinkSlot::dial(1)), "past the connect rows");
        }
        if MAX_ADMIN_LOCATORS > 1 {
            assert!(!numbered(listen_row(1)), "past the ports");
        }
        assert!(!numbered_by_session(
            LinkSlot::dial(0).expect("a slot"),
            0,
            0,
            0
        ));
        let groups = wz_session_core::link_restriction::GROUP_SLOTS;
        if let Some(past) = LinkSlot::new(groups.end) {
            assert!(!numbered_by_session(past, 8, 8, 8), "a slot of no kind");
        }
    }

    /// A face is named by the slot the table gives its peer, and by none for a peer no row names or
    /// no peer; its own slot is kept. Turned red by a naming that drops the face's own slot, or
    /// that compares the zid as given.
    #[test]
    fn a_face_is_named_by_its_peers_row() {
        let mut row = PeerSlotRow {
            zid_len: 4,
            slot: 63,
            ..PeerSlotRow::default()
        };
        row.zid[..4].copy_from_slice(&[0xc1; 4]);
        let rows = [row];
        let port = FaceLink::of(listen_row(0));
        let named = named_by_peer(port, &rows, Some(&[0xc1, 0xc1, 0xc1, 0xc1, 0][..]));
        assert_eq!((named.slot(), named.peer_slot()), (port.slot(), slot(63)));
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
                (port.slot(), None)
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
        let rows = [row(0xc1, 63), row(0xc2, 62)];
        assert_eq!(table_of(&rows), (1 << 63) | (1 << 62));
        assert_eq!(table_of(&[]), 0);
        let rule = LinkRule::of_bits(LinkRule::PATH_AND_PEERS, false).expect("a rule");
        let at_port = listen_row(0).expect("a port's slot");
        let set = LinkRestriction::only([at_port.get(), 63]).expect("two slots");
        let made = of_entity(EntityLinks::ruled(set, rule), table_of(&rows));
        let port = FaceLink::of(Some(at_port));
        assert!(made.admits(port.with_peer(slot(63))));
        assert!(
            !made.admits(port.with_peer(slot(62))),
            "another registered peer"
        );
        assert!(made.admits(port.with_unregistered_peer()));
        assert!(
            !made.admits(FaceLink::of(listen_row(1)).with_peer(slot(63))),
            "another port"
        );
        assert!(
            of_set(set).admits(FaceLink::of(listen_row(1)).with_peer(slot(63))),
            "CONTROL: read with no rule, the peer's name alone admits it"
        );
        assert!(!refuses_rule(EntityLinks::ruled(set, rule)));
    }

    /// A set reaches the faces of its slots and no other; no set reaches every face. Of two
    /// faces that dialled two rows of one connect list, a set of the second row's slot reaches the
    /// second alone. Turned red by a set kept as every link (`of_set`), or one slot for every
    /// dialled face (`dialled`).
    #[test]
    fn a_set_reaches_the_faces_of_its_slots_alone() {
        let one = of_set(LinkRestriction::only([0]).expect("one slot"));
        assert!(one.admits(dialled(0)));
        assert!(!one.admits(FaceLink::of(listen_row(0))));
        assert!(!one.admits(FaceLink::UNNAMED));
        assert!(of_set(LinkRestriction::Any).admits(FaceLink::of(listen_row(0))));
        if wz_session_core::caps::MAX_STATIC_CONNECT > 1 {
            let second = LinkSlot::dial(1).expect("a second connect row").get();
            let second = of_set(LinkRestriction::only([second]).expect("one slot"));
            assert!(second.admits(dialled(1)), "the endpoint it picked");
            assert!(!second.admits(dialled(0)), "the other endpoint of the list");
        }
    }

    /// A group's face is the slot of its row, and a group past the build's groups names none.
    /// Turned red by a numbering of the engine's own.
    #[cfg(feature = "group")]
    #[test]
    fn the_groups_are_numbered_by_their_row() {
        use wz_session_core::caps::MAX_SESSION_GROUPS;
        let slot = |row| group(NthGroup::of_config(row)).slot();
        for row in 0..MAX_SESSION_GROUPS {
            assert_eq!(slot(row), LinkSlot::group(row), "group {row}");
        }
        assert_eq!(
            slot(MAX_SESSION_GROUPS),
            None,
            "a group past the slots names none"
        );
        assert_eq!(slot(usize::MAX), None);
    }

    /// A report that has a group by the place of its face alone names the slot of the group's row:
    /// the first group's place, past the dial role's, is the first group slot, and a place before
    /// the groups' names none. Turned red by the place read as the row (`group_at`), which names the
    /// slot of the next group.
    #[cfg(all(feature = "group", feature = "link-report"))]
    #[test]
    fn a_group_named_by_its_place_is_the_slot_of_its_row() {
        use super::super::group::FIRST_GROUP_PLACE;
        for row in 0..wz_session_core::caps::MAX_SESSION_GROUPS {
            assert_eq!(
                group_at(FIRST_GROUP_PLACE + row).slot(),
                LinkSlot::group(row),
                "group {row}"
            );
        }
        assert_eq!(
            group_at(0).slot(),
            None,
            "CONTROL: the dial role's place names no group"
        );
    }

    /// A set reaches the groups whose slots it names and no other, and no set reaches every group,
    /// one past the slots too. Turned red by a group reached whatever its slot (`reaches_group`
    /// not asking the set), or by a group that names no slot reached by a set.
    #[cfg(feature = "group")]
    #[test]
    fn a_set_reaches_the_groups_whose_slots_it_names() {
        use wz_session_core::caps::MAX_SESSION_GROUPS;
        let first_slot = LinkSlot::group(0).expect("a group's slot").get();
        let first = of_set(LinkRestriction::only([first_slot]).expect("one slot"));
        let reaches_group = |links, row| reaches_group(links, NthGroup::of_config(row));
        assert!(reaches_group(first, 0));
        assert!(!reaches_group(first, 1));
        assert!(
            !reaches_group(first, MAX_SESSION_GROUPS),
            "a group past the slots"
        );
        let dial = of_set(LinkRestriction::only([0]).expect("one slot"));
        assert!(!reaches_group(dial, 0), "a unicast slot names no group");
        let any = of_set(LinkRestriction::Any);
        for row in [0, 1, MAX_SESSION_GROUPS, usize::MAX] {
            assert!(reaches_group(any, row), "row {row}");
        }
    }

    /// A get walks the groups only where its set may reach one: every link, or a set that names a
    /// group's slot. Turned red by a test that reads the set's unicast slots as groups', or that
    /// never walks the groups for a set.
    #[cfg(all(feature = "query", feature = "group"))]
    #[test]
    fn a_get_walks_the_groups_only_where_its_set_names_one() {
        assert!(may_reach_a_group(of_set(LinkRestriction::Any)));
        use wz_session_core::caps::MAX_SESSION_GROUPS;
        let groups = wz_session_core::link_restriction::GROUP_SLOTS;
        let port = listen_row(0).expect("a port's slot").get();
        let unicast = LinkRestriction::only([0, port]).expect("two slots");
        assert!(!may_reach_a_group(of_set(unicast)));
        if let Some(past) = LinkSlot::new(groups.end) {
            let peer = LinkRestriction::only([0, past.get()]).expect("two slots");
            assert!(!may_reach_a_group(of_set(peer)), "a slot past the groups");
        }
        for row in [0, MAX_SESSION_GROUPS - 1] {
            let named = LinkSlot::group(row).expect("a group's slot").get();
            let set = LinkRestriction::only([0, named]).expect("two slots");
            assert!(may_reach_a_group(of_set(set)), "group {row}");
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
        for node_fallback in [NodeFallback::Groups, NodeFallback::GroupsEveryMember] {
            let falls_back = QueryAsk {
                target_peer: Some([0xc3, 0x01].into()),
                node_fallback,
                ..QueryAsk::PLAIN
            };
            let honoured = refused_of_query(&falls_back, || false);
            if cfg!(all(feature = "get-to-peer", feature = "group")) {
                assert_eq!(
                    honoured,
                    Ok(()),
                    "asked where the build can: {node_fallback:?}"
                );
            } else {
                assert_eq!(
                    honoured,
                    Err(StatementNotHonoured::TargetPeer),
                    "{node_fallback:?}"
                );
            }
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

    /// A get that asks to see no timestamp is asked where the build hides one and refused by name
    /// where it shows every one; a get that asks to see them is asked in both. Turned red by a
    /// choice a build cannot keep let through (`refused_of_query`).
    #[test]
    fn a_get_that_hides_timestamps_is_refused_only_where_the_build_shows_all() {
        use wz_session_core::timestamp_visibility::ExposeTimestamp;
        let choosing = |expose| {
            let query = QueryAsk {
                expose_timestamp: ExposeTimestamp::Chosen(expose),
                ..QueryAsk::PLAIN
            };
            refused_of_query(&query, || false)
        };
        let hidden = if HIDES {
            Ok(())
        } else {
            Err(StatementNotHonoured::HiddenTimestamp)
        };
        assert_eq!(choosing(false), hidden);
        assert_eq!(choosing(true), Ok(()), "CONTROL: a get shown them");
    }

    /// A report of the sends link by link is asked where the build reports links, whether or not
    /// the session honours a set of links: the report restricts no link. Turned red by a report
    /// refused in the build that fills it (`refused_of_query`).
    #[cfg(feature = "link-report")]
    #[test]
    fn a_report_of_the_links_is_asked_where_the_build_reports_them() {
        use wz_session_core::link_report::{LinkOutcome, LinkReport, ReportRef};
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
            link_report: Some(ReportRef::of(&Nothing)),
            ..QueryAsk::PLAIN
        };
        assert_eq!(refused_of_query(&stated, || true), Ok(()));
        assert_eq!(refused_of_query(&stated, || false), Ok(()));
    }
}
