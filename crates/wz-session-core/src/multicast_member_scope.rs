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

use alloc::vec::Vec;

use crate::transport_profile::owned::DeclareOwnedVariant;

use crate::network_message::NetworkMessage;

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
            held: Vec::new(),
            #[cfg(all(
                feature = "session-unicast",
                feature = "rx-lent-control",
                any(not(feature = "transport-stats"), feature = "reassembly"),
                not(feature = "routing-namespace"),
                not(feature = "multicast-declarations"),
                not(feature = "multicast-ingress-gate")
            ))]
            keyexprs: MemberKeyexprs::new(),
        }
    }
}

/// One member's declarations as the session's observer holds them: the member's tag and the
/// raw ids it still has declared, per kind.
#[derive(Debug)]
pub(crate) struct MemberDeclarations {
    tag: u64,
    /// The raw ids the member holds declared, each under its kind's rank in the high half
    /// ([`DeclKind::rank`]), in ascending order: one vector for the three kinds, read kind by kind
    /// and id by id when the member leaves.
    held: Vec<u64>,
    #[cfg(all(
        feature = "session-unicast",
        feature = "rx-lent-control",
        any(not(feature = "transport-stats"), feature = "reassembly"),
        not(feature = "routing-namespace"),
        not(feature = "multicast-declarations"),
        not(feature = "multicast-ingress-gate")
    ))]
    keyexprs: MemberKeyexprs,
}

/// The keyexpr ids one member holds declared, in rows of its own.
#[cfg(all(
    feature = "session-unicast",
    feature = "rx-lent-control",
    any(not(feature = "transport-stats"), feature = "reassembly"),
    not(feature = "routing-namespace"),
    not(feature = "multicast-declarations"),
    not(feature = "multicast-ingress-gate")
))]
#[derive(Debug)]
struct MemberKeyexprs {
    ids: [crate::wire_id::ExprId; crate::caps::MAX_MEMBER_KEYEXPRS],
    held: usize,
}

#[cfg(all(
    feature = "session-unicast",
    feature = "rx-lent-control",
    any(not(feature = "transport-stats"), feature = "reassembly"),
    not(feature = "routing-namespace"),
    not(feature = "multicast-declarations"),
    not(feature = "multicast-ingress-gate")
))]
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
        let at = self.held().iter().position(|held| *held == id);
        // A held id was found, so at least one is held.
        if let (Some(at), Some(last)) = (at, self.held.checked_sub(1)) {
            self.held = last;
            self.ids.swap(at, last);
        }
    }
}

/// A keyexpr of a new id a member declared past the ids it may hold (`MAX_MEMBER_KEYEXPRS`): no
/// alias is bound for it (`MemberDeclarations::scope_lent`).
#[cfg(all(
    feature = "session-unicast",
    feature = "rx-lent-control",
    any(not(feature = "transport-stats"), feature = "reassembly"),
    not(feature = "routing-namespace"),
    not(feature = "multicast-declarations"),
    not(feature = "multicast-ingress-gate"),
    feature = "codec-frame",
    feature = "codec-join",
    feature = "codec-close",
    feature = "storage-profile"
))]
#[derive(Debug)]
pub(crate) struct PastBound;

impl MemberDeclarations {
    /// The tag the member's records reach the observer under.
    #[cfg(all(
        feature = "session-unicast",
        feature = "rx-lent-control",
        any(not(feature = "transport-stats"), feature = "reassembly"),
        not(feature = "routing-namespace"),
        not(feature = "multicast-declarations"),
        not(feature = "multicast-ingress-gate"),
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
    /// past 32 bits), which is left as sent. The one rule of the owned and the lent forms.
    fn note(&mut self, kind: DeclKind, raw: u64, declared: bool) -> Option<u64> {
        if raw == 0 || raw > u64::from(u32::MAX) {
            return None;
        }
        // A keyexpr is held in the member's own table (`MemberKeyexprs`), by its own id under the
        // member's tag, and is not an entity id this scopes.
        let rank = kind.rank()?;
        let key = (rank << 32) | raw;
        match (self.held.binary_search(&key), declared) {
            (Err(at), true) => self.held.insert(at, key),
            (Ok(at), false) => {
                let _ = self.held.remove(at);
            }
            // A redeclared id is held already, and an id never held has nothing to let go of.
            (Ok(_), true) | (Err(_), false) => {}
        }
        Some((self.tag << 32) | raw)
    }

