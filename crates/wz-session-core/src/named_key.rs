// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A key expression a session sends, as one value: its whole text, which what is checked and
//! counted of the message reads, and the form the wire names it by ([`WireKey`]), by a
//! declaration of the session's where one covers it.
//!
//! The two are one fact, so they are made together and cannot disagree: a literal from its text
//! alone ([`NamedKey::literal`]), and a key named by a declaration from its text and the
//! declaration as the table that holds it states it ([`NamedKey::under`], which takes the rest
//! of the text after the declared literal as the suffix). A [`Prefix`] is made by those tables
//! only, so no caller pairs an id with a literal of its own.
//!
//! [`WireKey`]: crate::wire_key::WireKey
//! [`NamedKey::literal`]: crate::named_key::NamedKey::literal
//! [`NamedKey::under`]: crate::named_key::NamedKey::under
//! [`Prefix`]: crate::named_key::Prefix

use crate::wire_key::{KeyText, MappedId, WireKey};

/// A declaration of the session's that a key may be named by: its id and the literal it names,
/// as the table that holds the declaration states them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Prefix<'p> {
    id: MappedId,
    literal: &'p str,
}

impl<'p> Prefix<'p> {
    /// The declaration `id` of `literal`, as a table of the session's declarations holds it.
    pub(crate) const fn of(id: MappedId, literal: &'p str) -> Self {
        Self { id, literal }
    }

    /// The declaration's id.
    pub const fn id(self) -> MappedId {
        self.id
    }

    /// The literal it names.
    pub const fn literal(self) -> &'p str {
        self.literal
    }
}

/// A key a session sends: its whole text and the form the wire names it by, which agree.
#[derive(Clone, Copy, Debug)]
pub struct NamedKey<'a> {
    text: KeyText<'a>,
    wire: WireKey<'a>,
    /// Whether the text passed the wire's pre-emit gate where the session's tables kept it
    /// (`Self::check_outbound`): set by those tables alone, from the judgement of the row. Only a
    /// build with the gate judges a key.
    #[cfg(all(feature = "outbound-key-canon", feature = "storage-profile"))]
    proven: bool,
}

/// Two keys are one key when their texts and wire forms are: what is known of the text is not
/// part of the key.
impl PartialEq for NamedKey<'_> {
    fn eq(&self, other: &Self) -> bool {
        self.text == other.text && self.wire == other.wire
    }
}

impl Eq for NamedKey<'_> {}

impl<'a> NamedKey<'a> {
    /// `text`, named whole on the wire; `None` for an empty text, which names no key.
    pub const fn literal(text: &'a str) -> Option<Self> {
        match KeyText::new(text) {
            Some(text) => Some(Self {
                text,
                wire: WireKey::Literal(text),
                #[cfg(all(feature = "outbound-key-canon", feature = "storage-profile"))]
                proven: false,
            }),
            None => None,
        }
    }

    /// `text`, named by the declaration `prefix` and the rest of the text after its literal;
    /// `None` for an empty text or one that does not start with the declared literal.
    pub fn under(text: &'a str, prefix: Prefix<'_>) -> Option<Self> {
        let rest = text.strip_prefix(prefix.literal)?;
        Some(Self {
            text: KeyText::new(text)?,
            wire: WireKey::mapped(prefix.id, KeyText::new(rest)),
            #[cfg(all(feature = "outbound-key-canon", feature = "storage-profile"))]
            proven: false,
        })
    }

    /// `text`, named by the declaration `declared` where that begins the text, and whole
    /// otherwise: with no declaration, or one the text does not start with. `None` for an empty
    /// text.
    // Out of line: every key a session's tables name, by a row's declaration or by an id, is
    // named through it.
    #[inline(never)]
    pub fn under_or_whole(text: &'a str, declared: Option<Prefix<'_>>) -> Option<Self> {
        declared
            .and_then(|prefix| Self::under(text, prefix))
            .or_else(|| Self::built(text))
            .or_else(|| Self::literal(text))
    }

