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
//! [`MemberDeclarations`] does both for the observer, which sees no peer: each member is given a
//! tag when it is admitted, every subscriber, queryable and token id the member declares or
//! retracts reaches the observer with the tag in its high half ([`MemberDeclarations::scope`]),
//! and when the member leaves, an undeclaration of each id it still holds is made
//! ([`MemberDeclarations::retracted`]). Both upstreams number an entity in 32 bits, so the
//! low half holds every id a member can send; an id past it is left as sent.
//!
//! Where the group's records are lent, the keyexprs a member declares are the member's too: every
//! record it sent reaches the observer under its tag, by which the session's one alias table of
//! the group binds and reads the member's keyexpr ids, and the ids it still holds are unbound when
//! it leaves, as zenoh-pico drops a peer's resources with the peer
//! (`vendor/zenoh-pico/src/transport/peer.c` @ `_z_resource_slist_free(&src->_remote_resources);`).
//! A member holds at most `MAX_MEMBER_KEYEXPRS` of them, in rows of its own, so one member cannot
//! take the room of the others.
//!
//! The subscriber, queryable and token ids a member holds are rows of its own too, one column of
//! each kind, `MAX_REMOTE_DECLS` rows each: what one peer may hold open to a session of one kind,
//! and a member is one peer. Neither upstream bounds them: zenoh-pico keeps each peer's
//! declarations in a list of the session that grows with each
//! (`vendor/zenoh-pico/src/session/interest.c` @
//! `zn->_remote_declares = _z_declare_data_slist_push_empty(zn->_remote_declares);`), and zenoh in a
//! map that grows (`zenoh/src/api/session.rs` @
//! `pub(crate) remote_subscribers: HashMap<SubscriberId, KeyExpr<'static>>,`). A declaration of
//! one more new id of a kind is refused: its record reaches the observer with no declaration, so
//! no table holds one the member's departure would not retract, and the observer counts it with
//! the refusals of that kind's table, as one past the table's own room.

/// The tags a dispatcher hands its members, from 1, so no member's scoped id is a raw one.
#[derive(Debug)]
pub(crate) struct MemberTags {
    next: u64,
}

impl MemberTags {
    pub(crate) const fn new() -> Self {
        Self { next: 1 }
    }

    /// The next member's declarations, under a tag no live member holds while fewer than 2^32
    /// members have come and gone.
    pub(crate) fn admit(&mut self) -> MemberDeclarations {
        let tag = self.next;
        self.next = if tag >= u64::from(u32::MAX) {
            1
        } else {
            tag.saturating_add(1)
        };
        MemberDeclarations {
            tag,
            held: [HeldIds::new(), HeldIds::new(), HeldIds::new()],
            keyexprs: MemberKeyexprs::new(),
        }
    }
}

/// One member's declarations as the session's observer holds them: the member's tag and the
/// raw ids it still has declared, per kind.
#[derive(Debug)]
pub(crate) struct MemberDeclarations {
    tag: u64,
    /// The raw ids the member holds declared, one column of each kind at its index of
    /// [`DeclKind::HELD`], the order the member's departure retracts them in.
    held: [HeldIds; 3],
    keyexprs: MemberKeyexprs,
}

/// The raw ids of one kind one member holds declared, in ascending order, in rows of its own.
#[derive(Debug)]
struct HeldIds {
    ids: [u32; crate::caps::MAX_REMOTE_DECLS],
    held: usize,
}

impl HeldIds {
    const fn new() -> Self {
        Self {
            ids: [0; crate::caps::MAX_REMOTE_DECLS],
            held: 0,
        }
    }

    fn held(&self) -> &[u32] {
        self.ids.get(..self.held).unwrap_or_default()
    }

    /// Note that the member declared `id`: `false` for a new id with every row held, which is
    /// not noted. A redeclared id is held already.
    #[cfg(all(
        feature = "codec-frame",
        feature = "codec-join",
        feature = "codec-close",
        feature = "storage-profile"
    ))]
    fn declare(&mut self, id: u32) -> bool {
        let at = match self.held().binary_search(&id) {
            Ok(_) => return true,
            Err(at) => at,
        };
        // The rows from the id's place to the first free one, which is past the held ones: none
        // when every row is held.
        let Some(rows) = self.ids.get_mut(at..=self.held) else {
            return false;
        };
        rows.rotate_right(1);
        if let Some(row) = rows.first_mut() {
            *row = id;
        }
        // Below the rows' count, as the row just taken says.
        self.held = self.held.saturating_add(1);
        true
    }

    /// Note that the member retracted `id`; an id it does not hold has nothing to let go of.
    #[cfg(all(
        feature = "codec-frame",
        feature = "codec-join",
        feature = "codec-close",
        feature = "storage-profile"
    ))]
    fn undeclare(&mut self, id: u32) {
        let Ok(at) = self.held().binary_search(&id) else {
            return;
        };
        if let Some(rows) = self.ids.get_mut(at..self.held) {
            rows.rotate_left(1);
        }
        self.held = self.held.saturating_sub(1);
    }
}

