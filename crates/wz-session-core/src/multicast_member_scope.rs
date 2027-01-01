// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
//
//! Open-debt item 913 — the declarations each member of a multicast group hands this node's
//! session, kept apart member by member.
//!
//! A group session's observer holds what the group declared to it in one table per kind, keyed
//! by the declaration's id, as a unicast session's holds what its one peer declared. On a group
//! the ids are each member's own: two zenoh-pico sessions on one group number their entities
//! from the same counter, so both declare their first subscriber under one id, and one member's
//! undeclaration then retracts the other's subscriber. zenoh-pico keeps a write filter's target
//! by the declaration's id AND its peer
//! (`vendor/zenoh-pico/src/net/filtering.c` @
//! `_z_filter_target_t target = {.decl_id = msg->id, .peer = (uintptr_t)peer};`), and drops every
//! target of a peer whose connection drops (`_Z_INTEREST_MSG_TYPE_CONNECTION_DROPPED`).
//!
//! Here the observer's rows are keyed by both too: every record a member sent reaches the observer
//! under the member's tag, the subscriber, queryable and token ids of it with the tag, and the address
//! it spoke from, in the high half (`scope`), and the keyexpr ids read and bound under it
//! ([`crate::wire_id::sender_peer_key`]). Upstream numbers an entity in 32 bits, so the low half
//! is the id whole. The rows are the one record of what a member declared: when it leaves, the
//! observer walks them by the member's tag ([`MemberRows`]) and is handed the undeclaration of
//! each, as zenoh-pico drops a peer's resources with the peer
//! (`vendor/zenoh-pico/src/transport/peer.c` @ `_z_resource_slist_free(&src->_remote_resources);`).
//!
//! What a member may hold of one kind is what the table its rows are in lets one peer hold. Its
//! keyexprs are `MAX_MEMBER_KEYEXPRS` at most (`past_member_keyexprs`), which a build may put at
//! every id there is: the rows the group's face shares among its members are then the bound, of which
//! each takes its part as a peer with a face of its own does ([`crate::row_pool`]).

use crate::driver_loop::InPlaceRecord;
use crate::wire_id::{id_sender, member_ids, ADDRESS_SHIFT, MEMBER_IDS_END, MEMBER_SHIFT};

/// Read `declare` as the member tagged `sender`, or a link's one peer (0), declared it: the subscriber, queryable or token id
/// it names put under the tag where the walk that read it holds it, and one that names no id to
/// scope (a keyexpr's, which its readers scope; an entity said by its key, whose id is 0, held under
/// the tag by `MappingSpaces::sourced`) left as it is.
pub(crate) fn scope(sender: u64, declare: &mut wz_codecs::declare::DeclareView<'_>) {
    use wz_codecs::declare::DeclareViewVariant as V;
    let id = match &mut declare.body {
        V::CodecZenohDeclSubscriber(d) => &mut d.id,
        V::CodecZenohUndeclSubscriber(u) => &mut u.id,
        V::CodecZenohDeclQueryable(d) => &mut d.id,
        V::CodecZenohUndeclQueryable(u) => &mut u.id,
        V::CodecZenohDeclToken(d) => &mut d.id,
        V::CodecZenohUndeclToken(u) => &mut u.id,
        _ => return,
    };
    // Narrowed as upstream narrows it, so no id a sender names reaches another's rows, nor reads as
    // one a member of a group is held under.
    let raw = *id & u64::from(u32::MAX);
    *id = if raw == 0 {
        0
    } else {
        crate::wire_id::sender_entity_id(sender, raw)
    };
}

/// Whether a keyexpr `key` declared by the member whose tag is in it is one more than the member
/// may hold beside `held`, the keys the session's one alias table of the group has bound. A key
/// of a link's one peer is of no member, and reads no row of the table: `held` is not asked for.
#[inline]
pub(crate) fn past_member_keyexprs<I: Iterator<Item = u64>>(
    key: u64,
    held: impl FnOnce() -> I,
) -> bool {
    // No member declares one more than every id, so no row is read to count them.
    !EVERY_ID && past_keyexprs(key, crate::caps::MAX_MEMBER_KEYEXPRS, held)
}