    /// `text` named by its id in the build's table, which every node of the deployment holds
    /// declared, when the table lists it whole: one probe of the table, nothing kept, nothing
    /// told. `None` for a text the table does not list.
    #[cfg(feature = "static-key-ids")]
    fn built(text: &'a str) -> Option<Self> {
        let id = MappedId::new(crate::static_key_ids::BUILT.id_of(text)?)?;
        Self::under(text, Prefix::of(id, text))
    }

    /// No key is the build's in a build without its table.
    #[cfg(not(feature = "static-key-ids"))]
    #[inline(always)]
    fn built(_text: &'a str) -> Option<Self> {
        None
    }

    /// `text` named by the declaration `head` writes its Put for, with nothing after it: for a
    /// write filter's row that found the session names its key so
    /// ([`crate::session_tables::WriteFilterRow::keep_plan`]). `None` for an empty text.
    #[cfg(all(feature = "alloc", feature = "codec-push"))]
    pub(crate) fn by_head(text: &'a str, head: &crate::lent_push::PutHead) -> Option<Self> {
        Some(Self {
            text: KeyText::new(text)?,
            wire: WireKey::Id(MappedId::new(head.id())?),
            #[cfg(all(feature = "outbound-key-canon", feature = "storage-profile"))]
            proven: false,
        })
    }

    /// How the key is named, apart from its text ([`KeyShape`]): what a holder that copies the
    /// text keeps, to name the copy as this key is named.
    pub fn shape(self) -> KeyShape {
        let (by, rest) = match self.wire {
            WireKey::Literal(_) => (None, 0),
            WireKey::Id(id) => (Some(id), 0),
            WireKey::IdSuffix(id, rest) => (Some(id), rest.as_str().len()),
        };
        KeyShape {
            by,
            rest,
            #[cfg(all(feature = "outbound-key-canon", feature = "storage-profile"))]
            proven: self.proven,
        }
    }

    /// The whole text.
    pub const fn text(self) -> &'a str {
        self.text.as_str()
    }

    /// The form the wire names it by.
    pub const fn wire(self) -> WireKey<'a> {
        self.wire
    }

    /// This key, its text proven to pass the wire's pre-emit gate: for the session's tables, which
    /// judged it once where they kept it ([`crate::session_tables::SessionTables::named`]).
    #[cfg(all(feature = "outbound-key-canon", feature = "storage-profile"))]
    pub(crate) const fn proven(self) -> Self {
        Self {
            proven: true,
            ..self
        }
    }

    /// Whether the text was proven to pass the wire's pre-emit gate where it was kept.
    #[cfg(all(feature = "outbound-key-canon", feature = "storage-profile"))]
    pub const fn is_proven(self) -> bool {
        self.proven
    }

    /// The wire's pre-emit gate on the text under the session's `gate`
    /// ([`OutboundKeyGate::judge`]), judged again only for a key not proven where it was kept:
    /// every send of a declaration reads it, so a key the tables judged when they kept it is not
    /// walked again at each link it is announced or replayed on. A session that sends keys as they
    /// are held ([`OutboundKeyGate::AsHeld`]), and a build without the gate
    /// (`outbound-key-canon`), admit every key, as zenoh-pico sends the key its program holds.
    ///
    /// [`OutboundKeyGate::judge`]: crate::session_init_params::OutboundKeyGate::judge
    /// [`OutboundKeyGate::AsHeld`]: crate::session_init_params::OutboundKeyGate::AsHeld
    #[cfg(feature = "storage-profile")]
    pub fn check_outbound(
        self,
        gate: crate::session_init_params::OutboundKeyGate,
    ) -> Result<(), crate::keyexpr_canon::OutboundKeyexprError> {
        #[cfg(feature = "outbound-key-canon")]
        if self.proven {
            return Ok(());
        }
        gate.judge(self.text())
    }
}