/// The keyexpr ids one member holds declared, in rows of its own.
#[derive(Debug)]
struct MemberKeyexprs {
    ids: [crate::wire_id::ExprId; crate::caps::MAX_MEMBER_KEYEXPRS],
    held: usize,
}

impl MemberKeyexprs {
    const fn new() -> Self {
        Self {
            ids: [0; crate::caps::MAX_MEMBER_KEYEXPRS],
            held: 0,
        }
    }

    fn held(&self) -> &[crate::wire_id::ExprId] {
        self.ids.get(..self.held).unwrap_or_default()
    }

    /// Note that the member declared `id`: `false` for a new id with every row held, which is
    /// not noted. A redeclared id is held already.
    #[cfg(all(
        feature = "codec-frame",
        feature = "codec-join",
        feature = "codec-close",
        feature = "storage-profile"
    ))]
    fn declare(&mut self, id: crate::wire_id::ExprId) -> bool {
        if self.held().contains(&id) {
            return true;
        }
        let Some(row) = self.ids.get_mut(self.held) else {
            return false;
        };
        *row = id;
        // Below the rows' count, as the row just taken says.
        self.held = self.held.saturating_add(1);
        true
    }

    /// Note that the member retracted `id`.
    #[cfg(all(
        feature = "codec-frame",
        feature = "codec-join",
        feature = "codec-close",
        feature = "storage-profile"
    ))]
    fn undeclare(&mut self, id: crate::wire_id::ExprId) {
        let held = self.ids.get_mut(..self.held).unwrap_or_default();
        let Some((&mut last, before)) = held.split_last_mut() else {
            return;
        };
        // The last id held takes the row of the one retracted, which the scan hands back.
        if last != id {
            let Some(row) = before.iter_mut().find(|held| **held == id) else {
                return;
            };
            *row = last;
        }
        self.held = self.held.saturating_sub(1);
    }
}

/// A declaration of a new id a member made past the ids it may hold of its kind
/// (`MemberDeclarations::scope_lent`).
#[cfg(all(
    feature = "codec-frame",
    feature = "codec-join",
    feature = "codec-close",
    feature = "storage-profile"
))]
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum PastBound {
    /// A keyexpr past `MAX_MEMBER_KEYEXPRS`: no alias is bound for it, and the record is handed
    /// on marked so for the alias table to count.
    Keyexpr,
    /// A subscriber, queryable or token past `MAX_REMOTE_DECLS`, by the kind of the observer's
    /// table: the record is handed on refused, with no declaration for any table to take, since
    /// the member's departure could not retract it, and the observer counts it with that table's
    /// refusals.
    Entity(crate::declare::remote::DeclKind),
}