/// The most keyexpr ids a member may hold and still be refused one: it names a key by every `u16`
/// but zero.
const REFUSED_PAST: usize = 65_534;
const _: () = assert!(REFUSED_PAST + 1 == u16::MAX as usize);

/// Whether a member may hold a key under every id it has.
const EVERY_ID: bool = crate::caps::MAX_MEMBER_KEYEXPRS > REFUSED_PAST;

/// [`past_member_keyexprs`] of a member that may hold `most`.
#[inline]
fn past_keyexprs<I: Iterator<Item = u64>>(key: u64, most: usize, held: impl FnOnce() -> I) -> bool {
    // Each address of a member has names of its own.
    let sender = key >> ADDRESS_SHIFT;
    if sender == 0 {
        return false;
    }
    core::hint::cold_path();
    held()
        .filter(|other| other >> ADDRESS_SHIFT == sender && *other != key)
        .count()
        >= most
}

/// A kind of declaration a member's departure retracts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum DeclKind {
    /// A subscriber.
    Subscriber,
    /// A queryable.
    Queryable,
    /// A liveliness token.
    Token,
    /// A keyexpr, by the member's own id: retracted under the member's tag.
    Keyexpr,
}

impl DeclKind {
    /// The kind a departure retracts after this one.
    const fn next(self) -> Option<Self> {
        match self {
            Self::Subscriber => Some(Self::Queryable),
            Self::Queryable => Some(Self::Token),
            Self::Token => Some(Self::Keyexpr),
            Self::Keyexpr => None,
        }
    }
}

/// Which of a member's rows a walk takes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Takes {
    Every,
    /// Its tokens an ask that went out was for, and no word of it said since ([`MemberRows::asked_of`]).
    Asked,
    /// Those, and its tokens on any other key that may be over (the same).
    Unsaid,
    /// Its subscribers and queryables such an ask was for, as its tokens, and those of a life that may be
    /// over ([`MemberRows::rest_of`]).
    Rest,
    /// Those of a life that may be over ([`MemberRows::former_of`]).
    Former,
    /// The same as the life they are of ended, with the keys it named ([`MemberRows::ended_of`]).
    Ended,
}

impl Takes {
    /// Whether the row of a declaration of `kind` that states `said` is one of them.
    fn takes(
        self,
        kind: crate::declare::remote::DeclKind,
        said: crate::declare::remote::RowSaid,
    ) -> bool {
        use crate::declare::remote::{DeclKind, Word};
        let marks = said.marks(kind);
        let asked = matches!(marks.word, Word::Asked | Word::Again);
        match self {
            Self::Every => true,
            Self::Asked => kind == DeclKind::Token && asked,
            Self::Unsaid => kind == DeclKind::Token && marks.word != Word::Sure,
            Self::Rest => kind != DeclKind::Token && (asked || marks.former()),
            Self::Former | Self::Ended => marks.former(),
        }
    }
}

/// The walk of what a group's member that left still has declared in the tables of the group's
/// session, kind by kind (its subscribers, its queryables, its tokens, its keyexprs), each kind's
/// ids in ascending order. It holds nothing of the tables: each is asked for the next, so the
/// retraction of one is handed before the next is read.
#[derive(Debug, Clone, Copy)]
pub struct MemberRows {
    kind: Option<DeclKind>,
    /// The least id the kind's next row may have.
    from: u64,
    /// The ids of the walk: from this one to [`Self::end`].
    start: u64,
    end: u64,
    takes: Takes,
}

