// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! How a declaration names its key on the wire, beside what it matches locally: the key an
//! entity's retraction names
//! ([`RetractionKey`]), and the form and the ask of a
//! matching Interest (`InterestForm`, with `session-matching` and `declare-interest`).
//!
//! Both are wire facts a declaring C ABI chooses the way its reference library does, and both
//! were the tokio engine's (`wz-runtime-tokio`'s session module, which re-exports them). They
//! moved here when the pico C ABI over the cooperative engine (`docs/capi-pico-on-coop-engine.md`)
//! had to hand them to an engine without naming that one.

#[cfg(feature = "session-matching")]
use alloc::string::String;

/// The kind of an entity of any node, in every build: what a node that tells for other nodes too
/// names one by, where [`DeclaredKind`] has the kinds the build's own session declares.
pub use wz_package_face::RetractedEntity as EntityKind;

/// The kind of an entity the session declares, as data: the one send of every entity's declaration
/// and retraction reads it (the session actions' `send_declare_entity` and
/// `send_undeclare_entity`), so an engine that tells a declaration from a row of its tables names
/// the kind and writes no send per kind. A value with no session behind it, so what decides a
/// declaration names it without the session's machinery. A build that declares no kind has no
/// value of it, so what tells an entity is written once for every build.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DeclaredKind {
    /// A subscriber.
    #[cfg(feature = "declare-subscriber")]
    Subscriber,
    /// A queryable.
    #[cfg(feature = "declare-queryable")]
    Queryable,
    /// A liveliness token.
    #[cfg(feature = "declare-token")]
    Token,
}

impl DeclaredKind {
    /// This kind among those of every build ([`EntityKind`]).
    pub const fn entity(self) -> EntityKind {
        match self {
            #[cfg(feature = "declare-subscriber")]
            Self::Subscriber => EntityKind::Subscriber,
            #[cfg(feature = "declare-queryable")]
            Self::Queryable => EntityKind::Queryable,
            #[cfg(feature = "declare-token")]
            Self::Token => EntityKind::Token,
        }
    }
}

/// What a session under `naming` names beside the id of an entity of `kind` it retracts, in a
/// build that links the package `P`: no key under `none`, the key as declared under `declared`,
/// and under `package` what `P` answers for the kind. A build whose domain holds `package`
/// links a package that answers (the generated module asserts it), so one that answers nothing
/// names as `declared`, the policy's default.
#[cfg(any(
    feature = "declare-relay",
    all(
        feature = "storage-profile",
        feature = "session-unicast",
        any(feature = "key-wire-forms", feature = "declare-undeclare"),
        any(
            feature = "declare-subscriber",
            feature = "declare-queryable",
            feature = "declare-token"
        )
    )
))]
pub(crate) fn retraction_name<P: wz_package_face::Package>(
    naming: crate::policy::RetractionNaming,
    kind: EntityKind,
) -> wz_package_face::RetractionName {
    use crate::policy::RetractionNaming;
    use wz_package_face::RetractionName;
    match (naming, P::RETRACTION_NAME) {
        (RetractionNaming::None, _) => RetractionName::NoKey,
        (RetractionNaming::Package, Some(name_of)) => name_of(kind),
        (RetractionNaming::Declared | RetractionNaming::Package, _) => RetractionName::AsDeclared,
    }
}

/// Whether a node under `naming` names the whole key beside the id of an entity of `kind` that it
/// retracts from a face it told of it for another node: where the build's package answers so. What
/// it tells for others it numbers itself and declares no key expression for, as zenoh's router
/// does, which retracts by the id alone (`zenoh/src/net/routing/hat/client/pubsub.rs` @
/// `ext_wire_expr: WireExprType::null(),`): so the key as declared is none.
#[cfg(feature = "declare-relay")]
pub fn relayed_retraction_names_key(
    naming: crate::policy::RetractionNaming,
    kind: EntityKind,
) -> bool {
    let naming = crate::policy_binding::in_build(naming);
    retraction_name::<wz_package_slot::Selected>(naming, kind)
        == wz_package_face::RetractionName::Whole
}