impl MemberDeclarations {
    /// The tag the member's records reach the observer under.
    #[cfg(all(
        feature = "codec-frame",
        feature = "codec-join",
        feature = "codec-close",
        feature = "storage-profile"
    ))]
    pub(crate) const fn tag(&self) -> u64 {
        self.tag
    }

    /// `id` under this member's tag; an id 0 (a retraction that names its key instead) or one
    /// past 32 bits is left as it is.
    fn scoped(&self, id: u64) -> u64 {
        if id == 0 || id > u64::from(u32::MAX) {
            id
        } else {
            (self.tag << 32) | id
        }
    }

    /// Note that this member declared (`declared`) or retracted the raw id `raw` of `kind`, and
    /// answer the id it reaches the observer under; `None` for an id that is not scoped (0, or
    /// past 32 bits), which is left as sent, and a refusal for a new id past the kind's rows.
    /// Gated as its one caller, `Self::scope_lent`.
    #[cfg(all(
        feature = "codec-frame",
        feature = "codec-join",
        feature = "codec-close",
        feature = "storage-profile"
    ))]
    fn note(&mut self, kind: DeclKind, raw: u64, declared: bool) -> Result<Option<u64>, PastBound> {
        let Ok(id) = u32::try_from(raw) else {
            return Ok(None);
        };
        // A keyexpr is held in the member's own table (`MemberKeyexprs`), by its own id under the
        // member's tag, and is not an entity id this scopes.
        let Some((at, table)) = kind.column().filter(|_| id != 0) else {
            return Ok(None);
        };
        let Some(column) = self.held.get_mut(at) else {
            return Ok(None);
        };
        if !declared {
            column.undeclare(id);
        } else if !column.declare(id) {
            return Err(PastBound::Entity(table));
        }
        Ok(Some((self.tag << 32) | raw))
    }

    /// Whether the member holds anything a departure retracts: an entity id, or, where its
    /// records are lent, a keyexpr id.
    pub(crate) fn owes_retractions(&self) -> bool {
        if !self.keyexprs.held().is_empty() {
            return true;
        }
        self.held.iter().any(|column| !column.held().is_empty())
    }

    /// Put the subscriber, queryable or token id of one Declare read where its frame lies under
    /// this member's tag: a copy of it with the id scoped, the raw id kept declared, or the
    /// declaration as it lies for one this does not scope. A keyexpr the member declares or
    /// retracts is noted, and one of a new id past the ids it may hold of its kind is refused.
    #[cfg(all(
        feature = "codec-frame",
        feature = "codec-join",
        feature = "codec-close",
        feature = "storage-profile"
    ))]
    pub(crate) fn scope_lent<'f>(
        &mut self,
        declare: &wz_codecs::declare::DeclareView<'f>,
    ) -> Result<Option<wz_codecs::declare::DeclareView<'f>>, PastBound> {
        use crate::wire_id::declared_expr_id;
        use wz_codecs::declare::DeclareViewVariant as V;
        let (kind, raw, declared) = match &declare.body {
            V::CodecZenohDeclSubscriber(d) => (DeclKind::Subscriber, d.id, true),
            V::CodecZenohUndeclSubscriber(u) => (DeclKind::Subscriber, u.id, false),
            V::CodecZenohDeclQueryable(d) => (DeclKind::Queryable, d.id, true),
            V::CodecZenohUndeclQueryable(u) => (DeclKind::Queryable, u.id, false),
            V::CodecZenohDeclToken(d) => (DeclKind::Token, d.id, true),
            V::CodecZenohUndeclToken(u) => (DeclKind::Token, u.id, false),
            V::CodecZenohDeclKexpr(d) => {
                return if self.keyexprs.declare(declared_expr_id(d.id)) {
                    Ok(None)
                } else {
                    Err(PastBound::Keyexpr)
                };
            }
            V::CodecZenohUndeclKexpr(u) => {
                self.keyexprs.undeclare(declared_expr_id(u.id));
                return Ok(None);
            }
            _ => return Ok(None),
        };
        let Some(scoped_id) = self.note(kind, raw, declared)? else {
            return Ok(None);
        };
        let mut scoped = declare.clone();
        match &mut scoped.body {
            V::CodecZenohDeclSubscriber(d) => d.id = scoped_id,
            V::CodecZenohUndeclSubscriber(u) => u.id = scoped_id,
            V::CodecZenohDeclQueryable(d) => d.id = scoped_id,
            V::CodecZenohUndeclQueryable(u) => u.id = scoped_id,
            V::CodecZenohDeclToken(d) => d.id = scoped_id,
            V::CodecZenohUndeclToken(u) => u.id = scoped_id,
            _ => {}
        }
        Ok(Some(scoped))
    }

    /// An undeclaration of every subscriber, queryable and token the member still holds, by its
    /// scoped id, and, where its records are lent, of every keyexpr it holds, by its own id under
    /// its tag: what the session's observer is handed when the member leaves.
    pub(crate) fn retracted(&self) -> impl Iterator<Item = Retraction> + '_ {
        let entity = move |kind: DeclKind, id: u64| Retraction {
            kind,
            id: self.scoped(id),
            sender: self.tag,
        };
        let entities =
            DeclKind::HELD
                .into_iter()
                .zip(&self.held)
                .flat_map(move |(kind, column)| {
                    column
                        .held()
                        .iter()
                        .map(move |&id| entity(kind, u64::from(id)))
                });
        entities.chain(self.keyexprs.held().iter().map(move |&id| Retraction {
            kind: DeclKind::Keyexpr,
            id: u64::from(id),
            sender: self.tag,
        }))
    }
}

/// The three kinds of declaration a member's id is scoped in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum DeclKind {
    /// A subscriber.
    Subscriber,
    /// A queryable.
    Queryable,
    /// A liveliness token.
    Token,
    /// A keyexpr, by the member's own id: retracted lent, under the member's tag.
    Keyexpr,
}

impl DeclKind {
    /// The kinds a member's ids are held of, in the order its departure retracts them: the column
    /// of each in `MemberDeclarations::held` is its index here.
    const HELD: [Self; 3] = [Self::Subscriber, Self::Queryable, Self::Token];

    /// The column of `MemberDeclarations::held` an id of this kind is held in, its index of
    /// [`Self::HELD`], and the kind of the observer's table it is counted in when it is refused;
    /// `None` for a keyexpr, which the member's own rows hold.
    #[cfg(all(
        feature = "codec-frame",
        feature = "codec-join",
        feature = "codec-close",
        feature = "storage-profile"
    ))]
    const fn column(self) -> Option<(usize, crate::declare::remote::DeclKind)> {
        use crate::declare::remote::DeclKind as Table;
        match self {
            Self::Subscriber => Some((0, Table::Subscriber)),
            Self::Queryable => Some((1, Table::Queryable)),
            Self::Token => Some((2, Table::Token)),
            Self::Keyexpr => None,
        }
    }
}

/// The undeclaration of one declaration a member that left still held, by the id it reached the
/// session's observer under, handed over lent (`Self::lent`) as the group's records are.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Retraction {
    kind: DeclKind,
    id: u64,
    /// The tag of the member that held it, which the lent form is handed under.
    sender: u64,
}