/// How a key is named apart from its text ([`NamedKey::shape`]): the declaration it is named by,
/// if any, how many bytes at the end of its text follow that declaration, and whether its text
/// was proven where it was kept. It borrows nothing, so a holder that copies a key's text out of
/// the tables that keep it names the copy by it as the tables named the original.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct KeyShape {
    by: Option<MappedId>,
    rest: usize,
    #[cfg(all(feature = "outbound-key-canon", feature = "storage-profile"))]
    proven: bool,
}

impl KeyShape {
    /// `text` named as the key this shape was read off was: `None` for an empty text, or one
    /// shorter than the rest the shape names after its declaration.
    pub fn name(self, text: &str) -> Option<NamedKey<'_>> {
        let wire = match self.by {
            None => WireKey::Literal(KeyText::new(text)?),
            Some(id) => {
                let rest = text.get(text.len().checked_sub(self.rest)?..)?;
                WireKey::mapped(id, KeyText::new(rest))
            }
        };
        Some(NamedKey {
            text: KeyText::new(text)?,
            wire,
            #[cfg(all(feature = "outbound-key-canon", feature = "storage-profile"))]
            proven: self.proven,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A copy of a key's text named by the key's shape is the same key: a literal, one named by a
    /// declaration with a rest, and one the declaration covers whole. A text shorter than the rest
    /// names nothing. Turned red by a shape that drops the declaration or measures the rest from
    /// the front of the text.
    #[test]
    fn a_copy_named_by_the_keys_shape_is_the_same_key() {
        let id = MappedId::new(7).unwrap();
        let prefix = Prefix::of(id, "home/");
        let keys = [
            NamedKey::literal("home/temp").unwrap(),
            NamedKey::under("home/temp", prefix).unwrap(),
            NamedKey::under("home/", prefix).unwrap(),
        ];
        for key in keys {
            let copy = std::string::String::from(key.text());
            assert_eq!(key.shape().name(&copy), Some(key), "{key:?}");
        }
        assert_eq!(keys[1].shape().name("tem"), None, "shorter than its rest");
        assert_eq!(keys[0].shape().name(""), None);
    }

    /// A literal is its text on the wire; a key under a declaration is that declaration's id and
    /// the rest of the text, or the id alone when the declaration covers it all; a text that does
    /// not start with the declared literal, or an empty one, is no key.
    #[test]
    fn a_key_is_its_text_and_the_form_that_names_it() {
        let id = MappedId::new(7).unwrap();
        let prefix = Prefix::of(id, "home/");
        let literal = NamedKey::literal("home/temp").unwrap();
        assert_eq!(literal.text(), "home/temp");
        assert_eq!(literal.wire(), WireKey::literal("home/temp").unwrap());
        let under = NamedKey::under("home/temp", prefix).unwrap();
        assert_eq!(under.text(), "home/temp");
        assert_eq!(under.wire(), WireKey::mapped(id, KeyText::new("temp")));
        assert_eq!(
            NamedKey::under("home/", prefix).unwrap().wire(),
            WireKey::Id(id),
            "the declaration covers it all"
        );
        assert_eq!(NamedKey::under("away/temp", prefix), None);
        assert_eq!(NamedKey::literal(""), None);
    }

    /// A key is named under a declaration that begins it, and whole under one that does not or
    /// with none; an empty text is no key either way.
    #[test]
    fn a_key_is_named_under_its_declaration_or_whole() {
        let id = MappedId::new(7).unwrap();
        let prefix = Prefix::of(id, "home/");
        assert_eq!(
            NamedKey::under_or_whole("home/temp", Some(prefix)),
            NamedKey::under("home/temp", prefix)
        );
        assert_eq!(
            NamedKey::under_or_whole("away/temp", Some(prefix)),
            NamedKey::literal("away/temp"),
            "a declaration the text does not start with names it whole"
        );
        assert_eq!(
            NamedKey::under_or_whole("home/temp", None),
            NamedKey::literal("home/temp")
        );
        assert_eq!(NamedKey::under_or_whole("", Some(prefix)), None);
        assert_eq!(NamedKey::under_or_whole("", None), None);
    }

    /// A key the build's table lists whole is named by its id there where no declaration names
    /// it, and with no allocation; a declaration that begins it names it first, and a key the
    /// table lists only a prefix of, or does not list, goes whole. The fixture's table is the
    /// build's in the crate's tests (`static_key_ids/fixture.json`). Turned red by a key of the
    /// table sent whole, or a declaration passed over for the table.
    #[cfg(feature = "static-key-ids")]
    #[test]
    fn a_key_the_builds_table_lists_is_named_by_its_id_where_no_declaration_names_it() {
        let listed = MappedId::new(60_996).unwrap();
        let named = || NamedKey::under_or_whole("built/rig", None);
        #[cfg(feature = "alloc")]
        let named = crate::test_heap::refused(named);
        #[cfg(not(feature = "alloc"))]
        let named = named();
        let named = named.unwrap();
        assert_eq!(named.text(), "built/rig");
        assert_eq!(named.wire(), WireKey::Id(listed));
        let declared = MappedId::new(7).unwrap();
        assert_eq!(
            NamedKey::under_or_whole("built/rig", Some(Prefix::of(declared, "built/")))
                .unwrap()
                .wire(),
            WireKey::mapped(declared, KeyText::new("rig")),
            "the declaration that begins it first"
        );
        assert_eq!(
            NamedKey::under_or_whole("built/rig/x", None),
            NamedKey::literal("built/rig/x")
        );
        assert_eq!(
            NamedKey::under_or_whole("home/temp", None),
            NamedKey::literal("home/temp")
        );
    }

    /// A key made by a front end is not proven and is judged by the wire's gate, which refuses a
    /// text of the family pico aborts on; a key the tables proved is admitted with no walk, and is
    /// the same key as the unproven one. Turned red by a key proven where it was made
    /// (`NamedKey::literal`), or by the gate trusting an unproven key.
    #[cfg(all(feature = "outbound-key-canon", feature = "storage-profile"))]
    #[test]
    fn only_a_key_the_tables_proved_skips_the_wire_gate() {
        use crate::session_init_params::OutboundKeyGate::Canon;
        let refused = NamedKey::literal("**/c/*").unwrap();
        assert!(!refused.is_proven());
        assert!(refused.check_outbound(Canon).is_err());
        let plain = NamedKey::literal("home/temp").unwrap();
        assert!(!plain.is_proven());
        assert!(plain.check_outbound(Canon).is_ok());
        let proven = plain.proven();
        assert!(proven.is_proven());
        assert!(proven.check_outbound(Canon).is_ok());
        assert_eq!(
            proven, plain,
            "what is known of the text is not part of the key"
        );
    }

    /// A session that sends keys as they are held, and every session of a build without the
    /// outbound key gate, passes every key: the family a zenoh-pico peer's canonizer aborts on, and
    /// a text not in canon form, as well as a plain key. A session held to canon form refuses the
    /// first two exactly where the build has the gate. Turned red by `check_outbound` judging a key
    /// by the build alone, or under `AsHeld`.
    #[cfg(feature = "storage-profile")]
    #[test]
    fn a_key_is_judged_only_under_a_canon_gate_of_a_build_with_it() {
        use crate::session_init_params::OutboundKeyGate::{AsHeld, Canon};
        for text in ["**/c/*", "demo//a", "home/temp"] {
            let key = NamedKey::literal(text).unwrap();
            assert_eq!(key.check_outbound(AsHeld), Ok(()), "{text}");
            let refused = cfg!(feature = "outbound-key-canon") && text != "home/temp";
            assert_eq!(key.check_outbound(Canon).is_err(), refused, "{text}");
        }
    }
}