impl MemberRows {
    /// The tokens of the member tagged `sender` that its answer to the ask that is out is the end of: it is
    /// whole, and left them out. Of an answer that says each of its tokens again, on whatever key
    /// (`every`), each it is not sure to have; of any other, those on a key it was asked for on.
    #[cold]
    pub const fn asked_of(sender: u64, every: bool) -> Self {
        Self {
            takes: if every { Takes::Unsaid } else { Takes::Asked },
            ..Self::of(sender)
        }
    }

    /// The subscribers and queryables of the member tagged `sender` that its answer to the ask that is
    /// out is the end of, as [`Self::asked_of`] its tokens: those on a key it was asked for on, and with
    /// them each of a life that may be over, as none of them is told to anyone to be taken back. Any other
    /// stands until its node says so, or its life is over.
    #[cold]
    pub const fn rest_of(sender: u64) -> Self {
        Self {
            takes: Takes::Rest,
            ..Self::of(sender)
        }
    }

    /// What the member tagged `sender` declared in a life of its that is over.
    #[cold]
    pub const fn former_of(sender: u64) -> Self {
        Self {
            takes: Takes::Former,
            ..Self::of(sender)
        }
    }

    /// [`Self::former_of`] as the node says that it is in another life, which names no key by what that one
    /// did.
    #[cold]
    pub const fn ended_of(sender: u64) -> Self {
        Self {
            takes: Takes::Ended,
            ..Self::of(sender)
        }
    }

    /// The rows of the member tagged `sender` (`MulticastPeerLost::sender`): none for 0, the tag
    /// of a group that keeps no member apart.
    pub const fn of(sender: u64) -> Self {
        let ids = member_ids(sender);
        let (start, end) = (*ids.start(), *ids.end());
        Self {
            kind: if sender == 0 {
                None
            } else {
                Some(DeclKind::Subscriber)
            },
            from: start,
            start,
            end,
            takes: Takes::Every,
        }
    }

    /// The rows of every member, for a group whose link is gone.
    pub const fn of_every_member() -> Self {
        let start = 1 << MEMBER_SHIFT;
        Self {
            kind: Some(DeclKind::Subscriber),
            from: start,
            start,
            end: MEMBER_IDS_END - 1,
            takes: Takes::Every,
        }
    }

    /// How many tokens `tables` hold of the member tagged `sender`.
    #[cold]
    pub fn tokens_of<P: crate::bounded::Storage>(
        sender: u64,
        tables: &crate::peer_tables::PeerTables<P>,
    ) -> usize {
        let mut rows = Self::of(sender);
        rows.kind = rows.kind.map(|_| DeclKind::Token);
        let token = |row: &Retraction| row.kind == DeclKind::Token;
        core::iter::from_fn(|| rows.next_in(tables).filter(token)).count()
    }

    /// The next declaration `tables` still hold of the walk's.
    pub fn next_in<P: crate::bounded::Storage>(
        &mut self,
        tables: &crate::peer_tables::PeerTables<P>,
    ) -> Option<Retraction> {
        use crate::declare::remote::DeclKind as Table;
        loop {
            let kind = self.kind?;
            let table = match kind {
                DeclKind::Subscriber => Some(Table::Subscriber),
                DeclKind::Queryable => Some(Table::Queryable),
                DeclKind::Token => Some(Table::Token),
                DeclKind::Keyexpr => None,
            };
            let ids = self.from..=self.end;
            let next = match table {
                Some(table) => {
                    tables.least_row(table, ids, &mut |said| self.takes.takes(table, said))
                }
                // An ask is for none of them.
                None if !matches!(self.takes, Takes::Every | Takes::Ended) => None,
                None => tables.least_alias(ids),
            };
            if let Some(id) = next {
                self.from = id.saturating_add(1);
                return Some(Retraction { kind, id });
            }
            self.kind = kind.next();
            self.from = self.start;
        }
    }
}

/// The undeclaration of one declaration a member that left still held.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Retraction {
    kind: DeclKind,
    /// The id its row is held under, the member's tag in the high half.
    id: u64,
}

