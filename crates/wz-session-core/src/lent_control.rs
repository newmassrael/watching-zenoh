// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! Control messages written from the caller's own text, with nothing built on a
//! heap: a `Declare` as the codec's BORROWED view, and an `Interest` or a
//! `ResponseFinal` as the codec's parts, over the keyexpr the caller holds, ready to
//! be encoded straight into the slot its link lends (fixed-memory step S9d).
//!
//! # What this replaces
//!
//! The `build_*` families (`crate::declare_build`, [`crate::interest_build`],
//! `crate::response_final_build`) make the codec's OWNED mirror of each message:
//! a `DeclareOwned` whose keyexpr suffix is a `String`, whose envelope extension
//! chain is a `Vec`, which is then encoded and dropped. That is one to four
//! allocations per control message sent, measured by
//! `wz-session-lwip`'s `slot_control_records`, and it is built for the one purpose
//! of being turned back into the borrowed view that owns `encode`
//! (`try_as_borrowed`). A Put has been written the short way since step S4
//! (`send_push_literal`, under `tx-lend-only`): the borrowed `Push` is composed in
//! place over the caller's `&str` and `&[u8]`. This module is that, for the control
//! plane, and it is the writer side of what step S9d did for the reader side
//! (`driver_loop::InPlaceRecord` lends the control records a peer sends).
//!
//! # One definition of every byte
//!
//! A writer here and the owned builder it mirrors must put the same bytes on the
//! wire for every input, and nothing but a test can say so, so each constant that
//! both read is shared rather than restated: the Declare envelope header
//! (`crate::declare_build`), the `Interest` and `InterestBody` header composition
//! ([`crate::interest_build`]), the `ext_qos` entry and the declare QoS
//! ([`crate::declare_ext_qos`]), the queryable-info packing
//! (`crate::queryable_info`) and the `ext_keyexpr` inner header
//! (`crate::declare_ext_keyexpr`). What is restated is only what the owned
//! builders themselves state inline (the `N` flag on a declaration with a suffix,
//! the message ids), and the `lent_control` tests hold every writer byte-equal to
//! its builder across the inputs the builders accept.
//!
//! # What a caller owns
//!
//! A writer returns a value that borrows the caller's text for its lifetime `'a`
//! and holds its (fixed) extension chain inline; it is encoded with
//! `encode(sink)` and carries `MAX_ENCODED_BYTES` like every borrowed codec. The
//! one writer that needs a buffer of its own is the retraction that NAMES its
//! keyexpr (`NamedKeyexpr`): the extension's
//! body is `[inner header | VLE id |
//! suffix]`, bytes that are not contiguous in anything the caller holds, so the
//! caller makes the body first, in an array on its stack, and the writer borrows
//! it.
//!
//! # Refusals
//!
//! Nothing here allocates, truncates or falls back. A keyexpr longer than the
//! link's lent slot is refused by the ENCODE (`CodecError::BufferOverflow` from
//! the lent sink), which the session counts; a keyexpr longer than the
//! session's `MAX_KEYEXPR_BYTES` is refused by the constructor of
//! `NamedKeyexpr` (`CodecError::BufferOverflow`). The writers that mirror a
//! builder with an `assert!` on a zero mapping id take an id that is not zero by its
//! type instead, for the same reason the builder refuses it (id `0` is the
//! literal-keyexpr sentinel, and a declaration of it
//! has no meaning).

use sce_forge_runtime::codec::{Bounded, CodecError, FrameText, FrameTextRun, Maybe};
#[cfg(feature = "codec-declare")]
use sce_forge_runtime::codec::{Bytes, FromEntries};
use wz_codecs::ext_entry::{ExtEntryParts, ExtEntryPartsBody};
#[cfg(feature = "codec-declare")]
use wz_codecs::ext_zint::ExtZint;
use wz_codecs::ext_zint::ExtZintParts;
use wz_codecs::interest::InterestParts;
use wz_codecs::interest_body::InterestBodyParts;
#[cfg(feature = "codec-declare")]
use wz_codecs::lent::{ExtEntry, ExtEntryVariant, Wireexpr, WireexprLocal, WireexprVariant};
use wz_codecs::wireexpr::{WireexprParts, WireexprPartsBody};

#[cfg(feature = "codec-declare")]
use crate::policy::DeclareQosExt;
#[cfg(feature = "declare-final")]
use wz_codecs::lent::DeclFinal;
#[cfg(feature = "codec-declare")]
use wz_codecs::lent::{
    DeclKexpr, DeclQueryable, DeclSubscriber, DeclToken, Declare, DeclareVariant, ExtZbuf,
    UndeclKexpr, UndeclQueryable, UndeclSubscriber, UndeclToken, WireexprNonlocal,
};
#[cfg(feature = "codec-declare")]
use wz_codecs::wire_const;

use crate::declare_ext_qos::{QOS_DECLARE, QOS_EXT_HEADER};
use crate::interest_build::{
    interest_body_arm, interest_body_header, interest_header, InterestKinds,
};
use crate::sample::QosLevel;

use crate::lent_layout::Layout;

#[cfg(feature = "codec-declare")]
/// The chain a control message carries when it carries one extension: the one
/// entry, in the codec's own fixed-capacity list of eight. The build checks that
/// the list and the chain's bounds hold one entry.
fn chain_of<'a, L: FromEntries<ExtEntry<'a>>, const MAX: usize, const MIN: usize>(
    entry: ExtEntry<'a>,
) -> Bounded<L, MAX, MIN> {
    Bounded::one(entry)
}

/// An `ext_qos` entry carrying `qos`: `zextz64!(0x1, false)`, terminal (no
/// chain-continuation bit, since it is the only entry). The borrowed twin of
/// [`crate::declare_ext_qos::qos_ext`].
#[cfg(feature = "codec-declare")]
pub(crate) fn qos_entry<'a>(qos: QosLevel) -> ExtEntry<'a> {
    ExtEntry {
        header: QOS_EXT_HEADER,
        body: ExtEntryVariant::CodecZenohExtZint(ExtZint {
            value: u64::from(qos.raw),
        }),
    }
}

/// What the `Z` bit of a message header says about its chain: set when the
/// message carries one. The same rule as
/// [`crate::ext_nodeid::sync_header_z`], over a header that starts clear.
pub(crate) const fn with_z(header: u8) -> u8 {
    header | crate::ext_nodeid::MESSAGE_FLAG_Z
}

// ── Declare ──────────────────────────────────────────────────────────────────

/// The body of an `ext_keyexpr` extension, written where its caller keeps it:
/// `[inner header | VLE(mapping id) | suffix]`, the bytes
/// `crate::declare_ext_keyexpr::build_ext_wireexpr` makes in a `Vec`. A
/// retraction that NAMES the key it retracts (`undeclare_*_naming`) borrows it.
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

    /// The extension entry, borrowing this body. The borrowed twin of the entry
    /// [`crate::declare_ext_keyexpr::build_ext_wireexpr`] makes.
    fn entry(&self) -> ExtEntry<'_> {
        let value = self.body.as_bytes();
        ExtEntry {
            header: crate::declare_ext_keyexpr::KEYEXPR_EXT_HEADER,
            body: ExtEntryVariant::CodecZenohExtZbuf(ExtZbuf {
                value_len: value.len() as u64,
                // A zbuf's bound is past any length a slice has, so every body is within it.
                value: Bounded::try_from(value).unwrap_or_default(),
            }),
        }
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
#[derive(Clone, Copy)]
pub struct KeyexprExt<'a> {
    body: &'a [u8],
}

#[cfg(feature = "codec-declare")]
impl<'a> KeyexprExt<'a> {
    /// The extension's value, borrowing the body: what a retraction laid out from its parts
    /// lends its entry ([`Self::parts_entry`]).
    pub fn value(self) -> Result<Bytes<'a, 4294967295>, CodecError> {
        Bytes::try_from(self.body)
    }

    /// The extension entry as the codec's parts, lending `value` ([`Self::value`]).
    pub fn parts_entry<'v>(
        value: &'v Bytes<'v, 4294967295>,
    ) -> wz_codecs::ext_entry::ExtEntryParts<'v> {
        wz_codecs::ext_entry::ExtEntryParts {
            header: crate::declare_ext_keyexpr::KEYEXPR_EXT_HEADER,
            body: wz_codecs::ext_entry::ExtEntryPartsBody::CodecZenohExtZbuf(
                wz_codecs::ext_zbuf::ExtZbufParts {
                    value: Bounded::lent(value),
                },
            ),
        }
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

/// The `Declare` envelope of `form` around `body`: the header every `declare_build` builder
/// emits (`N_MID_DECLARE`, `Z` when `form` stamps the `ext_qos`, plus `I` when it answers an
/// interest) and the `ext_qos` entry of [`QOS_DECLARE`] when it is stamped.
#[cfg(feature = "codec-declare")]
fn envelope<'a>(
    form: DeclareQosExt,
    interest_id: Option<u64>,
    body: DeclareVariant<'a>,
) -> Declare<'a> {
    Declare {
        header: envelope_header(form, interest_id),
        interest_id: interest_id.into(),
        extensions: envelope_chain(form),
        body,
    }
}

/// The `Declare` envelope's header under `form`
/// ([`crate::declare_ext_qos::declare_envelope_header`]), plus `I` when it answers the interest
/// `interest_id`.
#[cfg(feature = "codec-declare")]
fn envelope_header(form: DeclareQosExt, interest_id: Option<u64>) -> u8 {
    let mut header = crate::declare_ext_qos::declare_envelope_header(form);
    if interest_id.is_some() {
        header |= wire_const::FLAG_N_DECLARE_I;
    }
    header
}

/// The `ext_qos` entry of [`QOS_DECLARE`] a `stamped` envelope carries, and nothing under
/// `implied`.
#[cfg(feature = "codec-declare")]
fn envelope_chain<'a, L: FromEntries<ExtEntry<'a>>>(
    form: DeclareQosExt,
) -> Maybe<Bounded<L, { usize::MAX }, 1>> {
    match crate::declare_ext_qos::written_form(form) {
        DeclareQosExt::Stamped => Maybe::some(chain_of(qos_entry(QOS_DECLARE))),
        DeclareQosExt::Implied => Maybe::none(),
    }
}

/// The `Local`-arm wireexpr every id-based declaration, and every restricted
/// interest, names its keyexpr with. `LengthOutOfRange` for a suffix past its
/// `u16` length ([`crate::codec_owned::sent_suffix`]), and so for every composer
/// below that names a key.
#[cfg(feature = "codec-declare")]
pub(crate) fn local<'a>(
    mapping_id: crate::wire_id::ExprId,
    suffix: Option<&'a str>,
) -> Result<Wireexpr<'a>, CodecError> {
    Ok(Wireexpr {
        body: WireexprVariant::WireexprLocal(WireexprLocal {
            id: mapping_id,
            suffix_len: suffix.map(|s| s.len() as u64).into(),
            suffix: suffix
                .map(crate::codec_owned::sent_suffix)
                .transpose()?
                .into(),
        }),
    })
}

/// [`local`] as the codec's parts, refused as it is: the key a declaration and an Interest laid
/// out from their parts name (`LentDeclaration`, [`interest`]). The parts lend the suffix where
/// the caller holds it, so they live no longer than it.
fn local_parts<'a>(
    mapping_id: crate::wire_id::ExprId,
    suffix: Option<&'a FrameText<'a>>,
) -> Result<wz_codecs::wireexpr_local::WireexprLocalParts<'a>, CodecError> {
    Ok(wz_codecs::wireexpr_local::WireexprLocalParts {
        id: mapping_id,
        suffix: suffix
            .map(|text| Bounded::try_from(FrameTextRun::one(text)))
            .transpose()?
            .into(),
    })
}

