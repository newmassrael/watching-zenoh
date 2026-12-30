// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! Control messages written from the caller's own text, with nothing built on a
//! heap: a declaration by its one writer (`LentDeclaration`), and an `Interest` or a
//! `ResponseFinal` by theirs (`LentInterest`, `ResponseFinalOf`), over the keyexpr the caller
//! holds, written straight into the slot its link lends (fixed-memory step S9d).
//!
//! # One writer of a declaration
//!
//! Every declaration a session, a group or a node sends is written by `LentDeclaration`. A
//! sender that needs the owned record (a router's egress, a tool) reads it back from the bytes
//! the writer writes (`WrittenDeclaration::read_back`), so no second body builds one. An
//! Interest and a `ResponseFinal` keep their owned builders as well
//! ([`crate::interest_build`], `crate::response_final_build`), for the senders that hold the
//! owned message; the writers here are the ones a send uses where it lends its slot.
//!
//! # One definition of every byte
//!
//! Each constant a writer here shares with another writer or reader of the same bytes is shared
//! rather than restated: the Declare envelope header, the `ext_qos` entry and the declare QoS
//! ([`crate::declare_ext_qos`]), the `Interest` and `InterestBody` header composition
//! ([`crate::interest_build`]), the queryable-info packing (`crate::queryable_info`) and the
//! `ext_keyexpr` inner header (`crate::declare_ext_keyexpr`). The tests hold every declaration
//! to a peer's, built apart from the writer, and to zenoh-pico's bytes, and every Interest and
//! `ResponseFinal` to its builder's.
//!
//! # What a caller owns
//!
//! A writer borrows the caller's text for its lifetime `'a` and holds its (fixed) extension
//! chain inline. The one declaration that needs a buffer of its own is the retraction that
//! NAMES its keyexpr (`NamedKeyexpr`): the extension's body is `[inner header | VLE id |
//! suffix]`, bytes that are not contiguous in anything the caller holds, so the caller makes the
//! body first, where it keeps it, and the writer borrows it.
//!
//! # Refusals
//!
//! Nothing here allocates, truncates or falls back. A keyexpr longer than the
//! link's lent slot is refused by the write (`CodecError::BufferOverflow` from
//! the lent sink), which the session counts; a keyexpr longer than the
//! session's `MAX_KEYEXPR_BYTES` is refused by the constructor of
//! `NamedKeyexpr` (`CodecError::BufferOverflow`). A keyexpr is declared by an id that is not
//! zero by its type: id `0` is the literal-keyexpr sentinel, and a declaration of it has no
//! meaning.

use sce_forge_runtime::codec::CodecError;

#[cfg(all(
    feature = "codec-declare",
    any(
        all(feature = "session-multicast", feature = "alloc"),
        feature = "declare-keyexpr",
        feature = "declare-subscriber",
        feature = "declare-queryable",
        feature = "declare-token",
        feature = "liveliness-token",
        feature = "declare-relay"
    )
))]
use crate::policy::DeclareQosExt;
#[cfg(all(
    feature = "codec-declare",
    any(
        all(feature = "session-multicast", feature = "alloc"),
        feature = "declare-keyexpr",
        feature = "declare-subscriber",
        feature = "declare-queryable",
        feature = "declare-token",
        feature = "liveliness-token",
        feature = "declare-relay"
    )
))]
use wz_codecs::wire_const;

use crate::declare_ext_qos::{QOS_DECLARE, QOS_EXT_HEADER};
use crate::interest_build::{interest_body_header, interest_header, InterestKinds};

use crate::lent_layout::{chained, len_of, Layout};

// ── Declare ──────────────────────────────────────────────────────────────────

/// The body of an `ext_keyexpr` extension, written where its caller keeps it:
/// `[inner header | VLE(mapping id) | suffix]`, the bytes
/// `crate::declare_ext_keyexpr::build_ext_wireexpr` makes in a `Vec`. A
/// retraction that NAMES the key it retracts borrows it.
///
/// The head is laid out over the session's one sink (`lent_layout::Layout`),
/// whose VLE is the one every generated codec writes through it and not a second
/// implementation of it.
/// The body is held in [`PlacedBytes`](crate::bounded::PlacedBytes), its length
/// first and its room read as a value, and named in place ([`Self::name`]) rather
/// than made and returned: no frame or copy of the body's room is on the way, so
/// its code is one body for every `MAX_KEYEXPR_BYTES` (R4800).
#[cfg(feature = "codec-declare")]
#[derive(Clone)]
pub struct NamedKeyexpr {
    body: NamedBody,
}

/// The storage of a [`NamedKeyexpr`]'s `ext_keyexpr` body: the inner header, a VLE id (at most
/// nine bytes) and a suffix of at most [`crate::caps::MAX_KEYEXPR_BYTES`], the longest keyexpr a
/// session keeps text for.
#[cfg(feature = "codec-declare")]
type NamedBody =
    crate::bounded::PlacedBytes<{ NAMED_KEYEXPR_HEAD + crate::caps::MAX_KEYEXPR_BYTES }>;

/// The longest `ext_keyexpr` body a [`NamedKeyexpr`] holds, its storage's bytes.
#[cfg(feature = "codec-declare")]
pub const NAMED_KEYEXPR_BYTES: usize = NamedBody::BYTES;

/// The inner header and the longest VLE of a mapping id: the head of a [`NamedKeyexpr`]'s body.
#[cfg(feature = "codec-declare")]
const NAMED_KEYEXPR_HEAD: usize = 1 + 9;

#[cfg(feature = "codec-declare")]
impl NamedKeyexpr {
    /// A body that names nothing yet, nothing of it written: what [`Self::name`] names a key
    /// in, where its caller keeps it.
    pub const fn empty() -> Self {
        Self {
            body: crate::bounded::PlacedBytes::new(),
        }
    }

    /// Name the key `mapping_id` + `suffix` (`0` + the whole keyexpr names a
    /// literal), in place of what the body named. `CodecError::BufferOverflow` when
    /// `suffix` is longer than `limit`, the session's `MAX_KEYEXPR_BYTES`
    /// ([`SessionLimits::max_keyexpr_bytes_held`](crate::limits::SessionLimits::max_keyexpr_bytes_held)):
    /// the refusal of a key this session holds no text for, never a truncated one, with
    /// the body naming nothing. The limit's domain keeps it at most the capacity the
    /// body is sized by.
    pub fn name(
        &mut self,
        mapping_id: crate::wire_id::ExprId,
        suffix: &str,
        limit: crate::limits::MaxKeyexprBytesHeld,
    ) -> Result<(), CodecError> {
        self.body.clear();
        // The bound is on the suffix, whatever the id's VLE costs: a key is
        // refused by what it IS, not by how wide the id beside it happens to be.
        // The value is compared even where the build fixes it: the body is wider than the
        // bound by the id, so the body alone would not refuse at the bound.
        if !limit.get().admits(suffix.len()) {
            return Err(CodecError::BufferOverflow);
        }
        let mut head = [0u8; NAMED_KEYEXPR_HEAD];
        let has_suffix = if suffix.is_empty() {
            0
        } else {
            crate::declare_ext_keyexpr::INNER_HAS_SUFFIX
        };
        let mut out = Layout::window(&mut head);
        out.byte(crate::declare_ext_keyexpr::INNER_IS_LOCAL | has_suffix);
        out.vle(u64::from(mapping_id));
        // The inner header and the longest VLE are the head's room, so the window holds them.
        let left = out.left().ok_or(CodecError::BufferOverflow)?;
        let head = head
            .get(..NAMED_KEYEXPR_HEAD.wrapping_sub(left))
            .unwrap_or_default();
        // Held within the bound its storage is sized by, so the entry lends it
        // to the `ZBuf` with no check.
        let named = self
            .body
            .push(head)
            .and_then(|()| self.body.push(suffix.as_bytes()));
        if named.is_err() {
            self.body.clear();
            return Err(CodecError::BufferOverflow);
        }
        Ok(())
    }

    /// The body for the key `mapping_id` + `suffix`, made and returned whole: [`Self::name`]
    /// on an empty body. A holder that keeps the body where it names it calls `name` there and
    /// copies no body's room.
    pub fn new(
        mapping_id: crate::wire_id::ExprId,
        suffix: &str,
        limit: crate::limits::MaxKeyexprBytesHeld,
    ) -> Result<Self, CodecError> {
        let mut named = Self::empty();
        named.name(mapping_id, suffix, limit)?;
        Ok(named)
    }

    /// The body for a LITERAL keyexpr (mapping id `0`), the form a sourced
    /// retraction carries, as [`Self::new`] makes it.
    pub fn literal(
        keyexpr: &str,
        limit: crate::limits::MaxKeyexprBytesHeld,
    ) -> Result<Self, CodecError> {
        Self::new(0, keyexpr, limit)
    }

    /// The body as a retraction names its key by, borrowed.
    pub fn ext(&self) -> KeyexprExt<'_> {
        KeyexprExt {
            body: self.body.as_bytes(),
        }
    }
}

/// The `ext_keyexpr` body a retraction names its key by, `[inner header | VLE(mapping id) |
/// suffix]`, borrowed from where it was written: a session's [`NamedKeyexpr`], or, for a key no
/// session bound holds, a node's heap (`LiteralKeyexpr`).
#[cfg(feature = "codec-declare")]
#[derive(Debug, Clone, Copy)]
pub struct KeyexprExt<'a> {
    body: &'a [u8],
}

#[cfg(feature = "codec-declare")]
impl<'a> KeyexprExt<'a> {
    /// The extension's body, `[inner header | VLE(mapping id) | suffix]`, as a retraction that
    /// names its key writes it.
    pub fn body(self) -> &'a [u8] {
        self.body
    }
}

/// The `ext_keyexpr` body of a LITERAL key (mapping id `0`) on the heap, of any length the
/// protocol carries: what a node retracts a key it relays for others by, which no session's
/// `MAX_KEYEXPR_BYTES` bounds. [`NamedKeyexpr::literal`] is its bounded twin, of the same bytes.
#[cfg(feature = "declare-relay")]
pub struct LiteralKeyexpr {
    body: alloc::vec::Vec<u8>,
}

#[cfg(feature = "declare-relay")]
impl LiteralKeyexpr {
    /// The body naming `keyexpr`, written by the one writer of the body
    /// (`crate::declare_ext_keyexpr::ext_wireexpr_body_into`).
    pub fn new(keyexpr: &str) -> Self {
        Self {
            body: crate::declare_ext_keyexpr::ext_wireexpr_body(0, keyexpr),
        }
    }

    /// The body as a retraction names its key by, borrowed.
    pub fn ext(&self) -> KeyexprExt<'_> {
        KeyexprExt { body: &self.body }
    }
}

/// The `Declare` envelope's header under `form`
/// ([`crate::declare_ext_qos::declare_envelope_header`]), plus `I` when it answers the interest
/// `interest_id`.
#[cfg(all(
    feature = "codec-declare",
    any(
        all(feature = "session-multicast", feature = "alloc"),
        feature = "declare-keyexpr",
        feature = "declare-subscriber",
        feature = "declare-queryable",
        feature = "declare-token",
        feature = "liveliness-token",
        feature = "declare-relay"
    )
))]
fn envelope_header(form: DeclareQosExt, interest_id: Option<u64>) -> u8 {
    let mut header = crate::declare_ext_qos::declare_envelope_header(form);
    if interest_id.is_some() {
        header |= wire_const::FLAG_N_DECLARE_I;
    }
    header
}

/// The namespace a declaration's literal key is written under ([`WrittenDeclaration::under_namespace`]):
/// none where it is written as it is held.
#[cfg(all(
    feature = "routing-namespace",
    feature = "codec-declare",
    any(
        all(feature = "session-multicast", feature = "alloc"),
        feature = "declare-keyexpr",
        feature = "declare-subscriber",
        feature = "declare-queryable",
        feature = "declare-token",
        feature = "liveliness-token",
        feature = "declare-relay"
    )
))]
type KeyNamespace<'n> = Option<&'n str>;

/// A build that writes no key under a namespace holds none.
#[cfg(all(
    not(feature = "routing-namespace"),
    feature = "codec-declare",
    any(
        all(feature = "session-multicast", feature = "alloc"),
        feature = "declare-keyexpr",
        feature = "declare-subscriber",
        feature = "declare-queryable",
        feature = "declare-token",
        feature = "liveliness-token",
        feature = "declare-relay"
    )
))]
type KeyNamespace<'n> = core::marker::PhantomData<&'n str>;

/// The pieces the suffix of a declaration's key is written from, held where its parts lend them:
/// the declaration's suffix, or, for a literal key (id `0`) written under a namespace, the
/// namespace, `/` and the suffix one after the other under one length, the key upstream's egress
/// makes a text of its own (`zenoh/src/net/routing/namespace.rs` @
/// `fn handle_namespace_egress(&self, key_expr: &mut WireExpr, new_keyexpr_declare: bool) {`).
/// A key named by an alias passes as it is: its declaration carried the namespace.
#[cfg(all(
    feature = "routing-namespace",
    feature = "codec-declare",
    any(
        all(feature = "session-multicast", feature = "alloc"),
        feature = "declare-keyexpr",
        feature = "declare-subscriber",
        feature = "declare-queryable",
        feature = "declare-token",
        feature = "liveliness-token",
        feature = "declare-relay"
    )
))]
struct KeyPieces<'k> {
    pieces: [&'k str; 3],
    held: usize,
}

#[cfg(all(
    feature = "routing-namespace",
    feature = "codec-declare",
    any(
        all(feature = "session-multicast", feature = "alloc"),
        feature = "declare-keyexpr",
        feature = "declare-subscriber",
        feature = "declare-queryable",
        feature = "declare-token",
        feature = "liveliness-token",
        feature = "declare-relay"
    )
))]
impl<'k> KeyPieces<'k> {
    fn of(
        namespace: KeyNamespace<'k>,
        mapping_id: crate::wire_id::ExprId,
        suffix: Option<&'k str>,
    ) -> Self {
        let rest = suffix.filter(|rest| !rest.is_empty());
        match (namespace.filter(|_| mapping_id == 0), rest) {
            (Some(namespace), Some(rest)) => Self {
                pieces: [namespace, "/", rest],
                held: 3,
            },
            // The namespace alone is the key where it prefixes an empty one.
            (Some(namespace), None) => Self {
                pieces: [namespace, "", ""],
                held: 1,
            },
            (None, _) => Self {
                pieces: [suffix.unwrap_or_default(), "", ""],
                held: usize::from(suffix.is_some()),
            },
        }
    }

    /// The pieces the suffix is written from, `None` for a key with no suffix.
    fn held(&self) -> Option<&[&'k str]> {
        self.pieces.get(..self.held).filter(|held| !held.is_empty())
    }
}

/// The suffix of a declaration's key, held where its parts lend it: a build that writes no key
/// under a namespace writes the suffix alone.
#[cfg(all(
    not(feature = "routing-namespace"),
    feature = "codec-declare",
    any(
        all(feature = "session-multicast", feature = "alloc"),
        feature = "declare-keyexpr",
        feature = "declare-subscriber",
        feature = "declare-queryable",
        feature = "declare-token",
        feature = "liveliness-token",
        feature = "declare-relay"
    )
))]
struct KeyPieces<'k> {
    suffix: Option<&'k str>,
}

#[cfg(all(
    not(feature = "routing-namespace"),
    feature = "codec-declare",
    any(
        all(feature = "session-multicast", feature = "alloc"),
        feature = "declare-keyexpr",
        feature = "declare-subscriber",
        feature = "declare-queryable",
        feature = "declare-token",
        feature = "liveliness-token",
        feature = "declare-relay"
    )
))]
impl<'k> KeyPieces<'k> {
    fn of(
        namespace: KeyNamespace<'k>,
        mapping_id: crate::wire_id::ExprId,
        suffix: Option<&'k str>,
    ) -> Self {
        let _ = (namespace, mapping_id);
        Self { suffix }
    }

    /// The suffix, `None` for a key with no suffix.
    fn held(&self) -> Option<&[&'k str]> {
        self.suffix.as_ref().map(core::slice::from_ref)
    }
}

/// The `M` bit of a declaration body's header: its key is in the sender's space (the `Local` arm),
/// as every key a [`LentDeclaration`] writes is. A keyexpr's declaration has no such bit, so a
/// build that declares keyexprs alone writes none.
#[cfg(all(
    feature = "codec-declare",
    any(
        feature = "declare-subscriber",
        feature = "declare-queryable",
        feature = "declare-token",
        feature = "liveliness-token",
        feature = "declare-relay"
    )
))]
const FLAG_DECL_M: u8 = 0x40;