impl Retraction {
    /// Of the token the rows hold under `id`, which its member declares another by now.
    pub const fn of_token(id: u64) -> Self {
        Self {
            kind: DeclKind::Token,
            id,
        }
    }

    /// Hand `hand` the undeclaration as a record the member sent, its Declare as a frame read in
    /// place carries one: the id-only form, with no extension.
    pub fn lend(self, hand: impl FnOnce(InPlaceRecord<'_, '_>)) {
        let declare = self.declare();
        hand(
            InPlaceRecord::of_frame(
                crate::driver_loop::RecordView::Declare(&declare),
                true,
                0,
                crate::qos::Priority::DEFAULT,
            )
            .sent_by(id_sender(self.id)),
        );
    }

    fn declare(self) -> wz_codecs::declare::DeclareView<'static> {
        use wz_codecs::declare::DeclareViewVariant as V;
        use wz_codecs::wire_const;
        let id = self.id;
        let body = match self.kind {
            DeclKind::Subscriber => {
                V::CodecZenohUndeclSubscriber(wz_codecs::undecl_subscriber::UndeclSubscriberView {
                    header: wire_const::D_MID_UNDECL_SUBSCRIBER,
                    id,
                    extensions: Default::default(),
                    wire_expr: Default::default(),
                })
            }
            DeclKind::Queryable => {
                V::CodecZenohUndeclQueryable(wz_codecs::undecl_queryable::UndeclQueryableView {
                    header: wire_const::D_MID_UNDECL_QUERYABLE,
                    id,
                    extensions: Default::default(),
                    wire_expr: Default::default(),
                })
            }
            DeclKind::Token => V::CodecZenohUndeclToken(wz_codecs::undecl_token::UndeclTokenView {
                header: wire_const::D_MID_UNDECL_TOKEN,
                id,
                extensions: Default::default(),
                wire_expr: Default::default(),
            }),
            DeclKind::Keyexpr => {
                V::CodecZenohUndeclKexpr(wz_codecs::undecl_kexpr::UndeclKexprView {
                    header: wire_const::D_MID_UNDECL_KEXPR,
                    id: id & u64::from(u32::MAX),
                    extensions: Default::default(),
                })
            }
        };
        wz_codecs::declare::DeclareView {
            body,
            ..Default::default()
        }
    }
}

// Every test reads a member's declarations as the group's walk lends them.
#[cfg(test)]
mod tests {
    use super::*;
    use crate::id_map::{FixedIdMap, IdMap};
    use crate::wire_id::sender_entity_id;
    use alloc::vec::Vec;

    /// The lent Declare a frame read in place carries for `declare`.
    fn lent_wire(declare: &crate::transport_profile::owned::DeclareOwned) -> Vec<u8> {
        declare
            .try_as_borrowed()
            .expect("a borrowed view")
            .encode_to_vec()
    }

    /// The id the subscriber `id` reaches the observer under from the member tagged `sender`.
    fn subscriber_from(sender: u64, id: u64) -> u64 {
        let wire = lent_wire(&fx::stamped(fx::declare(fx::decl_subscriber(
            id,
            0,
            Some("demo/mc/**"),
        ))));
        let mut view = wz_codecs::declare::DeclareView::decode(
            &mut sce_forge_runtime::codec::SceCursor::new(&wire),
        )
        .expect("it decodes");
        scope(sender, &mut view);
        match view.body {
            wz_codecs::declare::DeclareViewVariant::CodecZenohDeclSubscriber(d) => d.id,
            other => panic!("a subscriber's Declare reads as {other:?}"),
        }
    }