/// The `Nonlocal`-arm wireexpr, which names an id of the PEER's table, refused as
/// [`local`] is.
#[cfg(feature = "codec-declare")]
fn nonlocal<'a>(
    mapping_id: crate::wire_id::ExprId,
    suffix: Option<&'a str>,
) -> Result<Wireexpr<'a>, CodecError> {
    Ok(Wireexpr {
        body: WireexprVariant::WireexprNonlocal(WireexprNonlocal {
            id: mapping_id,
            suffix_len: suffix.map(|s| s.len() as u64).into(),
            suffix: suffix
                .map(crate::codec_owned::sent_suffix)
                .transpose()?
                .into(),
        }),
    })
}

/// The `N` flag of a declaration header: a suffix follows the id.
#[cfg(feature = "codec-declare")]
const fn n_flag(suffix: Option<&str>) -> u8 {
    if suffix.is_some() {
        wire_const::FLAG_D_N
    } else {
        0
    }
}

/// `Declare(DeclKexpr)`: bind `mapping_id` to `suffix` in the peer's table.
/// `crate::declare_build::build_declare_kexpr`, written in place.
///
/// The id is not zero by its type: id zero is the literal-keyexpr sentinel and a declaration of
/// it has no table semantics, which the owned builder refuses at run time.
#[cfg(feature = "codec-declare")]
pub fn declare_kexpr(
    form: DeclareQosExt,
    mapping_id: core::num::NonZero<crate::wire_id::ExprId>,
    suffix: &str,
) -> Result<Declare<'_>, CodecError> {
    Ok(envelope(
        form,
        None,
        DeclareVariant::CodecZenohDeclKexpr(kexpr_body(mapping_id, suffix)?),
    ))
}

/// The body of [`declare_kexpr`].
#[cfg(feature = "codec-declare")]
fn kexpr_body(
    mapping_id: core::num::NonZero<crate::wire_id::ExprId>,
    suffix: &str,
) -> Result<DeclKexpr<'_>, CodecError> {
    Ok(DeclKexpr {
        header: wire_const::D_MID_KEXPR | wire_const::FLAG_D_N,
        id: u64::from(mapping_id.get()),
        keyexpr: local(0, Some(suffix))?,
        extensions: Maybe::none(),
    })
}

/// `Declare(DeclSubscriber)` on `(keyexpr_mapping_id, keyexpr_suffix)`.
/// `crate::declare_build::build_declare_subscriber`, written in place.
#[cfg(feature = "codec-declare")]
pub fn declare_subscriber(
    form: DeclareQosExt,
    subscriber_id: u64,
    keyexpr_mapping_id: crate::wire_id::ExprId,
    keyexpr_suffix: Option<&str>,
) -> Result<Declare<'_>, CodecError> {
    Ok(envelope(
        form,
        None,
        DeclareVariant::CodecZenohDeclSubscriber(subscriber_body(
            subscriber_id,
            keyexpr_mapping_id,
            keyexpr_suffix,
        )?),
    ))
}

/// The body of [`declare_subscriber`].
#[cfg(feature = "codec-declare")]
fn subscriber_body(
    subscriber_id: u64,
    keyexpr_mapping_id: crate::wire_id::ExprId,
    keyexpr_suffix: Option<&str>,
) -> Result<DeclSubscriber<'_>, CodecError> {
    Ok(DeclSubscriber {
        header: wire_const::D_MID_SUBSCRIBER | n_flag(keyexpr_suffix),
        id: subscriber_id,
        keyexpr: local(keyexpr_mapping_id, keyexpr_suffix)?,
        extensions: Maybe::none(),
    })
}

/// `Declare(DeclQueryable)` on `(keyexpr_mapping_id, keyexpr_suffix)`, carrying
/// `info` as the `ext_info` extension when it is not the default (the
/// omit-on-default rule of `crate::queryable_info::set_queryable_info`).
/// `crate::declare_build::build_declare_queryable` followed by
/// `crate::declare_build::set_declare_queryable_info`, written in place.
#[cfg(feature = "codec-declare")]
pub fn declare_queryable(
    form: DeclareQosExt,
    queryable_id: u64,
    keyexpr_mapping_id: crate::wire_id::ExprId,
    keyexpr_suffix: Option<&str>,
    info: crate::queryable_info::QueryableInfo,
) -> Result<Declare<'_>, CodecError> {
    Ok(envelope(
        form,
        None,
        DeclareVariant::CodecZenohDeclQueryable(queryable_body(
            queryable_id,
            keyexpr_mapping_id,
            keyexpr_suffix,
            info,
        )?),
    ))
}

/// The body of [`declare_queryable`].
#[cfg(feature = "codec-declare")]
fn queryable_body(
    queryable_id: u64,
    keyexpr_mapping_id: crate::wire_id::ExprId,
    keyexpr_suffix: Option<&str>,
    info: crate::queryable_info::QueryableInfo,
) -> Result<DeclQueryable<'_>, CodecError> {
    let mut header = wire_const::D_MID_QUERYABLE | n_flag(keyexpr_suffix);
    let packed = crate::queryable_info::pack(info);
    let extensions = (packed != 0).then(|| {
        header = with_z(header);
        chain_of(ExtEntry {
            header: crate::queryable_info::QUERYABLE_INFO_EXT_HEADER,
            body: ExtEntryVariant::CodecZenohExtZint(ExtZint { value: packed }),
        })
    });
    Ok(DeclQueryable {
        header,
        id: queryable_id,
        keyexpr: local(keyexpr_mapping_id, keyexpr_suffix)?,
        extensions: extensions.into(),
    })
}

/// `Declare(DeclToken)` on `(keyexpr_mapping_id, keyexpr_suffix)`.
/// `crate::declare_build::build_declare_token`, written in place.
#[cfg(feature = "codec-declare")]
pub fn declare_token(
    form: DeclareQosExt,
    token_id: u64,
    keyexpr_mapping_id: crate::wire_id::ExprId,
    keyexpr_suffix: Option<&str>,
) -> Result<Declare<'_>, CodecError> {
    Ok(envelope(
        form,
        None,
        DeclareVariant::CodecZenohDeclToken(token_body(
            token_id,
            keyexpr_mapping_id,
            keyexpr_suffix,
        )?),
    ))
}

/// The body of [`declare_token`].
#[cfg(feature = "codec-declare")]
fn token_body(
    token_id: u64,
    keyexpr_mapping_id: crate::wire_id::ExprId,
    keyexpr_suffix: Option<&str>,
) -> Result<DeclToken<'_>, CodecError> {
    Ok(DeclToken {
        header: wire_const::D_MID_TOKEN | n_flag(keyexpr_suffix),
        id: token_id,
        keyexpr: local(keyexpr_mapping_id, keyexpr_suffix)?,
        extensions: Maybe::none(),
    })
}

/// `Declare(DeclSubscriber)` naming an id of the PEER's table (the `Nonlocal`
/// arm). `crate::declare_build::build_declare_subscriber_nonlocal`, written in
/// place; panics on a zero mapping id as the builder does.
#[cfg(feature = "codec-declare")]
pub fn declare_subscriber_nonlocal(
    form: DeclareQosExt,
    subscriber_id: u64,
    keyexpr_mapping_id: crate::wire_id::ExprId,
    keyexpr_suffix: Option<&str>,
) -> Result<Declare<'_>, CodecError> {
    assert!(
        keyexpr_mapping_id != 0,
        "declare_subscriber_nonlocal requires a non-zero mapping id",
    );
    Ok(envelope(
        form,
        None,
        DeclareVariant::CodecZenohDeclSubscriber(DeclSubscriber {
            header: wire_const::D_MID_SUBSCRIBER | n_flag(keyexpr_suffix),
            id: subscriber_id,
            keyexpr: nonlocal(keyexpr_mapping_id, keyexpr_suffix)?,
            extensions: Maybe::none(),
        }),
    ))
}

/// `Declare(DeclQueryable)` naming an id of the peer's table.
/// `crate::declare_build::build_declare_queryable_nonlocal`, written in place;
/// panics on a zero mapping id as the builder does.
#[cfg(feature = "codec-declare")]
pub fn declare_queryable_nonlocal(
    form: DeclareQosExt,
    queryable_id: u64,
    keyexpr_mapping_id: crate::wire_id::ExprId,
    keyexpr_suffix: Option<&str>,
) -> Result<Declare<'_>, CodecError> {
    assert!(
        keyexpr_mapping_id != 0,
        "declare_queryable_nonlocal requires a non-zero mapping id",
    );
    Ok(envelope(
        form,
        None,
        DeclareVariant::CodecZenohDeclQueryable(DeclQueryable {
            header: wire_const::D_MID_QUERYABLE | n_flag(keyexpr_suffix),
            id: queryable_id,
            keyexpr: nonlocal(keyexpr_mapping_id, keyexpr_suffix)?,
            extensions: Maybe::none(),
        }),
    ))
}

/// `Declare(DeclToken)` naming an id of the peer's table.
/// `crate::declare_build::build_declare_token_nonlocal`, written in place;
/// panics on a zero mapping id as the builder does.
#[cfg(feature = "codec-declare")]
pub fn declare_token_nonlocal(
    form: DeclareQosExt,
    token_id: u64,
    keyexpr_mapping_id: crate::wire_id::ExprId,
    keyexpr_suffix: Option<&str>,
) -> Result<Declare<'_>, CodecError> {
    assert!(
        keyexpr_mapping_id != 0,
        "declare_token_nonlocal requires a non-zero mapping id",
    );
    Ok(envelope(
        form,
        None,
        DeclareVariant::CodecZenohDeclToken(DeclToken {
            header: wire_const::D_MID_TOKEN | n_flag(keyexpr_suffix),
            id: token_id,
            keyexpr: nonlocal(keyexpr_mapping_id, keyexpr_suffix)?,
            extensions: Maybe::none(),
        }),
    ))
}

/// `Declare(UndeclKexpr)`: drop `mapping_id` from the peer's table.
/// `crate::declare_build::build_undeclare_kexpr`, written in place.
#[cfg(feature = "codec-declare")]
pub fn undeclare_kexpr<'a>(form: DeclareQosExt, mapping_id: crate::wire_id::ExprId) -> Declare<'a> {
    envelope(
        form,
        None,
        DeclareVariant::CodecZenohUndeclKexpr(UndeclKexpr {
            header: wire_const::D_MID_UNDECL_KEXPR,
            id: u64::from(mapping_id),
            extensions: Maybe::none(),
        }),
    )
}

/// `Declare(UndeclSubscriber)` of `subscriber_id`.
/// `crate::declare_build::build_undeclare_subscriber`, written in place.
#[cfg(feature = "codec-declare")]
pub fn undeclare_subscriber<'a>(form: DeclareQosExt, subscriber_id: u64) -> Declare<'a> {
    envelope(
        form,
        None,
        DeclareVariant::CodecZenohUndeclSubscriber(UndeclSubscriber {
            header: wire_const::D_MID_UNDECL_SUBSCRIBER,
            id: subscriber_id,
            extensions: Maybe::none(),
        }),
    )
}

/// `Declare(UndeclQueryable)` of `queryable_id`.
/// `crate::declare_build::build_undeclare_queryable`, written in place.
#[cfg(feature = "codec-declare")]
pub fn undeclare_queryable<'a>(form: DeclareQosExt, queryable_id: u64) -> Declare<'a> {
    envelope(
        form,
        None,
        DeclareVariant::CodecZenohUndeclQueryable(UndeclQueryable {
            header: wire_const::D_MID_UNDECL_QUERYABLE,
            id: queryable_id,
            extensions: Maybe::none(),
        }),
    )
}