/// The key an entity's `Undeclare*` names beside its id, in the wire form it is held under: a
/// declared prefix's id and the rest of the key, or `0` and the whole literal. A subscriber's
/// retraction and a queryable's take the same shape.
///
/// The rest is named by its length and read against the entity's own key ([`Self::names`]),
/// which every engine keeps for as long as the entity stands: so this holds no text, and handing
/// it to an engine copies none.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RetractionKey {
    /// The prefix's mapping id, or `0` for a literal.
    pub mapping_id: crate::wire_id::ExprId,
    /// How many bytes at the end of the key follow the prefix; not read for a literal.
    rest_len: usize,
}

impl RetractionKey {
    /// The whole key, under no declaration.
    pub const fn literal() -> Self {
        Self {
            mapping_id: 0,
            rest_len: 0,
        }
    }

    /// Declaration `mapping_id` followed by `rest`, the end of the entity's key past the declared
    /// prefix (empty when the declaration covers all of it).
    pub const fn declared(mapping_id: crate::wire_id::ExprId, rest: &str) -> Self {
        Self {
            mapping_id,
            rest_len: rest.len(),
        }
    }

    /// The names in two words of two bytes, the declaration's id and the length of the rest, for a row
    /// that keeps them past its going: a rest longer than a word counts is named whole.
    #[cfg(feature = "told-rows")]
    pub(crate) const fn words(self) -> [u16; 2] {
        if self.rest_len > u16::MAX as usize {
            return [0; 2];
        }
        [self.mapping_id, self.rest_len as u16]
    }

    /// The names `words` keep ([`Self::words`]).
    pub(crate) const fn of_words([mapping_id, rest_len]: [u16; 2]) -> Self {
        Self {
            mapping_id,
            rest_len: rest_len as usize,
        }
    }

    /// What the retraction names of `keyexpr`, the entity's own key: the declaration's id and the
    /// rest of the key past it, or `0` and the whole key. A key the rest does not end (shorter
    /// than it, or cut by it inside a character) is not the key this was made for, and is named
    /// whole, which every peer reads.
    pub fn names<'k>(&self, keyexpr: &'k str) -> (crate::wire_id::ExprId, &'k str) {
        if self.mapping_id == 0 {
            return (0, keyexpr);
        }
        match keyexpr
            .len()
            .checked_sub(self.rest_len)
            .and_then(|at| keyexpr.get(at..))
        {
            Some(rest) => (self.mapping_id, rest),
            None => (0, keyexpr),
        }
    }
}

/// Open-debt item 913 — the kind of entity a session announces on a multicast group or retracts
/// there: the three every engine that joins groups names alike.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum GroupDeclaration {
    /// A subscriber.
    Subscriber,
    /// A queryable, with whether it answers a query completely.
    Queryable {
        /// The queryable's completeness, which its declaration carries.
        complete: bool,
    },
    /// A liveliness token.
    Token,
}

/// Open-debt item 913 — how a group session names a key on the group: a keyexpr it declared to
/// the group (`mapping_id`, never 0) followed by `suffix`, or the literal (`mapping_id` 0 and
/// the whole key as `suffix`). zenoh-pico names a key by a declaration on its group only when
/// its multicast declarations are on, and by the literal otherwise
/// (`vendor/zenoh-pico/src/session/keyexpr.c` @ `#if Z_FEATURE_MULTICAST_DECLARATIONS == 0`).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct GroupKey<'a> {
    /// The declaration the key starts with, `0` for none.
    pub mapping_id: crate::wire_id::ExprId,
    /// What follows the declaration; the whole key when `mapping_id` is 0, `None` when the
    /// declaration covers the whole key.
    pub suffix: Option<&'a str>,
}

impl<'a> GroupKey<'a> {
    /// The literal `keyexpr`, no declaration.
    pub const fn literal(keyexpr: &'a str) -> Self {
        Self {
            mapping_id: 0,
            suffix: Some(keyexpr),
        }
    }
}