/// The `N` bit of a declaration body's header: its key carries a suffix.
#[cfg(all(
    feature = "codec-declare",
    any(
        all(feature = "session-multicast", feature = "alloc"),
        feature = "declare-keyexpr",
        feature = "declare-subscriber",
        feature = "declare-queryable",
        feature = "declare-token",
        feature = "liveliness-token",
        feature = "declare-relay"
    )
))]
const FLAG_DECL_N: u8 = 0x20;

/// A declaration as the fields it is written from, in the order a reader reads them: the envelope
/// (its header, the interest it answers, the declare QoS), then the body (its header, its id, its
/// key and the one extension a kind carries), each header's `N` and `Z` bits set from what the
/// fields hold. Written by hand until the codec writes a chain's known extensions from typed fields
/// (SCE request SR30), as zenoh-pico's `_z_declare_encode` writes them; the codec's writer replaces
/// it then (size register step `codec-tx-W`), and the tests that hold these bytes to a peer's,
/// which the generated codec writes, hold that writer.
#[cfg(all(
    feature = "codec-declare",
    any(
        all(feature = "session-multicast", feature = "alloc"),
        feature = "declare-keyexpr",
        feature = "declare-subscriber",
        feature = "declare-queryable",
        feature = "declare-token",
        feature = "liveliness-token",
        feature = "declare-relay"
    )
))]
#[derive(Clone, Copy)]
struct DeclarationFields<'k> {
    /// The envelope's header with its `I` bit; its `Z` bit is the QoS's.
    envelope: u8,
    /// The interest the envelope answers.
    interest_id: Option<u64>,
    /// Whether the envelope carries the declare QoS.
    qos: bool,
    /// The body's header with its `M` bit where it has one.
    header: u8,
    /// The body's id; none for the close of an interest's answer.
    id: Option<u64>,
    /// The key: its id in the sender's space, and the pieces of its suffix under one length.
    key: Option<(crate::wire_id::ExprId, Option<&'k [&'k str]>)>,
    /// The queryable's info, which rides no extension at its default, zero.
    info: u64,
    /// The `ext_keyexpr` body a retraction names its key by, its pieces under one length.
    named: Option<&'k [&'k [u8]]>,
}

#[cfg(all(
    feature = "codec-declare",
    any(
        all(feature = "session-multicast", feature = "alloc"),
        feature = "declare-keyexpr",
        feature = "declare-subscriber",
        feature = "declare-queryable",
        feature = "declare-token",
        feature = "liveliness-token",
        feature = "declare-relay"
    )
))]
impl<'k> DeclarationFields<'k> {
    /// The envelope of `form` around a body of `header` and no field, naming `interest_id` where
    /// it answers one; its QoS rides where `form` stamps it.
    fn envelope(form: DeclareQosExt, interest_id: Option<u64>, header: u8) -> Self {
        Self {
            envelope: envelope_header(form, interest_id),
            interest_id,
            qos: matches!(
                crate::policy_binding::in_build(form),
                DeclareQosExt::Stamped
            ),
            header,
            id: None,
            key: None,
            info: 0,
            named: None,
        }
    }

    /// The fields laid out over `out`. `LengthOutOfRange`, before the first byte, for a key's
    /// suffix past the protocol's `u16` length or a named key past its `u32`.
    fn lay(&self, out: &mut Layout<'_>) -> Result<(), CodecError> {
        let suffix = self.key.and_then(|(_, suffix)| suffix).map(|pieces| {
            (
                pieces,
                pieces
                    .iter()
                    .map(|piece| piece.len())
                    .fold(0, usize::saturating_add),
            )
        });
        let named = self.named.map(|pieces| {
            (
                pieces,
                pieces
                    .iter()
                    .map(|piece| piece.len())
                    .fold(0, usize::saturating_add),
            )
        });
        if suffix.is_some_and(|(_, len)| len > usize::from(u16::MAX))
            || named.is_some_and(|(_, len)| u32::try_from(len).is_err())
        {
            return Err(CodecError::LengthOutOfRange);
        }
        out.byte(chained(
            self.envelope & !crate::ext_nodeid::MESSAGE_FLAG_Z,
            usize::from(self.qos),
        ));
        if let Some(interest_id) = self.interest_id {
            out.vle(interest_id);
        }
        if self.qos {
            out.byte(QOS_EXT_HEADER);
            out.vle(u64::from(QOS_DECLARE.raw));
        }
        let mut left = usize::from(self.info != 0).saturating_add(usize::from(named.is_some()));
        let header = if suffix.is_some() {
            self.header | FLAG_DECL_N
        } else {
            self.header
        };
        out.byte(chained(header, left));
        if let Some(id) = self.id {
            out.vle(id);
        }
        if let Some((mapping_id, _)) = self.key {
            out.vle(u64::from(mapping_id));
        }
        if let Some((pieces, len)) = suffix {
            out.vle(len_of(len));
            for piece in pieces {
                out.bytes(piece.as_bytes());
            }
        }
        if self.info != 0 {
            left = left.saturating_sub(1);
            out.byte(chained(
                crate::queryable_info::QUERYABLE_INFO_EXT_HEADER,
                left,
            ));
            out.vle(self.info);
        }
        if let Some((pieces, len)) = named {
            out.byte(crate::declare_ext_keyexpr::KEYEXPR_EXT_HEADER);
            out.vle(len_of(len));
            for piece in pieces {
                out.bytes(piece);
            }
        }
        Ok(())
    }
}

// ── Interest ─────────────────────────────────────────────────────────────────

/// The longest suffix of a key an Interest names: its length is the protocol's `u16`.
const SUFFIX_MAX: usize = u16::MAX as usize;

/// `suffix` where it is within the protocol's `u16` length; `LengthOutOfRange` past it.
fn bounded_suffix(suffix: Option<&str>) -> Result<Option<&str>, CodecError> {
    match suffix {
        Some(text) if text.len() > SUFFIX_MAX => Err(CodecError::LengthOutOfRange),
        _ => Ok(suffix),
    }
}

/// An `Interest` as the fields it is written from ([`interest`], [`interest_exact`],
/// [`interest_final`] and their kin), each written by hand in the order a reader reads them:
/// the header (`C`, `F`, and `Z` where the declare QoS rides), the interest's id, the body
/// that asks (its header, and the key in the sender's space with its suffix), and the QoS.
/// Written by hand until the codec writes a chain's known extensions from typed fields (SCE
/// request SR30), as zenoh-pico's `_z_interest_encode` writes them; the codec's writer replaces
/// it then (size register step `codec-tx-W`), and the tests that hold these bytes to the owned
/// builders', which the generated codec writes, hold that writer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LentInterest<'a> {
    /// The header with its `C` and `F` bits; its `Z` bit is [`Self::propagated`]'s.
    header: u8,
    interest_id: u64,
    /// What it asks: none for a Final.
    ask: Option<InterestAsk<'a>>,
    /// Whether it carries the declare `ext_qos` ([`QOS_DECLARE`]).
    propagated: bool,
}

/// The body of an `Interest` that asks: its header (the kinds, `R`, `N`, `M` and `A`) and the
/// key, its id in the sender's space and its suffix, none for an Interest on every key.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct InterestAsk<'a> {
    header: u8,
    key: Option<(crate::wire_id::ExprId, Option<&'a str>)>,
}

impl LentInterest<'_> {
    /// The header the Interest is written with, its `Z` bit set where the declare QoS rides.
    pub fn header(&self) -> u8 {
        chained(self.header, usize::from(self.propagated))
    }

    /// The Interest written into `w`.
    pub fn encode<K: sce_forge_runtime::codec::SceSink>(&self, w: &mut K) -> Result<(), K::Error> {
        w.write_u8(self.header())?;
        w.write_vle_u64(self.interest_id)?;
        if let Some(ask) = self.ask {
            w.write_u8(ask.header)?;
            if let Some((mapping_id, suffix)) = ask.key {
                w.write_vle_u64(u64::from(mapping_id))?;
                if let Some(text) = suffix {
                    w.write_vle_u64(len_of(text.len()))?;
                    w.write_bytes(text.as_bytes())?;
                }
            }
        }
        if self.propagated {
            w.write_u8(QOS_EXT_HEADER)?;
            w.write_vle_u64(u64::from(QOS_DECLARE.raw))?;
        }
        Ok(())
    }
}

/// An `Interest` asking for `kinds` on `(keyexpr_mapping_id, keyexpr_suffix)`,
/// CURRENT and/or FUTURE, optionally aggregated.
/// `crate::interest_build::build_interest_kinds_with_aggregate`, written in
/// place; with the three flags it is every `build_interest_*` that asks a keyexpr
/// (`subscribers`, `queryables`, the liveliness `get` and `subscriber`, `kinds`).
/// The suffix is the caller's to hold: the Interest borrows it where it lies.
pub fn interest<'a>(
    interest_id: u64,
    kinds: InterestKinds,
    current: bool,
    future: bool,
    aggregate: bool,
    keyexpr_mapping_id: crate::wire_id::ExprId,
    keyexpr_suffix: Option<&'a str>,
) -> Result<LentInterest<'a>, CodecError> {
    // Neither CURRENT nor FUTURE is the Final form, which asks for nothing and holds no body.
    if !(current || future) {
        return Err(CodecError::PresentIfMismatch);
    }
    interest_or_final(
        interest_id,
        InterestKinds::KEYEXPRS | kinds,
        current,
        future,
        aggregate,
        keyexpr_mapping_id,
        keyexpr_suffix,
    )
}

/// [`interest`] asking for `kinds` exactly, or, with neither CURRENT nor FUTURE, the Final of
/// `interest_id` ([`interest_final`]), which holds no body: everything a session sends of an
/// interest of its own, laid out by one body. `LengthOutOfRange` for a suffix past its `u16`
/// length.
pub fn interest_or_final<'a>(
    interest_id: u64,
    kinds: InterestKinds,
    current: bool,
    future: bool,
    aggregate: bool,
    keyexpr_mapping_id: crate::wire_id::ExprId,
    keyexpr_suffix: Option<&'a str>,
) -> Result<LentInterest<'a>, CodecError> {
    let suffix = bounded_suffix(keyexpr_suffix)?;
    Ok(LentInterest {
        header: interest_header(current, future),
        interest_id,
        ask: (current || future).then_some(InterestAsk {
            header: interest_body_header(kinds, Some(suffix.is_some()), aggregate),
            key: Some((keyexpr_mapping_id, suffix)),
        }),
        propagated: false,
    })
}

/// An `Interest` with no keyexpr: every declaration of `kinds` is asked for
/// (`R`, `N` and `M` clear).
/// `crate::interest_build::build_interest_propagated` without a keyexpr, but
/// with no `ext_qos` (see [`interest_propagated`]).
pub fn interest_unrestricted<'a>(
    interest_id: u64,
    kinds: InterestKinds,
    current: bool,
    future: bool,
    aggregate: bool,
) -> LentInterest<'a> {
    assert!(
        current || future,
        "an Interest with neither CURRENT nor FUTURE is a Final, which asks for nothing",
    );
    LentInterest {
        header: interest_header(current, future),
        interest_id,
        ask: Some(InterestAsk {
            header: interest_body_header(InterestKinds::KEYEXPRS | kinds, None, aggregate),
            key: None,
        }),
        propagated: false,
    }
}

/// An `Interest` carrying the declare `ext_qos` ([`QOS_DECLARE`]), the shape the
/// liveliness SUBSCRIBER and every propagated interest send: `interest` with the
/// extension attached and the header's `Z` set.
/// `crate::interest_build::build_interest_liveliness_subscriber` and
/// `crate::interest_build::build_interest_propagated`, written in place.
pub fn interest_propagated(interest: LentInterest<'_>) -> LentInterest<'_> {
    LentInterest {
        propagated: true,
        ..interest
    }
}

/// An `Interest` asking for `kinds` exactly (`K` only when they name it) on the keyexpr `keyexpr`
/// names, or on every key without one. `crate::interest_build::build_interest_exact`, written in
/// place: `LengthOutOfRange` for a suffix past its `u16` length, and `PresentIfMismatch` for neither
/// CURRENT nor FUTURE, a Final, which holds no body.
pub fn interest_exact<'a>(
    interest_id: u64,
    kinds: InterestKinds,
    current: bool,
    future: bool,
    keyexpr: Option<(crate::wire_id::ExprId, Option<&'a str>)>,
) -> Result<LentInterest<'a>, CodecError> {
    let key = keyexpr
        .map(|(mapping_id, suffix)| bounded_suffix(suffix).map(|suffix| (mapping_id, suffix)))
        .transpose()?;
    if !(current || future) {
        return Err(CodecError::PresentIfMismatch);
    }
    Ok(LentInterest {
        header: interest_header(current, future),
        interest_id,
        ask: Some(InterestAsk {
            header: interest_body_header(kinds, key.map(|(_, suffix)| suffix.is_some()), false),
            key,
        }),
        propagated: false,
    })
}

/// The `Interest` asking its receiver for the key it declared under `number`.
/// `crate::interest_build::build_interest_in_key`, written in place.
pub fn interest_in_key<'a>(interest_id: u64, number: crate::wire_id::ExprId) -> LentInterest<'a> {
    LentInterest {
        header: interest_header(true, false),
        interest_id,
        ask: Some(InterestAsk {
            header: crate::interest_build::key_ask_body(),
            key: Some((number, None)),
        }),
        propagated: false,
    }
}

/// The `Interest` that cancels `interest_id` (no body).
/// `crate::interest_build::build_interest_final`, written in place.
pub fn interest_final<'a>(interest_id: u64) -> LentInterest<'a> {
    LentInterest {
        header: interest_header(false, false),
        interest_id,
        ask: None,
        propagated: false,
    }
}

/// [`interest_final`] carrying the declare `ext_qos`: the cancel a propagating
/// broker sends. `crate::interest_build::build_interest_final_propagated`.
pub fn interest_final_propagated<'a>(interest_id: u64) -> LentInterest<'a> {
    interest_propagated(interest_final(interest_id))
}

/// An `Interest` ([`LentInterest`]) as the argument of its one writer: the body a link and a
/// group write every Interest they ask with, not generic, so the writer of an `Interest` is
/// compiled once, over the one layout, whoever sends it.
#[derive(Clone, Copy)]
pub struct InterestOf<'a, 'i>(pub &'a LentInterest<'i>);

impl InterestOf<'_, '_> {
    // Out of line: a sender that hands it on through a closure of its own calls this body and
    // does not carry a copy of it.
    #[inline(never)]
    pub fn write_wire(&self, out: &mut Layout<'_>) -> Result<(), CodecError> {
        let Ok(()) = self.0.encode(out);
        Ok(())
    }
}

// ── ResponseFinal ────────────────────────────────────────────────────────────

/// The bytes the final of `request_id` with `qos` encodes to ([`ResponseFinalOf`]): what a
/// sender asks a link to lend for it, since a `ResponseFinal` has no size constant. Its own frame,
/// not inlined, so the value it counts is on the stack only while it counts.
///
/// Counted by the final's one layout (`Layout::count`), so the writer of a `ResponseFinal` is one
/// copy, over the layout, for the count and the store.
#[cfg(feature = "codec-response-final")]
#[inline(never)]
pub fn response_final_len(
    request_id: crate::wire_id::RequestId,
    qos: crate::sample::QosLevel,
) -> usize {
    let mut out = Layout::count();
    let Ok(()) = ResponseFinalOf { request_id, qos }.encode(&mut out);
    out.counted()
}

/// The final of the replies to a query, as the arguments of its writer: the one writer a link and
/// a group write it with, not generic, so it is compiled once whoever sends it.
#[cfg(feature = "codec-response-final")]
#[derive(Clone, Copy)]
pub struct ResponseFinalOf {
    /// The query it ends.
    pub request_id: crate::wire_id::RequestId,
    /// The query's QoS, which its `ext_qos` carries unless it is the default.
    pub qos: crate::sample::QosLevel,
}

/// The header of a `ResponseFinal`, before its `Z` bit.
#[cfg(feature = "codec-response-final")]
const RESPONSE_FINAL_HEADER: u8 = 0x1A;

#[cfg(feature = "codec-response-final")]
impl ResponseFinalOf {
    /// The `ResponseFinal` closing the reply stream of its query, written into `w` by hand,
    /// carrying its QoS as `ext_qos` unless it is the default (the omit-on-default rule of
    /// `crate::declare_ext_qos::set_response_final_qos`).
    /// `crate::response_final_build::build_response_final`, written in place; by hand for the
    /// reason [`LentInterest`] is.
    pub fn encode<K: sce_forge_runtime::codec::SceSink>(&self, w: &mut K) -> Result<(), K::Error> {
        let stated = self.qos != crate::sample::QosLevel::DEFAULT;
        w.write_u8(chained(RESPONSE_FINAL_HEADER, usize::from(stated)))?;
        w.write_vle_u64(u64::from(self.request_id))?;
        if stated {
            w.write_u8(QOS_EXT_HEADER)?;
            w.write_vle_u64(u64::from(self.qos.raw))?;
        }
        Ok(())
    }
}