/// `Declare(UndeclToken)` of `token_id`.
/// `crate::declare_build::build_undeclare_token`, written in place.
#[cfg(feature = "codec-declare")]
pub fn undeclare_token<'a>(form: DeclareQosExt, token_id: u64) -> Declare<'a> {
    envelope(
        form,
        None,
        DeclareVariant::CodecZenohUndeclToken(UndeclToken {
            header: wire_const::D_MID_UNDECL_TOKEN,
            id: token_id,
            extensions: Maybe::none(),
        }),
    )
}

/// `Declare(UndeclSubscriber)` of `subscriber_id` that also NAMES the key it was
/// held on, as `ext_keyexpr` (`key`). With `id == 0` and
/// [`NamedKeyexpr::literal`] it is the sourced retraction of
/// `crate::declare_build::build_undeclare_subscriber_with_keyexpr`; with a real
/// id and [`NamedKeyexpr::new`] it is
/// `crate::declare_build::build_undeclare_subscriber_on_wire`.
#[cfg(feature = "codec-declare")]
pub fn undeclare_subscriber_naming(
    form: DeclareQosExt,
    subscriber_id: u64,
    key: &NamedKeyexpr,
) -> Declare<'_> {
    envelope(
        form,
        None,
        DeclareVariant::CodecZenohUndeclSubscriber(UndeclSubscriber {
            header: with_z(wire_const::D_MID_UNDECL_SUBSCRIBER),
            id: subscriber_id,
            extensions: Maybe::some(chain_of(key.entry())),
        }),
    )
}

/// `Declare(UndeclQueryable)` that also names its key; see
/// [`undeclare_subscriber_naming`].
#[cfg(feature = "codec-declare")]
pub fn undeclare_queryable_naming(
    form: DeclareQosExt,
    queryable_id: u64,
    key: &NamedKeyexpr,
) -> Declare<'_> {
    envelope(
        form,
        None,
        DeclareVariant::CodecZenohUndeclQueryable(UndeclQueryable {
            header: with_z(wire_const::D_MID_UNDECL_QUERYABLE),
            id: queryable_id,
            extensions: Maybe::some(chain_of(key.entry())),
        }),
    )
}

/// `Declare(UndeclToken)` that also names its key; see
/// [`undeclare_subscriber_naming`].
#[cfg(feature = "codec-declare")]
pub fn undeclare_token_naming(
    form: DeclareQosExt,
    token_id: u64,
    key: &NamedKeyexpr,
) -> Declare<'_> {
    envelope(
        form,
        None,
        DeclareVariant::CodecZenohUndeclToken(UndeclToken {
            header: with_z(wire_const::D_MID_UNDECL_TOKEN),
            id: token_id,
            extensions: Maybe::some(chain_of(key.entry())),
        }),
    )
}

/// `Declare(DeclFinal)`, the terminator of a declaration burst.
/// `crate::declare_build::build_declare_final`, written in place.
#[cfg(feature = "declare-final")]
pub fn declare_final<'a>(form: DeclareQosExt) -> Declare<'a> {
    envelope(
        form,
        None,
        DeclareVariant::CodecZenohDeclFinal(final_body()),
    )
}

/// The body of [`declare_final`].
#[cfg(feature = "declare-final")]
fn final_body<'a>() -> DeclFinal<'a> {
    DeclFinal {
        header: wire_const::D_MID_FINAL,
        extensions: Maybe::none(),
    }
}

/// Stamp `declare` as the answer to the interest `interest_id`: the `I` flag and
/// the id. `crate::declare_build`'s private stamp, over the borrowed form.
#[cfg(feature = "codec-declare")]
pub fn answering(mut declare: Declare<'_>, interest_id: u64) -> Declare<'_> {
    declare.header |= wire_const::FLAG_N_DECLARE_I;
    declare.interest_id.set(interest_id);
    declare
}

/// The reply to a liveliness-token interest for one held token: a `DeclToken` of
/// id `0` on the literal `keyexpr`, answering `interest_id`.
/// `crate::declare_build::build_declare_token_reply`, written in place.
#[cfg(feature = "codec-declare")]
pub fn declare_token_reply(
    form: DeclareQosExt,
    interest_id: u64,
    keyexpr: &str,
) -> Result<Declare<'_>, CodecError> {
    Ok(answering(
        declare_token(form, 0, 0, Some(keyexpr))?,
        interest_id,
    ))
}

/// [`declare_token_reply`] with a non-zero token id, the id a later FUTURE push of
/// the same keyexpr reuses. `crate::declare_build::build_declare_token_reply_with_id`.
#[cfg(feature = "codec-declare")]
pub fn declare_token_reply_with_id(
    form: DeclareQosExt,
    interest_id: u64,
    token_id: u64,
    keyexpr: &str,
) -> Result<Declare<'_>, CodecError> {
    Ok(answering(
        declare_token(form, token_id, 0, Some(keyexpr))?,
        interest_id,
    ))
}

/// The reply to a subscriber interest: a `DeclSubscriber` of id `0` on the literal
/// `keyexpr`. `crate::declare_build::build_declare_subscriber_reply`.
#[cfg(feature = "codec-declare")]
pub fn declare_subscriber_reply(
    form: DeclareQosExt,
    interest_id: u64,
    keyexpr: &str,
) -> Result<Declare<'_>, CodecError> {
    Ok(answering(
        declare_subscriber(form, 0, 0, Some(keyexpr))?,
        interest_id,
    ))
}

/// [`declare_subscriber_reply`] with a non-zero id.
/// `crate::declare_build::build_declare_subscriber_reply_with_id`.
#[cfg(feature = "codec-declare")]
pub fn declare_subscriber_reply_with_id(
    form: DeclareQosExt,
    interest_id: u64,
    subscriber_id: u64,
    keyexpr: &str,
) -> Result<Declare<'_>, CodecError> {
    Ok(answering(
        declare_subscriber(form, subscriber_id, 0, Some(keyexpr))?,
        interest_id,
    ))
}

/// The reply to a queryable interest: a `DeclQueryable` of id `0` on the literal
/// `keyexpr`, carrying the queryable's `info`.
/// `crate::declare_build::build_declare_queryable_reply`.
#[cfg(feature = "codec-declare")]
pub fn declare_queryable_reply(
    form: DeclareQosExt,
    interest_id: u64,
    keyexpr: &str,
    info: crate::queryable_info::QueryableInfo,
) -> Result<Declare<'_>, CodecError> {
    Ok(answering(
        declare_queryable(form, 0, 0, Some(keyexpr), info)?,
        interest_id,
    ))
}

/// [`declare_queryable_reply`] with a non-zero id.
/// `crate::declare_build::build_declare_queryable_reply_with_id`.
#[cfg(feature = "codec-declare")]
pub fn declare_queryable_reply_with_id(
    form: DeclareQosExt,
    interest_id: u64,
    queryable_id: u64,
    keyexpr: &str,
    info: crate::queryable_info::QueryableInfo,
) -> Result<Declare<'_>, CodecError> {
    Ok(answering(
        declare_queryable(form, queryable_id, 0, Some(keyexpr), info)?,
        interest_id,
    ))
}

/// The terminator of an interest response: a `DeclFinal` answering `interest_id`.
/// `crate::declare_build::build_declare_final_reply`, written in place.
#[cfg(feature = "declare-final")]
pub fn declare_final_reply<'a>(form: DeclareQosExt, interest_id: u64) -> Declare<'a> {
    answering(declare_final(form), interest_id)
}

// ── Interest ─────────────────────────────────────────────────────────────────

/// [`qos_entry`] as the codec's parts: the one entry of the chain an Interest and a
/// `ResponseFinal` carry, laid out by the one entry writer every message laid out from its parts
/// shares.
const fn qos_entry_parts(qos: QosLevel) -> ExtEntryParts<'static> {
    ExtEntryParts {
        header: QOS_EXT_HEADER,
        body: ExtEntryPartsBody::CodecZenohExtZint(ExtZintParts {
            value: qos.raw as u64,
        }),
    }
}

/// The declare `ext_qos` chain ([`QOS_DECLARE`]) every propagated Interest carries
/// ([`interest_propagated`]): a constant, so an Interest's parts borrow it whoever holds them.
static DECLARE_QOS_CHAIN: [ExtEntryParts<'static>; 1] = [qos_entry_parts(QOS_DECLARE)];

/// The `Local`-arm wireexpr as the codec's parts ([`local_parts`]): the key an Interest that
/// names one is asked on.
fn local_wireexpr<'a>(
    mapping_id: crate::wire_id::ExprId,
    suffix: Option<&'a FrameText<'a>>,
) -> Result<WireexprParts<'a>, CodecError> {
    Ok(WireexprParts {
        body: WireexprPartsBody::WireexprLocal(local_parts(mapping_id, suffix)?),
    })
}

/// An `Interest` asking for `kinds` on `(keyexpr_mapping_id, keyexpr_suffix)`,
/// CURRENT and/or FUTURE, optionally aggregated.
/// `crate::interest_build::build_interest_kinds_with_aggregate`, written in
/// place; with the three flags it is every `build_interest_*` that asks a keyexpr
/// (`subscribers`, `queryables`, the liveliness `get` and `subscriber`, `kinds`).
/// The suffix is the caller's to hold: the parts lend it where it lies.
pub fn interest<'a>(
    interest_id: u64,
    kinds: InterestKinds,
    current: bool,
    future: bool,
    aggregate: bool,
    keyexpr_mapping_id: crate::wire_id::ExprId,
    keyexpr_suffix: Option<&'a FrameText<'a>>,
) -> Result<InterestParts<'a>, CodecError> {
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
    keyexpr_suffix: Option<&'a FrameText<'a>>,
) -> Result<InterestParts<'a>, CodecError> {
    Ok(InterestParts {
        header: interest_header(current, future),
        interest_id,
        header_c_or_f: interest_body_arm(
            current,
            future,
            InterestBodyParts {
                header: interest_body_header(kinds, Some(keyexpr_suffix.is_some()), aggregate),
                keyexpr: Maybe::some(local_wireexpr(keyexpr_mapping_id, keyexpr_suffix)?),
            },
        ),
        extensions: Maybe::none(),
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
) -> InterestParts<'a> {
    assert!(
        current || future,
        "an Interest with neither CURRENT nor FUTURE is a Final, which asks for nothing",
    );
    InterestParts {
        header: interest_header(current, future),
        interest_id,
        header_c_or_f: interest_body_arm(
            current,
            future,
            InterestBodyParts {
                header: interest_body_header(InterestKinds::KEYEXPRS | kinds, None, aggregate),
                keyexpr: Maybe::none(),
            },
        ),
        extensions: Maybe::none(),
    }
}

/// An `Interest` carrying the declare `ext_qos` ([`QOS_DECLARE`]), the shape the
/// liveliness SUBSCRIBER and every propagated interest send: `interest` with the
/// extension attached and the header's `Z` set.
/// `crate::interest_build::build_interest_liveliness_subscriber` and
/// `crate::interest_build::build_interest_propagated`, written in place.
pub fn interest_propagated(mut interest: InterestParts<'_>) -> InterestParts<'_> {
    interest.header = with_z(interest.header);
    interest.extensions = Maybe::some(Bounded::from(&DECLARE_QOS_CHAIN));
    interest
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
    keyexpr: Option<(crate::wire_id::ExprId, Option<&'a FrameText<'a>>)>,
) -> Result<InterestParts<'a>, CodecError> {
    let body = InterestBodyParts {
        header: interest_body_header(kinds, keyexpr.map(|(_, suffix)| suffix.is_some()), false),
        keyexpr: keyexpr
            .map(|(mapping_id, suffix)| local_wireexpr(mapping_id, suffix))
            .transpose()?
            .into(),
    };
    let Some(arm) = interest_body_arm(current, future, body) else {
        return Err(CodecError::PresentIfMismatch);
    };
    Ok(InterestParts {
        header: interest_header(current, future),
        interest_id,
        header_c_or_f: Some(arm),
        extensions: Maybe::none(),
    })
}