/// A key as the wire names it, in the form a send of a key takes it.
impl<'a> From<crate::wire_key::WireKey<'a>> for GroupKey<'a> {
    fn from(wire: crate::wire_key::WireKey<'a>) -> Self {
        use crate::wire_key::WireKey;
        match wire {
            WireKey::Literal(text) => Self::literal(text.as_str()),
            WireKey::Id(id) => Self {
                mapping_id: id.get(),
                suffix: None,
            },
            WireKey::IdSuffix(id, rest) => Self {
                mapping_id: id.get(),
                suffix: Some(rest.as_str()),
            },
        }
    }
}

/// R2962 — HOW a matching Interest names its key and what it asks of the peer, for a caller that
/// is not an engine's own declared publisher or querier.
///
/// Those ask in one fixed way: the literal keyexpr, no aggregate. A declaring C ABI asks in the
/// way its reference library does — zenoh-pico's write filter names the entity's own DECLARED key
/// (`mapping_id` plus the rest of the key as `suffix`) and, as a client, asks for aggregated
/// answers (`vendor/zenoh-pico/src/net/filtering.c` @ `_z_write_filter_create`). The session has
/// no opinion about that, so the ABI hands it in.
#[cfg(feature = "session-matching")]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InterestForm {
    /// The keyexpr declaration the Interest names, `0` for none.
    pub mapping_id: crate::wire_id::ExprId,
    /// What follows the declared prefix; the whole literal when `mapping_id` is 0.
    pub suffix: Option<String>,
    /// Ask the peer to answer aggregated (see
    /// [`build_interest_kinds_with_aggregate`](crate::interest_build::build_interest_kinds_with_aggregate)).
    pub aggregate: bool,
}

/// An [`InterestForm`] lent for one call: the rest of the key is read where the caller holds it,
/// so a declaration that names its key from its own text hands it over without a copy, and an
/// engine copies it only where it keeps one of its own.
#[cfg(feature = "session-matching")]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct InterestAsk<'a> {
    /// The keyexpr declaration the Interest names, `0` for none.
    pub mapping_id: crate::wire_id::ExprId,
    /// What follows the declared prefix; the whole literal when `mapping_id` is 0.
    pub suffix: Option<&'a str>,
    /// Ask the peer to answer aggregated, as [`InterestForm::aggregate`].
    pub aggregate: bool,
}

#[cfg(feature = "session-matching")]
impl InterestAsk<'_> {
    /// The form an engine keeps of this ask, the rest of the key copied.
    pub fn to_form(self) -> InterestForm {
        InterestForm {
            mapping_id: self.mapping_id,
            suffix: self.suffix.map(String::from),
            aggregate: self.aggregate,
        }
    }
}

#[cfg(feature = "session-matching")]
impl InterestForm {
    /// This form lent as an ask, for an engine that is handed one.
    pub fn as_ask(&self) -> InterestAsk<'_> {
        InterestAsk {
            mapping_id: self.mapping_id,
            suffix: self.suffix.as_deref(),
            aggregate: self.aggregate,
        }
    }
}

#[cfg(test)]
mod retraction_tests {
    use super::RetractionKey;

    /// The two words a row keeps a retraction's names in read back as them: a declaration with the
    /// longest rest a word counts, one with none, and a literal; a rest past that is named whole. The
    /// CONTROL is the key itself. Turned red by a length cut to its low bytes.
    #[cfg(feature = "told-rows")]
    #[test]
    fn a_retractions_names_are_kept_in_two_words() {
        let kept = |names: RetractionKey| RetractionKey::of_words(names.words());
        let longest = std::string::String::from("/a").repeat(32_767) + "/";
        assert_eq!(longest.len(), usize::from(u16::MAX));
        let key = std::string::String::from("demo") + &longest;
        for names in [
            RetractionKey::declared(7, &longest),
            RetractionKey::declared(u16::MAX, ""),
            RetractionKey::literal(),
        ] {
            assert_eq!(kept(names).names(&key), names.names(&key), "{names:?}");
        }
        let longer = longest + "b";
        let key = std::string::String::from("demo") + &longer;
        assert_eq!(
            kept(RetractionKey::declared(7, &longer)),
            RetractionKey::literal()
        );
        assert_eq!(
            RetractionKey::declared(7, &longer).names(&key),
            (7, &longer[..]),
            "CONTROL"
        );
    }