    /// Whether the member holds anything a departure retracts: an entity id, or, where its
    /// records are lent, a keyexpr id.
    pub(crate) fn owes_retractions(&self) -> bool {
        #[cfg(all(
            feature = "session-unicast",
            feature = "rx-lent-control",
            any(not(feature = "transport-stats"), feature = "reassembly"),
            not(feature = "routing-namespace"),
            not(feature = "multicast-declarations"),
            not(feature = "multicast-ingress-gate")
        ))]
        if !self.keyexprs.held().is_empty() {
            return true;
        }
        !self.held.is_empty()
    }

    /// Put every subscriber, queryable and token id `messages` declare or retract under this
    /// member's tag, and keep the raw ids it holds declared.
    pub(crate) fn scope(&mut self, messages: &mut [NetworkMessage]) {
        for message in messages.iter_mut() {
            let NetworkMessage::Declare(declare) = message else {
                continue;
            };
            let (id, kind, declared) = match &mut declare.body {
                DeclareOwnedVariant::CodecZenohDeclSubscriber(d) => {
                    (&mut d.id, DeclKind::Subscriber, true)
                }
                DeclareOwnedVariant::CodecZenohUndeclSubscriber(u) => {
                    (&mut u.id, DeclKind::Subscriber, false)
                }
                DeclareOwnedVariant::CodecZenohDeclQueryable(d) => {
                    (&mut d.id, DeclKind::Queryable, true)
                }
                DeclareOwnedVariant::CodecZenohUndeclQueryable(u) => {
                    (&mut u.id, DeclKind::Queryable, false)
                }
                DeclareOwnedVariant::CodecZenohDeclToken(d) => (&mut d.id, DeclKind::Token, true),
                DeclareOwnedVariant::CodecZenohUndeclToken(u) => {
                    (&mut u.id, DeclKind::Token, false)
                }
                _ => continue,
            };
            if let Some(scoped) = self.note(kind, *id, declared) {
                *id = scoped;
            }
        }
    }

    /// The lent form of [`Self::scope`] for one Declare read where its frame lies: a copy of it
    /// with the id under this member's tag, the raw id kept as `scope` keeps it, or the
    /// declaration as it lies for one this does not scope. A keyexpr the member declares or
    /// retracts is noted, and one of a new id past the ids it may hold is refused.
    #[cfg(all(
        feature = "session-unicast",
        feature = "rx-lent-control",
        any(not(feature = "transport-stats"), feature = "reassembly"),
        not(feature = "routing-namespace"),
        not(feature = "multicast-declarations"),
        not(feature = "multicast-ingress-gate"),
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
                    Err(PastBound)
                };
            }
            V::CodecZenohUndeclKexpr(u) => {
                self.keyexprs.undeclare(declared_expr_id(u.id));
                return Ok(None);
            }
            _ => return Ok(None),
        };
        let Some(scoped_id) = self.note(kind, raw, declared) else {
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
            #[cfg(all(
                feature = "session-unicast",
                feature = "rx-lent-control",
                any(not(feature = "transport-stats"), feature = "reassembly"),
                not(feature = "routing-namespace"),
                not(feature = "multicast-declarations"),
                not(feature = "multicast-ingress-gate")
            ))]
            sender: self.tag,
        };
        let entities = self.held.iter().filter_map(move |&key| {
            let kind = DeclKind::of_rank(key >> 32)?;
            Some(entity(kind, key & u64::from(u32::MAX)))
        });
        #[cfg(all(
            feature = "session-unicast",
            feature = "rx-lent-control",
            any(not(feature = "transport-stats"), feature = "reassembly"),
            not(feature = "routing-namespace"),
            not(feature = "multicast-declarations"),
            not(feature = "multicast-ingress-gate")
        ))]
        {
            entities.chain(self.keyexprs.held().iter().map(move |&id| Retraction {
                kind: DeclKind::Keyexpr,
                id: u64::from(id),
                sender: self.tag,
            }))
        }
        #[cfg(not(all(
            feature = "session-unicast",
            feature = "rx-lent-control",
            any(not(feature = "transport-stats"), feature = "reassembly"),
            not(feature = "routing-namespace"),
            not(feature = "multicast-declarations"),
            not(feature = "multicast-ingress-gate")
        )))]
        {
            entities
        }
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
    #[cfg(all(
        feature = "session-unicast",
        feature = "rx-lent-control",
        any(not(feature = "transport-stats"), feature = "reassembly"),
        not(feature = "routing-namespace"),
        not(feature = "multicast-declarations"),
        not(feature = "multicast-ingress-gate")
    ))]
    Keyexpr,
}