    /// One id two members declare reaches the observer as two, an id past 32 bits as the 32 the
    /// member's rows hold it under, so none reaches another member's, and an id of 0 as sent.
    /// Turned red by an id scoped by no tag, or one whose high bits are kept.
    #[test]
    fn an_id_reaches_the_observer_under_its_members_tag() {
        assert_eq!(subscriber_from(1, 2), sender_entity_id(1, 2));
        assert_eq!(subscriber_from(3, 2), sender_entity_id(3, 2));
        assert_eq!(
            subscriber_from(1, sender_entity_id(3, 2)),
            sender_entity_id(1, 2),
            "no id names another member's row"
        );
        assert_eq!(subscriber_from(1, 0), 0, "0 names no id");
    }

    /// The least id a walk has not passed is found whatever the order the table answers in, and an
    /// id before the walk's place or of another member is none of it. Turned red by a walk that
    /// takes the first id it meets, or one whose range leaves out either end.
    #[test]
    fn a_walk_finds_the_least_id_it_has_not_passed() {
        let id = sender_entity_id;
        let first = |rows: &MemberRows, held: &[u64]| {
            let mut table = FixedIdMap::<(), 8>::default();
            for id in held {
                table.bind(*id, ()).expect("room for the row");
            }
            table
                .least(rows.from..=rows.end, |_| true)
                .map(|(id, _)| id)
        };
        let mut rows = MemberRows::of(2);
        let held = [id(2, 900), id(1, 3), id(2, 400), id(3, 1), id(2, 700)];
        assert_eq!(first(&rows, &held), Some(id(2, 400)));
        rows.from = id(2, 401);
        assert_eq!(first(&rows, &held), Some(id(2, 700)));
        rows.from = id(2, 690);
        assert_eq!(first(&rows, &held), Some(id(2, 700)));
        let last = id(2, u64::from(u32::MAX));
        rows.from = last;
        assert_eq!(first(&rows, &held), None);
        assert_eq!(first(&rows, &[last, id(3, 0)]), Some(last));
        assert_eq!(first(&rows, &[id(3, 0)]), None, "none past the end");
        assert_eq!(first(&rows, &[]), None);
    }

    /// A member's keyexprs are counted by its tag: at its bound one more is past it, while one it
    /// holds is declared again, another member's is admitted, and a link's one peer is held to no
    /// member's bound, its table not read. Turned red by a count that reads every row, one that
    /// counts the key declared again, or one that asks for the rows of sender 0.
    #[test]
    fn a_members_keyexprs_are_counted_by_its_tag() {
        const MOST: usize = 16;
        let most = MOST as u64;
        let key = sender_entity_id;
        let held = || (1..=most).map(|id| key(1, id));
        assert!(past_keyexprs(key(1, most + 1), MOST, held));
        assert!(!past_keyexprs(key(1, 1), MOST, held), "a held id again");
        assert!(!past_keyexprs(key(2, 1), MOST, held), "another member's");
        let unread = || -> core::iter::Empty<u64> { panic!("the table is read") };
        assert!(
            !past_keyexprs(key(0, most + 1), MOST, unread),
            "a link's one peer is no member"
        );
        if crate::caps::MAX_MEMBER_KEYEXPRS >= usize::from(u16::MAX) {
            assert!(
                !past_member_keyexprs(key(1, most + 1), unread),
                "a member that may declare every id is not counted"
            );
        } else {
            let held = || (1..=u64::from(u16::MAX)).map(|id| key(1, id));
            assert!(past_member_keyexprs(key(1, 1 << 16), held));
        }
    }