    /// A literal names the whole key; a declaration names its id and the end of the key it was
    /// made from, read against the key it is handed with, an empty rest included.
    ///
    /// # Control
    ///
    /// Reading the rest from the front of the key reds the second assertion.
    #[test]
    fn a_retraction_names_the_rest_of_the_key_it_is_read_against() {
        let key = "demo/example/**";
        assert_eq!(RetractionKey::literal().names(key), (0, key));
        assert_eq!(RetractionKey::declared(4, "/**").names(key), (4, "/**"));
        assert_eq!(RetractionKey::declared(4, "").names(key), (4, ""));
        assert_eq!(RetractionKey::declared(0, "/**").names(key), (0, key));
    }

    /// A key the rest does not end is named whole: one shorter than the rest, and one the rest
    /// would cut inside a character.
    #[test]
    fn a_key_the_rest_does_not_end_is_named_whole() {
        let short = RetractionKey::declared(9, "/a/b/c/d");
        assert_eq!(short.names("x"), (0, "x"));
        let cut = RetractionKey::declared(9, "b");
        assert_eq!(cut.names("aé"), (0, "aé"));
    }
}

#[cfg(test)]
mod group_key_tests {
    use super::GroupKey;
    use crate::wire_key::{KeyText, MappedId, WireKey};

    /// Each wire form of a key is sent as the same key: the whole text under no declaration, the
    /// declaration alone, and the declaration with the rest of the key.
    #[test]
    fn a_wire_key_is_sent_as_the_key_it_names() {
        let id = MappedId::new(7).expect("not zero");
        let text = KeyText::new("demo/example").expect("not empty");
        let rest = KeyText::new("/tail").expect("not empty");
        let cases = [
            (WireKey::Literal(text), 0, Some("demo/example")),
            (WireKey::Id(id), 7, None),
            (WireKey::IdSuffix(id, rest), 7, Some("/tail")),
        ];
        for (wire, mapping_id, suffix) in cases {
            let key = GroupKey::from(wire);
            assert_eq!(
                (key.mapping_id, key.suffix),
                (mapping_id, suffix),
                "{wire:?}"
            );
        }
    }
}

#[cfg(all(test, feature = "session-matching", feature = "declare-interest"))]
mod tests {
    use super::*;

    /// A form lent as an ask and kept again is the form it was, with a rest of the key or none.
    #[test]
    fn a_form_lent_as_an_ask_is_kept_as_the_same_form() {
        for form in [
            InterestForm {
                mapping_id: 7,
                suffix: Some(String::from("/tail")),
                aggregate: true,
            },
            InterestForm {
                mapping_id: 7,
                suffix: None,
                aggregate: false,
            },
        ] {
            let ask = form.as_ask();
            assert_eq!(ask.suffix, form.suffix.as_deref());
            assert_eq!(ask.to_form(), form);
        }
    }
}

#[cfg(all(test, feature = "declare-relay"))]
mod relayed_retraction_tests {
    use super::{relayed_retraction_names_key, EntityKind};
    use crate::policy::RetractionNaming;

    /// A node that retracts for another names no key under wz's own values, nor in a build whose
    /// package answers nothing. Turned red by a node that names the key it declared.
    #[test]
    fn a_node_names_no_key_of_anothers_entity_unless_a_package_says_so() {
        for kind in [
            EntityKind::Subscriber,
            EntityKind::Queryable,
            EntityKind::Token,
        ] {
            for naming in [
                RetractionNaming::None,
                RetractionNaming::Declared,
                RetractionNaming::Package,
            ] {
                let named = relayed_retraction_names_key(naming, kind);
                assert!(!named, "{naming:?} {kind:?}");
            }
        }
    }
}