/// The `Interest` that cancels `interest_id` (no body).
/// `crate::interest_build::build_interest_final`, written in place.
pub fn interest_final<'a>(interest_id: u64) -> InterestParts<'a> {
    InterestParts {
        header: interest_header(false, false),
        interest_id,
        header_c_or_f: None,
        extensions: Maybe::none(),
    }
}

/// [`interest_final`] carrying the declare `ext_qos`: the cancel a propagating
/// broker sends. `crate::interest_build::build_interest_final_propagated`.
pub fn interest_final_propagated<'a>(interest_id: u64) -> InterestParts<'a> {
    interest_propagated(interest_final(interest_id))
}

/// An `Interest` written from its parts ([`interest_exact`], [`interest_final`] and their kin),
/// as the argument of its one writer: the body a link and a group write every Interest they ask
/// with, not generic, so the codec's writer of an `Interest` is compiled once, over the one
/// layout, whoever sends it.
#[derive(Clone, Copy)]
pub struct InterestOf<'a, 'i>(pub &'a InterestParts<'i>);

impl crate::tx_buf::WireWrite for InterestOf<'_, '_> {
    // Out of line: a sender that hands it on through a closure of its own calls this body and
    // does not carry a copy of it.
    #[inline(never)]
    fn write_wire(&self, sink: &mut crate::tx_buf::TxSink<'_>) -> Result<(), CodecError> {
        // A buffer that hands out no window (a count of a transmit buffer, the fragment window)
        // is written in turn.
        crate::lent_layout::store_tx(sink, true, &|out: &mut Layout<'_>| {
            let Ok(()) = self.0.encode(out);
            Ok(())
        })
    }
}

// ── ResponseFinal ────────────────────────────────────────────────────────────

/// The bytes the final of `request_id` with `qos` encodes to ([`ResponseFinalOf`]): what a
/// sender asks a link to lend for it, since a `ResponseFinal` has no size constant (its extension
/// chain may carry a u32-long body). Its own frame, not inlined, so the value it counts is on the
/// stack only while it counts.
///
/// Counted by the final's one layout (`Layout::count`), so the codec's writer of a
/// `ResponseFinal` is one copy, over the layout, for the count and the store.
#[cfg(feature = "codec-response-final")]
#[inline(never)]
pub fn response_final_len(request_id: crate::wire_id::RequestId, qos: QosLevel) -> usize {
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
    pub qos: QosLevel,
}

#[cfg(feature = "codec-response-final")]
impl ResponseFinalOf {
    /// The `ResponseFinal` closing the reply stream of its query, laid out over `w` from the
    /// codec's parts, carrying its QoS as `ext_qos` unless it is the default (the omit-on-default
    /// rule of `crate::declare_ext_qos::set_response_final_qos`); the chain's one entry is held in
    /// this frame while it is written. `crate::response_final_build::build_response_final`,
    /// written in place.
    pub fn encode<K: sce_forge_runtime::codec::SceSink>(&self, w: &mut K) -> Result<(), K::Error> {
        let qos = [qos_entry_parts(self.qos)];
        let stated = self.qos != QosLevel::DEFAULT;
        wz_codecs::response_final::ResponseFinalParts {
            header: if stated { with_z(0x1A) } else { 0x1A },
            request_id: self.request_id,
            extensions: if stated {
                Maybe::some(Bounded::from(&qos))
            } else {
                Maybe::none()
            },
        }
        .encode(w)
    }
}

#[cfg(feature = "codec-response-final")]
impl crate::tx_buf::WireWrite for ResponseFinalOf {
    // Out of line: a sender that hands it on through a closure of its own calls this body and
    // does not carry a copy of it.
    #[inline(never)]
    fn write_wire(&self, sink: &mut crate::tx_buf::TxSink<'_>) -> Result<(), CodecError> {
        // A buffer that hands out no window (a count of a transmit buffer, the fragment window)
        // is written in turn.
        crate::lent_layout::store_tx(sink, true, &|out: &mut Layout<'_>| {
            let Ok(()) = self.encode(out);
            Ok(())
        })
    }
}

// ── One writer of every declaration ─────────────────────────────────────────

/// A declaration written from its parts, as the arguments of the writer of this module that
/// makes it: every declaration a session sends its link, and every one a group sends, where an
/// owned `DeclareOwned` would be built only to be encoded and dropped. Its writer (its `WireWrite`) is one body, not
/// generic, so the encoder of each kind is compiled once into it whoever sends the declaration.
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
#[derive(Clone, Copy)]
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
    /// The answer to an interest in liveliness tokens for one held token, written as the token
    /// responder's borrowed reply (`declare::local_token::build_token_reply`): its envelope
    /// carries no `ext_qos`.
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
        all(feature = "session-multicast", feature = "alloc")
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
    /// The bytes the declaration encodes to: what a send asks its link to lend for it, since a
    /// `Declare` has no size constant. A declaration that cannot be composed counts as zero: its
    /// writer then refuses it with the same error.
    ///
    /// Counted by its one layout (`Layout::count`), so each kind's encoder is the one the store
    /// runs, and no second measure of the kind is compiled.
    #[inline(never)]
    pub fn encoded_len(&self, form: DeclareQosExt) -> usize {
        self.encoded_len_in(form, None)
    }

    /// [`Self::encoded_len`] of the declaration written in the envelope of `interest`.
    #[inline(never)]
    fn encoded_len_in(&self, form: DeclareQosExt, interest: Option<u64>) -> usize {
        let mut out = Layout::count();
        self.lay(form, interest, &mut out)
            .map_or(0, |()| out.counted())
    }

    /// The declaration as a session of `form` writes it to its link
    /// ([`crate::tx_buf::WireWrite`]), in an envelope that names no interest
    /// ([`WrittenDeclaration::in_interest`]).
    pub fn written_as(&self, form: DeclareQosExt) -> WrittenDeclaration<'_, '_> {
        WrittenDeclaration {
            form,
            interest: None,
            declaration: self,
        }
    }

    /// The declaration laid out over `out`, the one layout of its count and its store: its
    /// envelope and its body as the codec's parts, written by the entry of the `Declare` writer
    /// for its kind, which derives each header's flags from what the parts hold.
    /// `LengthOutOfRange`, with nothing laid out, for a keyexpr past the protocol's `u16` length.
    ///
    /// Out of line: the count and the store each call it.
    #[inline(never)]
    /// `interest` is the interest the envelope of a declaration that answers none of its own
    /// names (`Self::Subscriber`, `Self::Queryable`, `Self::Token`, `Self::Keyexpr`); an
    /// answer's envelope names its own, and a retraction's none.
    fn lay(
        &self,
        form: DeclareQosExt,
        interest: Option<u64>,
        out: &mut Layout<'_>,
    ) -> Result<(), CodecError> {
        use wz_codecs::declare::{DeclareEnvelopeParts, DeclareWire};

        let form = crate::declare_ext_qos::written_form(form);
        // A build of answers and retractions alone writes no envelope of its own interest.
        let _ = interest;
        let envelope = |interest_id: Option<u64>| DeclareEnvelopeParts {
            header: envelope_header(form, interest_id),
            interest_id: interest_id.into(),
            extensions: match form {
                DeclareQosExt::Stamped => Maybe::some(Bounded::from(&DECLARE_QOS_CHAIN)),
                DeclareQosExt::Implied => Maybe::none(),
            },
        };
        match *self {
            #[cfg(any(
                feature = "liveliness-token",
                feature = "declare-subscriber",
                feature = "declare-relay"
            ))]
            Self::FinalReply { interest_id } => {
                let body = wz_codecs::decl_final::DeclFinalParts {
                    header: wire_const::D_MID_FINAL,
                    extensions: Maybe::none(),
                };
                let Ok(()) = DeclareWire::encode_codec_zenoh_decl_final(
                    &envelope(Some(interest_id)),
                    &body,
                    out,
                );
            }
            #[cfg(feature = "declare-subscriber")]
            Self::SubscriberReply {
                interest_id,
                subscriber_id,
                keyexpr,
            } => {
                let suffix = FrameText::new(keyexpr);
                let key = local_parts(0, Some(&suffix))?;
                let keyexpr = WireexprParts {
                    body: WireexprPartsBody::WireexprLocal(key),
                };
                let body = wz_codecs::decl_subscriber::DeclSubscriberParts {
                    header: wire_const::D_MID_SUBSCRIBER,
                    id: subscriber_id,
                    keyexpr,
                    extensions: Maybe::none(),
                };
                let Ok(()) = DeclareWire::encode_codec_zenoh_decl_subscriber(
                    &envelope(Some(interest_id)),
                    &body,
                    out,
                );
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
                let info_value = ExtZintParts {
                    value: crate::queryable_info::pack(
                        crate::queryable_info::QueryableInfo::local(complete),
                    ),
                };
                // An info of the default values rides no extension.
                let carried = usize::from(info_value.value != 0);
                let info = [ExtEntryParts {
                    header: crate::queryable_info::QUERYABLE_INFO_EXT_HEADER,
                    body: ExtEntryPartsBody::CodecZenohExtZint(info_value),
                }];
                let suffix = FrameText::new(keyexpr);
                let key = local_parts(0, Some(&suffix))?;
                let keyexpr = WireexprParts {
                    body: WireexprPartsBody::WireexprLocal(key),
                };
                let body = wz_codecs::decl_queryable::DeclQueryableParts {
                    header: wire_const::D_MID_QUERYABLE,
                    id: queryable_id,
                    keyexpr,
                    extensions: Bounded::new(sce_forge_runtime::codec::FrameSlice::new(
                        info.get(..carried).unwrap_or_default(),
                    ))
                    .into(),
                };
                let Ok(()) = DeclareWire::encode_codec_zenoh_decl_queryable(
                    &envelope(Some(interest_id)),
                    &body,
                    out,
                );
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
                let suffix = FrameText::new(keyexpr);
                let key = local_parts(0, Some(&suffix))?;
                let keyexpr = WireexprParts {
                    body: WireexprPartsBody::WireexprLocal(key),
                };
                let body = wz_codecs::decl_kexpr::DeclKexprParts {
                    header: wire_const::D_MID_KEXPR,
                    id: u64::from(mapping_id.get()),
                    keyexpr,
                    extensions: Maybe::none(),
                };
                let Ok(()) = DeclareWire::encode_codec_zenoh_decl_kexpr(
                    &envelope(Some(interest_id)),
                    &body,
                    out,
                );
            }
            #[cfg(feature = "liveliness-token")]
            Self::TokenReply {
                token_id,
                keyexpr,
                interest_id,
            } => {
                // The token responder's reply: its envelope carries no `ext_qos`.
                let envelope = DeclareEnvelopeParts {
                    header: envelope_header(form, Some(interest_id)),
                    interest_id: Some(interest_id).into(),
                    extensions: Maybe::none(),
                };
                let suffix = FrameText::new(keyexpr);
                let key = local_parts(0, Some(&suffix))?;
                let keyexpr = WireexprParts {
                    body: WireexprPartsBody::WireexprLocal(key),
                };
                let body = wz_codecs::decl_token::DeclTokenParts {
                    header: wire_const::D_MID_TOKEN,
                    id: token_id,
                    keyexpr,
                    extensions: Maybe::none(),
                };
                let Ok(()) = DeclareWire::encode_codec_zenoh_decl_token(&envelope, &body, out);
            }
            #[cfg(any(feature = "declare-subscriber", feature = "declare-relay"))]
            Self::Subscriber {
                id,
                mapping_id,
                suffix,
            } => {
                let suffix = suffix.map(FrameText::new);
                let key = local_parts(mapping_id, suffix.as_ref())?;
                let keyexpr = WireexprParts {
                    body: WireexprPartsBody::WireexprLocal(key),
                };
                let body = wz_codecs::decl_subscriber::DeclSubscriberParts {
                    header: wire_const::D_MID_SUBSCRIBER,
                    id,
                    keyexpr,
                    extensions: Maybe::none(),
                };
                let Ok(()) = DeclareWire::encode_codec_zenoh_decl_subscriber(
                    &envelope(interest),
                    &body,
                    out,
                );
            }
            #[cfg(any(feature = "declare-queryable", feature = "declare-relay"))]
            Self::Queryable {
                id,
                mapping_id,
                suffix,
                info,
            } => {
                let info_value = ExtZintParts {
                    value: crate::queryable_info::pack(info),
                };
                // An info of the default values rides no extension.
                let carried = usize::from(info_value.value != 0);
                let info = [ExtEntryParts {
                    header: crate::queryable_info::QUERYABLE_INFO_EXT_HEADER,
                    body: ExtEntryPartsBody::CodecZenohExtZint(info_value),
                }];
                let suffix = suffix.map(FrameText::new);
                let key = local_parts(mapping_id, suffix.as_ref())?;
                let keyexpr = WireexprParts {
                    body: WireexprPartsBody::WireexprLocal(key),
                };
                let body = wz_codecs::decl_queryable::DeclQueryableParts {
                    header: wire_const::D_MID_QUERYABLE,
                    id,
                    keyexpr,
                    extensions: Bounded::new(sce_forge_runtime::codec::FrameSlice::new(
                        info.get(..carried).unwrap_or_default(),
                    ))
                    .into(),
                };
                let Ok(()) =
                    DeclareWire::encode_codec_zenoh_decl_queryable(&envelope(interest), &body, out);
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
                let suffix = suffix.map(FrameText::new);
                let key = local_parts(mapping_id, suffix.as_ref())?;
                let keyexpr = WireexprParts {
                    body: WireexprPartsBody::WireexprLocal(key),
                };
                let body = wz_codecs::decl_token::DeclTokenParts {
                    header: wire_const::D_MID_TOKEN,
                    id,
                    keyexpr,
                    extensions: Maybe::none(),
                };
                let Ok(()) =
                    DeclareWire::encode_codec_zenoh_decl_token(&envelope(interest), &body, out);
            }
            #[cfg(any(
                feature = "declare-keyexpr",
                all(feature = "session-multicast", feature = "alloc")
            ))]
            Self::Keyexpr { mapping_id, suffix } => {
                let suffix = FrameText::new(suffix);
                let key = local_parts(0, Some(&suffix))?;
                let keyexpr = WireexprParts {
                    body: WireexprPartsBody::WireexprLocal(key),
                };
                let body = wz_codecs::decl_kexpr::DeclKexprParts {
                    header: wire_const::D_MID_KEXPR,
                    id: u64::from(mapping_id.get()),
                    keyexpr,
                    extensions: Maybe::none(),
                };
                let Ok(()) =
                    DeclareWire::encode_codec_zenoh_decl_kexpr(&envelope(interest), &body, out);
            }
            #[cfg(any(
                all(feature = "declare-keyexpr", feature = "declare-undeclare"),
                all(feature = "session-multicast", feature = "alloc")
            ))]
            Self::UndeclareKeyexpr { mapping_id } => {
                let body = wz_codecs::undecl_kexpr::UndeclKexprParts {
                    header: wire_const::D_MID_UNDECL_KEXPR,
                    id: u64::from(mapping_id),
                    extensions: Maybe::none(),
                };
                let Ok(()) =
                    DeclareWire::encode_codec_zenoh_undecl_kexpr(&envelope(None), &body, out);
            }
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
                let value = key.map(KeyexprExt::value).transpose()?;
                let named = value.as_ref().map(KeyexprExt::parts_entry);
                let body = wz_codecs::undecl_subscriber::UndeclSubscriberParts {
                    header: wire_const::D_MID_UNDECL_SUBSCRIBER,
                    id,
                    extensions: Bounded::new(sce_forge_runtime::codec::FrameSlice::new(
                        named.as_slice(),
                    ))
                    .into(),
                };
                let Ok(()) =
                    DeclareWire::encode_codec_zenoh_undecl_subscriber(&envelope(None), &body, out);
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
                let value = key.map(KeyexprExt::value).transpose()?;
                let named = value.as_ref().map(KeyexprExt::parts_entry);
                let body = wz_codecs::undecl_queryable::UndeclQueryableParts {
                    header: wire_const::D_MID_UNDECL_QUERYABLE,
                    id,
                    extensions: Bounded::new(sce_forge_runtime::codec::FrameSlice::new(
                        named.as_slice(),
                    ))
                    .into(),
                };
                let Ok(()) =
                    DeclareWire::encode_codec_zenoh_undecl_queryable(&envelope(None), &body, out);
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
                let value = key.map(KeyexprExt::value).transpose()?;
                let named = value.as_ref().map(KeyexprExt::parts_entry);
                let body = wz_codecs::undecl_token::UndeclTokenParts {
                    header: wire_const::D_MID_UNDECL_TOKEN,
                    id,
                    extensions: Bounded::new(sce_forge_runtime::codec::FrameSlice::new(
                        named.as_slice(),
                    ))
                    .into(),
                };
                let Ok(()) =
                    DeclareWire::encode_codec_zenoh_undecl_token(&envelope(None), &body, out);
            }
        }
        Ok(())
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
impl WrittenDeclaration<'_, '_> {
    /// The QoS the declaration is framed and sent at, as its owned `Declare` is read
    /// (`declare_ext_qos::read_declare_qos`): the declare QoS, which a `stamped` envelope
    /// carries and an `implied` one means. A token reply's envelope carries no `ext_qos` in
    /// either form, so it is read as any unstamped Declare of the form is.
    pub fn qos(&self) -> QosLevel {
        #[cfg(feature = "liveliness-token")]
        if let LentDeclaration::TokenReply { .. } = self.declaration {
            return crate::declare_ext_qos::unstamped_declare_qos(self.form);
        }
        QOS_DECLARE
    }