impl DeclKind {
    /// The rank a held id of this kind is kept under (`MemberDeclarations::held`), in the order a
    /// departure retracts the kinds; `None` for a keyexpr, which the member's own rows hold.
    const fn rank(self) -> Option<u64> {
        match self {
            Self::Subscriber => Some(0),
            Self::Queryable => Some(1),
            Self::Token => Some(2),
            #[cfg(all(
                feature = "session-unicast",
                feature = "rx-lent-control",
                any(not(feature = "transport-stats"), feature = "reassembly"),
                not(feature = "routing-namespace"),
                not(feature = "multicast-declarations"),
                not(feature = "multicast-ingress-gate")
            ))]
            Self::Keyexpr => None,
        }
    }

    /// The kind a held id's rank names.
    const fn of_rank(rank: u64) -> Option<Self> {
        match rank {
            0 => Some(Self::Subscriber),
            1 => Some(Self::Queryable),
            2 => Some(Self::Token),
            _ => None,
        }
    }
}

/// The undeclaration of one declaration a member that left still held, by the id it reached the
/// session's observer under: handed over owned ([`Self::owned`]) or, where the group's records
/// are lent, lent (`Self::lent`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Retraction {
    kind: DeclKind,
    id: u64,
    /// The tag of the member that held it, which the lent form is handed under.
    #[cfg(all(
        feature = "session-unicast",
        feature = "rx-lent-control",
        any(not(feature = "transport-stats"), feature = "reassembly"),
        not(feature = "routing-namespace"),
        not(feature = "multicast-declarations"),
        not(feature = "multicast-ingress-gate")
    ))]
    sender: u64,
}