impl Retraction {
    /// The undeclaration as the lent Declare a frame read in place would hand over: the id-only
    /// form, with no extension.
    #[cfg(all(
        feature = "codec-frame",
        feature = "codec-join",
        feature = "codec-close",
        feature = "storage-profile"
    ))]
    pub(crate) fn lent(self) -> wz_codecs::declare::DeclareView<'static> {
        use wz_codecs::declare::DeclareViewVariant as V;
        use wz_codecs::wire_const;
        let body = match self.kind {
            DeclKind::Subscriber => {
                V::CodecZenohUndeclSubscriber(wz_codecs::undecl_subscriber::UndeclSubscriberView {
                    header: wire_const::D_MID_UNDECL_SUBSCRIBER,
                    id: self.id,
                    extensions: Default::default(),
                })
            }
            DeclKind::Queryable => {
                V::CodecZenohUndeclQueryable(wz_codecs::undecl_queryable::UndeclQueryableView {
                    header: wire_const::D_MID_UNDECL_QUERYABLE,
                    id: self.id,
                    extensions: Default::default(),
                })
            }
            DeclKind::Token => V::CodecZenohUndeclToken(wz_codecs::undecl_token::UndeclTokenView {
                header: wire_const::D_MID_UNDECL_TOKEN,
                id: self.id,
                extensions: Default::default(),
            }),
            DeclKind::Keyexpr => {
                V::CodecZenohUndeclKexpr(wz_codecs::undecl_kexpr::UndeclKexprView {
                    header: wire_const::D_MID_UNDECL_KEXPR,
                    id: self.id,
                    extensions: Default::default(),
                })
            }
        };
        wz_codecs::declare::DeclareView {
            body,
            ..Default::default()
        }
    }

    /// The tag of the member that held it, which its lent form is handed under.
    #[cfg(all(
        feature = "codec-frame",
        feature = "codec-join",
        feature = "codec-close",
        feature = "storage-profile"
    ))]
    pub(crate) const fn sender(self) -> u64 {
        self.sender
    }
}

// Every test reads a member's declarations as the group's walk lends them.
#[cfg(all(
    test,
    feature = "codec-frame",
    feature = "codec-join",
    feature = "codec-close",
    feature = "storage-profile"
))]
mod tests {
    use super::*;
    use alloc::vec::Vec;