#[cfg(feature = "codec-response-final")]
impl ResponseFinalOf {
    // Out of line: a sender that hands it on through a closure of its own calls this body and
    // does not carry a copy of it.
    #[inline(never)]
    pub fn write_wire(&self, out: &mut Layout<'_>) -> Result<(), CodecError> {
        let Ok(()) = self.encode(out);
        Ok(())
    }
}

// ── One writer of every declaration ─────────────────────────────────────────

/// A declaration written from its parts, as the arguments of the writer of this module that
/// makes it: every declaration a session sends its link, and every one a group sends, where an
/// owned `DeclareOwned` would be built only to be encoded and dropped. Its writer
/// (`WrittenDeclaration::write_wire`) is one body, not generic, so the encoder of each kind is
/// compiled once into it whoever sends the declaration.
///
/// Each kind is here where a sender of it is: a link's under its own declaration plane, and a
/// group's (`session-multicast` with a heap) under the plane the group declares it by.
#[cfg(all(
    feature = "codec-declare",
    any(
        all(feature = "session-multicast", feature = "alloc"),
        feature = "declare-keyexpr",
        feature = "declare-subscriber",
        feature = "declare-queryable",
        feature = "declare-token",
        feature = "liveliness-token",
        feature = "declare-relay"
    )
))]
#[derive(Debug, Clone, Copy)]
pub enum LentDeclaration<'a> {
    /// The close of an interest's answer.
    #[cfg(any(
        feature = "liveliness-token",
        feature = "declare-subscriber",
        feature = "declare-relay"
    ))]
    FinalReply {
        /// The interest it closes.
        interest_id: u64,
    },
    /// A subscriber declared in answer to an interest.
    #[cfg(feature = "declare-subscriber")]
    SubscriberReply {
        /// The interest it answers.
        interest_id: u64,
        /// The subscriber's id.
        subscriber_id: u64,
        /// The subscriber's key, literal.
        keyexpr: &'a str,
    },
    /// A queryable declared in answer to an interest.
    #[cfg(all(
        feature = "declare-queryable",
        any(feature = "liveliness-token", feature = "declare-subscriber"),
        feature = "alloc"
    ))]
    QueryableReply {
        /// The interest it answers.
        interest_id: u64,
        /// The queryable's id.
        queryable_id: u64,
        /// The queryable's key, literal.
        keyexpr: &'a str,
        /// Whether the queryable is complete.
        complete: bool,
    },
    /// A keyexpr a group declared, sent to a member that asked for the keyexprs held now.
    #[cfg(all(
        any(feature = "liveliness-token", feature = "declare-subscriber"),
        all(feature = "session-multicast", feature = "alloc")
    ))]
    KeyexprReply {
        /// The interest it answers.
        interest_id: u64,
        /// The id the keyexpr was declared as.
        mapping_id: core::num::NonZero<crate::wire_id::ExprId>,
        /// The keyexpr, literal.
        keyexpr: &'a str,
    },
    /// The answer to an interest in liveliness tokens for one held token.
    #[cfg(feature = "liveliness-token")]
    TokenReply {
        /// The held token's id.
        token_id: u64,
        /// The held token's key, literal.
        keyexpr: &'a str,
        /// The interest it answers.
        interest_id: u64,
    },
    /// A subscriber declared on `mapping_id` and `suffix`.
    #[cfg(any(feature = "declare-subscriber", feature = "declare-relay"))]
    Subscriber {
        /// The subscriber's id.
        id: u64,
        /// The keyexpr id its key is declared on, 0 for none.
        mapping_id: crate::wire_id::ExprId,
        /// The key's suffix, if it has one.
        suffix: Option<&'a str>,
    },
    /// A queryable declared on `mapping_id` and `suffix`.
    #[cfg(any(feature = "declare-queryable", feature = "declare-relay"))]
    Queryable {
        /// The queryable's id.
        id: u64,
        /// The keyexpr id its key is declared on, 0 for none.
        mapping_id: crate::wire_id::ExprId,
        /// The key's suffix, if it has one.
        suffix: Option<&'a str>,
        /// Its completeness and distance; the default values ride no extension.
        info: crate::queryable_info::QueryableInfo,
    },
    /// A liveliness token declared on `mapping_id` and `suffix`.
    #[cfg(any(
        feature = "declare-token",
        feature = "declare-relay",
        all(
            feature = "liveliness-token",
            all(feature = "session-multicast", feature = "alloc")
        )
    ))]
    Token {
        /// The token's id.
        id: u64,
        /// The keyexpr id its key is declared on, 0 for none.
        mapping_id: crate::wire_id::ExprId,
        /// The key's suffix, if it has one.
        suffix: Option<&'a str>,
    },
    /// A keyexpr declared as `mapping_id`.
    #[cfg(any(
        feature = "declare-keyexpr",
        feature = "declare-relay",
        all(feature = "session-multicast", feature = "alloc")
    ))]
    Keyexpr {
        /// The id the keyexpr is declared as.
        mapping_id: core::num::NonZero<crate::wire_id::ExprId>,
        /// The keyexpr, literal.
        suffix: &'a str,
    },
    /// The undeclaration of the keyexpr declared as `mapping_id`.
    #[cfg(any(
        all(feature = "declare-keyexpr", feature = "declare-undeclare"),
        all(feature = "session-multicast", feature = "alloc"),
        feature = "declare-relay"
    ))]
    UndeclareKeyexpr {
        /// The id the keyexpr was declared as.
        mapping_id: crate::wire_id::ExprId,
    },
    /// The retraction of a subscriber, naming its key when `key` holds it.
    #[cfg(any(
        all(
            feature = "declare-subscriber",
            any(
                feature = "declare-undeclare",
                all(feature = "session-multicast", feature = "alloc")
            )
        ),
        feature = "declare-relay"
    ))]
    UndeclareSubscriber {
        /// The id it was declared by.
        id: u64,
        /// The `ext_keyexpr` body of the key it was declared on, if it is named.
        key: Option<KeyexprExt<'a>>,
    },
    /// The retraction of a queryable, naming its key when `key` holds it.
    #[cfg(any(
        all(
            feature = "declare-queryable",
            any(
                feature = "declare-undeclare",
                all(feature = "session-multicast", feature = "alloc")
            )
        ),
        feature = "declare-relay"
    ))]
    UndeclareQueryable {
        /// The id it was declared by.
        id: u64,
        /// The `ext_keyexpr` body of the key it was declared on, if it is named.
        key: Option<KeyexprExt<'a>>,
    },
    /// The retraction of a liveliness token, naming its key when `key` holds it.
    #[cfg(any(
        all(feature = "declare-token", feature = "declare-undeclare"),
        all(
            feature = "liveliness-token",
            all(feature = "session-multicast", feature = "alloc")
        ),
        feature = "declare-relay"
    ))]
    UndeclareToken {
        /// The id it was declared by.
        id: u64,
        /// The `ext_keyexpr` body of the key it was declared on, if it is named.
        key: Option<KeyexprExt<'a>>,
    },
}

#[cfg(all(
    feature = "codec-declare",
    any(
        feature = "declare-subscriber",
        feature = "declare-queryable",
        feature = "declare-token"
    )
))]
impl crate::declare_form::DeclaredKind {
    /// The declaration of the entity `id` of this kind on the key `mapping_id` and `suffix`
    /// name, a queryable answering for the whole of its key when `complete`: the one place an
    /// entity's kind becomes the declaration a link and a group send.
    pub fn declared(
        self,
        id: u64,
        mapping_id: crate::wire_id::ExprId,
        suffix: Option<&str>,
        complete: bool,
    ) -> LentDeclaration<'_> {
        #[cfg(not(feature = "declare-queryable"))]
        let _ = complete;
        match self {
            #[cfg(feature = "declare-subscriber")]
            Self::Subscriber => LentDeclaration::Subscriber {
                id,
                mapping_id,
                suffix,
            },
            #[cfg(feature = "declare-queryable")]
            Self::Queryable => LentDeclaration::Queryable {
                id,
                mapping_id,
                suffix,
                info: crate::queryable_info::QueryableInfo::local(complete),
            },
            #[cfg(feature = "declare-token")]
            Self::Token => LentDeclaration::Token {
                id,
                mapping_id,
                suffix,
            },
        }
    }

    /// The retraction of the entity `id` of this kind, naming its key when `key` holds it: the
    /// one place an entity's kind becomes the retraction a link and a group send.
    #[cfg(any(
        feature = "declare-undeclare",
        all(feature = "session-multicast", feature = "alloc")
    ))]
    pub fn retracted(self, id: u64, key: Option<KeyexprExt<'_>>) -> LentDeclaration<'_> {
        match self {
            #[cfg(feature = "declare-subscriber")]
            Self::Subscriber => LentDeclaration::UndeclareSubscriber { id, key },
            #[cfg(feature = "declare-queryable")]
            Self::Queryable => LentDeclaration::UndeclareQueryable { id, key },
            #[cfg(feature = "declare-token")]
            Self::Token => LentDeclaration::UndeclareToken { id, key },
        }
    }
}

#[cfg(all(
    feature = "codec-declare",
    any(
        all(feature = "session-multicast", feature = "alloc"),
        feature = "declare-keyexpr",
        feature = "declare-subscriber",
        feature = "declare-queryable",
        feature = "declare-token",
        feature = "liveliness-token",
        feature = "declare-relay"
    )
))]
impl LentDeclaration<'_> {
    /// What the egress rules of a governed group judge the declaration by where it answers a
    /// member's interest: its kind, whether it is a retraction, and the literal key it names, as
    /// the answer carries it. `None` for a declaration that answers none.
    #[cfg(all(
        wz_egress_gate,
        feature = "session-multicast",
        feature = "alloc",
        any(feature = "liveliness-token", feature = "declare-subscriber")
    ))]
    pub(crate) fn answered(&self) -> Option<(crate::judged::DeclareArm, bool, Option<&str>)> {
        use crate::judged::DeclareArm;
        match *self {
            Self::FinalReply { .. } => Some((DeclareArm::Final, false, None)),
            Self::KeyexprReply { .. } => Some((DeclareArm::Keyexpr, false, None)),
            #[cfg(feature = "declare-subscriber")]
            Self::SubscriberReply { keyexpr, .. } => {
                Some((DeclareArm::Subscriber, false, Some(keyexpr)))
            }
            #[cfg(feature = "declare-queryable")]
            Self::QueryableReply { keyexpr, .. } => {
                Some((DeclareArm::Queryable, false, Some(keyexpr)))
            }
            #[cfg(feature = "liveliness-token")]
            Self::TokenReply { keyexpr, .. } => Some((DeclareArm::Token, false, Some(keyexpr))),
            // An aggregate the interest was told of, retracted by its id alone.
            #[cfg(feature = "declare-subscriber")]
            Self::UndeclareSubscriber { key: None, .. } => {
                Some((DeclareArm::Subscriber, true, None))
            }
            _ => None,
        }
    }

    /// The declaration an answer to a member's interest makes, its key named by the list `ids` the
    /// group's nodes share, and the interest it answers, which its envelope names
    /// ([`WrittenDeclaration::in_interest`]). `None` for a declaration that answers none with a key, and
    /// for a key no entry names for less than its text.
    #[cfg(all(
        feature = "group-key-form",
        any(feature = "liveliness-token", feature = "declare-subscriber")
    ))]
    pub(crate) fn answer_by(&self, ids: &crate::shared_key_ids::KeyIds) -> Option<(Self, u64)> {
        match *self {
            #[cfg(feature = "declare-subscriber")]
            Self::SubscriberReply {
                interest_id,
                subscriber_id,
                keyexpr,
            } => {
                let key = ids.group_key(keyexpr)?;
                let named = Self::Subscriber {
                    id: subscriber_id,
                    mapping_id: key.mapping_id,
                    suffix: key.suffix,
                };
                Some((named, interest_id))
            }
            #[cfg(feature = "declare-queryable")]
            Self::QueryableReply {
                interest_id,
                queryable_id,
                keyexpr,
                complete,
            } => {
                let key = ids.group_key(keyexpr)?;
                let named = Self::Queryable {
                    id: queryable_id,
                    mapping_id: key.mapping_id,
                    suffix: key.suffix,
                    info: crate::queryable_info::QueryableInfo::local(complete),
                };
                Some((named, interest_id))
            }
            #[cfg(feature = "liveliness-token")]
            Self::TokenReply {
                token_id,
                keyexpr,
                interest_id,
            } => {
                let key = ids.group_key(keyexpr)?;
                let named = Self::Token {
                    id: token_id,
                    mapping_id: key.mapping_id,
                    suffix: key.suffix,
                };
                Some((named, interest_id))
            }
            _ => None,
        }
    }

    /// The bytes the declaration encodes to: what a send asks its link to lend for it, since a
    /// `Declare` has no size constant. A declaration that cannot be composed counts as zero: its
    /// writer then refuses it with the same error.
    ///
    /// Counted by its one layout (`Layout::count`), so each kind's encoder is the one the store
    /// runs, and no second measure of the kind is compiled.
    #[inline(never)]
    pub fn encoded_len(&self, form: DeclareQosExt) -> usize {
        self.encoded_len_in(form, None, KeyNamespace::default())
    }

    /// [`Self::encoded_len`] of the declaration written in the envelope of `interest`.
    #[inline(never)]
    fn encoded_len_in(
        &self,
        form: DeclareQosExt,
        interest: Option<u64>,
        namespace: KeyNamespace<'_>,
    ) -> usize {
        let mut out = Layout::count();
        self.lay(form, interest, namespace, &mut out)
            .map_or(0, |()| out.counted())
    }

    /// The declaration as a session of `form` writes it to its link
    /// ([`crate::tx_buf::WireWriter`]), in an envelope that names no interest
    /// ([`WrittenDeclaration::in_interest`]).
    pub fn written_as(&self, form: DeclareQosExt) -> WrittenDeclaration<'_, '_> {
        WrittenDeclaration {
            form,
            interest: None,
            namespace: KeyNamespace::default(),
            declaration: self,
        }
    }

    /// The declaration laid out over `out`, the one layout of its count and its store: its kind's
    /// fields ([`DeclarationFields`]), each header's flags set from what they hold.
    /// `LengthOutOfRange`, with nothing laid out, for a keyexpr past the protocol's `u16` length.
    ///
    /// Out of line: the count and the store each call it.
    #[inline(never)]
    /// `interest` is the interest the envelope of a declaration that answers none of its own
    /// names (`Self::Subscriber`, `Self::Queryable`, `Self::Token`, `Self::Keyexpr`); an
    /// answer's envelope names its own, and a retraction's none. `namespace` is the one its
    /// literal keys are written under ([`KeyPieces`]).
    fn lay(
        &self,
        form: DeclareQosExt,
        interest: Option<u64>,
        namespace: KeyNamespace<'_>,
        out: &mut Layout<'_>,
    ) -> Result<(), CodecError> {
        let form = crate::policy_binding::in_build(form);
        // A build of answers and retractions alone writes no envelope of its own interest.
        let _ = interest;
        #[cfg(not(feature = "routing-namespace"))]
        let _ = namespace;
        match *self {
            #[cfg(any(
                feature = "liveliness-token",
                feature = "declare-subscriber",
                feature = "declare-relay"
            ))]
            Self::FinalReply { interest_id } => {
                DeclarationFields::envelope(form, Some(interest_id), wire_const::D_MID_FINAL)
                    .lay(out)
            }
            #[cfg(feature = "declare-subscriber")]
            Self::SubscriberReply {
                interest_id,
                subscriber_id,
                keyexpr,
            } => {
                let pieces = KeyPieces::of(namespace, 0, Some(keyexpr));
                DeclarationFields {
                    id: Some(subscriber_id),
                    key: Some((0, pieces.held())),
                    ..DeclarationFields::envelope(
                        form,
                        Some(interest_id),
                        wire_const::D_MID_SUBSCRIBER | FLAG_DECL_M,
                    )
                }
                .lay(out)
            }
            #[cfg(all(
                feature = "declare-queryable",
                any(feature = "liveliness-token", feature = "declare-subscriber"),
                feature = "alloc"
            ))]
            Self::QueryableReply {
                interest_id,
                queryable_id,
                keyexpr,
                complete,
            } => {
                let pieces = KeyPieces::of(namespace, 0, Some(keyexpr));
                DeclarationFields {
                    id: Some(queryable_id),
                    key: Some((0, pieces.held())),
                    info: crate::queryable_info::pack(crate::queryable_info::QueryableInfo::local(
                        complete,
                    )),
                    ..DeclarationFields::envelope(
                        form,
                        Some(interest_id),
                        wire_const::D_MID_QUERYABLE | FLAG_DECL_M,
                    )
                }
                .lay(out)
            }
            #[cfg(all(
                any(feature = "liveliness-token", feature = "declare-subscriber"),
                all(feature = "session-multicast", feature = "alloc")
            ))]
            Self::KeyexprReply {
                interest_id,
                mapping_id,
                keyexpr,
            } => {
                let pieces = KeyPieces::of(namespace, 0, Some(keyexpr));
                DeclarationFields {
                    id: Some(u64::from(mapping_id.get())),
                    key: Some((0, pieces.held())),
                    ..DeclarationFields::envelope(form, Some(interest_id), wire_const::D_MID_KEXPR)
                }
                .lay(out)
            }
            #[cfg(feature = "liveliness-token")]
            Self::TokenReply {
                token_id,
                keyexpr,
                interest_id,
            } => {
                let pieces = KeyPieces::of(namespace, 0, Some(keyexpr));
                DeclarationFields {
                    id: Some(token_id),
                    key: Some((0, pieces.held())),
                    ..DeclarationFields::envelope(
                        form,
                        Some(interest_id),
                        wire_const::D_MID_TOKEN | FLAG_DECL_M,
                    )
                }
                .lay(out)
            }
            #[cfg(any(feature = "declare-subscriber", feature = "declare-relay"))]
            Self::Subscriber {
                id,
                mapping_id,
                suffix,
            } => {
                let pieces = KeyPieces::of(namespace, mapping_id, suffix);
                DeclarationFields {
                    id: Some(id),
                    key: Some((mapping_id, pieces.held())),
                    ..DeclarationFields::envelope(
                        form,
                        interest,
                        wire_const::D_MID_SUBSCRIBER | FLAG_DECL_M,
                    )
                }
                .lay(out)
            }
            #[cfg(any(feature = "declare-queryable", feature = "declare-relay"))]
            Self::Queryable {
                id,
                mapping_id,
                suffix,
                info,
            } => {
                let pieces = KeyPieces::of(namespace, mapping_id, suffix);
                DeclarationFields {
                    id: Some(id),
                    key: Some((mapping_id, pieces.held())),
                    info: crate::queryable_info::pack(info),
                    ..DeclarationFields::envelope(
                        form,
                        interest,
                        wire_const::D_MID_QUERYABLE | FLAG_DECL_M,
                    )
                }
                .lay(out)
            }
            #[cfg(any(
                feature = "declare-token",
                feature = "declare-relay",
                all(
                    feature = "liveliness-token",
                    all(feature = "session-multicast", feature = "alloc")
                )
            ))]
            Self::Token {
                id,
                mapping_id,
                suffix,
            } => {
                let pieces = KeyPieces::of(namespace, mapping_id, suffix);
                DeclarationFields {
                    id: Some(id),
                    key: Some((mapping_id, pieces.held())),
                    ..DeclarationFields::envelope(
                        form,
                        interest,
                        wire_const::D_MID_TOKEN | FLAG_DECL_M,
                    )
                }
                .lay(out)
            }
            #[cfg(any(
                feature = "declare-keyexpr",
                feature = "declare-relay",
                all(feature = "session-multicast", feature = "alloc")
            ))]
            Self::Keyexpr { mapping_id, suffix } => {
                let pieces = KeyPieces::of(namespace, 0, Some(suffix));
                DeclarationFields {
                    id: Some(u64::from(mapping_id.get())),
                    key: Some((0, pieces.held())),
                    ..DeclarationFields::envelope(form, interest, wire_const::D_MID_KEXPR)
                }
                .lay(out)
            }
            #[cfg(any(
                all(feature = "declare-keyexpr", feature = "declare-undeclare"),
                all(feature = "session-multicast", feature = "alloc"),
                feature = "declare-relay"
            ))]
            Self::UndeclareKeyexpr { mapping_id } => DeclarationFields {
                id: Some(u64::from(mapping_id)),
                ..DeclarationFields::envelope(form, None, wire_const::D_MID_UNDECL_KEXPR)
            }
            .lay(out),
            #[cfg(any(
                all(
                    feature = "declare-subscriber",
                    any(
                        feature = "declare-undeclare",
                        all(feature = "session-multicast", feature = "alloc")
                    )
                ),
                feature = "declare-relay"
            ))]
            Self::UndeclareSubscriber { id, key } => {
                let whole = key.map(|key| [key.body()]);
                DeclarationFields {
                    id: Some(id),
                    named: whole.as_ref().map(<[&[u8]; 1]>::as_slice),
                    ..DeclarationFields::envelope(form, None, wire_const::D_MID_UNDECL_SUBSCRIBER)
                }
                .lay(out)
            }
            #[cfg(any(
                all(
                    feature = "declare-queryable",
                    any(
                        feature = "declare-undeclare",
                        all(feature = "session-multicast", feature = "alloc")
                    )
                ),
                feature = "declare-relay"
            ))]
            Self::UndeclareQueryable { id, key } => {
                let whole = key.map(|key| [key.body()]);
                let named = whole.as_ref().map(<[&[u8]; 1]>::as_slice);
                // Of the retractions, upstream prefixes only the literal key a queryable's names
                // (`zenoh/src/net/routing/namespace.rs` @
                // `DeclareBody::UndeclareQueryable(m) => {`): its inner header and id `0`, then
                // the namespace, `/` and the key, one value.
                #[cfg(feature = "routing-namespace")]
                let prefixed = key
                    .map(KeyexprExt::body)
                    .filter(|body| {
                        matches!(body, [head, 0, ..]
                            if head & crate::declare_ext_keyexpr::INNER_HAS_SUFFIX != 0)
                    })
                    .zip(namespace)
                    .map(|(body, namespace)| {
                        [
                            body.get(..2).unwrap_or_default(),
                            namespace.as_bytes(),
                            b"/".as_slice(),
                            body.get(2..).unwrap_or_default(),
                        ]
                    });
                #[cfg(feature = "routing-namespace")]
                let named = prefixed.as_ref().map(<[&[u8]; 4]>::as_slice).or(named);
                DeclarationFields {
                    id: Some(id),
                    named,
                    ..DeclarationFields::envelope(form, None, wire_const::D_MID_UNDECL_QUERYABLE)
                }
                .lay(out)
            }
            #[cfg(any(
                all(feature = "declare-token", feature = "declare-undeclare"),
                all(
                    feature = "liveliness-token",
                    all(feature = "session-multicast", feature = "alloc")
                ),
                feature = "declare-relay"
            ))]
            Self::UndeclareToken { id, key } => {
                let whole = key.map(|key| [key.body()]);
                DeclarationFields {
                    id: Some(id),
                    named: whole.as_ref().map(<[&[u8]; 1]>::as_slice),
                    ..DeclarationFields::envelope(form, None, wire_const::D_MID_UNDECL_TOKEN)
                }
                .lay(out)
            }
        }
    }
}