impl Retraction {
    /// The undeclaration as an owned message.
    pub(crate) fn owned(self) -> NetworkMessage {
        use crate::declare_build::{
            build_undeclare_queryable, build_undeclare_subscriber, build_undeclare_token,
        };
        let declare = match self.kind {
            DeclKind::Subscriber => build_undeclare_subscriber(self.id),
            DeclKind::Queryable => build_undeclare_queryable(self.id),
            DeclKind::Token => build_undeclare_token(self.id),
            #[cfg(all(
                feature = "session-unicast",
                feature = "rx-lent-control",
                any(not(feature = "transport-stats"), feature = "reassembly"),
                not(feature = "routing-namespace"),
                not(feature = "multicast-declarations"),
                not(feature = "multicast-ingress-gate")
            ))]
            DeclKind::Keyexpr => crate::declare_build::build_undeclare_kexpr(
                crate::wire_id::declared_expr_id(self.id),
            ),
        };
        NetworkMessage::Declare(alloc::boxed::Box::new(declare))
    }

    /// The undeclaration as the lent Declare a frame read in place would hand over: the id-only
    /// form the owned one is, with no extension.
    #[cfg(all(
        feature = "session-unicast",
        feature = "rx-lent-control",
        any(not(feature = "transport-stats"), feature = "reassembly"),
        not(feature = "routing-namespace"),
        not(feature = "multicast-declarations"),
        not(feature = "multicast-ingress-gate"),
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
                    extensions: None,
                })
            }
            DeclKind::Queryable => {
                V::CodecZenohUndeclQueryable(wz_codecs::undecl_queryable::UndeclQueryableView {
                    header: wire_const::D_MID_UNDECL_QUERYABLE,
                    id: self.id,
                    extensions: None,
                })
            }
            DeclKind::Token => V::CodecZenohUndeclToken(wz_codecs::undecl_token::UndeclTokenView {
                header: wire_const::D_MID_UNDECL_TOKEN,
                id: self.id,
                extensions: None,
            }),
            DeclKind::Keyexpr => {
                V::CodecZenohUndeclKexpr(wz_codecs::undecl_kexpr::UndeclKexprView {
                    header: wire_const::D_MID_UNDECL_KEXPR,
                    id: self.id,
                    extensions: None,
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
        feature = "session-unicast",
        feature = "rx-lent-control",
        any(not(feature = "transport-stats"), feature = "reassembly"),
        not(feature = "routing-namespace"),
        not(feature = "multicast-declarations"),
        not(feature = "multicast-ingress-gate"),
        feature = "codec-frame",
        feature = "codec-join",
        feature = "codec-close",
        feature = "storage-profile"
    ))]
    pub(crate) const fn sender(self) -> u64 {
        self.sender
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::vec::Vec;

    fn declare_subscriber(id: u64) -> NetworkMessage {
        NetworkMessage::Declare(alloc::boxed::Box::new(
            crate::declare_build::build_declare_subscriber(id, 0, Some("demo/mc/**"))
                .expect("the subscriber builds"),
        ))
    }

    fn subscriber_id(message: &NetworkMessage) -> u64 {
        match message {
            NetworkMessage::Declare(declare) => match &declare.body {
                DeclareOwnedVariant::CodecZenohDeclSubscriber(d) => d.id,
                DeclareOwnedVariant::CodecZenohUndeclSubscriber(u) => u.id,
                _ => panic!("not a subscriber declaration"),
            },
            _ => panic!("not a declaration"),
        }
    }

    /// Two members that declare one id reach the observer under two, and the one that leaves
    /// retracts only its own.
    #[test]
    fn two_members_one_id_stay_two_declarations() {
        let mut tags = MemberTags::new();
        let mut first = tags.admit();
        let mut second = tags.admit();
        let mut from_first = [declare_subscriber(2)];
        let mut from_second = [declare_subscriber(2)];
        first.scope(&mut from_first);
        second.scope(&mut from_second);
        assert_ne!(
            subscriber_id(&from_first[0]),
            subscriber_id(&from_second[0]),
            "one id from two members must reach the observer as two"
        );
        let retracted: Vec<NetworkMessage> = first.retracted().map(Retraction::owned).collect();
        assert_eq!(
            retracted.iter().map(subscriber_id).collect::<Vec<_>>(),
            [subscriber_id(&from_first[0])],
            "the leaving member retracts its own declaration and nothing else"
        );
    }

    /// A member's undeclaration ends what it holds, so its departure retracts nothing twice.
    #[test]
    fn an_undeclared_id_is_not_retracted_again() {
        let mut member = MemberTags::new().admit();
        let mut declared = [declare_subscriber(2)];
        member.scope(&mut declared);
        let mut undeclared = [NetworkMessage::Declare(alloc::boxed::Box::new(
            crate::declare_build::build_undeclare_subscriber(2),
        ))];
        member.scope(&mut undeclared);
        assert_eq!(subscriber_id(&undeclared[0]), subscriber_id(&declared[0]));
        assert!(member.retracted().next().is_none());
        assert!(!member.owes_retractions());
    }

    /// What a departed member retracts comes kind by kind (its subscribers, its queryables, its
    /// tokens), each kind's ids in ascending order, an id declared twice once and an id it
    /// undeclared not at all; a member that holds nothing owes nothing. Turned red by a held
    /// vector kept out of order (`note`'s insert at its search's place), a rank out of the
    /// retraction's order (`DeclKind::rank`), or a redeclared id held twice.
    #[test]
    fn a_departed_member_retracts_kind_by_kind_in_id_order() {
        use crate::declare_build::{
            build_declare_queryable, build_declare_token, build_undeclare_queryable,
        };
        let declare = |message: crate::transport_profile::owned::DeclareOwned| {
            NetworkMessage::Declare(alloc::boxed::Box::new(message))
        };
        let mut member = MemberTags::new().admit();
        assert!(
            !member.owes_retractions(),
            "CONTROL: an admitted member holds nothing"
        );
        let mut messages = [
            declare(build_declare_token(4, 0, Some("demo/mc/t")).expect("a token")),
            declare_subscriber(5),
            declare(build_declare_queryable(3, 0, Some("demo/mc/q")).expect("a queryable")),
            declare_subscriber(2),
            declare_subscriber(5),
            declare(build_declare_queryable(1, 0, Some("demo/mc/q")).expect("a queryable")),
            declare(build_undeclare_queryable(3)),
        ];
        member.scope(&mut messages);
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
        feature = "session-unicast",
        feature = "rx-lent-control",
        any(not(feature = "transport-stats"), feature = "reassembly"),
        not(feature = "routing-namespace"),
        not(feature = "multicast-declarations"),
        not(feature = "multicast-ingress-gate"),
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
        feature = "session-unicast",
        feature = "rx-lent-control",
        any(not(feature = "transport-stats"), feature = "reassembly"),
        not(feature = "routing-namespace"),
        not(feature = "multicast-declarations"),
        not(feature = "multicast-ingress-gate"),
        feature = "codec-frame",
        feature = "codec-join",
        feature = "codec-close",
        feature = "storage-profile"
    ))]
    fn keyexpr_scope(member: &mut MemberDeclarations, id: u16, declared: bool) -> &'static str {
        let owned = if declared {
            crate::declare_build::build_declare_kexpr(id, "demo/member/key").expect("a keyexpr")
        } else {
            crate::declare_build::build_undeclare_kexpr(id)
        };
        let wire = lent_wire(&owned);
        let view = wz_codecs::declare::DeclareView::decode(
            &mut sce_forge_runtime::codec::SceCursor::new(&wire),
        )
        .expect("it decodes");
        // Bound first: as the tail of the block the result would be dropped after `wire`, which
        // the view it may hold borrows.
        let scoped = member.scope_lent(&view);
        match scoped {
            Ok(None) => "as sent",
            Ok(Some(_)) => "scoped",
            Err(PastBound) => "past bound",
        }
    }

    /// A member holds as many keyexpr ids as its rows: one more new id is refused, a held id is
    /// declared again, and a retraction frees a row for the next.
    #[cfg(all(
        feature = "session-unicast",
        feature = "rx-lent-control",
        any(not(feature = "transport-stats"), feature = "reassembly"),
        not(feature = "routing-namespace"),
        not(feature = "multicast-declarations"),
        not(feature = "multicast-ingress-gate"),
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

    /// A member that leaves retracts the keyexprs it still holds, each by its own id under its
    /// tag, and nothing of another member's.
    #[cfg(all(
        feature = "session-unicast",
        feature = "rx-lent-control",
        any(not(feature = "transport-stats"), feature = "reassembly"),
        not(feature = "routing-namespace"),
        not(feature = "multicast-declarations"),
        not(feature = "multicast-ingress-gate"),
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
        feature = "session-unicast",
        feature = "rx-lent-control",
        any(not(feature = "transport-stats"), feature = "reassembly"),
        not(feature = "routing-namespace"),
        not(feature = "multicast-declarations"),
        not(feature = "multicast-ingress-gate")
    ))]
    #[test]
    fn a_walk_handed_a_members_column_scopes_its_declare_under_the_members_tag() {
        use crate::driver_loop::{EventSink, IterationEvent, LentWalk};
        let payload = lent_wire(
            &crate::declare_build::build_declare_subscriber(2, 0, Some("demo/mc/**"))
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
                let mut record = crate::network_message::new_record_buf();
                #[cfg(all(feature = "transport-stats", feature = "alloc"))]
                let mut count = |_: &crate::network_message::RecordClass<'_>| {};
                let walk = LentWalk::new(
                    &payload,
                    &mut record,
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
        feature = "session-unicast",
        feature = "rx-lent-control",
        any(not(feature = "transport-stats"), feature = "reassembly"),
        not(feature = "routing-namespace"),
        not(feature = "multicast-declarations"),
        not(feature = "multicast-ingress-gate")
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
            &crate::declare_build::build_declare_subscriber(2, 0, Some("demo/mc/a"))
                .expect("the subscriber builds"),
        );
        payload.extend(lent_wire(
            &crate::declare_build::build_declare_subscriber(3, 0, Some("demo/mc/b"))
                .expect("the subscriber builds"),
        ));
        let walked = |takes: bool, may_stop: bool| {
            let mut session = Session { records: 0, takes };
            let mut record = crate::network_message::new_record_buf();
            #[cfg(all(feature = "transport-stats", feature = "alloc"))]
            let mut count = |_: &crate::network_message::RecordClass<'_>| {};
            let walk = LentWalk::new(
                &payload,
                &mut record,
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
        feature = "session-unicast",
        feature = "rx-lent-control",
        feature = "transport-stats",
        feature = "reassembly",
        not(feature = "routing-namespace"),
        not(feature = "multicast-declarations"),
        not(feature = "multicast-ingress-gate")
    ))]
    #[test]
    fn a_step_that_reads_nothing_lends_no_record_of_a_payload() {
        use crate::driver_loop::{EventSink, IterationEvent, LentWalk, Unread};
        let mut payload = lent_wire(
            &crate::declare_build::build_declare_subscriber(2, 0, Some("demo/mc/a"))
                .expect("the subscriber builds"),
        );
        payload.extend(lent_wire(
            &crate::declare_build::build_declare_subscriber(3, 0, Some("demo/mc/b"))
                .expect("the subscriber builds"),
        ));
        let counted = |sink: &mut dyn EventSink| {
            let mut records = 0_usize;
            let walked = {
                let mut record = crate::network_message::new_record_buf();
                let mut count = |_: &crate::network_message::RecordClass<'_>| records += 1;
                let walk = LentWalk::new(
                    &payload,
                    &mut record,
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
        feature = "session-unicast",
        feature = "rx-lent-control",
        feature = "reassembly",
        not(feature = "routing-namespace"),
        not(feature = "multicast-declarations"),
        not(feature = "multicast-ingress-gate")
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
                rejoin_fragment(
                    reasm,
                    fragment,
                    crate::sn::mask_from_res(0x02),
                    0,
                    face,
                    None,
                    sink,
                );
            }
        }
        let message = lent_wire(
            &crate::declare_build::build_declare_subscriber(2, 0, Some("demo/mc/**"))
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