    /// The bytes the declaration encodes to in its form and envelope
    /// ([`LentDeclaration::encoded_len`]).
    pub fn encoded_len(&self) -> usize {
        self.declaration.encoded_len_in(self.form, self.interest)
    }

    /// The declaration written in the envelope of the interest `interest` names, as the
    /// session's envelope rule settles it for the declaration's cause
    /// (`crate::extbound::declaration_interest`). It names the envelope of a declaration that
    /// answers no interest of its own; an answer's and a retraction's are written as they are.
    pub fn in_interest(self, interest: Option<u64>) -> Self {
        Self { interest, ..self }
    }

    /// The bytes the one writer writes for the declaration, the `Declare` record whole: what a
    /// sender that keeps or inspects a declaration holds, and a fixture puts on a wire.
    #[cfg(feature = "alloc")]
    pub fn to_vec(&self) -> Result<alloc::vec::Vec<u8>, CodecError> {
        let mut bytes = alloc::vec![0; self.encoded_len()];
        let mut out = Layout::window(&mut bytes);
        self.declaration.lay(self.form, self.interest, &mut out)?;
        match out.left() {
            Some(0) => Ok(bytes),
            _ => Err(CodecError::BufferOverflow),
        }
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
impl crate::tx_buf::WireWrite for WrittenDeclaration<'_, '_> {
    // Out of line: a sender that hands it on through a closure of its own calls this body and
    // does not carry a copy of it.
    #[inline(never)]
    fn write_wire(&self, sink: &mut crate::tx_buf::TxSink<'_>) -> Result<(), CodecError> {
        // A buffer that hands out no window (a count of a transmit buffer, the fragment window)
        // is written in turn.
        crate::lent_layout::store_tx(sink, true, &|out: &mut Layout<'_>| {
            self.declaration.lay(self.form, self.interest, out)
        })
    }
}

/// Every writer against the builder it mirrors: the same bytes for every input the
/// builder takes, decoded back to the record the builder made, and the refusals.
/// Each comparison is also pinned to a non-empty, non-trivial subject (the matrix
/// is asserted to have run), so a writer that always returned the same message
/// would be caught by the first row that differs and not pass an empty loop.
#[cfg(all(
    test,
    feature = "alloc",
    feature = "codec-declare",
    feature = "declare-final",
    feature = "codec-response-final"
))]
mod tests {
    use super::*;
    use crate::declare_build as owned;
    use crate::interest_build as ibuild;
    use crate::queryable_info::QueryableInfo;
    use crate::transport_profile::owned::{DeclareOwned, InterestOwned};
    use alloc::vec::Vec;