// The writer of every declaration a link or a group sends from its parts is this one body.
/// A declaration as a session of `form` writes it ([`LentDeclaration::written_as`]): its
/// envelope carries the `ext_qos` exactly when `form` stamps it.
#[cfg(all(
    feature = "codec-declare",
    any(
        all(feature = "session-multicast", feature = "alloc"),
        feature = "declare-keyexpr",
        feature = "declare-subscriber",
        feature = "declare-queryable",
        feature = "declare-token",
        feature = "liveliness-token",
        feature = "declare-relay"
    )
))]
#[derive(Clone, Copy)]
pub struct WrittenDeclaration<'d, 'a> {
    form: DeclareQosExt,
    interest: Option<u64>,
    namespace: KeyNamespace<'d>,
    declaration: &'d LentDeclaration<'a>,
}

#[cfg(all(
    feature = "codec-declare",
    any(
        all(feature = "session-multicast", feature = "alloc"),
        feature = "declare-keyexpr",
        feature = "declare-subscriber",
        feature = "declare-queryable",
        feature = "declare-token",
        feature = "liveliness-token",
        feature = "declare-relay"
    )
))]
impl<'d> WrittenDeclaration<'d, '_> {
    /// The declaration with its literal keys written under `namespace`, as a session whose keys
    /// carry one writes every declaration it makes: the namespace, `/` and the key are one key
    /// (`KeyPieces`), and a queryable's retraction names it so. A key named by an alias, and
    /// `None`, are written as they are held.
    #[cfg(feature = "routing-namespace")]
    pub fn under_namespace(self, namespace: Option<&'d str>) -> Self {
        Self { namespace, ..self }
    }

    /// The QoS the declaration is framed and sent at, as its owned `Declare` is read
    /// (`declare_ext_qos::read_declare_qos`): the declare QoS, which a `stamped` envelope
    /// carries and an `implied` one means.
    pub fn qos(&self) -> crate::sample::QosLevel {
        QOS_DECLARE
    }

    /// The bytes the declaration encodes to in its form and envelope
    /// ([`LentDeclaration::encoded_len`]).
    pub fn encoded_len(&self) -> usize {
        self.declaration
            .encoded_len_in(self.form, self.interest, self.namespace)
    }

    /// The declaration written in the envelope of the interest `interest` names, as the
    /// session's envelope rule settles it for the declaration's cause
    /// (`crate::extbound::declaration_interest`). It names the envelope of a declaration that
    /// answers no interest of its own; an answer's and a retraction's are written as they are.
    pub fn in_interest(self, interest: Option<u64>) -> Self {
        Self { interest, ..self }
    }

    /// Write the `Declare` record whole into the front of `into`, a buffer the caller holds:
    /// how many bytes it took, or `BufferOverflow` where they do not fit.
    pub fn write_into(&self, into: &mut [u8]) -> Result<usize, CodecError> {
        let len = self.encoded_len();
        let mut out = Layout::window(into.get_mut(..len).ok_or(CodecError::BufferOverflow)?);
        self.declaration
            .lay(self.form, self.interest, self.namespace, &mut out)?;
        match out.left() {
            Some(0) => Ok(len),
            _ => Err(CodecError::BufferOverflow),
        }
    }

    /// The bytes the one writer writes for the declaration, the `Declare` record whole: what a
    /// sender that keeps or inspects a declaration holds, and a fixture puts on a wire.
    #[cfg(feature = "alloc")]
    pub fn to_vec(&self) -> Result<alloc::vec::Vec<u8>, CodecError> {
        let mut bytes = alloc::vec![0; self.encoded_len()];
        self.write_into(&mut bytes)?;
        Ok(bytes)
    }

    /// The declaration as a receiver reads the bytes [`Self::to_vec`] writes: the owned record a
    /// router forwards and a tool renders, made by the one writer and the one reader, never by a
    /// builder of its own.
    #[cfg(all(feature = "alloc", feature = "codec-frame"))]
    pub fn read_back(&self) -> Result<crate::transport_profile::owned::DeclareOwned, CodecError> {
        let mut messages = crate::network_message::parse_frame_payload(&self.to_vec()?)?;
        match (messages.pop(), messages.is_empty()) {
            (Some(crate::network_message::NetworkMessage::Declare(declare)), true) => Ok(*declare),
            _ => Err(CodecError::LengthOutOfRange),
        }
    }
}

#[cfg(all(
    feature = "codec-declare",
    any(
        all(feature = "session-multicast", feature = "alloc"),
        feature = "declare-keyexpr",
        feature = "declare-subscriber",
        feature = "declare-queryable",
        feature = "declare-token",
        feature = "liveliness-token",
        feature = "declare-relay"
    )
))]
impl WrittenDeclaration<'_, '_> {
    // Out of line: a sender that hands it on through a closure of its own calls this body and
    // does not carry a copy of it.
    #[inline(never)]
    pub fn write_wire(&self, out: &mut Layout<'_>) -> Result<(), CodecError> {
        self.declaration
            .lay(self.form, self.interest, self.namespace, out)
    }
}

/// Every writer against a second source: a declaration against a peer's, built apart from the
/// writer (`wz-session-core-test-support`), and against zenoh-pico's bytes; an Interest and a
/// `ResponseFinal` against their owned builders. The same bytes for every input, decoded back
/// to the record, and the refusals. Each comparison is also pinned to a non-empty, non-trivial
/// subject (the matrix is asserted to have run), so a writer that always returned the same
/// message would be caught by the first row that differs and not pass an empty loop.
#[cfg(all(
    test,
    feature = "alloc",
    feature = "codec-declare",
    feature = "declare-final",
    feature = "codec-response-final"
))]
mod tests {
    use super::*;
    use crate::interest_build as ibuild;
    use crate::sample::QosLevel;
    use crate::transport_profile::owned::InterestOwned;
    use alloc::vec::Vec;