    /// The id the subscriber, queryable or token declaration (or retraction) `declare` reaches
    /// the observer under once `member` scopes it; `None` for one it does not scope.
    #[cfg(all(
        feature = "codec-frame",
        feature = "codec-join",
        feature = "codec-close",
        feature = "storage-profile"
    ))]
    fn scope_one(
        member: &mut MemberDeclarations,
        declare: crate::transport_profile::owned::DeclareOwned,
    ) -> Option<u64> {
        use wz_codecs::declare::DeclareViewVariant as V;
        let wire = lent_wire(&declare);
        let view = wz_codecs::declare::DeclareView::decode(
            &mut sce_forge_runtime::codec::SceCursor::new(&wire),
        )
        .expect("it decodes");
        let scoped = member
            .scope_lent(&view)
            .expect("within the member's bound")?;
        match &scoped.body {
            V::CodecZenohDeclSubscriber(d) => Some(d.id),
            V::CodecZenohUndeclSubscriber(u) => Some(u.id),
            V::CodecZenohDeclQueryable(d) => Some(d.id),
            V::CodecZenohUndeclQueryable(u) => Some(u.id),
            V::CodecZenohDeclToken(d) => Some(d.id),
            V::CodecZenohUndeclToken(u) => Some(u.id),
            _ => None,
        }
    }

    #[cfg(all(
        feature = "codec-frame",
        feature = "codec-join",
        feature = "codec-close",
        feature = "storage-profile"
    ))]
    fn subscriber(id: u64) -> crate::transport_profile::owned::DeclareOwned {
        crate::declare_build::build_declare_subscriber(
            crate::policy::DeclareQosExt::Stamped,
            id,
            0,
            Some("demo/mc/**"),
        )
        .expect("the subscriber builds")
    }

    /// Two members that declare one id reach the observer under two, and the one that leaves
    /// retracts only its own.
    #[cfg(all(
        feature = "codec-frame",
        feature = "codec-join",
        feature = "codec-close",
        feature = "storage-profile"
    ))]
    #[test]
    fn two_members_one_id_stay_two_declarations() {
        let mut tags = MemberTags::new();
        let mut first = tags.admit();
        let mut second = tags.admit();
        let from_first = scope_one(&mut first, subscriber(2)).expect("scoped");
        let from_second = scope_one(&mut second, subscriber(2)).expect("scoped");
        assert_ne!(
            from_first, from_second,
            "one id from two members must reach the observer as two"
        );
        let retracted: Vec<u64> = first.retracted().map(|retraction| retraction.id).collect();
        assert_eq!(
            retracted,
            [from_first],
            "the leaving member retracts its own declaration and nothing else"
        );
    }

    /// A retracted keyexpr id leaves the ids held, the last one taking its row, and an id not
    /// held changes nothing. Turned red by a retraction that drops the last id in place of the
    /// one retracted, or one that counts an id it does not hold.
    #[cfg(all(
        feature = "codec-frame",
        feature = "codec-join",
        feature = "codec-close",
        feature = "storage-profile"
    ))]
    #[test]
    fn a_retracted_keyexpr_leaves_the_others_held() {
        let mut keyexprs = MemberKeyexprs::new();
        let ids = [4, 5, 6];
        let held = ids.len().min(crate::caps::MAX_MEMBER_KEYEXPRS);
        for id in ids.iter().take(held) {
            assert!(keyexprs.declare(*id));
        }
        assert_eq!(
            keyexprs.held(),
            ids.get(..held).unwrap_or_default(),
            "CONTROL"
        );
        if held < ids.len() {
            return;
        }
        keyexprs.undeclare(9);
        assert_eq!(keyexprs.held(), [4, 5, 6], "an id not held changes nothing");
        keyexprs.undeclare(4);
        assert_eq!(keyexprs.held(), [6, 5], "the last takes the first's row");
        keyexprs.undeclare(5);
        assert_eq!(keyexprs.held(), [6], "the last held goes from the end");
        keyexprs.undeclare(6);
        keyexprs.undeclare(6);
        assert!(keyexprs.held().is_empty(), "none held, none retracted");
    }

    /// A member's undeclaration ends what it holds, so its departure retracts nothing twice.
    #[cfg(all(
        feature = "codec-frame",
        feature = "codec-join",
        feature = "codec-close",
        feature = "storage-profile"
    ))]
    #[test]
    fn an_undeclared_id_is_not_retracted_again() {
        let mut member = MemberTags::new().admit();
        let declared = scope_one(&mut member, subscriber(2));
        let undeclared = scope_one(
            &mut member,
            crate::declare_build::build_undeclare_subscriber(
                crate::policy::DeclareQosExt::Stamped,
                2,
            ),
        );
        assert_eq!(undeclared, declared);
        assert!(member.retracted().next().is_none());
        assert!(!member.owes_retractions());
    }

    /// What a departed member retracts comes kind by kind (its subscribers, its queryables, its
    /// tokens), each kind's ids in ascending order, an id declared twice once and an id it
    /// undeclared not at all; a member that holds nothing owes nothing. Turned red by a column
    /// kept out of order (`HeldIds::declare`'s rotation from its search's place), a kind out of
    /// the retraction's order (`DeclKind::HELD` against `DeclKind::column`), or a redeclared id
    /// held twice.
    #[cfg(all(
        feature = "codec-frame",
        feature = "codec-join",
        feature = "codec-close",
        feature = "storage-profile"
    ))]
    #[test]
    fn a_departed_member_retracts_kind_by_kind_in_id_order() {
        use crate::declare_build::{
            build_declare_queryable, build_declare_token, build_undeclare_queryable,
        };
        let mut member = MemberTags::new().admit();
        assert!(
            !member.owes_retractions(),
            "CONTROL: an admitted member holds nothing"
        );
        for declare in [
            build_declare_token(
                crate::policy::DeclareQosExt::Stamped,
                4,
                0,
                Some("demo/mc/t"),
            )
            .expect("a token"),
            subscriber(5),
            build_declare_queryable(
                crate::policy::DeclareQosExt::Stamped,
                3,
                0,
                Some("demo/mc/q"),
            )
            .expect("a queryable"),
            subscriber(2),
            subscriber(5),
            build_declare_queryable(
                crate::policy::DeclareQosExt::Stamped,
                1,
                0,
                Some("demo/mc/q"),
            )
            .expect("a queryable"),
            build_undeclare_queryable(crate::policy::DeclareQosExt::Stamped, 3),
        ] {
            let _ = scope_one(&mut member, declare);
        }
        assert!(member.owes_retractions());
        let scoped = |id: u64| (member.tag << 32) | id;
        let retracted: Vec<(DeclKind, u64)> = member
            .retracted()
            .map(|retraction| (retraction.kind, retraction.id))
            .collect();
        assert_eq!(
            retracted,
            [
                (DeclKind::Subscriber, scoped(2)),
                (DeclKind::Subscriber, scoped(5)),
                (DeclKind::Queryable, scoped(1)),
                (DeclKind::Token, scoped(4)),
            ]
        );
    }

    /// The lent Declare a frame read in place carries for `declare`.
    #[cfg(all(
        feature = "codec-frame",
        feature = "codec-join",
        feature = "codec-close",
        feature = "storage-profile"
    ))]
    fn lent_wire(declare: &crate::transport_profile::owned::DeclareOwned) -> Vec<u8> {
        declare
            .try_as_borrowed()
            .expect("a borrowed view")
            .encode_to_vec()
    }

    /// What `member` makes of the keyexpr declaration (`declared`) or retraction of `id`.
    #[cfg(all(
        feature = "codec-frame",
        feature = "codec-join",
        feature = "codec-close",
        feature = "storage-profile"
    ))]
    fn keyexpr_scope(member: &mut MemberDeclarations, id: u16, declared: bool) -> &'static str {
        let owned = if declared {
            crate::declare_build::build_declare_kexpr(
                crate::policy::DeclareQosExt::Stamped,
                id,
                "demo/member/key",
            )
            .expect("a keyexpr")
        } else {
            crate::declare_build::build_undeclare_kexpr(crate::policy::DeclareQosExt::Stamped, id)
        };
        let wire = lent_wire(&owned);
        let view = wz_codecs::declare::DeclareView::decode(
            &mut sce_forge_runtime::codec::SceCursor::new(&wire),
        )
        .expect("it decodes");
        // Bound before it is read, so it is dropped before the frame its scope borrows.
        let scoped = member.scope_lent(&view);
        match scoped {
            Ok(None) => "as sent",
            Ok(Some(_)) => "scoped",
            Err(PastBound::Keyexpr) => "past bound",
            Err(PastBound::Entity(_)) => "an entity past bound",
        }
    }

    /// A member holds as many keyexpr ids as its rows: one more new id is refused, a held id is
    /// declared again, and a retraction frees a row for the next.
    #[cfg(all(
        feature = "codec-frame",
        feature = "codec-join",
        feature = "codec-close",
        feature = "storage-profile"
    ))]
    #[test]
    fn a_member_holds_its_keyexprs_to_its_rows() {
        let rows = crate::caps::MAX_MEMBER_KEYEXPRS;
        let past = u16::try_from(rows + 1).expect("the rows fit an id");
        let mut member = MemberTags::new().admit();
        for id in 1..past {
            assert_eq!(keyexpr_scope(&mut member, id, true), "as sent", "id {id}");
        }
        assert_eq!(
            keyexpr_scope(&mut member, past, true),
            "past bound",
            "one more new id than the member's rows"
        );
        if rows > 0 {
            assert_eq!(
                keyexpr_scope(&mut member, 1, true),
                "as sent",
                "a held id again"
            );
            assert_eq!(keyexpr_scope(&mut member, 1, false), "as sent");
            assert_eq!(
                keyexpr_scope(&mut member, past, true),
                "as sent",
                "the retraction freed a row"
            );
        }
    }

    /// A member holds as many ids of each kind as one peer may hold open (`MAX_REMOTE_DECLS`): one
    /// more new id of a kind is refused, while a held id is declared again and an id of another
    /// kind is held in that kind's rows; a retraction frees a row for the next, and the member's
    /// departure retracts what it holds of the full kind and no refused id. Turned red by a column
    /// that takes an id past its rows (`HeldIds::declare`'s `get_mut(at..=self.held)`), a
    /// refusal that is not one (`note`'s `Err(PastBound::Entity(table))`), or a retraction that frees
    /// no row (`HeldIds::undeclare`).
    #[cfg(all(
        feature = "codec-frame",
        feature = "codec-join",
        feature = "codec-close",
        feature = "storage-profile"
    ))]
    #[test]
    fn a_member_holds_each_kinds_ids_to_its_rows() {
        use crate::declare_build::{build_declare_token, build_undeclare_subscriber};
        let rows = u64::try_from(crate::caps::MAX_REMOTE_DECLS).expect("the rows fit an id");
        let past = rows + 1;
        let mut member = MemberTags::new().admit();
        let scope = |member: &mut MemberDeclarations, declare| {
            let wire = lent_wire(&declare);
            let view = wz_codecs::declare::DeclareView::decode(
                &mut sce_forge_runtime::codec::SceCursor::new(&wire),
            )
            .expect("it decodes");
            // Bound before it is read, so it is dropped before the frame its scope borrows.
            let scoped = member.scope_lent(&view);
            match scoped {
                Ok(Some(_)) => "scoped",
                Ok(None) => "as sent",
                Err(PastBound::Entity(_)) => "refused",
                Err(PastBound::Keyexpr) => "a keyexpr past bound",
            }
        };
        // Declared from the highest id down, so each id is noted ahead of every held one.
        for id in (1..=rows).rev() {
            assert_eq!(scope(&mut member, subscriber(id)), "scoped", "id {id}");
        }
        assert_eq!(
            scope(&mut member, subscriber(past)),
            "refused",
            "one more new subscriber id than the member's rows"
        );
        assert_eq!(
            scope(&mut member, subscriber(1)),
            "scoped",
            "CONTROL: a held id again"
        );
        assert_eq!(
            scope(
                &mut member,
                build_declare_token(
                    crate::policy::DeclareQosExt::Stamped,
                    past,
                    0,
                    Some("demo/mc/t")
                )
                .expect("a token")
            ),
            "scoped",
            "CONTROL: a token is held in rows of its own"
        );
        assert_eq!(
            scope(
                &mut member,
                build_undeclare_subscriber(crate::policy::DeclareQosExt::Stamped, 1)
            ),
            "scoped"
        );
        assert_eq!(
            scope(&mut member, subscriber(past)),
            "scoped",
            "the retraction freed a row"
        );
        let scoped = |id: u64| (member.tag << 32) | id;
        let subscribers: Vec<u64> = member
            .retracted()
            .filter(|retraction| retraction.kind == DeclKind::Subscriber)
            .map(|retraction| retraction.id)
            .collect();
        let held: Vec<u64> = (2..=past).map(scoped).collect();
        assert_eq!(
            subscribers, held,
            "the departure retracts every subscriber id held, in order, and not the one let go of"
        );
    }

    /// A member that leaves retracts the keyexprs it still holds, each by its own id under its
    /// tag, and nothing of another member's.
    #[cfg(all(
        feature = "codec-frame",
        feature = "codec-join",
        feature = "codec-close",
        feature = "storage-profile"
    ))]
    #[test]
    fn a_departed_member_retracts_its_keyexprs_under_its_tag() {
        if crate::caps::MAX_MEMBER_KEYEXPRS < 2 {
            return;
        }
        let mut tags = MemberTags::new();
        let mut leaving = tags.admit();
        let mut staying = tags.admit();
        for id in [3, 5] {
            keyexpr_scope(&mut leaving, id, true);
        }
        keyexpr_scope(&mut leaving, 5, false);
        keyexpr_scope(&mut staying, 3, true);
        let retracted: Vec<(u64, u64)> = leaving
            .retracted()
            .map(|retraction| {
                let declare = retraction.lent();
                match declare.body {
                    wz_codecs::declare::DeclareViewVariant::CodecZenohUndeclKexpr(u) => {
                        (u.id, retraction.sender())
                    }
                    _ => panic!("a keyexpr's retraction is an UndeclKexpr"),
                }
            })
            .collect();
        assert_eq!(
            retracted,
            [(3, leaving.tag())],
            "the id it still holds, under its own tag"
        );
        assert_ne!(leaving.tag(), staying.tag());
    }

    /// A record walk handed a member's column hands each record under the member's tag, a
    /// subscriber's Declare by its id scoped by the member; handed none, the same payload's record
    /// comes as it lies, untagged. Turned red by a walk that hands a member's record past the
    /// column (`scope_lent_record` not taken for `Some`), or one that scopes without a column.
    #[cfg(all(
        feature = "storage-profile",
        feature = "codec-frame",
        feature = "codec-join",
        feature = "codec-close",
        feature = "rx-control",
    ))]
    #[test]
    fn a_walk_handed_a_members_column_scopes_its_declare_under_the_members_tag() {
        use crate::driver_loop::{EventSink, IterationEvent, LentWalk};
        let payload = lent_wire(
            &crate::declare_build::build_declare_subscriber(
                crate::policy::DeclareQosExt::Stamped,
                2,
                0,
                Some("demo/mc/**"),
            )
            .expect("the subscriber builds"),
        );
        let mut member = MemberTags::new().admit();
        let tag = member.tag();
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
            for column in [Some(&mut member), None] {
                #[cfg(all(feature = "transport-stats", feature = "alloc"))]
                let mut count = |_: &crate::network_message::RecordClass<'_>| {};
                let walk = LentWalk::new(
                    crate::ext_admit::ChainRules::BUILD,
                    &payload,
                    true,
                    1,
                    crate::qos::Priority::DEFAULT,
                    false,
                    #[cfg(feature = "transport-stats")]
                    &mut count,
                )
                .with_member(column);
                sink.walk_lent(walk).expect("the payload walks");
            }
        }
        assert_eq!(
            seen,
            [(tag, Some((tag << 32) | 2)), (0, Some(2))],
            "the member's record scoped and tagged, the record with no column as it lies"
        );
    }
    /// A walk handed a member's column hands a subscriber declaration of a new id past the
    /// member's rows on refused, with no declaration and the kind its table counts it under, while
    /// the same member's declaration of an id it holds is handed on scoped. Turned red by a walk
    /// that hands the refused record's declaration on (`InPlaceRecord::declare`'s refusal test),
    /// or marks it with no kind (`scope_lent_record`'s `PastBound::Entity` arm).
    #[cfg(all(
        feature = "storage-profile",
        feature = "codec-frame",
        feature = "codec-join",
        feature = "codec-close",
        feature = "rx-control",
    ))]
    #[test]
    fn a_walk_hands_a_declaration_past_the_members_rows_on_refused() {
        use crate::driver_loop::{EventSink, IterationEvent, LentWalk};
        let rows = u64::try_from(crate::caps::MAX_REMOTE_DECLS).expect("the rows fit an id");
        let mut member = MemberTags::new().admit();
        for id in 1..=rows {
            let wire = lent_wire(&subscriber(id));
            let view = wz_codecs::declare::DeclareView::decode(
                &mut sce_forge_runtime::codec::SceCursor::new(&wire),
            )
            .expect("it decodes");
            assert!(member.scope_lent(&view).is_ok(), "id {id} within the rows");
        }
        let tag = member.tag();
        let mut seen: Vec<(Option<u64>, Option<crate::declare::remote::DeclKind>)> = Vec::new();
        {
            let mut sink = |event: IterationEvent<'_, '_>| {
                if let IterationEvent::InPlace(record) = event {
                    let declared = record.declare().and_then(|declare| match &declare.body {
                        wz_codecs::declare::DeclareViewVariant::CodecZenohDeclSubscriber(d) => {
                            Some(d.id)
                        }
                        _ => None,
                    });
                    seen.push((declared, record.refused_declaration()));
                }
            };
            for id in [rows + 1, rows] {
                let payload = lent_wire(&subscriber(id));
                #[cfg(all(feature = "transport-stats", feature = "alloc"))]
                let mut count = |_: &crate::network_message::RecordClass<'_>| {};
                let walk = LentWalk::new(
                    crate::ext_admit::ChainRules::BUILD,
                    &payload,
                    true,
                    1,
                    crate::qos::Priority::DEFAULT,
                    false,
                    #[cfg(feature = "transport-stats")]
                    &mut count,
                )
                .with_member(Some(&mut member));
                sink.walk_lent(walk).expect("the payload walks");
            }
        }
        assert_eq!(
            seen,
            [
                (None, Some(crate::declare::remote::DeclKind::Subscriber)),
                (Some((tag << 32) | rows), None)
            ],
            "the new id past the rows is handed on refused; CONTROL: a held id is, scoped"
        );
    }

    /// A read's sink walks a payload through the session's sink: each record reaches the session's
    /// sink, and a walk that may stop ends before the next record once the session's sink takes no
    /// other, answered as stopped; one that may not reads the payload to its end. CONTROL a session
    /// that takes another is handed both. Turned red by a walk that hands a record past the read's
    /// sink to another sink, or asks it other than the session's sink whether it takes another
    /// (`ReadSink::takes_another`, `walk_lent_payload`'s `!may_stop || on_event.takes_another()`).
    #[cfg(all(
        feature = "storage-profile",
        feature = "codec-frame",
        feature = "codec-join",
        feature = "codec-close",
        feature = "rx-control",
        feature = "rx-in-place",
    ))]
    #[test]
    fn a_reads_sink_walks_a_payload_through_the_sessions_sink_and_stops_where_it_says() {
        use crate::driver_loop::{EventSink, InPlaceRecord, IterationEvent, LentWalk, ReadSink};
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
        }
        let mut payload = lent_wire(
            &crate::declare_build::build_declare_subscriber(
                crate::policy::DeclareQosExt::Stamped,
                2,
                0,
                Some("demo/mc/a"),
            )
            .expect("the subscriber builds"),
        );
        payload.extend(lent_wire(
            &crate::declare_build::build_declare_subscriber(
                crate::policy::DeclareQosExt::Stamped,
                3,
                0,
                Some("demo/mc/b"),
            )
            .expect("the subscriber builds"),
        ));
        let walked = |takes: bool, may_stop: bool| {
            let mut session = Session { records: 0, takes };
            #[cfg(all(feature = "transport-stats", feature = "alloc"))]
            let mut count = |_: &crate::network_message::RecordClass<'_>| {};
            let walk = LentWalk::new(
                crate::ext_admit::ChainRules::BUILD,
                &payload,
                true,
                1,
                crate::qos::Priority::DEFAULT,
                may_stop,
                #[cfg(feature = "transport-stats")]
                &mut count,
            );
            let (read, stopped) = ReadSink::new(may_stop, &mut session)
                .walk_lent(walk)
                .expect("the payload walks");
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
        feature = "storage-profile",
        feature = "codec-frame",
        feature = "codec-join",
        feature = "codec-close",
        feature = "rx-control",
        feature = "transport-stats",
        feature = "reassembly",
    ))]
    #[test]
    fn a_step_that_reads_nothing_lends_no_record_of_a_payload() {
        use crate::driver_loop::{EventSink, IterationEvent, LentWalk, Unread};
        let mut payload = lent_wire(
            &crate::declare_build::build_declare_subscriber(
                crate::policy::DeclareQosExt::Stamped,
                2,
                0,
                Some("demo/mc/a"),
            )
            .expect("the subscriber builds"),
        );
        payload.extend(lent_wire(
            &crate::declare_build::build_declare_subscriber(
                crate::policy::DeclareQosExt::Stamped,
                3,
                0,
                Some("demo/mc/b"),
            )
            .expect("the subscriber builds"),
        ));
        let counted = |sink: &mut dyn EventSink| {
            let mut records = 0_usize;
            let walked = {
                let mut count = |_: &crate::network_message::RecordClass<'_>| records += 1;
                let walk = LentWalk::new(
                    crate::ext_admit::ChainRules::BUILD,
                    &payload,
                    true,
                    1,
                    crate::qos::Priority::DEFAULT,
                    false,
                    &mut count,
                );
                sink.walk_lent(walk).expect("the payload walks")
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
    #[cfg(all(
        feature = "storage-profile",
        feature = "codec-frame",
        feature = "codec-join",
        feature = "codec-close",
        feature = "rx-control",
        feature = "reassembly",
    ))]
    #[test]
    fn one_stage_rejoins_a_members_chain_and_a_links_by_the_face_it_is_handed() {
        use crate::driver_loop::{
            rejoin_fragment, ChainFace, DriverLoopOutcome, EventSink, IterationEvent,
            MulticastPeerId,
        };
        use crate::reassembly_dispatch::{Fragment, ReassemblyConfig, ReassemblyDispatcher};
        #[derive(Debug, PartialEq)]
        enum Seen {
            Source(MulticastPeerId),
            Declare,
            DecodeError,
        }
        fn staged(
            reasm: &mut ReassemblyDispatcher<2, 256>,
            first_sn: u64,
            message: &[u8],
            source: Option<MulticastPeerId>,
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
        let message = lent_wire(
            &crate::declare_build::build_declare_subscriber(
                crate::policy::DeclareQosExt::Stamped,
                2,
                0,
                Some("demo/mc/**"),
            )
            .expect("the subscriber builds"),
        );
        // The keyexpr's last byte cut off: its length says more than the chain holds.
        let cut = message
            .get(..message.len() - 1)
            .expect("a message of bytes");
        let sender = MulticastPeerId::from_wire(&[0x5A; 8]);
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