    /// A record walk handed a member's tag hands each record under it, a subscriber's Declare by
    /// its id scoped by the member; handed none, the same payload's record comes as it lies,
    /// untagged. Turned red by a walk that hands a member's record past its tag
    /// (`EachRecord::sender` not answered for `Some`), or one that scopes without one.
    #[cfg(feature = "rx-control")]
    #[test]
    fn a_walk_handed_a_members_tag_scopes_its_declare_under_it() {
        use crate::driver_loop::{EventSink, IterationEvent, LentWalk};
        let payload = lent_wire(&fx::stamped(fx::declare(fx::decl_subscriber(
            2,
            0,
            Some("demo/mc/**"),
        ))));
        let tag = 5;
        let mut seen: Vec<(u64, Option<u64>)> = Vec::new();
        {
            let mut sink = |event: IterationEvent<'_, '_>| {
                if let IterationEvent::InPlace(record) = event {
                    let id = record.declare().and_then(|declare| match &declare.body {
                        wz_codecs::declare::DeclareViewVariant::CodecZenohDeclSubscriber(d) => {
                            Some(d.id)
                        }
                        _ => None,
                    });
                    seen.push((record.sender(), id));
                }
            };
            for member in [Some(tag), None] {
                #[cfg(all(feature = "transport-stats", feature = "alloc"))]
                let mut count = |_: &crate::network_message::RecordClass<'_>| {};
                let mut walk = LentWalk::new(
                    crate::ext_admit::ChainRules::BUILD,
                    &payload,
                    true,
                    1,
                    crate::qos::Priority::DEFAULT,
                    false,
                    #[cfg(feature = "transport-stats")]
                    &mut count,
                )
                .with_member(member);
                sink.walk_lent(&mut walk).expect("the payload walks");
            }
        }
        assert_eq!(
            seen,
            [(tag, Some(sender_entity_id(tag, 2))), (0, Some(2))],
            "the member's record scoped and tagged, the record of none as it lies"
        );
    }

    /// An id wider than an entity's 32 bits is read narrowed, as upstream reads it, from a member and
    /// from a link's one peer alike: past them lies the tag of a group's member, under which a table
    /// counts what one peer holds and finds what it declared. The CONTROL is the id that is no wider.
    /// Turned red by a link's ids handed as they lie (`EachRecord::sender` of a `LentWalk`), or a
    /// width kept where the id under it is 0 (`scope`).
    #[cfg(feature = "rx-control")]
    #[test]
    fn an_id_past_the_width_of_one_names_no_other_sender() {
        use crate::driver_loop::{EventSink, IterationEvent, LentWalk};
        const TAG: u64 = 5;
        let read = |member: Option<u64>, id: u64| {
            let payload = lent_wire(&fx::stamped(fx::declare(fx::decl_token(
                id,
                0,
                Some("demo/mc/alive"),
            ))));
            let mut seen = None;
            let mut sink = |event: IterationEvent<'_, '_>| {
                if let IterationEvent::InPlace(record) = event {
                    seen = record
                        .declare()
                        .and_then(crate::declare::remote::declared_id);
                }
            };
            #[cfg(all(feature = "transport-stats", feature = "alloc"))]
            let mut count = |_: &crate::network_message::RecordClass<'_>| {};
            let mut walk = LentWalk::new(
                crate::ext_admit::ChainRules::BUILD,
                &payload,
                true,
                1,
                crate::qos::Priority::DEFAULT,
                false,
                #[cfg(feature = "transport-stats")]
                &mut count,
            )
            .with_member(member);
            sink.walk_lent(&mut walk).expect("the payload walks");
            seen
        };
        let held = [Some(TAG), None]
            .map(|member| [2, (9 << 32) | 2, 9 << 32].map(|id| read(member, id).expect("a token")));
        let of = crate::wire_id::sender_entity_id(TAG, 2);
        assert_eq!(held, [[of, of, 0], [2, 2, 0]]);
    }