    /// The bytes of an owned `Declare`, through the borrowed view that owns encode.
    #[cfg(any(
        feature = "declare-subscriber",
        all(feature = "declare-relay", feature = "codec-frame")
    ))]
    fn owned_declare(declare: &crate::transport_profile::owned::DeclareOwned) -> Vec<u8> {
        declare.try_as_borrowed().expect("a view").encode_to_vec()
    }

    fn owned_interest(interest: &InterestOwned) -> Vec<u8> {
        interest.try_as_borrowed().expect("a view").encode_to_vec()
    }

    /// The bytes of a message laid out from the codec's parts, read as the codec's own forms give
    /// theirs, so a test compares the two alike.
    trait LaidOut {
        fn encode_to_vec(&self) -> Vec<u8>;
    }

    impl LaidOut for LentInterest<'_> {
        fn encode_to_vec(&self) -> Vec<u8> {
            let mut bytes = Vec::new();
            let Ok(()) = self.encode(&mut sce_forge_runtime::codec::VecSink::new(&mut bytes));
            bytes
        }
    }

    #[cfg(feature = "codec-response-final")]
    impl LaidOut for ResponseFinalOf {
        fn encode_to_vec(&self) -> Vec<u8> {
            let mut bytes = Vec::new();
            let Ok(()) = self.encode(&mut sce_forge_runtime::codec::VecSink::new(&mut bytes));
            bytes
        }
    }

    /// The `MAX_KEYEXPR_BYTES` a session holds when its creator states none.
    fn build_keys() -> crate::limits::MaxKeyexprBytesHeld {
        crate::limits::SessionLimits::defaults().max_keyexpr_bytes_held()
    }

    /// `(mapping id, suffix)` of every shape a declaration names a keyexpr by:
    /// a literal, an alias alone, an alias with a suffix, an empty suffix, a
    /// multi-byte VLE id and a long suffix.
    fn keys() -> [(crate::wire_id::ExprId, Option<&'static str>); 6] {
        [
            (0, Some("a/b")),
            (5, None),
            (7, Some("x/y/**")),
            (0, Some("")),
            (300, Some("k")),
            (
                crate::wire_id::ExprId::MAX,
                Some("a/very/long/keyexpr/chunk/that/runs/on/and/on/and/on"),
            ),
        ]
    }

    #[cfg(all(
        feature = "declare-subscriber",
        feature = "declare-queryable",
        feature = "liveliness-token",
        any(
            feature = "session-multicast",
            all(
                feature = "declare-keyexpr",
                feature = "declare-token",
                feature = "declare-undeclare"
            )
        )
    ))]
    const IDS: [u64; 4] = [0, 1, 127, 1 << 40];

    #[cfg(any(
        all(
            feature = "declare-subscriber",
            feature = "declare-queryable",
            feature = "liveliness-token",
            any(
                feature = "session-multicast",
                all(
                    feature = "declare-keyexpr",
                    feature = "declare-token",
                    feature = "declare-undeclare"
                )
            )
        ),
        all(feature = "declare-relay", feature = "codec-frame")
    ))]
    fn infos() -> [crate::queryable_info::QueryableInfo; 3] {
        use crate::queryable_info::QueryableInfo;
        [
            QueryableInfo::DEFAULT,
            QueryableInfo::local(true),
            QueryableInfo {
                complete: false,
                distance: 9,
            },
        ]
    }

    /// The bytes of `body` in the `Declare` a peer writes, answering `interest` when it holds
    /// one, and carrying the declare QoS where the session's `form` writes it: the second source
    /// the one writer is held to, built apart from it.
    #[cfg(any(
        feature = "declare-subscriber",
        all(feature = "declare-relay", feature = "codec-frame")
    ))]
    fn peer_in(
        form: DeclareQosExt,
        interest: Option<u64>,
        body: impl fx::DeclarationBody,
    ) -> Vec<u8> {
        let declare = fx::declare(body);
        let declare = match interest {
            Some(interest_id) => fx::answering(declare, interest_id),
            None => declare,
        };
        owned_declare(&fx::stamped_if(
            crate::policy_binding::in_build(form) == DeclareQosExt::Stamped,
            declare,
        ))
    }

    /// The bytes the one writer lays out for a declaration, which its count counts, and the arm
    /// they decode to.
    #[cfg(all(
        feature = "declare-subscriber",
        feature = "declare-queryable",
        feature = "liveliness-token",
        any(
            feature = "session-multicast",
            all(
                feature = "declare-keyexpr",
                feature = "declare-token",
                feature = "declare-undeclare"
            )
        )
    ))]
    fn one_kind(declaration: &LentDeclaration<'_>) -> (Vec<u8>, u8) {
        use wz_codecs::declare::DeclareWire;
        use wz_codecs::lent::Declare;
        let bytes = written_by(crate::tx_buf::WireWriter::new(
            &|out: &mut crate::tx_buf::Layout<'_>| {
                (declaration.written_as(DeclareQosExt::Stamped)).write_wire(out)
            },
        ))
        .expect("written");
        assert_eq!(
            declaration.encoded_len(DeclareQosExt::Stamped),
            bytes.len(),
            "the count"
        );
        let tag = {
            let mut cursor = sce_forge_runtime::codec::SceCursor::new(&bytes);
            let decoded = Declare::decode(&mut cursor).expect("it decodes");
            DeclareWire::tag_of(&decoded)
        };
        (bytes, tag)
    }

    /// What the one writer refuses for a declaration, which it counts as nothing.
    #[cfg(all(
        feature = "declare-subscriber",
        feature = "declare-queryable",
        feature = "liveliness-token",
        any(
            feature = "session-multicast",
            all(
                feature = "declare-keyexpr",
                feature = "declare-token",
                feature = "declare-undeclare"
            )
        )
    ))]
    fn refused(declaration: &LentDeclaration<'_>) -> Option<CodecError> {
        let refusal = written_by(crate::tx_buf::WireWriter::new(
            &|out: &mut crate::tx_buf::Layout<'_>| {
                (declaration.written_as(DeclareQosExt::Stamped)).write_wire(out)
            },
        ))
        .err();
        if refusal.is_some() {
            assert_eq!(
                declaration.encoded_len(DeclareQosExt::Stamped),
                0,
                "a refused declaration counts nothing"
            );
        }
        refusal
    }

    /// A declaration's envelope is the one a peer writes: the declare QoS entry and the interest
    /// it answers. Turned red by an entry other than the declare QoS, or by an interest id or `I`
    /// flag the envelope does not say.
    #[cfg(all(
        feature = "declare-subscriber",
        feature = "declare-queryable",
        feature = "liveliness-token",
        any(
            feature = "session-multicast",
            all(
                feature = "declare-keyexpr",
                feature = "declare-token",
                feature = "declare-undeclare"
            )
        )
    ))]
    #[test]
    fn a_declarations_envelope_is_a_peers() {
        for interest_id in [0, 1, 1 << 40] {
            let (written, _) = one_kind(&LentDeclaration::FinalReply { interest_id });
            assert_eq!(
                written,
                peer_in(DeclareQosExt::Stamped, Some(interest_id), fx::decl_final()),
                "{interest_id}"
            );
        }
    }

    /// A declaration of one kind is a peer's declaration of that kind, byte for byte, and
    /// presents that kind's arm: the subscriber's, the queryable's and the token's, each with and
    /// without the interest it answers, and the final of an interest's answer.
    #[cfg(all(
        feature = "declare-subscriber",
        feature = "declare-queryable",
        feature = "liveliness-token",
        any(
            feature = "session-multicast",
            all(
                feature = "declare-keyexpr",
                feature = "declare-token",
                feature = "declare-undeclare"
            )
        )
    ))]
    #[test]
    fn a_declaration_of_one_kind_is_written_as_a_peer_writes_it() {
        const SUBSCRIBER: u8 = 2;
        const QUERYABLE: u8 = 4;
        const TOKEN: u8 = 6;
        const FINAL: u8 = 26;
        let mut compared = 0usize;
        for id in IDS {
            for (mapping_id, suffix) in keys() {
                assert_eq!(
                    one_kind(&LentDeclaration::Subscriber {
                        id,
                        mapping_id,
                        suffix
                    }),
                    (
                        peer_in(
                            DeclareQosExt::Stamped,
                            None,
                            fx::decl_subscriber(id, mapping_id, suffix)
                        ),
                        SUBSCRIBER
                    ),
                    "subscriber {id} {mapping_id} {suffix:?}"
                );
                assert_eq!(
                    one_kind(&LentDeclaration::Token {
                        id,
                        mapping_id,
                        suffix
                    }),
                    (
                        peer_in(
                            DeclareQosExt::Stamped,
                            None,
                            fx::decl_token(id, mapping_id, suffix)
                        ),
                        TOKEN
                    ),
                    "token {id} {mapping_id} {suffix:?}"
                );
                for info in infos() {
                    assert_eq!(
                        one_kind(&LentDeclaration::Queryable {
                            id,
                            mapping_id,
                            suffix,
                            info
                        }),
                        (
                            peer_in(
                                DeclareQosExt::Stamped,
                                None,
                                fx::decl_queryable_with_info(
                                    id,
                                    mapping_id,
                                    suffix,
                                    info.complete,
                                    info.distance
                                )
                            ),
                            QUERYABLE
                        ),
                        "queryable {id} {mapping_id} {suffix:?} {info:?}"
                    );
                    compared += 1;
                }
                compared += 2;
            }
            for keyexpr in ["a/b", "x/y/**"] {
                assert_eq!(
                    one_kind(&LentDeclaration::SubscriberReply {
                        interest_id: 9,
                        subscriber_id: id,
                        keyexpr
                    }),
                    (
                        peer_in(
                            DeclareQosExt::Stamped,
                            Some(9),
                            fx::decl_subscriber(id, 0, Some(keyexpr))
                        ),
                        SUBSCRIBER
                    ),
                    "subscriber reply {id} {keyexpr:?}"
                );
                compared += 1;
            }
            assert_eq!(
                one_kind(&LentDeclaration::FinalReply { interest_id: id }),
                (
                    peer_in(DeclareQosExt::Stamped, Some(id), fx::decl_final()),
                    FINAL
                ),
                "final reply {id}"
            );
            compared += 1;
        }
        assert_eq!(
            compared,
            IDS.len() * (keys().len() * (2 + infos().len()) + 3)
        );
    }

    /// The answer to an interest in tokens is the borrowed reply the token responder builds, byte
    /// for byte, and presents the token's arm; a keyexpr past the protocol's `u16` length is
    /// refused by both. Turned red by an envelope that carries the declare QoS or the `Z` flag,
    /// or a body of another header, id or key.
    #[cfg(all(
        feature = "declare-subscriber",
        feature = "declare-queryable",
        feature = "liveliness-token",
        any(
            feature = "session-multicast",
            all(
                feature = "declare-keyexpr",
                feature = "declare-token",
                feature = "declare-undeclare"
            )
        )
    ))]
    #[test]
    fn a_token_reply_of_one_kind_is_a_peers_reply() {
        const TOKEN: u8 = 6;
        let mut compared = 0usize;
        for token_id in IDS {
            for keyexpr in ["a/b", "x/y/**", "a/very/long/keyexpr/chunk/that/runs/on"] {
                for interest_id in [0, 42, 1 << 40] {
                    assert_eq!(
                        one_kind(&LentDeclaration::TokenReply {
                            token_id,
                            keyexpr,
                            interest_id
                        }),
                        (
                            peer_in(
                                DeclareQosExt::Stamped,
                                Some(interest_id),
                                fx::decl_token(token_id, 0, Some(keyexpr))
                            ),
                            TOKEN
                        ),
                        "token reply {token_id} {keyexpr:?} {interest_id}"
                    );
                    compared += 1;
                }
            }
        }
        assert_eq!(compared, IDS.len() * 3 * 3);
        let past = "k".repeat(usize::from(u16::MAX) + 1);
        let reply = LentDeclaration::TokenReply {
            token_id: 1,
            keyexpr: &past,
            interest_id: 2,
        };
        assert_eq!(refused(&reply), Some(CodecError::LengthOutOfRange));
    }

    /// A suffix past the protocol's `u16` length is refused by the one writer of each kind, and
    /// counted as nothing.
    #[cfg(all(
        feature = "declare-subscriber",
        feature = "declare-queryable",
        feature = "liveliness-token",
        any(
            feature = "session-multicast",
            all(
                feature = "declare-keyexpr",
                feature = "declare-token",
                feature = "declare-undeclare"
            )
        )
    ))]
    #[test]
    fn a_declaration_of_one_kind_refuses_a_key_past_the_protocols_length() {
        let past = "k".repeat(usize::from(u16::MAX) + 1);
        let suffix = Some(past.as_str());
        assert_eq!(
            refused(&LentDeclaration::Subscriber {
                id: 1,
                mapping_id: 0,
                suffix
            }),
            Some(CodecError::LengthOutOfRange)
        );
        assert_eq!(
            refused(&LentDeclaration::Queryable {
                id: 1,
                mapping_id: 0,
                suffix,
                info: crate::queryable_info::QueryableInfo::DEFAULT
            }),
            Some(CodecError::LengthOutOfRange)
        );
        assert_eq!(
            refused(&LentDeclaration::Token {
                id: 1,
                mapping_id: 0,
                suffix
            }),
            Some(CodecError::LengthOutOfRange)
        );
        assert_eq!(
            refused(&LentDeclaration::SubscriberReply {
                interest_id: 1,
                subscriber_id: 1,
                keyexpr: &past
            }),
            Some(CodecError::LengthOutOfRange)
        );
    }

    /// The kinds a lend-only session writes beside the four above, each as a declaration of that
    /// one kind: the key expression and its retraction, the retraction of a subscriber, a
    /// queryable and a token by its id alone and naming its key, and a queryable's answer to an
    /// interest. Each is a peer's declaration of that kind, byte for byte, and presents that kind's
    /// arm.
    #[cfg(all(
        feature = "declare-subscriber",
        feature = "declare-queryable",
        feature = "liveliness-token",
        any(
            feature = "session-multicast",
            all(
                feature = "declare-keyexpr",
                feature = "declare-token",
                feature = "declare-undeclare"
            )
        )
    ))]
    #[test]
    fn the_lend_only_kinds_are_written_as_a_peer_writes_them() {
        use wz_codecs::declare::DeclareWire;
        let peer = |declare: crate::transport_profile::owned::DeclareOwned| {
            let declare = fx::stamped(declare);
            (owned_declare(&declare), DeclareWire::tag_of(&declare))
        };
        let named: [(crate::wire_id::ExprId, &str); 5] = [
            (0, "a/b"),
            (5, ""),
            (7, "x/y/**"),
            (300, "k"),
            (crate::wire_id::ExprId::MAX, "a/very/long/keyexpr/chunk"),
        ];
        let mut compared = 0usize;
        for (mapping, suffix) in named {
            if let Some(mapping_id) = core::num::NonZero::new(mapping) {
                assert_eq!(
                    one_kind(&LentDeclaration::Keyexpr { mapping_id, suffix }),
                    peer(fx::declare(fx::decl_kexpr(u64::from(mapping), suffix))),
                    "keyexpr {mapping} {suffix:?}"
                );
                compared += 1;
            }
            assert_eq!(
                one_kind(&LentDeclaration::UndeclareKeyexpr {
                    mapping_id: mapping
                }),
                peer(fx::declare(fx::undecl_kexpr(u64::from(mapping)))),
                "keyexpr retraction {mapping}"
            );
            compared += 1;
        }
        for id in IDS {
            assert_eq!(
                one_kind(&LentDeclaration::UndeclareSubscriber { id, key: None }),
                peer(fx::declare(fx::undecl_subscriber(id))),
                "subscriber retraction {id}"
            );
            assert_eq!(
                one_kind(&LentDeclaration::UndeclareQueryable { id, key: None }),
                peer(fx::declare(fx::undecl_queryable(id))),
                "queryable retraction {id}"
            );
            assert_eq!(
                one_kind(&LentDeclaration::UndeclareToken { id, key: None }),
                peer(fx::declare(fx::undecl_token(id))),
                "token retraction {id}"
            );
            compared += 3;
            for (mapping, suffix) in named {
                let key = NamedKeyexpr::new(mapping, suffix, build_keys()).unwrap();
                assert_eq!(
                    one_kind(&LentDeclaration::UndeclareSubscriber {
                        id,
                        key: Some(key.ext())
                    }),
                    peer(fx::declare(fx::undecl_subscriber_naming(
                        id, mapping, suffix
                    ))),
                    "subscriber retraction {id} naming {mapping} {suffix:?}"
                );
                assert_eq!(
                    one_kind(&LentDeclaration::UndeclareQueryable {
                        id,
                        key: Some(key.ext())
                    }),
                    peer(fx::declare(fx::undecl_queryable_naming(
                        id, mapping, suffix
                    ))),
                    "queryable retraction {id} naming {mapping} {suffix:?}"
                );
                assert_eq!(
                    one_kind(&LentDeclaration::UndeclareToken {
                        id,
                        key: Some(key.ext())
                    }),
                    peer(fx::declare(fx::undecl_token_naming(id, mapping, suffix))),
                    "token retraction {id} naming {mapping} {suffix:?}"
                );
                compared += 3;
            }
            for keyexpr in ["a/b", "x/y/**"] {
                for complete in [false, true] {
                    assert_eq!(
                        one_kind(&LentDeclaration::QueryableReply {
                            interest_id: 9,
                            queryable_id: id,
                            keyexpr,
                            complete
                        }),
                        peer(fx::answering(
                            fx::declare(fx::decl_queryable_with_info(
                                id,
                                0,
                                Some(keyexpr),
                                complete,
                                0
                            )),
                            9
                        )),
                        "queryable reply {id} {keyexpr:?} {complete}"
                    );
                    compared += 1;
                }
            }
        }
        assert_eq!(compared, 4 + 5 + IDS.len() * (3 + 3 * 5 + 2 * 2));
    }

    /// zenoh-pico's bytes of each declaration the one writer writes
    /// (`vendor/zenoh-pico/src/protocol/codec/declarations.c` @
    /// `z_result_t _z_declaration_encode(`), behind the envelope zenoh stamps on every one (the `Z` flag and the declare QoS `0x21 0x08`, which zenoh-pico leaves out):
    /// the `N` flag for a suffix, the `M` flag for a key of the sender's own table, each id as a
    /// VLE, a retraction's key as the keyexpr extension, and an answer's interest id after the
    /// envelope's header. Turned red by a writer that derives a flag otherwise, or writes an id, a
    /// key or an extension in other bytes.
    #[cfg(all(
        feature = "declare-subscriber",
        feature = "declare-queryable",
        feature = "liveliness-token",
        any(
            feature = "session-multicast",
            all(
                feature = "declare-keyexpr",
                feature = "declare-token",
                feature = "declare-undeclare"
            )
        )
    ))]
    #[test]
    fn the_one_writer_writes_zenoh_picos_bytes() {
        fn stamped(body: &[u8], text: &str) -> Vec<u8> {
            let mut bytes = alloc::vec![0x9E, 0x21, 0x08];
            bytes.extend_from_slice(body);
            bytes.extend_from_slice(text.as_bytes());
            bytes
        }
        let named = |mapping_id: crate::wire_id::ExprId, suffix: &str| {
            NamedKeyexpr::new(mapping_id, suffix, build_keys()).expect("a short key")
        };
        let (sub, qbl, tok, aliased) = (
            named(0, "demo/sub"),
            named(0, "demo/qbl"),
            named(0, "live/tok"),
            named(7, "/**"),
        );
        let none = crate::queryable_info::QueryableInfo::DEFAULT;
        let cases = [
            (
                LentDeclaration::Keyexpr {
                    mapping_id: core::num::NonZero::new(7).expect("a keyexpr id"),
                    suffix: "demo/test",
                },
                stamped(&[0x20, 0x07, 0x00, 0x09], "demo/test"),
            ),
            (
                LentDeclaration::Subscriber {
                    id: 5,
                    mapping_id: 7,
                    suffix: None,
                },
                stamped(&[0x42, 0x05, 0x07], ""),
            ),
            (
                LentDeclaration::Subscriber {
                    id: 5,
                    mapping_id: 7,
                    suffix: Some("abc"),
                },
                stamped(&[0x62, 0x05, 0x07, 0x03], "abc"),
            ),
            (
                LentDeclaration::Subscriber {
                    id: 5,
                    mapping_id: 0,
                    suffix: Some("demo/test"),
                },
                stamped(&[0x62, 0x05, 0x00, 0x09], "demo/test"),
            ),
            (
                LentDeclaration::Queryable {
                    id: 9,
                    mapping_id: 7,
                    suffix: None,
                    info: none,
                },
                stamped(&[0x44, 0x09, 0x07], ""),
            ),
            (
                LentDeclaration::Queryable {
                    id: 9,
                    mapping_id: 7,
                    suffix: Some("abc"),
                    info: none,
                },
                stamped(&[0x64, 0x09, 0x07, 0x03], "abc"),
            ),
            (
                LentDeclaration::Queryable {
                    id: 9,
                    mapping_id: 0,
                    suffix: Some("demo/test"),
                    info: none,
                },
                stamped(&[0x64, 0x09, 0x00, 0x09], "demo/test"),
            ),
            (
                LentDeclaration::Token {
                    id: 11,
                    mapping_id: 7,
                    suffix: None,
                },
                stamped(&[0x46, 0x0B, 0x07], ""),
            ),
            (
                LentDeclaration::Token {
                    id: 11,
                    mapping_id: 7,
                    suffix: Some("abc"),
                },
                stamped(&[0x66, 0x0B, 0x07, 0x03], "abc"),
            ),
            (
                LentDeclaration::Token {
                    id: 11,
                    mapping_id: 0,
                    suffix: Some("demo/test"),
                },
                stamped(&[0x66, 0x0B, 0x00, 0x09], "demo/test"),
            ),
            (
                LentDeclaration::UndeclareKeyexpr { mapping_id: 42 },
                stamped(&[0x01, 0x2A], ""),
            ),
            (
                LentDeclaration::UndeclareKeyexpr { mapping_id: 200 },
                stamped(&[0x01, 0xC8, 0x01], ""),
            ),
            (
                LentDeclaration::UndeclareSubscriber { id: 42, key: None },
                stamped(&[0x03, 0x2A], ""),
            ),
            (
                LentDeclaration::UndeclareSubscriber { id: 200, key: None },
                stamped(&[0x03, 0xC8, 0x01], ""),
            ),
            (
                LentDeclaration::UndeclareQueryable { id: 42, key: None },
                stamped(&[0x05, 0x2A], ""),
            ),
            (
                LentDeclaration::UndeclareQueryable { id: 200, key: None },
                stamped(&[0x05, 0xC8, 0x01], ""),
            ),
            (
                LentDeclaration::UndeclareToken { id: 42, key: None },
                stamped(&[0x07, 0x2A], ""),
            ),
            (
                LentDeclaration::UndeclareToken { id: 200, key: None },
                stamped(&[0x07, 0xC8, 0x01], ""),
            ),
            (
                LentDeclaration::UndeclareSubscriber {
                    id: 0,
                    key: Some(sub.ext()),
                },
                stamped(&[0x83, 0x00, 0x5F, 0x0A, 0x03, 0x00], "demo/sub"),
            ),
            (
                LentDeclaration::UndeclareQueryable {
                    id: 0,
                    key: Some(qbl.ext()),
                },
                stamped(&[0x85, 0x00, 0x5F, 0x0A, 0x03, 0x00], "demo/qbl"),
            ),
            (
                LentDeclaration::UndeclareToken {
                    id: 0,
                    key: Some(tok.ext()),
                },
                stamped(&[0x87, 0x00, 0x5F, 0x0A, 0x03, 0x00], "live/tok"),
            ),
            (
                LentDeclaration::UndeclareSubscriber {
                    id: 5,
                    key: Some(aliased.ext()),
                },
                stamped(&[0x83, 0x05, 0x5F, 0x05, 0x03, 0x07], "/**"),
            ),
        ];
        let written = |declaration: &LentDeclaration<'_>| {
            declaration
                .written_as(DeclareQosExt::Stamped)
                .to_vec()
                .expect("written")
        };
        for (declaration, expected) in &cases {
            assert_eq!(&written(declaration), expected);
        }
        assert_eq!(
            written(&LentDeclaration::FinalReply { interest_id: 9 }),
            [0xBE, 0x09, 0x21, 0x08, 0x1A]
        );
        let mut subscriber = alloc::vec![0xBE, 0x05, 0x21, 0x08, 0x62, 0x00, 0x00, 0x08];
        subscriber.extend_from_slice(b"demo/key");
        assert_eq!(
            written(&LentDeclaration::SubscriberReply {
                interest_id: 5,
                subscriber_id: 0,
                keyexpr: "demo/key"
            }),
            subscriber
        );
    }

    /// A named key lends the whole body the key was written into: for an id of each VLE width
    /// and for a key with no suffix. Turned red by a head laid out with another id, another inner
    /// header, or a length that leaves out a byte of the id's VLE or takes one past it.
    #[test]
    fn a_named_keyexprs_entry_is_its_body() {
        for (id, suffix) in [(7, "x/y/**"), (300, "x/y/**"), (u16::MAX, "a"), (9, "")] {
            let body = crate::declare_ext_keyexpr::ext_wireexpr_body(id, suffix);
            let key = NamedKeyexpr::new(id, suffix, build_keys()).unwrap();
            assert_eq!(key.ext().body(), body.as_slice(), "{id} {suffix:?}");
        }
    }

    /// A retraction that names its key carries the `Z` flag and the extension; one by its id
    /// alone carries neither, and a key suffix past the protocol's `u16` length is refused by
    /// the key expression's declaration as by its builder.
    #[cfg(all(
        feature = "declare-subscriber",
        feature = "declare-queryable",
        feature = "liveliness-token",
        any(
            feature = "session-multicast",
            all(
                feature = "declare-keyexpr",
                feature = "declare-token",
                feature = "declare-undeclare"
            )
        )
    ))]
    #[test]
    fn a_lend_only_kind_refuses_and_names_as_its_builder_does() {
        let body = crate::declare_ext_keyexpr::ext_wireexpr_body(0, "a/b");
        let key = NamedKeyexpr::literal("a/b", build_keys()).unwrap();
        let (named, _) = one_kind(&LentDeclaration::UndeclareSubscriber {
            id: 1,
            key: Some(key.ext()),
        });
        let (bare, _) = one_kind(&LentDeclaration::UndeclareSubscriber { id: 1, key: None });
        assert!(
            named.len() > bare.len(),
            "the named retraction carries the key"
        );
        assert!(
            named.windows(body.len()).any(|w| w == body.as_slice()),
            "the extension's body is the key's"
        );
        let past = "k".repeat(usize::from(u16::MAX) + 1);
        assert_eq!(
            refused(&LentDeclaration::Keyexpr {
                mapping_id: core::num::NonZero::<crate::wire_id::ExprId>::MIN,
                suffix: &past
            }),
            Some(CodecError::LengthOutOfRange)
        );
        assert_eq!(
            refused(&LentDeclaration::QueryableReply {
                interest_id: 1,
                queryable_id: 1,
                keyexpr: &past,
                complete: false
            }),
            Some(CodecError::LengthOutOfRange)
        );
    }

    /// The declaration of a keyexpr that answers an interest is a peer's answer, byte for byte,
    /// and presents its arm, and a suffix past the protocol's `u16` length is refused as the
    /// keyexpr's own declaration refuses it. Turned red by a writer that answers with another
    /// header, interest id, mapping id or key.
    #[cfg(all(
        feature = "session-multicast",
        feature = "declare-subscriber",
        feature = "declare-queryable",
        feature = "liveliness-token",
        any(
            feature = "session-multicast",
            all(
                feature = "declare-keyexpr",
                feature = "declare-token",
                feature = "declare-undeclare"
            )
        )
    ))]
    #[test]
    fn a_keyexpr_answering_an_interest_is_written_as_a_peer_writes_it() {
        use wz_codecs::declare::DeclareWire;
        let named: [(crate::wire_id::ExprId, &str); 4] = [
            (1, "a/b"),
            (7, ""),
            (300, "x/y/**"),
            (crate::wire_id::ExprId::MAX, "k"),
        ];
        let mut compared = 0usize;
        for interest_id in IDS {
            for (mapping, keyexpr) in named {
                let mapping_id = core::num::NonZero::new(mapping).expect("a declared id");
                let owned = fx::stamped(fx::answering(
                    fx::declare(fx::decl_kexpr(u64::from(mapping), keyexpr)),
                    interest_id,
                ));
                assert_eq!(
                    one_kind(&LentDeclaration::KeyexprReply {
                        interest_id,
                        mapping_id,
                        keyexpr
                    }),
                    (owned_declare(&owned), DeclareWire::tag_of(&owned)),
                    "keyexpr {mapping} {keyexpr:?} answering {interest_id}"
                );
                compared += 1;
            }
        }
        assert_eq!(compared, IDS.len() * named.len());
        let past = "k".repeat(usize::from(u16::MAX) + 1);
        assert_eq!(
            refused(&LentDeclaration::KeyexprReply {
                interest_id: 1,
                mapping_id: core::num::NonZero::<crate::wire_id::ExprId>::MIN,
                keyexpr: &past
            }),
            Some(CodecError::LengthOutOfRange)
        );
    }

    #[test]
    fn a_key_past_what_a_named_keyexpr_holds_is_refused_and_one_at_the_bound_is_not() {
        let at_bound = "k".repeat(crate::caps::MAX_KEYEXPR_BYTES);
        let past_bound = "k".repeat(crate::caps::MAX_KEYEXPR_BYTES + 1);
        // Even the widest id (three VLE bytes) leaves room for a suffix at the bound.
        let widest = crate::wire_id::ExprId::MAX;
        let key = NamedKeyexpr::new(widest, &at_bound, build_keys()).expect("at the bound");
        assert_eq!(
            key.ext().body().len(),
            crate::declare_ext_keyexpr::ext_wireexpr_body(widest, &at_bound).len(),
            "the key at the bound is named whole"
        );
        #[cfg(all(
            feature = "declare-subscriber",
            feature = "declare-queryable",
            feature = "liveliness-token",
            any(
                feature = "session-multicast",
                all(
                    feature = "declare-keyexpr",
                    feature = "declare-token",
                    feature = "declare-undeclare"
                )
            )
        ))]
        assert_eq!(
            one_kind(&LentDeclaration::UndeclareToken {
                id: 1,
                key: Some(key.ext())
            })
            .0,
            peer_in(
                DeclareQosExt::Stamped,
                None,
                fx::undecl_token_naming(1, widest, &at_bound)
            )
        );
        assert_eq!(
            NamedKeyexpr::new(widest, &past_bound, build_keys()).err(),
            Some(CodecError::BufferOverflow),
            "past the bound is refused, not cut"
        );
        assert_eq!(
            NamedKeyexpr::literal(&past_bound, build_keys()).err(),
            Some(CodecError::BufferOverflow)
        );
    }

    /// Turned red by a writer that writes the Final form as an interest with a body.
    #[test]
    fn a_lent_interest_that_asks_for_nothing_is_refused() {
        let key = "demo/key";
        let refused = interest(
            1,
            crate::interest_build::InterestKinds::SUBSCRIBERS,
            false,
            false,
            false,
            0,
            Some(key),
        );
        assert_eq!(refused.err(), Some(CodecError::PresentIfMismatch));
    }

    /// The ask for the key of a number is `K` and `R` on the receiver's own number, with no text, as
    /// its builder writes it. Turned red by a writer that says the number is the sender's (`M`).
    #[test]
    fn an_ask_for_the_key_of_a_number_names_the_receivers() {
        let built = ibuild::build_interest_in_key(7, 300).expect("an Interest");
        let lent = interest_in_key(7, 300).encode_to_vec();
        assert_eq!(lent, [0x39, 0x07, 0x11, 0xAC, 0x02]);
        assert_eq!(lent, owned_interest(&built), "the owned Interest");
    }

    /// An interest asking for its kinds exactly is written as `build_interest_exact` builds it, with
    /// a keyexpr of every shape and with none, and a Final asked for a body is refused by both.
    /// Turned red by a writer that adds `K` to kinds that do not name it.
    #[test]
    fn an_exact_interest_is_written_as_its_builder_writes_it() {
        use crate::interest_build::InterestKinds as K;
        let mut compared = 0usize;
        for kinds in [K::KEYEXPRS, K::TOKENS, K::SUBSCRIBERS, K::QUERYABLES] {
            for (current, future) in [(true, false), (false, true), (true, true), (false, false)] {
                let mut keyexprs: Vec<_> = keys().into_iter().map(Some).collect();
                keyexprs.push(None);
                for keyexpr in keyexprs {
                    let built = ibuild::build_interest_exact(7, kinds, current, future, keyexpr);
                    let lent = interest_exact(7, kinds, current, future, keyexpr);
                    if !current && !future {
                        assert_eq!(built.err(), Some(CodecError::PresentIfMismatch));
                        assert_eq!(lent.err(), Some(CodecError::PresentIfMismatch));
                        continue;
                    }
                    assert_eq!(
                        lent.expect("written").encode_to_vec(),
                        owned_interest(&built.expect("built")),
                    );
                    compared += 1;
                }
            }
        }
        assert_eq!(compared, 4 * 3 * 7);
    }

    #[test]
    fn an_interest_is_written_as_its_builder_writes_it() {
        use crate::interest_build::InterestKinds as K;
        let kinds = [
            K::SUBSCRIBERS,
            K::QUERYABLES,
            K::TOKENS,
            K::SUBSCRIBERS | K::QUERYABLES,
        ];
        let mut compared = 0usize;
        for interest_id in [0u64, 3, 1 << 20] {
            for kind in kinds {
                for current in [false, true] {
                    for future in [false, true] {
                        for aggregate in [false, true] {
                            for (mapping, suffix) in keys() {
                                let built = ibuild::build_interest_kinds_with_aggregate(
                                    interest_id,
                                    kind,
                                    current,
                                    future,
                                    aggregate,
                                    mapping,
                                    suffix,
                                );
                                compared += 1;
                                // C and F both clear is the Final form, which has no body: a
                                // keyexpr asked on it is no message, and neither writer makes
                                // one (the lent writer's refusal has a test of its own).
                                if !current && !future {
                                    assert_eq!(built.err(), Some(CodecError::PresentIfMismatch));
                                    continue;
                                }
                                let lent = interest(
                                    interest_id,
                                    kind,
                                    current,
                                    future,
                                    aggregate,
                                    mapping,
                                    suffix,
                                )
                                .unwrap()
                                .encode_to_vec();
                                let owned = owned_interest(&built.unwrap());
                                assert_eq!(
                                    lent,
                                    owned,
                                    "{interest_id} {kind:?} c={current} f={future} a={aggregate} {mapping} {suffix:?}"
                                );
                            }
                        }
                    }
                }
                // The propagated form: CURRENT always, FUTURE on request, the
                // declare ext_qos attached; with and without a keyexpr.
                for aggregate in [false, true] {
                    for current_future in [false, true] {
                        assert_eq!(
                            interest_propagated(
                                interest(
                                    interest_id,
                                    kind,
                                    true,
                                    current_future,
                                    aggregate,
                                    4,
                                    Some("p/**")
                                )
                                .unwrap()
                            )
                            .encode_to_vec(),
                            owned_interest(
                                &ibuild::build_interest_propagated(
                                    interest_id,
                                    kind,
                                    aggregate,
                                    current_future,
                                    Some((4, Some("p/**")))
                                )
                                .unwrap()
                            )
                        );
                        assert_eq!(
                            interest_propagated(interest_unrestricted(
                                interest_id,
                                kind,
                                true,
                                current_future,
                                aggregate
                            ))
                            .encode_to_vec(),
                            owned_interest(
                                &ibuild::build_interest_propagated(
                                    interest_id,
                                    kind,
                                    aggregate,
                                    current_future,
                                    None
                                )
                                .unwrap()
                            )
                        );
                        compared += 2;
                    }
                }
            }
            for history in [false, true] {
                assert_eq!(
                    interest_propagated(
                        interest(
                            interest_id,
                            K::TOKENS,
                            history,
                            true,
                            false,
                            0,
                            Some("live/**")
                        )
                        .unwrap()
                    )
                    .encode_to_vec(),
                    owned_interest(
                        &ibuild::build_interest_liveliness_subscriber(
                            interest_id,
                            history,
                            0,
                            Some("live/**")
                        )
                        .unwrap()
                    )
                );
                compared += 1;
            }
            assert_eq!(
                interest(
                    interest_id,
                    K::TOKENS,
                    true,
                    false,
                    false,
                    0,
                    Some("live/**")
                )
                .unwrap()
                .encode_to_vec(),
                owned_interest(
                    &ibuild::build_interest_liveliness_get(interest_id, 0, Some("live/**"))
                        .unwrap()
                )
            );
            assert_eq!(
                interest_final(interest_id).encode_to_vec(),
                owned_interest(&ibuild::build_interest_final(interest_id))
            );
            assert_eq!(
                interest_final_propagated(interest_id).encode_to_vec(),
                owned_interest(&ibuild::build_interest_final_propagated(interest_id))
            );
            compared += 3;
        }
        assert!(compared > 500, "the matrix ran: {compared} comparisons");
    }

    #[test]
    fn a_response_final_is_written_as_its_builder_writes_it() {
        use crate::qos::{CongestionControl, Priority};
        let levels = [
            QosLevel::DEFAULT,
            QosLevel::from_parts(Priority::Control, CongestionControl::Block, false),
            QosLevel::from_parts(Priority::DataHigh, CongestionControl::Drop, true),
        ];
        for request_id in [0u32, 7, 1 << 28, u32::MAX] {
            for qos in levels {
                let built = crate::response_final_build::build_response_final(request_id, qos);
                assert_eq!(
                    ResponseFinalOf { request_id, qos }.encode_to_vec(),
                    built.try_as_borrowed().expect("a view").encode_to_vec(),
                    "{request_id} {qos:?}"
                );
            }
        }
        // The default level writes no extension and the others do: the pair is what
        // makes the equality above mean something.
        assert_ne!(
            ResponseFinalOf {
                request_id: 1,
                qos: levels[0]
            }
            .encode_to_vec(),
            ResponseFinalOf {
                request_id: 1,
                qos: levels[1]
            }
            .encode_to_vec()
        );
    }

    /// A message written by one of the writers a link and a group both send with, into a vector.
    #[cfg(feature = "alloc")]
    fn written_by(writer: crate::tx_buf::WireWriter<'_>) -> Result<Vec<u8>, CodecError> {
        let mut bytes = Vec::new();
        crate::tx_buf::over_vec(&mut bytes, |out| writer.call(out))?;
        Ok(bytes)
    }

    /// The two forms of a Declare's envelope: `ext_qos` `0x21 0x08` under `stamped`, nothing
    /// under `implied`, as zenoh-pico writes one, where the build's domain holds it; a build
    /// whose domain holds only `stamped` writes that whatever form it is asked.
    #[cfg(any(feature = "liveliness-token", feature = "declare-subscriber"))]
    fn final_reply_forms() -> [(DeclareQosExt, &'static [u8]); 2] {
        use crate::policy_binding::PolicyValue;
        const STAMPED: &[u8] = &[0xBE, 0x00, 0x21, 0x08, 0x1A];
        let implied: &'static [u8] =
            if <DeclareQosExt as PolicyValue>::DOMAIN.contains(DeclareQosExt::Implied) {
                &[0x3E, 0x00, 0x1A]
            } else {
                STAMPED
            };
        [
            (DeclareQosExt::Stamped, STAMPED),
            (DeclareQosExt::Implied, implied),
        ]
    }

    /// The lent declaration a session or a group writes is the owned one's bytes in
    /// either form, and is framed at the declare QoS. Compiled where the lent declaration is
    /// (`LentDeclaration`). Turned red by an envelope that stamps under `implied`
    /// (`lent_control::envelope_chain`), or a QoS other than the declare one
    /// (`WrittenDeclaration::qos`).
    #[cfg(any(feature = "liveliness-token", feature = "declare-subscriber"))]
    #[test]
    fn an_implied_lent_declare_is_written_as_zenoh_picos_and_framed_at_the_declare_qos() {
        let last = LentDeclaration::FinalReply { interest_id: 0 };
        for (form, expected) in final_reply_forms() {
            let written = last.written_as(form);
            let bytes = written_by(crate::tx_buf::WireWriter::new(
                &|out: &mut crate::tx_buf::Layout<'_>| written.write_wire(out),
            ))
            .expect("written");
            assert_eq!(bytes, expected, "{form:?}");
            assert_eq!(written.encoded_len(), expected.len(), "{form:?}");
            assert_eq!(written.qos(), QOS_DECLARE, "{form:?}");
        }
    }

    /// The one writer of a query's final, which a link and a group both send it with, writes the
    /// borrowed final's bytes for each QoS and is counted as long as it is. Turned red by a writer
    /// that writes another request id or QoS than it is handed.
    #[cfg(feature = "alloc")]
    #[test]
    fn the_one_writer_of_a_final_writes_the_borrowed_finals_bytes() {
        use crate::qos::{CongestionControl, Priority};
        let levels = [
            QosLevel::DEFAULT,
            QosLevel::from_parts(Priority::DataHigh, CongestionControl::Drop, true),
        ];
        for request_id in [0u32, 7, 1 << 28, u32::MAX] {
            for qos in levels {
                let writer = ResponseFinalOf { request_id, qos };
                let bytes = written_by(crate::tx_buf::WireWriter::new(
                    &|out: &mut crate::tx_buf::Layout<'_>| writer.write_wire(out),
                ))
                .expect("written");
                assert_eq!(bytes, writer.encode_to_vec(), "{request_id} {qos:?}");
                assert_eq!(
                    response_final_len(request_id, qos),
                    bytes.len(),
                    "the count"
                );
                // Counted by the writer where its sink is a transmit buffer a count stands in for.
                #[cfg(feature = "transport-tx-lend")]
                assert_eq!(
                    crate::tx_buf::encoded_len(crate::tx_buf::WireWriter::new(
                        &|out: &mut crate::tx_buf::Layout<'_>| writer.write_wire(out)
                    )),
                    bytes.len()
                );
            }
        }
    }

    /// The one writer of an Interest writes the borrowed Interest's bytes, a final, one carrying the
    /// declare QoS and one with a body alike, and is counted as long as it is. Turned red by a
    /// writer that lays out another Interest than it is handed.
    #[cfg(feature = "alloc")]
    #[test]
    fn the_one_writer_of_an_interest_writes_the_borrowed_interests_bytes() {
        let mut compared = 0usize;
        for interest in [
            interest_final(7),
            interest_final_propagated(1 << 20),
            interest_exact(9, InterestKinds::TOKENS, true, true, Some((5, Some("a/b"))))
                .expect("a short key"),
        ] {
            let bytes = written_by(crate::tx_buf::WireWriter::new(
                &|out: &mut crate::tx_buf::Layout<'_>| InterestOf(&interest).write_wire(out),
            ))
            .expect("written");
            assert_eq!(bytes, interest.encode_to_vec());
            #[cfg(feature = "transport-tx-lend")]
            assert_eq!(
                crate::tx_buf::encoded_len(crate::tx_buf::WireWriter::new(
                    &|out: &mut crate::tx_buf::Layout<'_>| InterestOf(&interest).write_wire(out)
                )),
                bytes.len()
            );
            compared += 1;
        }
        assert_eq!(compared, 3);
    }

    /// The one writer of the declarations a link and a group send writes each kind as the
    /// declaration of that kind alone, counts it as long as it is, and reads the declare QoS off
    /// it, a token reply's too, as zenoh's router answers with it
    /// (`zenoh/src/net/routing/hat/peer/interests.rs` @ `ext_qos: declare::ext::QoSType::DECLARE,`);
    /// a key past the protocol's bound is refused and counted as nothing. Turned red by an arm
    /// that writes another kind's declaration or other arguments, or an envelope that leaves the
    /// declare QoS out.
    #[cfg(all(
        feature = "alloc",
        feature = "declare-subscriber",
        any(feature = "session-multicast", feature = "tx-lend-only")
    ))]
    #[test]
    fn the_one_writer_of_a_declaration_writes_its_kind_alone() {
        let cases = [
            (
                LentDeclaration::FinalReply { interest_id: 42 },
                peer_in(DeclareQosExt::Stamped, Some(42), fx::decl_final()),
            ),
            (
                LentDeclaration::SubscriberReply {
                    interest_id: 1 << 40,
                    subscriber_id: 9,
                    keyexpr: "demo/s",
                },
                peer_in(
                    DeclareQosExt::Stamped,
                    Some(1 << 40),
                    fx::decl_subscriber(9, 0, Some("demo/s")),
                ),
            ),
            (
                LentDeclaration::Subscriber {
                    id: 300,
                    mapping_id: 5,
                    suffix: Some("demo/s"),
                },
                peer_in(
                    DeclareQosExt::Stamped,
                    None,
                    fx::decl_subscriber(300, 5, Some("demo/s")),
                ),
            ),
            #[cfg(feature = "liveliness-token")]
            (
                LentDeclaration::TokenReply {
                    token_id: 3,
                    keyexpr: "demo/t",
                    interest_id: 42,
                },
                peer_in(
                    DeclareQosExt::Stamped,
                    Some(42),
                    fx::decl_token(3, 0, Some("demo/t")),
                ),
            ),
        ];
        for (declaration, expected) in &cases {
            let bytes = written_by(crate::tx_buf::WireWriter::new(
                &|out: &mut crate::tx_buf::Layout<'_>| {
                    (declaration.written_as(DeclareQosExt::Stamped)).write_wire(out)
                },
            ))
            .expect("written");
            assert_eq!(&bytes, expected);
            assert_eq!(declaration.encoded_len(DeclareQosExt::Stamped), bytes.len());
            assert_eq!(
                declaration.written_as(DeclareQosExt::Stamped).qos(),
                QOS_DECLARE
            );
        }
        let past = "k".repeat(usize::from(u16::MAX) + 1);
        let refused = LentDeclaration::SubscriberReply {
            interest_id: 1,
            subscriber_id: 2,
            keyexpr: &past,
        };
        assert_eq!(refused.encoded_len(DeclareQosExt::Stamped), 0);
        let mut sink = Vec::new();
        assert!(crate::tx_buf::over_vec(&mut sink, |out| refused
            .written_as(DeclareQosExt::Stamped)
            .write_wire(out))
        .is_err());
    }

    /// An Interest asked on a key expression declaration alone, aggregated over subscribers, is
    /// zenoh-pico's own four bytes: the id with no suffix and no `N` flag, as zenoh-pico writes it
    /// (`vendor/zenoh-pico/src/protocol/codec/interest.c` @
    /// `bool has_kesuffix = _z_wireexpr_has_suffix(&interest->_keyexpr);`); the exact Interest is
    /// the owned builder's bytes. A key whose rest past its declaration is empty reaches the writer
    /// with no suffix (`SessionTables::filter_interest`).
    /// Turned red by a writer that sets `N` or writes a suffix length for no suffix.
    #[cfg(all(
        feature = "declare-subscriber",
        any(feature = "session-multicast", feature = "tx-lend-only")
    ))]
    #[test]
    fn an_interest_on_a_declaration_alone_is_zenoh_picos_bytes() {
        assert_eq!(
            interest(6, InterestKinds::SUBSCRIBERS, true, true, true, 5, None)
                .expect("an Interest")
                .encode_to_vec(),
            [0x79, 0x06, 0xd3, 0x05],
            "zenoh-pico's Interest on a declared key"
        );
        let kinds = InterestKinds::KEYEXPRS | InterestKinds::SUBSCRIBERS;
        assert_eq!(
            interest_exact(6, kinds, true, false, Some((5, None)))
                .expect("an Interest")
                .encode_to_vec(),
            owned_interest(
                &ibuild::build_interest_exact(6, kinds, true, false, Some((5, None)))
                    .expect("an Interest")
            ),
            "the owned Interest"
        );
    }

    /// A declaration written in the envelope of an interest carries its id with the `I` flag, as
    /// a peer's answer does, its count counting it; an answer's envelope
    /// keeps its own whatever it is asked. Turned red by a declaration arm of the one writer whose
    /// envelope is `envelope(None)` again, or a count that leaves the id out.
    #[cfg(all(
        feature = "alloc",
        feature = "declare-subscriber",
        any(feature = "session-multicast", feature = "tx-lend-only")
    ))]
    #[test]
    fn a_declaration_written_in_an_interest_carries_its_id() {
        let declaration = LentDeclaration::Subscriber {
            id: 300,
            mapping_id: 5,
            suffix: Some("demo/s"),
        };
        let marked = declaration
            .written_as(DeclareQosExt::Stamped)
            .in_interest(Some(0));
        let bytes = written_by(crate::tx_buf::WireWriter::new(
            &|out: &mut crate::tx_buf::Layout<'_>| marked.write_wire(out),
        ))
        .expect("written");
        assert_eq!(
            bytes,
            peer_in(
                DeclareQosExt::Stamped,
                Some(0),
                fx::decl_subscriber(300, 5, Some("demo/s"))
            )
        );
        assert_eq!(marked.encoded_len(), bytes.len(), "the count");
        assert_ne!(
            written_by(crate::tx_buf::WireWriter::new(
                &|out: &mut crate::tx_buf::Layout<'_>| declaration
                    .written_as(DeclareQosExt::Stamped)
                    .write_wire(out)
            ))
            .expect("written"),
            bytes,
            "CONTROL: a declaration in no interest's envelope carries none"
        );
        let reply = LentDeclaration::FinalReply { interest_id: 42 };
        assert_eq!(
            written_by(crate::tx_buf::WireWriter::new(
                &|out: &mut crate::tx_buf::Layout<'_>| reply
                    .written_as(DeclareQosExt::Stamped)
                    .in_interest(Some(0))
                    .write_wire(out)
            ))
            .expect("written"),
            written_by(crate::tx_buf::WireWriter::new(
                &|out: &mut crate::tx_buf::Layout<'_>| reply
                    .written_as(DeclareQosExt::Stamped)
                    .write_wire(out)
            ))
            .expect("written"),
            "an answer keeps its own interest"
        );
    }

    /// What is written decodes to the message it describes, field by field, and
    /// not merely to the same bytes as a second source: the id, the keyexpr the peer
    /// resolves, the completeness it reads off the info extension, and the QoS of
    /// the envelope.
    #[test]
    fn what_is_written_decodes_to_the_message_it_describes() {
        #[cfg(any(feature = "declare-queryable", feature = "declare-relay"))]
        {
            use wz_codecs::declare::DeclareOwnedVariant;
            use wz_codecs::lent::Declare as DeclareView;
            let bytes = LentDeclaration::Queryable {
                id: 4,
                mapping_id: 9,
                suffix: Some("q/k"),
                info: crate::queryable_info::QueryableInfo::local(true),
            }
            .written_as(DeclareQosExt::Stamped)
            .to_vec()
            .expect("written");
            let mut cursor = sce_forge_runtime::codec::SceCursor::new(&bytes);
            let decoded = DeclareView::decode(&mut cursor)
                .expect("decodes")
                .try_into_owned_in::<crate::transport_profile::TransportStorage>()
                .expect("owns");
            assert_eq!(decoded.interest_id, Default::default());
            assert_eq!(
                crate::declare_ext_qos::read_declare_qos(&decoded, DeclareQosExt::Stamped),
                QOS_DECLARE,
                "the envelope carries the declare QoS"
            );
            let DeclareOwnedVariant::CodecZenohDeclQueryable(queryable) = &decoded.body else {
                panic!("a DeclQueryable, got {:?}", decoded.body);
            };
            assert_eq!(queryable.id, 4);
            assert_eq!(
                crate::wireexpr_resolve::id_and_suffix(&queryable.keyexpr.body),
                (9, Some("q/k"))
            );
            assert!(
                crate::queryable_info::read_queryable_info(crate::held_list::HeldList::entries(
                    &queryable.extensions
                ))
                .complete,
                "the completeness rides the info extension"
            );
        }
        use wz_codecs::lent::Interest as InterestView;

        let interest = interest_propagated(
            interest(
                8,
                InterestKinds::SUBSCRIBERS,
                true,
                true,
                false,
                2,
                Some("i/**"),
            )
            .unwrap(),
        );
        let bytes = interest.encode_to_vec();
        let mut cursor = sce_forge_runtime::codec::SceCursor::new(&bytes);
        let decoded = InterestView::decode(&mut cursor)
            .expect("decodes")
            .try_into_owned_in::<crate::transport_profile::TransportStorage>()
            .expect("owns");
        assert_eq!(decoded.interest_id, 8);
        assert!(decoded.c() && decoded.f() && decoded.z());
        assert_eq!(
            crate::declare_ext_qos::read_interest_qos(&decoded),
            QOS_DECLARE,
            "the propagated interest carries the declare QoS"
        );
        let body = crate::interest_build::interest_body(&decoded.header_c_or_f).expect("a body");
        assert!(body.su() && !body.qu() && !body.to() && !body.ag());
        let keyexpr = body.keyexpr.as_option().expect("a keyexpr");
        assert_eq!(
            crate::wireexpr_resolve::id_and_suffix(&keyexpr.body),
            (2, Some("i/**"))
        );
    }

    /// A suffix past the protocol's `u16` length is refused by every writer that names a key, and
    /// one at the bound is written: a declaration's and an Interest's alike.
    #[test]
    fn a_suffix_past_its_protocol_bound_is_refused_and_one_at_the_bound_is_not() {
        let at_bound = "k".repeat(usize::from(u16::MAX));
        let past_bound = "k".repeat(usize::from(u16::MAX) + 1);
        #[cfg(any(feature = "declare-subscriber", feature = "declare-relay"))]
        {
            let subscriber = |mapping_id, suffix: Option<&str>| {
                LentDeclaration::Subscriber {
                    id: 1,
                    mapping_id,
                    suffix,
                }
                .written_as(DeclareQosExt::Stamped)
                .to_vec()
                .err()
            };
            assert_eq!(subscriber(0, Some(&at_bound)), None);
            assert_eq!(
                subscriber(0, Some(&past_bound)),
                Some(CodecError::LengthOutOfRange)
            );
            // No suffix at all is not a refusal.
            assert_eq!(subscriber(5, None), None);
        }
        assert!(interest(
            1,
            InterestKinds::TOKENS,
            true,
            false,
            false,
            0,
            Some(&at_bound)
        )
        .is_ok());
        assert_eq!(
            interest(
                1,
                InterestKinds::TOKENS,
                true,
                false,
                false,
                0,
                Some(&past_bound)
            )
            .err(),
            Some(CodecError::LengthOutOfRange)
        );
        // A key past the bound is refused before the arm is read, whatever the arm; a Final
        // asked with a key within it names none.
        assert_eq!(
            interest_exact(
                1,
                InterestKinds::TOKENS,
                true,
                false,
                Some((0, Some(&at_bound)))
            )
            .map(|lent| lent.encode_to_vec().len()),
            Ok(1 + 1 + 1 + 1 + 3 + at_bound.len())
        );
        for (current, future) in [(true, false), (false, false)] {
            assert_eq!(
                interest_exact(
                    1,
                    InterestKinds::TOKENS,
                    current,
                    future,
                    Some((0, Some(&past_bound)))
                )
                .err(),
                Some(CodecError::LengthOutOfRange),
                "c={current} f={future}"
            );
        }
        assert_eq!(
            interest_or_final(
                1,
                InterestKinds::TOKENS,
                false,
                false,
                false,
                0,
                Some(&past_bound)
            )
            .err(),
            Some(CodecError::LengthOutOfRange),
            "a Final asked with a key past the bound"
        );
        assert_eq!(
            interest_or_final(1, InterestKinds::TOKENS, false, false, false, 0, Some("k"))
                .map(|lent| lent.encode_to_vec()),
            Ok(interest_final(1).encode_to_vec()),
            "a Final asked with a key names none"
        );
    }

    /// The bytes the one writer writes are the record whole, and the owned record a reader
    /// makes of them is those bytes again: what a router forwards and a tool renders. A key
    /// past the protocol's length is refused by both, nothing written.
    #[cfg(all(feature = "declare-subscriber", feature = "codec-frame"))]
    #[test]
    fn a_written_declaration_is_its_bytes_and_reads_back_as_them() {
        let declaration = LentDeclaration::Subscriber {
            id: 3,
            mapping_id: 0,
            suffix: Some("demo/a"),
        };
        for (form, interest) in [
            (DeclareQosExt::Stamped, None),
            (DeclareQosExt::Stamped, Some(4)),
            (DeclareQosExt::Implied, Some(4)),
        ] {
            let written = declaration.written_as(form).in_interest(interest);
            let bytes = written.to_vec().expect("a subscriber is written");
            assert_eq!(bytes.len(), written.encoded_len(), "{form:?} {interest:?}");
            assert_eq!(
                bytes,
                peer_in(form, interest, fx::decl_subscriber(3, 0, Some("demo/a"))),
                "{form:?} {interest:?}"
            );
            let read = written.read_back().expect("the bytes read back");
            assert_eq!(
                read.interest_id,
                sce_forge_runtime::codec::Maybe::from(interest),
                "{form:?} {interest:?}"
            );
            assert_eq!(owned_declare(&read), bytes, "{form:?} {interest:?}");
        }
        let past_bound = "k".repeat(usize::from(u16::MAX) + 1);
        let refused = LentDeclaration::Subscriber {
            id: 3,
            mapping_id: 0,
            suffix: Some(&past_bound),
        };
        let written = refused.written_as(DeclareQosExt::Stamped);
        assert_eq!(written.to_vec().err(), Some(CodecError::LengthOutOfRange));
        assert_eq!(
            written.read_back().err(),
            Some(CodecError::LengthOutOfRange)
        );
    }
    /// Every declaration a node relays for others, written by the one writer and read back, is
    /// the record of a peer's declaration of it, byte for byte, in both forms, answering an
    /// interest or none: a key longer than any session's bound included, which a retraction
    /// names on the heap. Turned red by a queryable that drops its distance, a reply whose
    /// envelope loses its interest or its `ext_qos`, or a retraction whose key is cut short.
    #[cfg(all(feature = "declare-relay", feature = "codec-frame"))]
    #[test]
    fn a_relayed_declaration_reads_back_as_a_peers_record() {
        fn read(
            declaration: &LentDeclaration<'_>,
            form: DeclareQosExt,
            interest: Option<u64>,
        ) -> Vec<u8> {
            owned_declare(
                &declaration
                    .written_as(form)
                    .in_interest(interest)
                    .read_back()
                    .expect("a relayed declaration reads back"),
            )
        }
        let long = "k/".repeat(crate::caps::MAX_KEYEXPR_BYTES);
        let mut compared = 0;
        for form in [DeclareQosExt::Stamped, DeclareQosExt::Implied] {
            for keyexpr in ["demo/a", long.as_str()] {
                for id in [0, 7] {
                    for interest in [None, Some(4)] {
                        let subscriber = LentDeclaration::Subscriber {
                            id,
                            mapping_id: 0,
                            suffix: Some(keyexpr),
                        };
                        assert_eq!(
                            read(&subscriber, form, interest),
                            peer_in(form, interest, fx::decl_subscriber(id, 0, Some(keyexpr))),
                            "subscriber {form:?} {id} {interest:?}"
                        );
                        for info in infos() {
                            let queryable = LentDeclaration::Queryable {
                                id,
                                mapping_id: 0,
                                suffix: Some(keyexpr),
                                info,
                            };
                            assert_eq!(
                                read(&queryable, form, interest),
                                peer_in(
                                    form,
                                    interest,
                                    fx::decl_queryable_with_info(
                                        id,
                                        0,
                                        Some(keyexpr),
                                        info.complete,
                                        info.distance
                                    )
                                ),
                                "queryable {form:?} {id} {interest:?} {info:?}"
                            );
                        }
                        let token = LentDeclaration::Token {
                            id,
                            mapping_id: 0,
                            suffix: Some(keyexpr),
                        };
                        assert_eq!(
                            read(&token, form, interest),
                            peer_in(form, interest, fx::decl_token(id, 0, Some(keyexpr))),
                            "token {form:?} {id} {interest:?}"
                        );
                        compared += 2 + infos().len();
                    }
                    assert_eq!(
                        read(
                            &LentDeclaration::UndeclareSubscriber { id, key: None },
                            form,
                            None
                        ),
                        peer_in(form, None, fx::undecl_subscriber(id)),
                        "subscriber retraction {form:?} {id}"
                    );
                    assert_eq!(
                        read(
                            &LentDeclaration::UndeclareQueryable { id, key: None },
                            form,
                            None
                        ),
                        peer_in(form, None, fx::undecl_queryable(id)),
                        "queryable retraction {form:?} {id}"
                    );
                    assert_eq!(
                        read(
                            &LentDeclaration::UndeclareToken { id, key: None },
                            form,
                            None
                        ),
                        peer_in(form, None, fx::undecl_token(id)),
                        "token retraction {form:?} {id}"
                    );
                    compared += 3;
                }
                let key = LiteralKeyexpr::new(keyexpr);
                assert_eq!(
                    read(
                        &LentDeclaration::UndeclareSubscriber {
                            id: 0,
                            key: Some(key.ext())
                        },
                        form,
                        None
                    ),
                    peer_in(form, None, fx::undecl_subscriber_naming(0, 0, keyexpr)),
                    "sourced subscriber retraction {form:?}"
                );
                assert_eq!(
                    read(
                        &LentDeclaration::UndeclareQueryable {
                            id: 0,
                            key: Some(key.ext())
                        },
                        form,
                        None
                    ),
                    peer_in(form, None, fx::undecl_queryable_naming(0, 0, keyexpr)),
                    "sourced queryable retraction {form:?}"
                );
                assert_eq!(
                    read(
                        &LentDeclaration::UndeclareToken {
                            id: 0,
                            key: Some(key.ext())
                        },
                        form,
                        None
                    ),
                    peer_in(form, None, fx::undecl_token_naming(0, 0, keyexpr)),
                    "sourced token retraction {form:?}"
                );
                compared += 3;
            }
            for interest_id in [0, 4, 1 << 40] {
                assert_eq!(
                    read(&LentDeclaration::FinalReply { interest_id }, form, None),
                    peer_in(form, Some(interest_id), fx::decl_final()),
                    "final reply {form:?} {interest_id}"
                );
                compared += 1;
            }
        }
        assert_eq!(
            compared,
            2 * (2 * (2 * (2 * (2 + infos().len()) + 3) + 3) + 3)
        );
        assert!(
            NamedKeyexpr::literal(&long, build_keys()).is_err(),
            "the long key is past every session's bound, so only the heap's body names it"
        );
    }

    /// Every declaration written under a namespace is, byte for byte, the one written bare and
    /// then decorated as upstream's egress decorates it (`crate::namespace::apply_egress_declare`):
    /// a literal key under it, the namespace alone for an empty one, a keyexpr's definition
    /// always, a queryable's retraction naming a literal key; an aliased key and the other
    /// retractions as they are. Its count is its bytes, and the send's writer writes them. The
    /// CONTROL is the bare writing, which differs exactly where a key is literal. Turned red by a
    /// writer that prefixes an aliased key, drops the `/`, or leaves a queryable's retraction bare.
    #[cfg(all(
        feature = "routing-namespace",
        feature = "codec-frame",
        feature = "declare-subscriber",
        feature = "declare-queryable",
        feature = "declare-token",
        feature = "declare-keyexpr",
        feature = "declare-undeclare",
        feature = "liveliness-token"
    ))]
    #[test]
    fn a_declaration_under_a_namespace_is_the_bare_one_the_namespace_decorates() {
        use crate::keyexpr_prefix::OwnedNonWildKeyExpr;
        use crate::policy_binding::PolicyValue;
        use crate::queryable_info::QueryableInfo;

        let namespace = OwnedNonWildKeyExpr::new("myns").expect("a namespace");
        let literal = NamedKeyexpr::literal("a/b", build_keys()).expect("a key");
        let aliased = NamedKeyexpr::new(5, "x/y", build_keys()).expect("a key");
        let declared = core::num::NonZero::new(6).expect("a declared id");
        let mut declarations = alloc::vec![
            LentDeclaration::FinalReply { interest_id: 3 },
            LentDeclaration::SubscriberReply {
                interest_id: 3,
                subscriber_id: 4,
                keyexpr: "a/b",
            },
            LentDeclaration::QueryableReply {
                interest_id: 3,
                queryable_id: 4,
                keyexpr: "a/b",
                complete: true,
            },
            LentDeclaration::TokenReply {
                token_id: 4,
                keyexpr: "a/b",
                interest_id: 3,
            },
            LentDeclaration::Keyexpr {
                mapping_id: declared,
                suffix: "a/b",
            },
            LentDeclaration::Keyexpr {
                mapping_id: declared,
                suffix: "",
            },
            LentDeclaration::UndeclareKeyexpr { mapping_id: 6 },
        ];
        for (mapping_id, suffix) in keys() {
            declarations.push(LentDeclaration::Subscriber {
                id: 1,
                mapping_id,
                suffix,
            });
            declarations.push(LentDeclaration::Queryable {
                id: 2,
                mapping_id,
                suffix,
                info: QueryableInfo::local(true),
            });
            declarations.push(LentDeclaration::Token {
                id: 3,
                mapping_id,
                suffix,
            });
        }
        for key in [None, Some(literal.ext()), Some(aliased.ext())] {
            declarations.push(LentDeclaration::UndeclareSubscriber { id: 1, key });
            declarations.push(LentDeclaration::UndeclareQueryable { id: 2, key });
            declarations.push(LentDeclaration::UndeclareToken { id: 3, key });
        }
        let forms = [DeclareQosExt::Stamped, DeclareQosExt::Implied]
            .into_iter()
            .filter(|form| <DeclareQosExt as PolicyValue>::DOMAIN.contains(*form));
        let (mut compared, mut prefixed, mut written_forms) = (0usize, 0usize, 0usize);
        for form in forms {
            written_forms += 1;
            for (at, declaration) in declarations.iter().enumerate() {
                let bare = declaration.written_as(form);
                let mut decorated = bare.read_back().expect("the bare declaration reads back");
                crate::namespace::apply_egress_declare(&namespace, &mut decorated)
                    .expect("the namespace decorates it");
                let under = bare.under_namespace(Some(namespace.as_str()));
                let bytes = under.to_vec().expect("written under the namespace");
                assert_eq!(
                    bytes,
                    owned_declare(&decorated),
                    "{form:?} declaration {at}"
                );
                assert_eq!(
                    written_by(crate::tx_buf::WireWriter::new(
                        &|out: &mut crate::tx_buf::Layout<'_>| under.write_wire(out)
                    ))
                    .as_ref(),
                    Ok(&bytes),
                    "{form:?} {at}"
                );
                assert_eq!(under.encoded_len(), bytes.len(), "{form:?} {at}");
                assert_eq!(
                    bare.under_namespace(None).to_vec(),
                    bare.to_vec(),
                    "{form:?} {at}: no namespace writes it bare"
                );
                prefixed += usize::from(bytes != bare.to_vec().expect("written bare"));
                compared += 1;
            }
        }
        assert!(
            written_forms > 0,
            "CONTROL: the build's domain holds a form"
        );
        assert_eq!(compared, written_forms * declarations.len());
        // Per form: the three answers that name a key, the two keyexpr definitions, the two
        // literal keys of `keys()` for each of the three entity kinds, and the queryable's
        // retraction naming a literal.
        assert_eq!(prefixed, written_forms * (3 + 2 + 2 * 3 + 1));
    }

    /// A key that fits alone but not under the namespace is refused under it, as one past the
    /// protocol's `u16` length is, and counts nothing; written bare it is the CONTROL. The same
    /// key aliased is written as it is. Turned red by a writer that bounds the suffix alone, or
    /// cuts the prefixed key short.
    #[cfg(all(
        feature = "routing-namespace",
        feature = "declare-subscriber",
        feature = "declare-keyexpr"
    ))]
    #[test]
    fn a_key_that_fits_only_without_the_namespace_is_refused_under_it() {
        let at_bound = "k".repeat(usize::from(u16::MAX));
        let subscriber = LentDeclaration::Subscriber {
            id: 1,
            mapping_id: 0,
            suffix: Some(&at_bound),
        };
        let keyexpr = LentDeclaration::Keyexpr {
            mapping_id: core::num::NonZero::new(6).expect("a declared id"),
            suffix: &at_bound,
        };
        for declaration in [subscriber, keyexpr] {
            let bare = declaration.written_as(DeclareQosExt::Stamped);
            assert!(
                bare.to_vec().is_ok(),
                "CONTROL: the key at the bound fits alone"
            );
            let under = bare.under_namespace(Some("ns"));
            assert_eq!(under.to_vec().err(), Some(CodecError::LengthOutOfRange));
            assert_eq!(
                written_by(crate::tx_buf::WireWriter::new(
                    &|out: &mut crate::tx_buf::Layout<'_>| under.write_wire(out)
                ))
                .err(),
                Some(CodecError::LengthOutOfRange)
            );
            assert_eq!(under.encoded_len(), 0);
        }
        let aliased = LentDeclaration::Subscriber {
            id: 1,
            mapping_id: 5,
            suffix: Some(&at_bound),
        };
        let aliased = aliased.written_as(DeclareQosExt::Stamped);
        assert_eq!(
            aliased.under_namespace(Some("ns")).to_vec(),
            aliased.to_vec(),
            "an aliased key is written as it is"
        );
    }
}