    /// The bytes of an owned `Declare`, through the borrowed view that owns encode.
    fn owned_declare(declare: &DeclareOwned) -> Vec<u8> {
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

    impl LaidOut for InterestParts<'_> {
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

    const IDS: [u64; 4] = [0, 1, 127, 1 << 40];

    fn infos() -> [QueryableInfo; 3] {
        [
            QueryableInfo::DEFAULT,
            QueryableInfo::local(true),
            QueryableInfo {
                complete: false,
                distance: 9,
            },
        ]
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
        let bytes = written_by(&declaration.written_as(DeclareQosExt::Stamped)).expect("written");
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
        let refusal = written_by(&declaration.written_as(DeclareQosExt::Stamped)).err();
        if refusal.is_some() {
            assert_eq!(
                declaration.encoded_len(DeclareQosExt::Stamped),
                0,
                "a refused declaration counts nothing"
            );
        }
        refusal
    }

    /// A declaration's envelope is the lent `Declare`'s: the declare QoS entry and the interest it
    /// answers. Turned red by an entry other than the declare QoS, or by an interest id or `I`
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
    fn a_declarations_envelope_is_the_lent_declares() {
        for interest_id in [0, 1, 1 << 40] {
            let (written, _) = one_kind(&LentDeclaration::FinalReply { interest_id });
            assert_eq!(
                written,
                declare_final_reply(DeclareQosExt::Stamped, interest_id).encode_to_vec(),
                "{interest_id}"
            );
        }
    }

    /// A declaration of one kind is the lent `Declare` of that kind, byte for byte, and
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
    fn a_declaration_of_one_kind_is_written_as_the_declare_of_it() {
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
                        declare_subscriber(DeclareQosExt::Stamped, id, mapping_id, suffix)
                            .unwrap()
                            .encode_to_vec(),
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
                        declare_token(DeclareQosExt::Stamped, id, mapping_id, suffix)
                            .unwrap()
                            .encode_to_vec(),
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
                            declare_queryable(DeclareQosExt::Stamped, id, mapping_id, suffix, info)
                                .unwrap()
                                .encode_to_vec(),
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
                        declare_subscriber_reply_with_id(DeclareQosExt::Stamped, 9, id, keyexpr)
                            .unwrap()
                            .encode_to_vec(),
                        SUBSCRIBER
                    ),
                    "subscriber reply {id} {keyexpr:?}"
                );
                compared += 1;
            }
            assert_eq!(
                one_kind(&LentDeclaration::FinalReply { interest_id: id }),
                (
                    declare_final_reply(DeclareQosExt::Stamped, id).encode_to_vec(),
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
    fn a_token_reply_of_one_kind_is_the_borrowed_reply_of_the_responder() {
        use crate::declare::local_token::build_token_reply;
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
                            build_token_reply(token_id, keyexpr, interest_id)
                                .unwrap()
                                .encode_to_vec(),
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
        assert_eq!(refused(&reply), build_token_reply(1, &past, 2).err());
        assert_eq!(refused(&reply), Some(CodecError::LengthOutOfRange));
    }

    /// A suffix past the protocol's `u16` length is refused by the one writer of each kind as by
    /// the `Declare` of it, and counted as nothing.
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
    fn a_declaration_of_one_kind_refuses_what_the_declare_refuses() {
        let past = "k".repeat(usize::from(u16::MAX) + 1);
        let suffix = Some(past.as_str());
        assert_eq!(
            refused(&LentDeclaration::Subscriber {
                id: 1,
                mapping_id: 0,
                suffix
            }),
            declare_subscriber(DeclareQosExt::Stamped, 1, 0, suffix).err()
        );
        assert_eq!(
            refused(&LentDeclaration::Queryable {
                id: 1,
                mapping_id: 0,
                suffix,
                info: QueryableInfo::DEFAULT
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

    /// The kinds a lend-only session writes from its parts beside the four above, each as a
    /// declaration of that one kind: the key expression and its retraction, the retraction of a
    /// subscriber, a queryable and a token by its id alone and naming its key, and a queryable's
    /// answer to an interest. Each is the bytes of the owned builder a heap session sends, and
    /// presents that builder's arm.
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
    fn the_lend_only_kinds_are_written_as_their_owned_builders_write_them() {
        use wz_codecs::declare::DeclareWire;
        let owned_of =
            |declare: &DeclareOwned| (owned_declare(declare), DeclareWire::tag_of(declare));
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
                    owned_of(
                        &owned::build_declare_kexpr(DeclareQosExt::Stamped, mapping, suffix)
                            .unwrap()
                    ),
                    "keyexpr {mapping} {suffix:?}"
                );
                compared += 1;
            }
            assert_eq!(
                one_kind(&LentDeclaration::UndeclareKeyexpr {
                    mapping_id: mapping
                }),
                owned_of(&owned::build_undeclare_kexpr(
                    DeclareQosExt::Stamped,
                    mapping
                )),
                "keyexpr retraction {mapping}"
            );
            compared += 1;
        }
        for id in IDS {
            assert_eq!(
                one_kind(&LentDeclaration::UndeclareSubscriber { id, key: None }),
                owned_of(&owned::build_undeclare_subscriber(
                    DeclareQosExt::Stamped,
                    id
                )),
                "subscriber retraction {id}"
            );
            assert_eq!(
                one_kind(&LentDeclaration::UndeclareQueryable { id, key: None }),
                owned_of(&owned::build_undeclare_queryable(
                    DeclareQosExt::Stamped,
                    id
                )),
                "queryable retraction {id}"
            );
            assert_eq!(
                one_kind(&LentDeclaration::UndeclareToken { id, key: None }),
                owned_of(&owned::build_undeclare_token(DeclareQosExt::Stamped, id)),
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
                    owned_of(
                        &owned::build_undeclare_subscriber_on_wire(
                            DeclareQosExt::Stamped,
                            id,
                            mapping,
                            suffix
                        )
                        .unwrap()
                    ),
                    "subscriber retraction {id} naming {mapping} {suffix:?}"
                );
                assert_eq!(
                    one_kind(&LentDeclaration::UndeclareQueryable {
                        id,
                        key: Some(key.ext())
                    }),
                    owned_of(
                        &owned::build_undeclare_queryable_on_wire(
                            DeclareQosExt::Stamped,
                            id,
                            mapping,
                            suffix
                        )
                        .unwrap()
                    ),
                    "queryable retraction {id} naming {mapping} {suffix:?}"
                );
                assert_eq!(
                    one_kind(&LentDeclaration::UndeclareToken {
                        id,
                        key: Some(key.ext())
                    }),
                    owned_of(
                        &owned::build_undeclare_token_on_wire(
                            DeclareQosExt::Stamped,
                            id,
                            mapping,
                            suffix
                        )
                        .unwrap()
                    ),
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
                        owned_of(
                            &owned::build_declare_queryable_reply_with_id(
                                DeclareQosExt::Stamped,
                                9,
                                id,
                                keyexpr,
                                QueryableInfo::local(complete)
                            )
                            .unwrap()
                        ),
                        "queryable reply {id} {keyexpr:?} {complete}"
                    );
                    compared += 1;
                }
            }
        }
        assert_eq!(compared, 4 + 5 + IDS.len() * (3 + 3 * 5 + 2 * 2));
    }

    /// The entry of a named key lends the whole body the key was written into, and says
    /// its length, and its parts lend the same body: for an id of each VLE width and for a key
    /// with no suffix. Turned red by a head laid out with another id, another inner header, or a
    /// length that leaves out a byte of the id's VLE or takes one past it.
    #[test]
    fn a_named_keyexprs_entry_is_its_body() {
        for (id, suffix) in [(7, "x/y/**"), (300, "x/y/**"), (u16::MAX, "a"), (9, "")] {
            let body = crate::declare_ext_keyexpr::ext_wireexpr_body(id, suffix);
            let key = NamedKeyexpr::new(id, suffix, build_keys()).unwrap();
            match key.entry().body {
                ExtEntryVariant::CodecZenohExtZbuf(zbuf) => {
                    assert_eq!(zbuf.value_len, body.len() as u64, "{id} {suffix:?}");
                    assert_eq!(*zbuf.value, body.as_slice(), "{id} {suffix:?}");
                }
                _ => panic!("an ext_keyexpr entry is a ZBuf"),
            }
            assert_eq!(
                *key.ext().value().expect("a body within its bound"),
                body.as_slice(),
                "{id} {suffix:?}"
            );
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

    /// The declaration of a keyexpr that answers an interest is the owned reply's bytes and
    /// presents its arm, and a suffix past the protocol's `u16` length is refused as the
    /// keyexpr's own declaration refuses it. Turned red by a writer that answers with another
    /// header, interest id, mapping id or key than `build_declare_kexpr_reply`.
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
    fn a_keyexpr_answering_an_interest_is_written_as_its_builder_writes_it() {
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
                let owned = owned::build_declare_kexpr_reply(
                    DeclareQosExt::Stamped,
                    interest_id,
                    mapping,
                    keyexpr,
                )
                .unwrap();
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
    fn a_declaration_is_written_as_its_builder_writes_it() {
        let mut compared = 0usize;
        for id in IDS {
            for (mapping, suffix) in keys() {
                assert_eq!(
                    declare_subscriber(DeclareQosExt::Stamped, id, mapping, suffix)
                        .unwrap()
                        .encode_to_vec(),
                    owned_declare(
                        &owned::build_declare_subscriber(
                            DeclareQosExt::Stamped,
                            id,
                            mapping,
                            suffix
                        )
                        .unwrap()
                    ),
                    "subscriber {id} {mapping} {suffix:?}"
                );
                assert_eq!(
                    declare_token(DeclareQosExt::Stamped, id, mapping, suffix)
                        .unwrap()
                        .encode_to_vec(),
                    owned_declare(
                        &owned::build_declare_token(DeclareQosExt::Stamped, id, mapping, suffix)
                            .unwrap()
                    ),
                    "token {id} {mapping} {suffix:?}"
                );
                for info in infos() {
                    let mut built =
                        owned::build_declare_queryable(DeclareQosExt::Stamped, id, mapping, suffix)
                            .unwrap();
                    owned::set_declare_queryable_info(&mut built, info).expect("within the bound");
                    assert_eq!(
                        declare_queryable(DeclareQosExt::Stamped, id, mapping, suffix, info)
                            .unwrap()
                            .encode_to_vec(),
                        owned_declare(&built),
                        "queryable {id} {mapping} {suffix:?} {info:?}"
                    );
                    compared += 1;
                }
                if mapping != 0 {
                    assert_eq!(
                        declare_subscriber_nonlocal(DeclareQosExt::Stamped, id, mapping, suffix)
                            .unwrap()
                            .encode_to_vec(),
                        owned_declare(
                            &owned::build_declare_subscriber_nonlocal(
                                DeclareQosExt::Stamped,
                                id,
                                mapping,
                                suffix
                            )
                            .unwrap()
                        ),
                        "nonlocal subscriber {id} {mapping} {suffix:?}"
                    );
                    assert_eq!(
                        declare_queryable_nonlocal(DeclareQosExt::Stamped, id, mapping, suffix)
                            .unwrap()
                            .encode_to_vec(),
                        owned_declare(
                            &owned::build_declare_queryable_nonlocal(
                                DeclareQosExt::Stamped,
                                id,
                                mapping,
                                suffix
                            )
                            .unwrap()
                        ),
                        "nonlocal queryable {id} {mapping} {suffix:?}"
                    );
                    assert_eq!(
                        declare_token_nonlocal(DeclareQosExt::Stamped, id, mapping, suffix)
                            .unwrap()
                            .encode_to_vec(),
                        owned_declare(
                            &owned::build_declare_token_nonlocal(
                                DeclareQosExt::Stamped,
                                id,
                                mapping,
                                suffix
                            )
                            .unwrap()
                        ),
                        "nonlocal token {id} {mapping} {suffix:?}"
                    );
                }
                compared += 2;
            }
            assert_eq!(
                undeclare_subscriber(DeclareQosExt::Stamped, id).encode_to_vec(),
                owned_declare(&owned::build_undeclare_subscriber(
                    DeclareQosExt::Stamped,
                    id
                ))
            );
            assert_eq!(
                undeclare_queryable(DeclareQosExt::Stamped, id).encode_to_vec(),
                owned_declare(&owned::build_undeclare_queryable(
                    DeclareQosExt::Stamped,
                    id
                ))
            );
            assert_eq!(
                undeclare_token(DeclareQosExt::Stamped, id).encode_to_vec(),
                owned_declare(&owned::build_undeclare_token(DeclareQosExt::Stamped, id))
            );
            compared += 3;
            if id != 0 {
                // A keyexpr's id is an `ExprId`; the entity id past its width
                // stands for the widest one.
                let kexpr =
                    crate::wire_id::ExprId::try_from(id).unwrap_or(crate::wire_id::ExprId::MAX);
                for suffix in ["a/b", "", "x/y/z/w"] {
                    assert_eq!(
                        declare_kexpr(
                            DeclareQosExt::Stamped,
                            core::num::NonZero::new(kexpr).unwrap(),
                            suffix
                        )
                        .unwrap()
                        .encode_to_vec(),
                        owned_declare(
                            &owned::build_declare_kexpr(DeclareQosExt::Stamped, kexpr, suffix)
                                .unwrap()
                        ),
                        "kexpr {kexpr} {suffix:?}"
                    );
                    compared += 1;
                }
                assert_eq!(
                    undeclare_kexpr(DeclareQosExt::Stamped, kexpr).encode_to_vec(),
                    owned_declare(&owned::build_undeclare_kexpr(DeclareQosExt::Stamped, kexpr))
                );
                compared += 1;
            }
        }
        assert_eq!(
            declare_final(DeclareQosExt::Stamped).encode_to_vec(),
            owned_declare(&owned::build_declare_final(DeclareQosExt::Stamped))
        );
        assert!(compared > 100, "the matrix ran: {compared} comparisons");
    }

    #[test]
    fn an_answer_to_an_interest_is_written_as_its_builder_writes_it() {
        for interest_id in [0u64, 1, 4242] {
            assert_eq!(
                declare_token_reply(DeclareQosExt::Stamped, interest_id, "live/a")
                    .unwrap()
                    .encode_to_vec(),
                owned_declare(
                    &owned::build_declare_token_reply(
                        DeclareQosExt::Stamped,
                        interest_id,
                        "live/a"
                    )
                    .unwrap()
                )
            );
            assert_eq!(
                declare_token_reply_with_id(DeclareQosExt::Stamped, interest_id, 9, "live/a")
                    .unwrap()
                    .encode_to_vec(),
                owned_declare(
                    &owned::build_declare_token_reply_with_id(
                        DeclareQosExt::Stamped,
                        interest_id,
                        9,
                        "live/a"
                    )
                    .unwrap()
                )
            );
            assert_eq!(
                declare_subscriber_reply(DeclareQosExt::Stamped, interest_id, "s/a")
                    .unwrap()
                    .encode_to_vec(),
                owned_declare(
                    &owned::build_declare_subscriber_reply(
                        DeclareQosExt::Stamped,
                        interest_id,
                        "s/a"
                    )
                    .unwrap()
                )
            );
            assert_eq!(
                declare_subscriber_reply_with_id(DeclareQosExt::Stamped, interest_id, 3, "s/a")
                    .unwrap()
                    .encode_to_vec(),
                owned_declare(
                    &owned::build_declare_subscriber_reply_with_id(
                        DeclareQosExt::Stamped,
                        interest_id,
                        3,
                        "s/a"
                    )
                    .unwrap()
                )
            );
            for info in infos() {
                assert_eq!(
                    declare_queryable_reply(DeclareQosExt::Stamped, interest_id, "q/a", info)
                        .unwrap()
                        .encode_to_vec(),
                    owned_declare(
                        &owned::build_declare_queryable_reply(
                            DeclareQosExt::Stamped,
                            interest_id,
                            "q/a",
                            info
                        )
                        .unwrap()
                    ),
                    "{info:?}"
                );
                assert_eq!(
                    declare_queryable_reply_with_id(
                        DeclareQosExt::Stamped,
                        interest_id,
                        6,
                        "q/a",
                        info
                    )
                    .unwrap()
                    .encode_to_vec(),
                    owned_declare(
                        &owned::build_declare_queryable_reply_with_id(
                            DeclareQosExt::Stamped,
                            interest_id,
                            6,
                            "q/a",
                            info
                        )
                        .unwrap()
                    ),
                    "{info:?}"
                );
            }
            assert_eq!(
                declare_final_reply(DeclareQosExt::Stamped, interest_id).encode_to_vec(),
                owned_declare(&owned::build_declare_final_reply(
                    DeclareQosExt::Stamped,
                    interest_id
                ))
            );
        }
        // The I flag and the id are what the stamp adds, and they are on the wire.
        let bytes = declare_final_reply(DeclareQosExt::Stamped, 77).encode_to_vec();
        assert_eq!(
            bytes[0] & wire_const::FLAG_N_DECLARE_I,
            wire_const::FLAG_N_DECLARE_I
        );
        assert_ne!(bytes, declare_final(DeclareQosExt::Stamped).encode_to_vec());
    }

    #[test]
    fn a_retraction_that_names_its_key_is_written_as_its_builder_writes_it() {
        for keyexpr in ["demo/data", "a", "x/y/z/**"] {
            let key = NamedKeyexpr::literal(keyexpr, build_keys()).unwrap();
            assert_eq!(
                undeclare_subscriber_naming(DeclareQosExt::Stamped, 0, &key).encode_to_vec(),
                owned_declare(
                    &owned::build_undeclare_subscriber_with_keyexpr(
                        DeclareQosExt::Stamped,
                        keyexpr
                    )
                    .unwrap()
                ),
                "{keyexpr}"
            );
            assert_eq!(
                undeclare_queryable_naming(DeclareQosExt::Stamped, 0, &key).encode_to_vec(),
                owned_declare(
                    &owned::build_undeclare_queryable_with_keyexpr(DeclareQosExt::Stamped, keyexpr)
                        .unwrap()
                ),
                "{keyexpr}"
            );
            assert_eq!(
                undeclare_token_naming(DeclareQosExt::Stamped, 0, &key).encode_to_vec(),
                owned_declare(
                    &owned::build_undeclare_token_with_keyexpr(DeclareQosExt::Stamped, keyexpr)
                        .unwrap()
                ),
                "{keyexpr}"
            );
        }
        for (id, mapping, suffix) in [
            (1u64, 7u16, "tail"),
            (9, 7, ""),
            (1 << 33, 300, "k/l"),
            (5, crate::wire_id::ExprId::MAX, "z"),
        ] {
            let key = NamedKeyexpr::new(mapping, suffix, build_keys()).unwrap();
            assert_eq!(
                undeclare_subscriber_naming(DeclareQosExt::Stamped, id, &key).encode_to_vec(),
                owned_declare(
                    &owned::build_undeclare_subscriber_on_wire(
                        DeclareQosExt::Stamped,
                        id,
                        mapping,
                        suffix
                    )
                    .unwrap()
                ),
                "{id} {mapping} {suffix:?}"
            );
            assert_eq!(
                undeclare_queryable_naming(DeclareQosExt::Stamped, id, &key).encode_to_vec(),
                owned_declare(
                    &owned::build_undeclare_queryable_on_wire(
                        DeclareQosExt::Stamped,
                        id,
                        mapping,
                        suffix
                    )
                    .unwrap()
                ),
                "{id} {mapping} {suffix:?}"
            );
            assert_eq!(
                undeclare_token_naming(DeclareQosExt::Stamped, id, &key).encode_to_vec(),
                owned_declare(
                    &owned::build_undeclare_token_on_wire(
                        DeclareQosExt::Stamped,
                        id,
                        mapping,
                        suffix
                    )
                    .unwrap()
                ),
                "{id} {mapping} {suffix:?}"
            );
        }
    }

    #[test]
    fn a_key_past_what_a_named_keyexpr_holds_is_refused_and_one_at_the_bound_is_not() {
        let at_bound = "k".repeat(crate::caps::MAX_KEYEXPR_BYTES);
        let past_bound = "k".repeat(crate::caps::MAX_KEYEXPR_BYTES + 1);
        // Even the widest id (three VLE bytes) leaves room for a suffix at the bound.
        let widest = crate::wire_id::ExprId::MAX;
        let key = NamedKeyexpr::new(widest, &at_bound, build_keys()).expect("at the bound");
        assert_eq!(
            undeclare_token_naming(DeclareQosExt::Stamped, 1, &key).encode_to_vec(),
            owned_declare(
                &owned::build_undeclare_token_on_wire(DeclareQosExt::Stamped, 1, widest, &at_bound)
                    .unwrap()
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
        let key = FrameText::new("demo/key");
        let refused = interest(
            1,
            crate::interest_build::InterestKinds::SUBSCRIBERS,
            false,
            false,
            false,
            0,
            Some(&key),
        );
        assert_eq!(refused.err(), Some(CodecError::PresentIfMismatch));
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
                    let suffix = keyexpr.and_then(|(_, suffix)| suffix).map(FrameText::new);
                    let lent = interest_exact(
                        7,
                        kinds,
                        current,
                        future,
                        keyexpr.map(|(mapping_id, _)| (mapping_id, suffix.as_ref())),
                    );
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
                                let text = suffix.map(FrameText::new);
                                let lent = interest(
                                    interest_id,
                                    kind,
                                    current,
                                    future,
                                    aggregate,
                                    mapping,
                                    text.as_ref(),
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
                                    Some(&FrameText::new("p/**"))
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
                            Some(&FrameText::new("live/**"))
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
                    Some(&FrameText::new("live/**"))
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
    fn written_by(writer: &dyn crate::tx_buf::WireWrite) -> Result<Vec<u8>, CodecError> {
        let mut bytes = Vec::new();
        writer.write_body(&mut crate::tx_buf::TxSink::new(&mut bytes))?;
        Ok(bytes)
    }

    /// The two forms of a Declare's envelope: `ext_qos` `0x21 0x08` under `stamped`, nothing
    /// under `implied`, as zenoh-pico writes one, where the build's domain holds it; a build
    /// whose domain holds only `stamped` writes that whatever form it is asked.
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

    /// A session of the `implied` form writes a Declare as zenoh-pico does, with no `ext_qos` and
    /// no `Z` bit: the final of an interest is `3e 00 1a`; the `stamped` form keeps `ext_qos`
    /// `0x21 0x08`. Turned red by an envelope that stamps under `implied`
    /// (`declare_ext_qos::declare_envelope_header`).
    #[test]
    fn an_implied_final_is_written_as_zenoh_picos() {
        for (form, expected) in final_reply_forms() {
            assert_eq!(
                declare_final_reply(form, 0).encode_to_vec(),
                expected,
                "{form:?}"
            );
        }
    }

    /// The lent declaration a session or a group writes is the owned one's bytes in
    /// either form, and is framed at the declare QoS, a token reply too under `implied`. Compiled
    /// where the lent declaration is (`LentDeclaration`). Turned red by an envelope that stamps
    /// under `implied` (`lent_control::envelope_chain`), or a token reply framed at the default
    /// QoS under `implied` (`WrittenDeclaration::qos`).
    #[cfg(any(feature = "liveliness-token", feature = "declare-subscriber"))]
    #[test]
    fn an_implied_lent_declare_is_written_as_zenoh_picos_and_framed_at_the_declare_qos() {
        let last = LentDeclaration::FinalReply { interest_id: 0 };
        for (form, expected) in final_reply_forms() {
            let written = last.written_as(form);
            let bytes = written_by(&written).expect("written");
            assert_eq!(bytes, expected, "{form:?}");
            assert_eq!(written.encoded_len(), expected.len(), "{form:?}");
            assert_eq!(written.qos(), QOS_DECLARE, "{form:?}");
        }
        #[cfg(feature = "liveliness-token")]
        {
            use crate::policy_binding::PolicyValue;
            let reply = LentDeclaration::TokenReply {
                token_id: 3,
                keyexpr: "demo/t",
                interest_id: 42,
            };
            let at = |form| reply.written_as(form).qos();
            assert_eq!(at(DeclareQosExt::Stamped), QosLevel::DEFAULT);
            if <DeclareQosExt as PolicyValue>::DOMAIN.contains(DeclareQosExt::Implied) {
                assert_eq!(at(DeclareQosExt::Implied), QOS_DECLARE);
            }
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
                let bytes = written_by(&writer).expect("written");
                assert_eq!(bytes, writer.encode_to_vec(), "{request_id} {qos:?}");
                assert_eq!(
                    response_final_len(request_id, qos),
                    bytes.len(),
                    "the count"
                );
                // Counted by the writer where its sink is a transmit buffer a count stands in for.
                #[cfg(feature = "transport-tx-lend")]
                assert_eq!(crate::tx_buf::encoded_len(&writer), bytes.len());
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
            interest_exact(
                9,
                InterestKinds::TOKENS,
                true,
                true,
                Some((5, Some(&FrameText::new("a/b")))),
            )
            .expect("a short key"),
        ] {
            let bytes = written_by(&InterestOf(&interest)).expect("written");
            assert_eq!(bytes, interest.encode_to_vec());
            #[cfg(feature = "transport-tx-lend")]
            assert_eq!(
                crate::tx_buf::encoded_len(&InterestOf(&interest)),
                bytes.len()
            );
            compared += 1;
        }
        assert_eq!(compared, 3);
    }

    /// The one writer of the declarations a link and a group send writes each kind as the
    /// declaration of that kind alone, counts it as long as it is, and reads the declare QoS off
    /// every kind but the token reply, whose envelope carries none; a key past the protocol's
    /// bound is refused and counted as nothing. Turned red by an arm that writes another kind's
    /// declaration or other arguments, or a QoS its envelope does not carry.
    #[cfg(all(
        feature = "alloc",
        feature = "declare-subscriber",
        any(feature = "session-multicast", feature = "tx-lend-only")
    ))]
    #[test]
    fn the_one_writer_of_a_declaration_writes_its_kind_alone() {
        use crate::tx_buf::WireWrite;
        let cases = [
            (
                LentDeclaration::FinalReply { interest_id: 42 },
                declare_final_reply(DeclareQosExt::Stamped, 42).encode_to_vec(),
            ),
            (
                LentDeclaration::SubscriberReply {
                    interest_id: 1 << 40,
                    subscriber_id: 9,
                    keyexpr: "demo/s",
                },
                declare_subscriber_reply_with_id(DeclareQosExt::Stamped, 1 << 40, 9, "demo/s")
                    .unwrap()
                    .encode_to_vec(),
            ),
            (
                LentDeclaration::Subscriber {
                    id: 300,
                    mapping_id: 5,
                    suffix: Some("demo/s"),
                },
                declare_subscriber(DeclareQosExt::Stamped, 300, 5, Some("demo/s"))
                    .unwrap()
                    .encode_to_vec(),
            ),
        ];
        for (declaration, expected) in &cases {
            let bytes =
                written_by(&declaration.written_as(DeclareQosExt::Stamped)).expect("written");
            assert_eq!(&bytes, expected);
            assert_eq!(declaration.encoded_len(DeclareQosExt::Stamped), bytes.len());
            assert_eq!(
                declaration.written_as(DeclareQosExt::Stamped).qos(),
                QOS_DECLARE
            );
        }
        #[cfg(feature = "liveliness-token")]
        {
            let reply = LentDeclaration::TokenReply {
                token_id: 3,
                keyexpr: "demo/t",
                interest_id: 42,
            };
            assert_eq!(
                written_by(&reply.written_as(DeclareQosExt::Stamped)).expect("written"),
                crate::declare::local_token::build_token_reply(3, "demo/t", 42)
                    .unwrap()
                    .encode_to_vec()
            );
            assert_eq!(
                reply.written_as(DeclareQosExt::Stamped).qos(),
                QosLevel::DEFAULT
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
        assert!(refused
            .written_as(DeclareQosExt::Stamped)
            .write_wire(&mut crate::tx_buf::TxSink::new(&mut sink))
            .is_err());
    }

    /// An Interest asked on a key expression declaration alone, aggregated over subscribers, is
    /// zenoh-pico's own four bytes: the id with no suffix and no `N` flag, as zenoh-pico writes it
    /// (`vendor/zenoh-pico/src/protocol/codec/interest.c` @
    /// `bool has_kesuffix = _z_wireexpr_has_suffix(&interest->_keyexpr);`); the exact Interest is
    /// the owned builder's bytes. A key whose rest past its declaration is empty reaches the writer
    /// with no suffix (`session_tables::InterestName`, whose suffix is a `wire_key::KeyText`).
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
    /// the borrowed form stamped by `answering` and the owned form stamped by
    /// `declare_build::in_envelope_of` do, its count counting it; an answer's envelope keeps its
    /// own whatever it is asked. Turned red by a declaration arm of the one writer whose envelope
    /// is `envelope(None)` again, or a count that leaves the id out.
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
        let bytes = written_by(&marked).expect("written");
        assert_eq!(
            bytes,
            answering(
                declare_subscriber(DeclareQosExt::Stamped, 300, 5, Some("demo/s")).unwrap(),
                0
            )
            .encode_to_vec()
        );
        assert_eq!(marked.encoded_len(), bytes.len(), "the count");
        #[cfg(all(
            feature = "storage-profile",
            feature = "session-unicast",
            feature = "routing-namespace"
        ))]
        assert_eq!(
            owned_declare(&owned::in_envelope_of(
                owned::build_declare_subscriber(DeclareQosExt::Stamped, 300, 5, Some("demo/s"))
                    .unwrap(),
                Some(0)
            )),
            bytes,
            "the owned form"
        );
        assert_ne!(
            written_by(&declaration.written_as(DeclareQosExt::Stamped)).expect("written"),
            bytes,
            "CONTROL: a declaration in no interest's envelope carries none"
        );
        let reply = LentDeclaration::FinalReply { interest_id: 42 };
        assert_eq!(
            written_by(
                &reply
                    .written_as(DeclareQosExt::Stamped)
                    .in_interest(Some(0))
            )
            .expect("written"),
            written_by(&reply.written_as(DeclareQosExt::Stamped)).expect("written"),
            "an answer keeps its own interest"
        );
    }

    /// What is written decodes to the message it describes, field by field, and
    /// not merely to the same bytes as the builder: the id, the keyexpr the peer
    /// resolves, the completeness it reads off the info extension, and the QoS of
    /// the envelope.
    #[test]
    fn what_is_written_decodes_to_the_message_it_describes() {
        use wz_codecs::declare::DeclareOwnedVariant;
        use wz_codecs::lent::{Declare as DeclareView, Interest as InterestView};
        let declare = declare_queryable(
            DeclareQosExt::Stamped,
            4,
            9,
            Some("q/k"),
            QueryableInfo::local(true),
        )
        .unwrap();
        let bytes = declare.encode_to_vec();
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

        let key = FrameText::new("i/**");
        let interest = interest_propagated(
            interest(
                8,
                InterestKinds::SUBSCRIBERS,
                true,
                true,
                false,
                2,
                Some(&key),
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

    /// A suffix past the protocol's `u16` length is refused by every composer that
    /// names a key, and one at the bound is written.
    #[test]
    fn a_suffix_past_its_protocol_bound_is_refused_and_one_at_the_bound_is_not() {
        let at_bound = "k".repeat(usize::from(u16::MAX));
        let past_bound = "k".repeat(usize::from(u16::MAX) + 1);
        assert!(declare_subscriber(DeclareQosExt::Stamped, 1, 0, Some(&at_bound)).is_ok());
        let refused = Some(CodecError::LengthOutOfRange);
        assert_eq!(
            declare_subscriber(DeclareQosExt::Stamped, 1, 0, Some(&past_bound)).err(),
            refused
        );
        assert_eq!(
            declare_queryable(
                DeclareQosExt::Stamped,
                1,
                0,
                Some(&past_bound),
                QueryableInfo::DEFAULT
            )
            .err(),
            refused
        );
        assert_eq!(
            declare_token(DeclareQosExt::Stamped, 1, 0, Some(&past_bound)).err(),
            refused
        );
        assert_eq!(
            declare_kexpr(
                DeclareQosExt::Stamped,
                core::num::NonZero::<crate::wire_id::ExprId>::MIN,
                &past_bound
            )
            .err(),
            refused
        );
        assert_eq!(
            declare_token_nonlocal(DeclareQosExt::Stamped, 1, 3, Some(&past_bound)).err(),
            refused
        );
        assert_eq!(
            declare_token_reply(DeclareQosExt::Stamped, 1, &past_bound).err(),
            refused
        );
        assert_eq!(
            interest(
                1,
                InterestKinds::TOKENS,
                true,
                false,
                false,
                0,
                Some(&FrameText::new(&past_bound))
            )
            .err(),
            refused
        );
        // No suffix at all is not a refusal.
        assert!(declare_subscriber(DeclareQosExt::Stamped, 1, 5, None).is_ok());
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
            let owned = match interest {
                Some(interest_id) => {
                    owned::build_declare_subscriber_reply_with_id(form, interest_id, 3, "demo/a")
                }
                None => owned::build_declare_subscriber(form, 3, 0, Some("demo/a")),
            }
            .expect("the owned subscriber");
            assert_eq!(bytes, owned_declare(&owned), "{form:?} {interest:?}");
            let read = written.read_back().expect("the bytes read back");
            assert_eq!(
                read.interest_id,
                Maybe::from(interest),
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
    /// the owned record the node's builders make, byte for byte, in both forms, answering an
    /// interest or none: a key longer than any session's bound included, which a retraction
    /// names on the heap. Turned red by a queryable that drops its distance, a reply whose
    /// envelope loses its interest or its `ext_qos`, or a retraction whose key is cut short.
    #[cfg(all(feature = "declare-relay", feature = "codec-frame"))]
    #[test]
    fn a_relayed_declaration_reads_back_as_the_record_its_builder_makes() {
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
                        let owned_subscriber = match interest {
                            Some(i) => {
                                owned::build_declare_subscriber_reply_with_id(form, i, id, keyexpr)
                            }
                            None => owned::build_declare_subscriber(form, id, 0, Some(keyexpr)),
                        }
                        .expect("the owned subscriber");
                        assert_eq!(
                            read(&subscriber, form, interest),
                            owned_declare(&owned_subscriber),
                            "subscriber {form:?} {id} {interest:?}"
                        );
                        for info in infos() {
                            let queryable = LentDeclaration::Queryable {
                                id,
                                mapping_id: 0,
                                suffix: Some(keyexpr),
                                info,
                            };
                            let owned_queryable = match interest {
                                Some(i) => owned::build_declare_queryable_reply_with_id(
                                    form, i, id, keyexpr, info,
                                ),
                                None => owned::build_declare_queryable(form, id, 0, Some(keyexpr))
                                    .and_then(|mut declare| {
                                        owned::set_declare_queryable_info(&mut declare, info)
                                            .map(|_| declare)
                                    }),
                            }
                            .expect("the owned queryable");
                            assert_eq!(
                                read(&queryable, form, interest),
                                owned_declare(&owned_queryable),
                                "queryable {form:?} {id} {interest:?} {info:?}"
                            );
                        }
                        let token = LentDeclaration::Token {
                            id,
                            mapping_id: 0,
                            suffix: Some(keyexpr),
                        };
                        let owned_token = match interest {
                            Some(i) => {
                                owned::build_declare_token_reply_with_id(form, i, id, keyexpr)
                            }
                            None => owned::build_declare_token(form, id, 0, Some(keyexpr)),
                        }
                        .expect("the owned token");
                        assert_eq!(
                            read(&token, form, interest),
                            owned_declare(&owned_token),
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
                        owned_declare(&owned::build_undeclare_subscriber(form, id)),
                        "subscriber retraction {form:?} {id}"
                    );
                    assert_eq!(
                        read(
                            &LentDeclaration::UndeclareQueryable { id, key: None },
                            form,
                            None
                        ),
                        owned_declare(&owned::build_undeclare_queryable(form, id)),
                        "queryable retraction {form:?} {id}"
                    );
                    assert_eq!(
                        read(
                            &LentDeclaration::UndeclareToken { id, key: None },
                            form,
                            None
                        ),
                        owned_declare(&owned::build_undeclare_token(form, id)),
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
                    owned_declare(
                        &owned::build_undeclare_subscriber_with_keyexpr(form, keyexpr)
                            .expect("the owned retraction")
                    ),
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
                    owned_declare(
                        &owned::build_undeclare_queryable_with_keyexpr(form, keyexpr)
                            .expect("the owned retraction")
                    ),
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
                    owned_declare(
                        &owned::build_undeclare_token_with_keyexpr(form, keyexpr)
                            .expect("the owned retraction")
                    ),
                    "sourced token retraction {form:?}"
                );
                compared += 3;
            }
            for interest_id in [0, 4, 1 << 40] {
                assert_eq!(
                    read(&LentDeclaration::FinalReply { interest_id }, form, None),
                    owned_declare(&owned::build_declare_final_reply(form, interest_id)),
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
}