    /// A walk that may stop ends before the next record once the session's sink takes no other,
    /// answered as stopped; one that may not reads the payload to its end. CONTROL a session that
    /// takes another is handed both. Turned red by a walk that does not ask the session's sink
    /// whether it takes another (`walk_lent_payload`'s `may_stop && !on_event.takes_another()`).
    #[cfg(all(feature = "rx-control", feature = "rx-in-place",))]
    #[test]
    fn a_walk_of_a_payload_stops_where_the_sessions_sink_says() {
        use crate::driver_loop::{EventSink, InPlaceRecord, IterationEvent, LentWalk};
        struct Session {
            records: usize,
            takes: bool,
        }
        impl EventSink for Session {
            fn event(&mut self, _: IterationEvent<'_, '_>) {}
            fn record(&mut self, _: InPlaceRecord<'_, '_>) {
                self.records += 1;
            }
            fn takes_another(&mut self) -> bool {
                self.takes
            }

            fn takes_units(&mut self, _begun: bool) {}
        }
        let mut payload = lent_wire(&fx::stamped(fx::declare(fx::decl_subscriber(
            2,
            0,
            Some("demo/mc/a"),
        ))));
        payload.extend(lent_wire(&fx::stamped(fx::declare(fx::decl_subscriber(
            3,
            0,
            Some("demo/mc/b"),
        )))));
        let walked = |takes: bool, may_stop: bool| {
            let mut session = Session { records: 0, takes };
            #[cfg(all(feature = "transport-stats", feature = "alloc"))]
            let mut count = |_: &crate::network_message::RecordClass<'_>| {};
            let mut walk = LentWalk::new(
                crate::ext_admit::ChainRules::BUILD,
                &payload,
                true,
                1,
                crate::qos::Priority::DEFAULT,
                may_stop,
                #[cfg(feature = "transport-stats")]
                &mut count,
            );
            let (read, stopped) = session.walk_lent(&mut walk).expect("the payload walks");
            (session.records, read < payload.len(), stopped)
        };
        assert_eq!(
            walked(false, true),
            (1, true, true),
            "a session that takes no other record ends the walk after the first"
        );
        assert_eq!(
            walked(false, false),
            (2, false, false),
            "a walk that may not stop reads the payload to its end"
        );
        assert_eq!(
            walked(true, true),
            (2, false, false),
            "CONTROL: a session that takes another"
        );
    }

    /// The sink of a step that reads nothing passes a payload over: no record of it is lent, so the
    /// walk's counter counts none, and the walk answers the payload read whole and not stopped.
    /// CONTROL the same payload walked into a sink of the provided walk, which counts both records.
    /// Turned red by an `Unread::walk_lent` that walks the payload as the provided walk does.
    #[cfg(all(
        feature = "rx-control",
        feature = "transport-stats",
        feature = "reassembly",
    ))]
    #[test]
    fn a_step_that_reads_nothing_lends_no_record_of_a_payload() {
        use crate::driver_loop::{EventSink, IterationEvent, LentWalk, Unread};
        let mut payload = lent_wire(&fx::stamped(fx::declare(fx::decl_subscriber(
            2,
            0,
            Some("demo/mc/a"),
        ))));
        payload.extend(lent_wire(&fx::stamped(fx::declare(fx::decl_subscriber(
            3,
            0,
            Some("demo/mc/b"),
        )))));
        let counted = |sink: &mut dyn EventSink| {
            let mut records = 0_usize;
            let walked = {
                let mut count = |_: &crate::network_message::RecordClass<'_>| records += 1;
                let mut walk = LentWalk::new(
                    crate::ext_admit::ChainRules::BUILD,
                    &payload,
                    true,
                    1,
                    crate::qos::Priority::DEFAULT,
                    false,
                    &mut count,
                );
                sink.walk_lent(&mut walk).expect("the payload walks")
            };
            (records, walked)
        };
        assert_eq!(
            counted(&mut Unread),
            (0, (payload.len(), false)),
            "a step that reads nothing lends no record and passes the payload over whole"
        );
        assert_eq!(
            counted(&mut |_: IterationEvent<'_, '_>| {}),
            (2, (payload.len(), false)),
            "CONTROL: the provided walk lends and counts both records"
        );
    }

    /// The one fragment stage rejoins a group member's chain and a link's alike, by the face it is
    /// handed: a member's completed chain is named to the sink ahead of its record, a link's comes
    /// with its record alone; a chain that does not decode is reported for a link's face and not for
    /// a member's. Turned red by a stage that names no source ahead of the records (`if let
    /// Some(sender) = source` in `rejoin_fragment`) or reports a decode error whatever the face
    /// (`filter(|_| reports_decode_error)`).
    #[cfg(all(feature = "rx-control", feature = "reassembly",))]
    #[test]
    fn one_stage_rejoins_a_members_chain_and_a_links_by_the_face_it_is_handed() {
        use crate::driver_loop::{
            rejoin_fragment, ChainFace, DriverLoopOutcome, EventSink, IterationEvent,
        };
        use crate::reassembly_dispatch::{Fragment, ReassemblyConfig, ReassemblyDispatcher};
        use crate::session_zid::SessionZid;
        #[derive(Debug, PartialEq)]
        enum Seen {
            Source(SessionZid),
            Declare,
            DecodeError,
        }
        fn staged(
            reasm: &mut ReassemblyDispatcher<2, 256>,
            first_sn: u64,
            message: &[u8],
            source: Option<SessionZid>,
            reports_decode_error: bool,
            sink: &mut dyn EventSink,
        ) {
            let (head, tail) = message.split_at(message.len() / 2);
            for (sn, more, payload) in [(first_sn, 1, head), (first_sn + 1, 0, tail)] {
                #[cfg(all(feature = "transport-stats", feature = "alloc"))]
                let mut count = |_: &crate::network_message::RecordClass<'_>| {};
                let face = ChainFace::new(
                    crate::ext_admit::ChainRules::BUILD,
                    source,
                    reports_decode_error,
                    #[cfg(all(feature = "transport-stats", feature = "alloc"))]
                    &mut count,
                );
                let fragment = Fragment {
                    peer_key: &[1, 0, 0, 0],
                    reliable: true,
                    sn,
                    more,
                    payload,
                    priority: crate::qos::Priority::DEFAULT,
                    markers: crate::extfragment::FragmentMarkers::NONE,
                };
                let plan = reasm.plan(&fragment);
                rejoin_fragment(
                    reasm,
                    fragment,
                    plan,
                    crate::sn::mask_from_res(0x02),
                    0,
                    face,
                    sink,
                );
            }
        }
        let message = lent_wire(&fx::stamped(fx::declare(fx::decl_subscriber(
            2,
            0,
            Some("demo/mc/**"),
        ))));
        // The keyexpr's last byte cut off: its length says more than the chain holds.
        let cut = message
            .get(..message.len() - 1)
            .expect("a message of bytes");
        let sender = SessionZid::from_array([0x5A; 8]);
        let mut reasm: ReassemblyDispatcher<2, 256> =
            ReassemblyDispatcher::new(ReassemblyConfig::new(2, 5_000));
        let mut seen: Vec<Seen> = Vec::new();
        let mut sink = |event: IterationEvent<'_, '_>| match event {
            IterationEvent::MulticastSource(id) => seen.push(Seen::Source(id)),
            IterationEvent::InPlace(record) if record.declare().is_some() => {
                seen.push(Seen::Declare)
            }
            IterationEvent::Poll(DriverLoopOutcome::ParseError(_)) => seen.push(Seen::DecodeError),
            _ => {}
        };
        staged(&mut reasm, 1, &message, Some(sender), false, &mut sink);
        staged(&mut reasm, 3, &message, None, true, &mut sink);
        staged(&mut reasm, 5, cut, Some(sender), false, &mut sink);
        staged(&mut reasm, 7, cut, None, true, &mut sink);
        assert_eq!(
            seen,
            [
                Seen::Source(sender),
                Seen::Declare,
                Seen::Declare,
                Seen::Source(sender),
                Seen::DecodeError,
            ],
            "a member's chain named ahead of its record, a link's alone; a decode error told \
             for the link's face only"
        );
    }
}
