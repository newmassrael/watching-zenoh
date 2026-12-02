// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! Control messages written from the caller's own text, with nothing built on a
//! heap: a `Declare`, an `Interest` or a `ResponseFinal` as the codec's BORROWED
//! view over the keyexpr the caller holds, ready to be encoded straight into the
//! slot its link lends (fixed-memory step S9d).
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

use sce_forge_runtime::codec::{Bounded, CodecError};
#[cfg(feature = "codec-declare")]
use sce_forge_runtime::codec::{SceSink, SliceSink};
use sce_forge_runtime::heapless::Vec as HeaplessVec;
use wz_codecs::ext_zint::ExtZint;
use wz_codecs::lent::{
    ExtEntry, ExtEntryVariant, Interest, InterestBody, Wireexpr, WireexprLocal, WireexprVariant,
};

#[cfg(feature = "codec-declare")]
use wz_codecs::declare::{DeclareEnvelopeSource, DeclareSource, DeclareVariantSource};
#[cfg(feature = "codec-declare")]
use wz_codecs::lent::{
    DeclFinal, DeclKexpr, DeclQueryable, DeclSubscriber, DeclToken, Declare, DeclareVariant,
    ExtZbuf, UndeclKexpr, UndeclQueryable, UndeclSubscriber, UndeclToken, WireexprNonlocal,
};
#[cfg(feature = "codec-declare")]
use wz_codecs::wire_const;

use crate::declare_ext_qos::{QOS_DECLARE, QOS_EXT_HEADER};
use crate::interest_build::{
    interest_body_arm, interest_body_header, interest_header, InterestKinds,
};
use crate::sample::QosLevel;

use crate::lent_layout::Layout;

/// The chain a control message carries when it carries one extension: the one
/// entry, in the codec's own fixed-capacity list of eight. The build checks that
/// the list and the chain's bounds hold one entry.
fn chain_of<'a, const MAX: usize, const MIN: usize>(
    entry: ExtEntry<'a>,
) -> Bounded<HeaplessVec<ExtEntry<'a>, 8>, MAX, MIN> {
    Bounded::one(entry)
}

/// An `ext_qos` entry carrying `qos`: `zextz64!(0x1, false)`, terminal (no
/// chain-continuation bit, since it is the only entry). The borrowed twin of
/// [`crate::declare_ext_qos::qos_ext`].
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
/// The head is written through the codec's own sink (`SliceSink`), so the VLE is
/// the one every generated codec writes and not a second implementation of it.
/// The body is held in [`PlacedBytes`](crate::bounded::PlacedBytes), its length
/// first and its room read as a value, and named in place ([`Self::name`]) rather
/// than made and returned: no frame or copy of the body's room is on the way, so
/// its code is one body for every `MAX_KEYEXPR_BYTES` (R4800).
#[cfg(feature = "codec-declare")]
#[derive(Clone)]
pub struct NamedKeyexpr {
    body: crate::bounded::PlacedBytes<NAMED_KEYEXPR_BYTES>,
}

/// The longest `ext_keyexpr` body a [`NamedKeyexpr`] holds: the inner header, a
/// VLE id (at most nine bytes) and a suffix of at most
/// [`crate::caps::MAX_KEYEXPR_BYTES`], the longest keyexpr a session keeps text
/// for.
#[cfg(feature = "codec-declare")]
pub const NAMED_KEYEXPR_BYTES: usize = NAMED_KEYEXPR_HEAD + crate::caps::MAX_KEYEXPR_BYTES;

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
        let mut sink = SliceSink::new(&mut head);
        let has_suffix = if suffix.is_empty() {
            0
        } else {
            crate::declare_ext_keyexpr::INNER_HAS_SUFFIX
        };
        sink.write_u8(crate::declare_ext_keyexpr::INNER_IS_LOCAL | has_suffix)?;
        sink.write_vle_u64(u64::from(mapping_id))?;
        let head = sink.into_written();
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
                value: Bounded::new(value).unwrap_or_default(),
            }),
        }
    }
}

/// The `Declare` envelope around `body`: the header every `declare_build` builder
/// emits (`N_MID_DECLARE | Z`, plus `I` when it answers an interest) and the one
/// `ext_qos` entry of [`QOS_DECLARE`].
#[cfg(feature = "codec-declare")]
fn envelope<'a>(interest_id: Option<u64>, body: DeclareVariant<'a>) -> Declare<'a> {
    Declare {
        header: envelope_header(interest_id),
        interest_id,
        extensions: Some(envelope_chain()),
        body,
    }
}

/// The `Declare` envelope's header: `N_MID_DECLARE | Z`, plus `I` when it answers the
/// interest `interest_id`.
#[cfg(feature = "codec-declare")]
fn envelope_header(interest_id: Option<u64>) -> u8 {
    let mut header = crate::declare_ext_qos::DECLARE_ENVELOPE_HEADER;
    if interest_id.is_some() {
        header |= wire_const::FLAG_N_DECLARE_I;
    }
    header
}

/// The `Declare` envelope's extension chain, in the list the lent `Declare` holds it in.
#[cfg(feature = "codec-declare")]
type EnvelopeChain<'a> = Bounded<HeaplessVec<ExtEntry<'a>, 8>, { usize::MAX }, 1>;

/// The one `ext_qos` entry of [`QOS_DECLARE`] every `Declare` envelope carries.
#[cfg(feature = "codec-declare")]
fn envelope_chain<'a>() -> EnvelopeChain<'a> {
    chain_of(qos_entry(QOS_DECLARE))
}

/// The arm of the `Declare` variant, over the lent body of each kind of declaration.
#[cfg(feature = "codec-declare")]
type LentArm<'s, 'a> = DeclareVariantSource<
    's,
    DeclKexpr<'a>,
    UndeclKexpr<'a>,
    DeclSubscriber<'a>,
    UndeclSubscriber<'a>,
    DeclQueryable<'a>,
    UndeclQueryable<'a>,
    DeclToken<'a>,
    UndeclToken<'a>,
    DeclFinal<'a>,
    DeclFinal<'a>,
>;

/// The body of one kind of declaration, and the arm of the `Declare` variant it is.
#[cfg(feature = "codec-declare")]
pub trait DeclarationBody<'a> {
    /// This body as its arm.
    fn arm(&self) -> LentArm<'_, 'a>;
}

#[cfg(feature = "codec-declare")]
impl<'a> DeclarationBody<'a> for DeclSubscriber<'a> {
    fn arm(&self) -> LentArm<'_, 'a> {
        DeclareVariantSource::CodecZenohDeclSubscriber(self)
    }
}

#[cfg(feature = "codec-declare")]
impl<'a> DeclarationBody<'a> for DeclQueryable<'a> {
    fn arm(&self) -> LentArm<'_, 'a> {
        DeclareVariantSource::CodecZenohDeclQueryable(self)
    }
}

#[cfg(feature = "codec-declare")]
impl<'a> DeclarationBody<'a> for DeclToken<'a> {
    fn arm(&self) -> LentArm<'_, 'a> {
        DeclareVariantSource::CodecZenohDeclToken(self)
    }
}

#[cfg(feature = "codec-declare")]
impl<'a> DeclarationBody<'a> for DeclFinal<'a> {
    fn arm(&self) -> LentArm<'_, 'a> {
        DeclareVariantSource::CodecZenohDeclFinal(self)
    }
}

#[cfg(feature = "codec-declare")]
impl<'a> DeclarationBody<'a> for DeclKexpr<'a> {
    fn arm(&self) -> LentArm<'_, 'a> {
        DeclareVariantSource::CodecZenohDeclKexpr(self)
    }
}

#[cfg(feature = "codec-declare")]
impl<'a> DeclarationBody<'a> for UndeclKexpr<'a> {
    fn arm(&self) -> LentArm<'_, 'a> {
        DeclareVariantSource::CodecZenohUndeclKexpr(self)
    }
}

#[cfg(feature = "codec-declare")]
impl<'a> DeclarationBody<'a> for UndeclSubscriber<'a> {
    fn arm(&self) -> LentArm<'_, 'a> {
        DeclareVariantSource::CodecZenohUndeclSubscriber(self)
    }
}

#[cfg(feature = "codec-declare")]
impl<'a> DeclarationBody<'a> for UndeclQueryable<'a> {
    fn arm(&self) -> LentArm<'_, 'a> {
        DeclareVariantSource::CodecZenohUndeclQueryable(self)
    }
}

#[cfg(feature = "codec-declare")]
impl<'a> DeclarationBody<'a> for UndeclToken<'a> {
    fn arm(&self) -> LentArm<'_, 'a> {
        DeclareVariantSource::CodecZenohUndeclToken(self)
    }
}

/// A `Declare` whose body is of the one kind `B`, as the codec's writer reads it
/// (`wz_codecs::declare::DeclareWire`): the envelope `envelope` makes, around a body
/// of that kind.
///
/// The lent [`Declare`] holds its body as the variant of every kind, so whatever one
/// a sender builds, its writer holds the encoder of each kind and a build links all of
/// them. This form names the kind in its type, so the writer of each is the encoder of
/// that kind alone, and a build links the encoders of the kinds it sends. The bytes are
/// the lent `Declare`'s, which the tests hold.
#[cfg(feature = "codec-declare")]
pub struct DeclarationOf<'a, B> {
    header: u8,
    interest_id: Option<u64>,
    /// The envelope's one extension, the `ext_qos` of [`QOS_DECLARE`], held as that entry (a list
    /// of the codec's capacity here was built, and moved with the declaration, in every composer);
    /// `None` for an envelope that carries none, the token reply's.
    qos: Option<ExtEntry<'a>>,
    body: B,
}

#[cfg(feature = "codec-declare")]
impl<'a, B: DeclarationBody<'a>> DeclarationOf<'a, B> {
    /// `body` in the envelope, answering the interest `interest_id` when there is one.
    pub fn new(interest_id: Option<u64>, body: B) -> Self {
        Self {
            header: envelope_header(interest_id),
            interest_id,
            qos: Some(qos_entry(QOS_DECLARE)),
            body,
        }
    }
}

// The signatures are the codec's traits'.
#[cfg(feature = "codec-declare")]
impl<'a, B: DeclarationBody<'a>> DeclareEnvelopeSource for DeclarationOf<'a, B> {
    fn header(&self) -> u8 {
        self.header
    }
    fn interest_id(&self) -> Option<u64> {
        self.interest_id
    }
    fn extensions(
        &self,
    ) -> Option<
        sce_forge_runtime::codec::BoundedIter<
            impl Iterator<Item = impl wz_codecs::ext_entry::ExtEntrySource> + Clone,
            { usize::MAX },
            1,
        >,
    > {
        self.qos.as_ref().and_then(|qos| {
            sce_forge_runtime::codec::BoundedIter::<_, { usize::MAX }, 1>::new(
                core::slice::from_ref(qos).iter(),
            )
        })
    }
}

#[allow(clippy::type_complexity)]
#[cfg(feature = "codec-declare")]
impl<'a, B: DeclarationBody<'a>> DeclareSource for DeclarationOf<'a, B> {
    fn body(
        &self,
    ) -> DeclareVariantSource<
        '_,
        impl wz_codecs::decl_kexpr::DeclKexprSource,
        impl wz_codecs::undecl_kexpr::UndeclKexprSource,
        impl wz_codecs::decl_subscriber::DeclSubscriberSource,
        impl wz_codecs::undecl_subscriber::UndeclSubscriberSource,
        impl wz_codecs::decl_queryable::DeclQueryableSource,
        impl wz_codecs::undecl_queryable::UndeclQueryableSource,
        impl wz_codecs::decl_token::DeclTokenSource,
        impl wz_codecs::undecl_token::UndeclTokenSource,
        impl wz_codecs::decl_final::DeclFinalSource,
        impl wz_codecs::decl_final::DeclFinalSource,
    > {
        self.body.arm()
    }
}

/// The `Local`-arm wireexpr every id-based declaration, and every restricted
/// interest, names its keyexpr with. `LengthOutOfRange` for a suffix past its
/// `u16` length ([`crate::codec_owned::sent_suffix`]), and so for every composer
/// below that names a key.
pub(crate) fn local<'a>(
    mapping_id: crate::wire_id::ExprId,
    suffix: Option<&'a str>,
) -> Result<Wireexpr<'a>, CodecError> {
    Ok(Wireexpr {
        body: WireexprVariant::WireexprLocal(WireexprLocal {
            id: mapping_id,
            suffix_len: suffix.map(|s| s.len() as u64),
            suffix: suffix.map(crate::codec_owned::sent_suffix).transpose()?,
        }),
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
            suffix_len: suffix.map(|s| s.len() as u64),
            suffix: suffix.map(crate::codec_owned::sent_suffix).transpose()?,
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
    mapping_id: core::num::NonZero<crate::wire_id::ExprId>,
    suffix: &str,
) -> Result<Declare<'_>, CodecError> {
    Ok(envelope(
        None,
        DeclareVariant::CodecZenohDeclKexpr(kexpr_body(mapping_id, suffix)?),
    ))
}

/// [`declare_kexpr`] as a declaration of that one kind ([`DeclarationOf`]).
#[cfg(feature = "codec-declare")]
pub fn kexpr_declaration(
    mapping_id: core::num::NonZero<crate::wire_id::ExprId>,
    suffix: &str,
) -> Result<DeclarationOf<'_, DeclKexpr<'_>>, CodecError> {
    Ok(DeclarationOf::new(None, kexpr_body(mapping_id, suffix)?))
}

/// [`kexpr_declaration`] answering the interest `interest_id`: a keyexpr the session holds, sent
/// to a member that asked for the keyexprs held now.
/// `crate::declare_build::build_declare_kexpr_reply`, written in place.
#[cfg(feature = "codec-declare")]
pub fn kexpr_reply_declaration(
    interest_id: u64,
    mapping_id: core::num::NonZero<crate::wire_id::ExprId>,
    suffix: &str,
) -> Result<DeclarationOf<'_, DeclKexpr<'_>>, CodecError> {
    Ok(DeclarationOf::new(
        Some(interest_id),
        kexpr_body(mapping_id, suffix)?,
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
        extensions: None,
    })
}

/// `Declare(DeclSubscriber)` on `(keyexpr_mapping_id, keyexpr_suffix)`.
/// `crate::declare_build::build_declare_subscriber`, written in place.
#[cfg(feature = "codec-declare")]
pub fn declare_subscriber(
    subscriber_id: u64,
    keyexpr_mapping_id: crate::wire_id::ExprId,
    keyexpr_suffix: Option<&str>,
) -> Result<Declare<'_>, CodecError> {
    Ok(envelope(
        None,
        DeclareVariant::CodecZenohDeclSubscriber(subscriber_body(
            subscriber_id,
            keyexpr_mapping_id,
            keyexpr_suffix,
        )?),
    ))
}

/// [`declare_subscriber`] as a declaration of that one kind ([`DeclarationOf`]).
#[cfg(feature = "codec-declare")]
pub fn subscriber_declaration(
    subscriber_id: u64,
    keyexpr_mapping_id: crate::wire_id::ExprId,
    keyexpr_suffix: Option<&str>,
) -> Result<DeclarationOf<'_, DeclSubscriber<'_>>, CodecError> {
    Ok(DeclarationOf::new(
        None,
        subscriber_body(subscriber_id, keyexpr_mapping_id, keyexpr_suffix)?,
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
        extensions: None,
    })
}

/// `Declare(DeclQueryable)` on `(keyexpr_mapping_id, keyexpr_suffix)`, carrying
/// `info` as the `ext_info` extension when it is not the default (the
/// omit-on-default rule of `crate::queryable_info::set_queryable_info`).
/// `crate::declare_build::build_declare_queryable` followed by
/// `crate::declare_build::set_declare_queryable_info`, written in place.
#[cfg(feature = "codec-declare")]
pub fn declare_queryable(
    queryable_id: u64,
    keyexpr_mapping_id: crate::wire_id::ExprId,
    keyexpr_suffix: Option<&str>,
    info: crate::queryable_info::QueryableInfo,
) -> Result<Declare<'_>, CodecError> {
    Ok(envelope(
        None,
        DeclareVariant::CodecZenohDeclQueryable(queryable_body(
            queryable_id,
            keyexpr_mapping_id,
            keyexpr_suffix,
            info,
        )?),
    ))
}

/// [`declare_queryable`] as a declaration of that one kind ([`DeclarationOf`]).
#[cfg(feature = "codec-declare")]
pub fn queryable_declaration(
    queryable_id: u64,
    keyexpr_mapping_id: crate::wire_id::ExprId,
    keyexpr_suffix: Option<&str>,
    info: crate::queryable_info::QueryableInfo,
) -> Result<DeclarationOf<'_, DeclQueryable<'_>>, CodecError> {
    Ok(DeclarationOf::new(
        None,
        queryable_body(queryable_id, keyexpr_mapping_id, keyexpr_suffix, info)?,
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
        extensions,
    })
}

/// `Declare(DeclToken)` on `(keyexpr_mapping_id, keyexpr_suffix)`.
/// `crate::declare_build::build_declare_token`, written in place.
#[cfg(feature = "codec-declare")]
pub fn declare_token(
    token_id: u64,
    keyexpr_mapping_id: crate::wire_id::ExprId,
    keyexpr_suffix: Option<&str>,
) -> Result<Declare<'_>, CodecError> {
    Ok(envelope(
        None,
        DeclareVariant::CodecZenohDeclToken(token_body(
            token_id,
            keyexpr_mapping_id,
            keyexpr_suffix,
        )?),
    ))
}

/// [`declare_token`] as a declaration of that one kind ([`DeclarationOf`]).
#[cfg(feature = "codec-declare")]
pub fn token_declaration(
    token_id: u64,
    keyexpr_mapping_id: crate::wire_id::ExprId,
    keyexpr_suffix: Option<&str>,
) -> Result<DeclarationOf<'_, DeclToken<'_>>, CodecError> {
    Ok(DeclarationOf::new(
        None,
        token_body(token_id, keyexpr_mapping_id, keyexpr_suffix)?,
    ))
}

/// The answer to a member's interest in liveliness tokens for the held token `token_id` on its
/// literal `keyexpr`, answering `interest_id`, as a declaration of that one kind
/// ([`DeclarationOf`]): the bytes of the borrowed reply `declare::local_token::build_token_reply`
/// builds, whose envelope carries no extension (no `Z` flag, no `ext_qos`), unlike the
/// envelope of [`DeclarationOf::new`]. `LengthOutOfRange` for a keyexpr past the protocol's
/// `u16` length, which is not answered.
#[cfg(feature = "codec-declare")]
pub fn token_reply_declaration(
    token_id: u64,
    keyexpr: &str,
    interest_id: u64,
) -> Result<DeclarationOf<'_, DeclToken<'_>>, CodecError> {
    Ok(DeclarationOf {
        header: wire_const::N_MID_DECLARE | wire_const::FLAG_N_DECLARE_I,
        interest_id: Some(interest_id),
        qos: None,
        body: token_body(token_id, 0, Some(keyexpr))?,
    })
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
        extensions: None,
    })
}

/// `Declare(DeclSubscriber)` naming an id of the PEER's table (the `Nonlocal`
/// arm). `crate::declare_build::build_declare_subscriber_nonlocal`, written in
/// place; panics on a zero mapping id as the builder does.
#[cfg(feature = "codec-declare")]
pub fn declare_subscriber_nonlocal(
    subscriber_id: u64,
    keyexpr_mapping_id: crate::wire_id::ExprId,
    keyexpr_suffix: Option<&str>,
) -> Result<Declare<'_>, CodecError> {
    assert!(
        keyexpr_mapping_id != 0,
        "declare_subscriber_nonlocal requires a non-zero mapping id",
    );
    Ok(envelope(
        None,
        DeclareVariant::CodecZenohDeclSubscriber(DeclSubscriber {
            header: wire_const::D_MID_SUBSCRIBER | n_flag(keyexpr_suffix),
            id: subscriber_id,
            keyexpr: nonlocal(keyexpr_mapping_id, keyexpr_suffix)?,
            extensions: None,
        }),
    ))
}

/// `Declare(DeclQueryable)` naming an id of the peer's table.
/// `crate::declare_build::build_declare_queryable_nonlocal`, written in place;
/// panics on a zero mapping id as the builder does.
#[cfg(feature = "codec-declare")]
pub fn declare_queryable_nonlocal(
    queryable_id: u64,
    keyexpr_mapping_id: crate::wire_id::ExprId,
    keyexpr_suffix: Option<&str>,
) -> Result<Declare<'_>, CodecError> {
    assert!(
        keyexpr_mapping_id != 0,
        "declare_queryable_nonlocal requires a non-zero mapping id",
    );
    Ok(envelope(
        None,
        DeclareVariant::CodecZenohDeclQueryable(DeclQueryable {
            header: wire_const::D_MID_QUERYABLE | n_flag(keyexpr_suffix),
            id: queryable_id,
            keyexpr: nonlocal(keyexpr_mapping_id, keyexpr_suffix)?,
            extensions: None,
        }),
    ))
}

/// `Declare(DeclToken)` naming an id of the peer's table.
/// `crate::declare_build::build_declare_token_nonlocal`, written in place;
/// panics on a zero mapping id as the builder does.
#[cfg(feature = "codec-declare")]
pub fn declare_token_nonlocal(
    token_id: u64,
    keyexpr_mapping_id: crate::wire_id::ExprId,
    keyexpr_suffix: Option<&str>,
) -> Result<Declare<'_>, CodecError> {
    assert!(
        keyexpr_mapping_id != 0,
        "declare_token_nonlocal requires a non-zero mapping id",
    );
    Ok(envelope(
        None,
        DeclareVariant::CodecZenohDeclToken(DeclToken {
            header: wire_const::D_MID_TOKEN | n_flag(keyexpr_suffix),
            id: token_id,
            keyexpr: nonlocal(keyexpr_mapping_id, keyexpr_suffix)?,
            extensions: None,
        }),
    ))
}

/// `Declare(UndeclKexpr)`: drop `mapping_id` from the peer's table.
/// `crate::declare_build::build_undeclare_kexpr`, written in place.
#[cfg(feature = "codec-declare")]
pub fn undeclare_kexpr<'a>(mapping_id: crate::wire_id::ExprId) -> Declare<'a> {
    envelope(
        None,
        DeclareVariant::CodecZenohUndeclKexpr(UndeclKexpr {
            header: wire_const::D_MID_UNDECL_KEXPR,
            id: u64::from(mapping_id),
            extensions: None,
        }),
    )
}

/// `Declare(UndeclSubscriber)` of `subscriber_id`.
/// `crate::declare_build::build_undeclare_subscriber`, written in place.
#[cfg(feature = "codec-declare")]
pub fn undeclare_subscriber<'a>(subscriber_id: u64) -> Declare<'a> {
    envelope(
        None,
        DeclareVariant::CodecZenohUndeclSubscriber(UndeclSubscriber {
            header: wire_const::D_MID_UNDECL_SUBSCRIBER,
            id: subscriber_id,
            extensions: None,
        }),
    )
}

/// `Declare(UndeclQueryable)` of `queryable_id`.
/// `crate::declare_build::build_undeclare_queryable`, written in place.
#[cfg(feature = "codec-declare")]
pub fn undeclare_queryable<'a>(queryable_id: u64) -> Declare<'a> {
    envelope(
        None,
        DeclareVariant::CodecZenohUndeclQueryable(UndeclQueryable {
            header: wire_const::D_MID_UNDECL_QUERYABLE,
            id: queryable_id,
            extensions: None,
        }),
    )
}

/// `Declare(UndeclToken)` of `token_id`.
/// `crate::declare_build::build_undeclare_token`, written in place.
#[cfg(feature = "codec-declare")]
pub fn undeclare_token<'a>(token_id: u64) -> Declare<'a> {
    envelope(
        None,
        DeclareVariant::CodecZenohUndeclToken(UndeclToken {
            header: wire_const::D_MID_UNDECL_TOKEN,
            id: token_id,
            extensions: None,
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
pub fn undeclare_subscriber_naming(subscriber_id: u64, key: &NamedKeyexpr) -> Declare<'_> {
    envelope(
        None,
        DeclareVariant::CodecZenohUndeclSubscriber(UndeclSubscriber {
            header: with_z(wire_const::D_MID_UNDECL_SUBSCRIBER),
            id: subscriber_id,
            extensions: Some(chain_of(key.entry())),
        }),
    )
}

/// `Declare(UndeclQueryable)` that also names its key; see
/// [`undeclare_subscriber_naming`].
#[cfg(feature = "codec-declare")]
pub fn undeclare_queryable_naming(queryable_id: u64, key: &NamedKeyexpr) -> Declare<'_> {
    envelope(
        None,
        DeclareVariant::CodecZenohUndeclQueryable(UndeclQueryable {
            header: with_z(wire_const::D_MID_UNDECL_QUERYABLE),
            id: queryable_id,
            extensions: Some(chain_of(key.entry())),
        }),
    )
}

/// `Declare(UndeclToken)` that also names its key; see
/// [`undeclare_subscriber_naming`].
#[cfg(feature = "codec-declare")]
pub fn undeclare_token_naming(token_id: u64, key: &NamedKeyexpr) -> Declare<'_> {
    envelope(
        None,
        DeclareVariant::CodecZenohUndeclToken(UndeclToken {
            header: with_z(wire_const::D_MID_UNDECL_TOKEN),
            id: token_id,
            extensions: Some(chain_of(key.entry())),
        }),
    )
}

/// [`undeclare_kexpr`] as a declaration of that one kind ([`DeclarationOf`]).
#[cfg(feature = "codec-declare")]
pub fn undeclare_kexpr_declaration<'a>(
    mapping_id: crate::wire_id::ExprId,
) -> DeclarationOf<'a, UndeclKexpr<'a>> {
    DeclarationOf::new(
        None,
        UndeclKexpr {
            header: wire_const::D_MID_UNDECL_KEXPR,
            id: u64::from(mapping_id),
            extensions: None,
        },
    )
}

/// The retraction of subscriber `subscriber_id` as a declaration of that one kind
/// ([`DeclarationOf`]): `crate::declare_build::build_undeclare_subscriber` without `key`, and
/// naming `key` `crate::declare_build::build_undeclare_subscriber_on_wire`.
#[cfg(feature = "codec-declare")]
pub fn undeclare_subscriber_declaration(
    subscriber_id: u64,
    key: Option<&NamedKeyexpr>,
) -> DeclarationOf<'_, UndeclSubscriber<'_>> {
    let (header, extensions) = match key {
        Some(key) => (
            with_z(wire_const::D_MID_UNDECL_SUBSCRIBER),
            Some(chain_of(key.entry())),
        ),
        None => (wire_const::D_MID_UNDECL_SUBSCRIBER, None),
    };
    DeclarationOf::new(
        None,
        UndeclSubscriber {
            header,
            id: subscriber_id,
            extensions,
        },
    )
}

/// [`undeclare_subscriber_declaration`] for a queryable.
#[cfg(feature = "codec-declare")]
pub fn undeclare_queryable_declaration(
    queryable_id: u64,
    key: Option<&NamedKeyexpr>,
) -> DeclarationOf<'_, UndeclQueryable<'_>> {
    let (header, extensions) = match key {
        Some(key) => (
            with_z(wire_const::D_MID_UNDECL_QUERYABLE),
            Some(chain_of(key.entry())),
        ),
        None => (wire_const::D_MID_UNDECL_QUERYABLE, None),
    };
    DeclarationOf::new(
        None,
        UndeclQueryable {
            header,
            id: queryable_id,
            extensions,
        },
    )
}

/// [`undeclare_subscriber_declaration`] for a liveliness token.
#[cfg(feature = "codec-declare")]
pub fn undeclare_token_declaration(
    token_id: u64,
    key: Option<&NamedKeyexpr>,
) -> DeclarationOf<'_, UndeclToken<'_>> {
    let (header, extensions) = match key {
        Some(key) => (
            with_z(wire_const::D_MID_UNDECL_TOKEN),
            Some(chain_of(key.entry())),
        ),
        None => (wire_const::D_MID_UNDECL_TOKEN, None),
    };
    DeclarationOf::new(
        None,
        UndeclToken {
            header,
            id: token_id,
            extensions,
        },
    )
}

/// `Declare(DeclFinal)`, the terminator of a declaration burst.
/// `crate::declare_build::build_declare_final`, written in place.
#[cfg(feature = "declare-final")]
pub fn declare_final<'a>() -> Declare<'a> {
    envelope(None, DeclareVariant::CodecZenohDeclFinal(final_body()))
}

/// The body of [`declare_final`].
#[cfg(feature = "declare-final")]
fn final_body<'a>() -> DeclFinal<'a> {
    DeclFinal {
        header: wire_const::D_MID_FINAL,
        extensions: None,
    }
}

/// Stamp `declare` as the answer to the interest `interest_id`: the `I` flag and
/// the id. `crate::declare_build`'s private stamp, over the borrowed form.
#[cfg(feature = "codec-declare")]
pub fn answering(mut declare: Declare<'_>, interest_id: u64) -> Declare<'_> {
    declare.header |= wire_const::FLAG_N_DECLARE_I;
    declare.interest_id = Some(interest_id);
    declare
}

/// The reply to a liveliness-token interest for one held token: a `DeclToken` of
/// id `0` on the literal `keyexpr`, answering `interest_id`.
/// `crate::declare_build::build_declare_token_reply`, written in place.
#[cfg(feature = "codec-declare")]
pub fn declare_token_reply(interest_id: u64, keyexpr: &str) -> Result<Declare<'_>, CodecError> {
    Ok(answering(declare_token(0, 0, Some(keyexpr))?, interest_id))
}

/// [`declare_token_reply`] with a non-zero token id, the id a later FUTURE push of
/// the same keyexpr reuses. `crate::declare_build::build_declare_token_reply_with_id`.
#[cfg(feature = "codec-declare")]
pub fn declare_token_reply_with_id(
    interest_id: u64,
    token_id: u64,
    keyexpr: &str,
) -> Result<Declare<'_>, CodecError> {
    Ok(answering(
        declare_token(token_id, 0, Some(keyexpr))?,
        interest_id,
    ))
}

/// The reply to a subscriber interest: a `DeclSubscriber` of id `0` on the literal
/// `keyexpr`. `crate::declare_build::build_declare_subscriber_reply`.
#[cfg(feature = "codec-declare")]
pub fn declare_subscriber_reply(
    interest_id: u64,
    keyexpr: &str,
) -> Result<Declare<'_>, CodecError> {
    Ok(answering(
        declare_subscriber(0, 0, Some(keyexpr))?,
        interest_id,
    ))
}

/// [`declare_subscriber_reply`] with a non-zero id.
/// `crate::declare_build::build_declare_subscriber_reply_with_id`.
#[cfg(feature = "codec-declare")]
pub fn declare_subscriber_reply_with_id(
    interest_id: u64,
    subscriber_id: u64,
    keyexpr: &str,
) -> Result<Declare<'_>, CodecError> {
    Ok(answering(
        declare_subscriber(subscriber_id, 0, Some(keyexpr))?,
        interest_id,
    ))
}

/// [`declare_subscriber_reply_with_id`] as a declaration of that one kind
/// ([`DeclarationOf`]).
#[cfg(feature = "codec-declare")]
pub fn subscriber_reply_declaration(
    interest_id: u64,
    subscriber_id: u64,
    keyexpr: &str,
) -> Result<DeclarationOf<'_, DeclSubscriber<'_>>, CodecError> {
    Ok(DeclarationOf::new(
        Some(interest_id),
        subscriber_body(subscriber_id, 0, Some(keyexpr))?,
    ))
}

/// The reply to a queryable interest: a `DeclQueryable` of id `0` on the literal
/// `keyexpr`, carrying the queryable's `info`.
/// `crate::declare_build::build_declare_queryable_reply`.
#[cfg(feature = "codec-declare")]
pub fn declare_queryable_reply(
    interest_id: u64,
    keyexpr: &str,
    info: crate::queryable_info::QueryableInfo,
) -> Result<Declare<'_>, CodecError> {
    Ok(answering(
        declare_queryable(0, 0, Some(keyexpr), info)?,
        interest_id,
    ))
}

/// [`declare_queryable_reply`] with a non-zero id.
/// `crate::declare_build::build_declare_queryable_reply_with_id`.
#[cfg(feature = "codec-declare")]
pub fn declare_queryable_reply_with_id(
    interest_id: u64,
    queryable_id: u64,
    keyexpr: &str,
    info: crate::queryable_info::QueryableInfo,
) -> Result<Declare<'_>, CodecError> {
    Ok(answering(
        declare_queryable(queryable_id, 0, Some(keyexpr), info)?,
        interest_id,
    ))
}

/// [`declare_queryable_reply_with_id`] as a declaration of that one kind ([`DeclarationOf`]).
#[cfg(feature = "codec-declare")]
pub fn queryable_reply_declaration(
    interest_id: u64,
    queryable_id: u64,
    keyexpr: &str,
    info: crate::queryable_info::QueryableInfo,
) -> Result<DeclarationOf<'_, DeclQueryable<'_>>, CodecError> {
    Ok(DeclarationOf::new(
        Some(interest_id),
        queryable_body(queryable_id, 0, Some(keyexpr), info)?,
    ))
}

/// The terminator of an interest response: a `DeclFinal` answering `interest_id`.
/// `crate::declare_build::build_declare_final_reply`, written in place.
#[cfg(feature = "declare-final")]
pub fn declare_final_reply<'a>(interest_id: u64) -> Declare<'a> {
    answering(declare_final(), interest_id)
}

/// [`declare_final_reply`] as a declaration of that one kind ([`DeclarationOf`]).
#[cfg(feature = "declare-final")]
pub fn final_reply_declaration<'a>(interest_id: u64) -> DeclarationOf<'a, DeclFinal<'a>> {
    DeclarationOf::new(Some(interest_id), final_body())
}

// ── Interest ─────────────────────────────────────────────────────────────────

/// An `Interest` asking for `kinds` on `(keyexpr_mapping_id, keyexpr_suffix)`,
/// CURRENT and/or FUTURE, optionally aggregated.
/// `crate::interest_build::build_interest_kinds_with_aggregate`, written in
/// place; with the three flags it is every `build_interest_*` that asks a keyexpr
/// (`subscribers`, `queryables`, the liveliness `get` and `subscriber`, `kinds`).
pub fn interest<'a>(
    interest_id: u64,
    kinds: InterestKinds,
    current: bool,
    future: bool,
    aggregate: bool,
    keyexpr_mapping_id: crate::wire_id::ExprId,
    keyexpr_suffix: Option<&'a str>,
) -> Result<Interest<'a>, CodecError> {
    // Neither CURRENT nor FUTURE is the Final form, which asks for nothing and holds no body.
    if !(current || future) {
        return Err(CodecError::PresentIfMismatch);
    }
    Ok(Interest {
        header: interest_header(current, future),
        interest_id,
        header_c_or_f: interest_body_arm(
            current,
            future,
            InterestBody {
                header: interest_body_header(
                    InterestKinds::KEYEXPRS | kinds,
                    Some(keyexpr_suffix.is_some()),
                    aggregate,
                ),
                keyexpr: Some(local(keyexpr_mapping_id, keyexpr_suffix)?),
            },
        ),
        extensions: None,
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
) -> Interest<'a> {
    assert!(
        current || future,
        "an Interest with neither CURRENT nor FUTURE is a Final, which asks for nothing",
    );
    Interest {
        header: interest_header(current, future),
        interest_id,
        header_c_or_f: interest_body_arm(
            current,
            future,
            InterestBody {
                header: interest_body_header(InterestKinds::KEYEXPRS | kinds, None, aggregate),
                keyexpr: None,
            },
        ),
        extensions: None,
    }
}

/// An `Interest` carrying the declare `ext_qos` ([`QOS_DECLARE`]), the shape the
/// liveliness SUBSCRIBER and every propagated interest send: `interest` with the
/// extension attached and the header's `Z` set.
/// `crate::interest_build::build_interest_liveliness_subscriber` and
/// `crate::interest_build::build_interest_propagated`, written in place.
pub fn interest_propagated(mut interest: Interest<'_>) -> Interest<'_> {
    interest.header = with_z(interest.header);
    interest.extensions = Some(chain_of(qos_entry(QOS_DECLARE)));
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
    keyexpr: Option<(crate::wire_id::ExprId, Option<&'a str>)>,
) -> Result<Interest<'a>, CodecError> {
    let body = InterestBody {
        header: interest_body_header(kinds, keyexpr.map(|(_, suffix)| suffix.is_some()), false),
        keyexpr: keyexpr
            .map(|(mapping_id, suffix)| local(mapping_id, suffix))
            .transpose()?,
    };
    let Some(arm) = interest_body_arm(current, future, body) else {
        return Err(CodecError::PresentIfMismatch);
    };
    Ok(Interest {
        header: interest_header(current, future),
        interest_id,
        header_c_or_f: Some(arm),
        extensions: None,
    })
}

/// The `Interest` that cancels `interest_id` (no body).
/// `crate::interest_build::build_interest_final`, written in place.
pub fn interest_final<'a>(interest_id: u64) -> Interest<'a> {
    Interest {
        header: interest_header(false, false),
        interest_id,
        header_c_or_f: None,
        extensions: None,
    }
}

/// [`interest_final`] carrying the declare `ext_qos`: the cancel a propagating
/// broker sends. `crate::interest_build::build_interest_final_propagated`.
pub fn interest_final_propagated<'a>(interest_id: u64) -> Interest<'a> {
    interest_propagated(interest_final(interest_id))
}

/// An `Interest` written from its parts ([`interest_exact`], [`interest_final`] and their kin),
/// as the argument of its one writer: the body a link and a group write every Interest they ask
/// with, not generic, so the codec's writer of an `Interest` is compiled once, over the one
/// layout, whoever sends it.
#[derive(Clone, Copy)]
pub struct InterestOf<'a, 'i>(pub &'a Interest<'i>);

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

/// The bytes [`response_final`] encodes to for the same arguments: what a sender asks a link to
/// lend for it, since a `ResponseFinal` has no size constant (its extension chain may carry a
/// u32-long body). Its own frame, not inlined, so the value it counts is on the stack only while
/// it counts.
///
/// Counted by the final's one layout (`Layout::count`), so the codec's writer of a
/// `ResponseFinal` is one copy, over the layout, for the count and the store.
#[cfg(feature = "codec-response-final")]
#[inline(never)]
pub fn response_final_len(request_id: crate::wire_id::RequestId, qos: QosLevel) -> usize {
    let mut out = Layout::count();
    let Ok(()) = response_final(request_id, qos).encode(&mut out);
    out.counted()
}

/// A `ResponseFinal` closing the reply stream of `request_id`, carrying `qos` as
/// `ext_qos` unless it is the default (the omit-on-default rule of
/// `crate::declare_ext_qos::set_response_final_qos`).
/// `crate::response_final_build::build_response_final`, written in place.
#[cfg(feature = "codec-response-final")]
pub fn response_final<'a>(
    request_id: crate::wire_id::RequestId,
    qos: QosLevel,
) -> wz_codecs::lent::ResponseFinal<'a> {
    let (header, extensions) = if qos == QosLevel::DEFAULT {
        (0x1A, None)
    } else {
        (with_z(0x1A), Some(chain_of(qos_entry(qos))))
    };
    wz_codecs::lent::ResponseFinal {
        header,
        request_id,
        extensions,
    }
}

/// The final of the replies to a query, as the arguments of its writer ([`response_final`]): the
/// one writer a link and a group write it with, not generic, so it is compiled once whoever sends
/// it.
#[cfg(feature = "codec-response-final")]
#[derive(Clone, Copy)]
pub struct ResponseFinalOf {
    /// The query it ends.
    pub request_id: crate::wire_id::RequestId,
    /// The query's QoS, which its `ext_qos` carries unless it is the default.
    pub qos: QosLevel,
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
            let Ok(()) = response_final(self.request_id, self.qos).encode(out);
            Ok(())
        })
    }
}

// ── One writer of every declaration ─────────────────────────────────────────

/// A declaration written from its parts, as the arguments of the writer of this module that
/// makes it: every declaration a session with no allocator or a lend-only session
/// (`tx-lend-only`) sends its link, and every one a group sends, where an owned `DeclareOwned`
/// would be built only to be encoded and dropped. Its writer (its `WireWrite`) is one body, not
/// generic, so the encoder of each kind is compiled once into it whoever sends the declaration.
///
/// Each kind is here where a sender of it is: a link's under its own declaration plane, and a
/// group's (`session-multicast` with a heap) under the plane the group declares it by.
#[cfg(all(
    feature = "codec-declare",
    any(
        all(feature = "session-multicast", feature = "alloc"),
        all(
            any(not(feature = "alloc"), feature = "tx-lend-only"),
            any(
                feature = "declare-keyexpr",
                feature = "declare-subscriber",
                feature = "declare-queryable",
                feature = "declare-token",
                feature = "liveliness-token"
            )
        )
    )
))]
#[derive(Clone, Copy)]
pub enum LentDeclaration<'a> {
    /// The close of an interest's answer.
    #[cfg(all(
        any(feature = "liveliness-token", feature = "declare-subscriber"),
        any(
            any(not(feature = "alloc"), feature = "tx-lend-only"),
            all(feature = "session-multicast", feature = "alloc")
        )
    ))]
    FinalReply {
        /// The interest it closes.
        interest_id: u64,
    },
    /// A subscriber declared in answer to an interest.
    #[cfg(all(
        feature = "declare-subscriber",
        any(
            any(not(feature = "alloc"), feature = "tx-lend-only"),
            all(feature = "session-multicast", feature = "alloc")
        )
    ))]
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
        feature = "alloc",
        any(feature = "tx-lend-only", feature = "session-multicast")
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
    /// responder's borrowed reply ([`token_reply_declaration`]): its envelope carries no
    /// `ext_qos`.
    #[cfg(all(
        feature = "liveliness-token",
        any(
            any(not(feature = "alloc"), feature = "tx-lend-only"),
            all(feature = "session-multicast", feature = "alloc")
        )
    ))]
    TokenReply {
        /// The held token's id.
        token_id: u64,
        /// The held token's key, literal.
        keyexpr: &'a str,
        /// The interest it answers.
        interest_id: u64,
    },
    /// A subscriber declared on `mapping_id` and `suffix`.
    #[cfg(all(
        feature = "declare-subscriber",
        any(
            any(not(feature = "alloc"), feature = "tx-lend-only"),
            all(feature = "session-multicast", feature = "alloc")
        )
    ))]
    Subscriber {
        /// The subscriber's id.
        id: u64,
        /// The keyexpr id its key is declared on, 0 for none.
        mapping_id: crate::wire_id::ExprId,
        /// The key's suffix, if it has one.
        suffix: Option<&'a str>,
    },
    /// A queryable declared on `mapping_id` and `suffix`.
    #[cfg(all(
        feature = "declare-queryable",
        any(
            any(not(feature = "alloc"), feature = "tx-lend-only"),
            all(feature = "session-multicast", feature = "alloc")
        )
    ))]
    Queryable {
        /// The queryable's id.
        id: u64,
        /// The keyexpr id its key is declared on, 0 for none.
        mapping_id: crate::wire_id::ExprId,
        /// The key's suffix, if it has one.
        suffix: Option<&'a str>,
        /// Whether the queryable is complete.
        complete: bool,
    },
    /// A liveliness token declared on `mapping_id` and `suffix`.
    #[cfg(any(
        all(
            feature = "declare-token",
            any(not(feature = "alloc"), feature = "tx-lend-only")
        ),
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
        all(
            feature = "declare-keyexpr",
            any(not(feature = "alloc"), feature = "tx-lend-only")
        ),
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
        all(
            feature = "declare-keyexpr",
            feature = "declare-undeclare",
            any(not(feature = "alloc"), feature = "tx-lend-only")
        ),
        all(feature = "session-multicast", feature = "alloc")
    ))]
    UndeclareKeyexpr {
        /// The id the keyexpr was declared as.
        mapping_id: crate::wire_id::ExprId,
    },
    /// The retraction of a subscriber, naming its key when `key` holds it.
    #[cfg(all(
        feature = "declare-subscriber",
        any(
            all(feature = "tx-lend-only", feature = "declare-undeclare"),
            all(feature = "session-multicast", feature = "alloc")
        )
    ))]
    UndeclareSubscriber {
        /// The id it was declared by.
        id: u64,
        /// The `ext_keyexpr` body of the key it was declared on, if it is named.
        key: Option<&'a NamedKeyexpr>,
    },
    /// The retraction of a queryable, naming its key when `key` holds it.
    #[cfg(all(
        feature = "declare-queryable",
        any(
            all(feature = "tx-lend-only", feature = "declare-undeclare"),
            all(feature = "session-multicast", feature = "alloc")
        )
    ))]
    UndeclareQueryable {
        /// The id it was declared by.
        id: u64,
        /// The `ext_keyexpr` body of the key it was declared on, if it is named.
        key: Option<&'a NamedKeyexpr>,
    },
    /// The retraction of a liveliness token, naming its key when `key` holds it.
    #[cfg(any(
        all(
            feature = "tx-lend-only",
            feature = "declare-token",
            feature = "declare-undeclare"
        ),
        all(
            feature = "liveliness-token",
            all(feature = "session-multicast", feature = "alloc")
        )
    ))]
    UndeclareToken {
        /// The id it was declared by.
        id: u64,
        /// The `ext_keyexpr` body of the key it was declared on, if it is named.
        key: Option<&'a NamedKeyexpr>,
    },
}

#[cfg(all(
    feature = "codec-declare",
    any(
        all(feature = "session-multicast", feature = "alloc"),
        all(
            any(not(feature = "alloc"), feature = "tx-lend-only"),
            any(
                feature = "declare-keyexpr",
                feature = "declare-subscriber",
                feature = "declare-queryable",
                feature = "declare-token",
                feature = "liveliness-token"
            )
        )
    )
))]
impl LentDeclaration<'_> {
    /// The declaration's own `ext_qos`, which its frame is read off: the declare QoS every
    /// `Declare` envelope carries, and the default for the token reply, whose envelope carries
    /// none.
    pub fn qos(&self) -> QosLevel {
        #[cfg(feature = "liveliness-token")]
        if let Self::TokenReply { .. } = self {
            return QosLevel::DEFAULT;
        }
        QOS_DECLARE
    }

    /// The bytes the declaration encodes to: what a send asks its link to lend for it, since a
    /// `Declare` has no size constant. Its own frame, so the `Declare` it counts is on the stack
    /// only while it counts. A declaration that cannot be composed counts as zero: its writer
    /// then refuses it with the same error.
    ///
    /// Where the writer writes through a transmit buffer a count can stand in for (a heap with
    /// lent slots) it is counted by the one writer run into a count, so each kind's encoder is
    /// compiled once. Where it does not, by the codec's measure of the kind: a build with no heap,
    /// and a heap build with no lent slot, whose writer's sink is a vector that a count is not.
    #[inline(never)]
    pub fn encoded_len(&self) -> usize {
        #[cfg(not(all(feature = "alloc", feature = "transport-tx-lend")))]
        {
            self.compose(CountDeclaration)
        }
        #[cfg(all(feature = "alloc", feature = "transport-tx-lend"))]
        {
            crate::tx_buf::encoded_len(self)
        }
    }

    /// Hand the declaration, borrowing the text the arguments borrow, to `with`: each kind as a
    /// declaration of that kind alone ([`DeclarationOf`]), so the writer holds the encoders of
    /// the kinds this enum has in the build and no other. `LengthOutOfRange` for a keyexpr past
    /// the protocol's `u16` length, which is not sent.
    fn compose<W: DeclarationWith>(&self, with: W) -> W::Out {
        match *self {
            #[cfg(all(
                any(feature = "liveliness-token", feature = "declare-subscriber"),
                any(
                    any(not(feature = "alloc"), feature = "tx-lend-only"),
                    all(feature = "session-multicast", feature = "alloc")
                )
            ))]
            Self::FinalReply { interest_id } => {
                with.declaration(Ok(final_reply_declaration(interest_id)))
            }
            #[cfg(all(
                feature = "declare-subscriber",
                any(
                    any(not(feature = "alloc"), feature = "tx-lend-only"),
                    all(feature = "session-multicast", feature = "alloc")
                )
            ))]
            Self::SubscriberReply {
                interest_id,
                subscriber_id,
                keyexpr,
            } => with.declaration(subscriber_reply_declaration(
                interest_id,
                subscriber_id,
                keyexpr,
            )),
            #[cfg(all(
                feature = "declare-queryable",
                any(feature = "liveliness-token", feature = "declare-subscriber"),
                feature = "alloc",
                any(feature = "tx-lend-only", feature = "session-multicast")
            ))]
            Self::QueryableReply {
                interest_id,
                queryable_id,
                keyexpr,
                complete,
            } => with.declaration(queryable_reply_declaration(
                interest_id,
                queryable_id,
                keyexpr,
                crate::queryable_info::QueryableInfo::local(complete),
            )),
            #[cfg(all(
                any(feature = "liveliness-token", feature = "declare-subscriber"),
                all(feature = "session-multicast", feature = "alloc")
            ))]
            Self::KeyexprReply {
                interest_id,
                mapping_id,
                keyexpr,
            } => with.declaration(kexpr_reply_declaration(interest_id, mapping_id, keyexpr)),
            #[cfg(all(
                feature = "liveliness-token",
                any(
                    any(not(feature = "alloc"), feature = "tx-lend-only"),
                    all(feature = "session-multicast", feature = "alloc")
                )
            ))]
            Self::TokenReply {
                token_id,
                keyexpr,
                interest_id,
            } => with.declaration(token_reply_declaration(token_id, keyexpr, interest_id)),
            #[cfg(all(
                feature = "declare-subscriber",
                any(
                    any(not(feature = "alloc"), feature = "tx-lend-only"),
                    all(feature = "session-multicast", feature = "alloc")
                )
            ))]
            Self::Subscriber {
                id,
                mapping_id,
                suffix,
            } => with.declaration(subscriber_declaration(id, mapping_id, suffix)),
            #[cfg(all(
                feature = "declare-queryable",
                any(
                    any(not(feature = "alloc"), feature = "tx-lend-only"),
                    all(feature = "session-multicast", feature = "alloc")
                )
            ))]
            Self::Queryable {
                id,
                mapping_id,
                suffix,
                complete,
            } => with.declaration(queryable_declaration(
                id,
                mapping_id,
                suffix,
                crate::queryable_info::QueryableInfo::local(complete),
            )),
            #[cfg(any(
                all(
                    feature = "declare-token",
                    any(not(feature = "alloc"), feature = "tx-lend-only")
                ),
                all(
                    feature = "liveliness-token",
                    all(feature = "session-multicast", feature = "alloc")
                )
            ))]
            Self::Token {
                id,
                mapping_id,
                suffix,
            } => with.declaration(token_declaration(id, mapping_id, suffix)),
            #[cfg(any(
                all(
                    feature = "declare-keyexpr",
                    any(not(feature = "alloc"), feature = "tx-lend-only")
                ),
                all(feature = "session-multicast", feature = "alloc")
            ))]
            Self::Keyexpr { mapping_id, suffix } => {
                with.declaration(kexpr_declaration(mapping_id, suffix))
            }
            #[cfg(any(
                all(
                    feature = "declare-keyexpr",
                    feature = "declare-undeclare",
                    any(not(feature = "alloc"), feature = "tx-lend-only")
                ),
                all(feature = "session-multicast", feature = "alloc")
            ))]
            Self::UndeclareKeyexpr { mapping_id } => {
                with.declaration(Ok(undeclare_kexpr_declaration(mapping_id)))
            }
            #[cfg(all(
                feature = "declare-subscriber",
                any(
                    all(feature = "tx-lend-only", feature = "declare-undeclare"),
                    all(feature = "session-multicast", feature = "alloc")
                )
            ))]
            Self::UndeclareSubscriber { id, key } => {
                with.declaration(Ok(undeclare_subscriber_declaration(id, key)))
            }
            #[cfg(all(
                feature = "declare-queryable",
                any(
                    all(feature = "tx-lend-only", feature = "declare-undeclare"),
                    all(feature = "session-multicast", feature = "alloc")
                )
            ))]
            Self::UndeclareQueryable { id, key } => {
                with.declaration(Ok(undeclare_queryable_declaration(id, key)))
            }
            #[cfg(any(
                all(
                    feature = "tx-lend-only",
                    feature = "declare-token",
                    feature = "declare-undeclare"
                ),
                all(
                    feature = "liveliness-token",
                    all(feature = "session-multicast", feature = "alloc")
                )
            ))]
            Self::UndeclareToken { id, key } => {
                with.declaration(Ok(undeclare_token_declaration(id, key)))
            }
        }
    }
}

// The writer of every declaration a link or a group sends from its parts is this one body.
#[cfg(all(
    feature = "codec-declare",
    any(
        all(feature = "session-multicast", feature = "alloc"),
        all(
            any(not(feature = "alloc"), feature = "tx-lend-only"),
            any(
                feature = "declare-keyexpr",
                feature = "declare-subscriber",
                feature = "declare-queryable",
                feature = "declare-token",
                feature = "liveliness-token"
            )
        )
    )
))]
impl crate::tx_buf::WireWrite for LentDeclaration<'_> {
    // Out of line: a sender that hands it on through a closure of its own calls this body and
    // does not carry a copy of it.
    #[inline(never)]
    fn write_wire(&self, sink: &mut crate::tx_buf::TxSink<'_>) -> Result<(), CodecError> {
        self.compose(WriteDeclaration(sink))
    }
}

/// What [`LentDeclaration::compose`] does with the declaration it composes, whose type is the
/// kind's own.
#[cfg(all(
    feature = "codec-declare",
    any(
        all(feature = "session-multicast", feature = "alloc"),
        all(
            any(not(feature = "alloc"), feature = "tx-lend-only"),
            any(
                feature = "declare-keyexpr",
                feature = "declare-subscriber",
                feature = "declare-queryable",
                feature = "declare-token",
                feature = "liveliness-token"
            )
        )
    )
))]
trait DeclarationWith {
    type Out;
    fn declaration<S: DeclareSource>(self, declaration: Result<S, CodecError>) -> Self::Out;
}

/// The bytes a declaration encodes to, zero for one that cannot be composed: the count of a build
/// whose writer does not write through a count (no heap, or a heap with no lent slot, where the
/// writer's sink is a vector), which counts by the codec's measure.
#[cfg(all(
    not(all(feature = "alloc", feature = "transport-tx-lend")),
    feature = "codec-declare",
    any(
        all(feature = "session-multicast", feature = "alloc"),
        all(
            any(not(feature = "alloc"), feature = "tx-lend-only"),
            any(
                feature = "declare-keyexpr",
                feature = "declare-subscriber",
                feature = "declare-queryable",
                feature = "declare-token",
                feature = "liveliness-token"
            )
        )
    )
))]
struct CountDeclaration;

#[cfg(all(
    not(all(feature = "alloc", feature = "transport-tx-lend")),
    feature = "codec-declare",
    any(
        all(feature = "session-multicast", feature = "alloc"),
        all(
            any(not(feature = "alloc"), feature = "tx-lend-only"),
            any(
                feature = "declare-keyexpr",
                feature = "declare-subscriber",
                feature = "declare-queryable",
                feature = "declare-token",
                feature = "liveliness-token"
            )
        )
    )
))]
impl DeclarationWith for CountDeclaration {
    type Out = usize;
    fn declaration<S: DeclareSource>(self, declaration: Result<S, CodecError>) -> usize {
        declaration.map_or(0, |declaration| {
            wz_codecs::declare::DeclareWire::measure(&declaration).len()
        })
    }
}

/// A declaration written into the transmit sink.
#[cfg(all(
    feature = "codec-declare",
    any(
        all(feature = "session-multicast", feature = "alloc"),
        all(
            any(not(feature = "alloc"), feature = "tx-lend-only"),
            any(
                feature = "declare-keyexpr",
                feature = "declare-subscriber",
                feature = "declare-queryable",
                feature = "declare-token",
                feature = "liveliness-token"
            )
        )
    )
))]
struct WriteDeclaration<'s, 'b>(&'s mut crate::tx_buf::TxSink<'b>);

#[cfg(all(
    feature = "codec-declare",
    any(
        all(feature = "session-multicast", feature = "alloc"),
        all(
            any(not(feature = "alloc"), feature = "tx-lend-only"),
            any(
                feature = "declare-keyexpr",
                feature = "declare-subscriber",
                feature = "declare-queryable",
                feature = "declare-token",
                feature = "liveliness-token"
            )
        )
    )
))]
impl DeclarationWith for WriteDeclaration<'_, '_> {
    type Out = Result<(), CodecError>;
    fn declaration<S: DeclareSource>(self, declaration: Result<S, CodecError>) -> Self::Out {
        wz_codecs::declare::DeclareWire::encode_source(&declaration?, self.0)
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

    /// The bytes the codec's writer writes for a declaration of one kind, which its measure
    /// counts, and the arm it presents.
    fn one_kind<S: DeclareSource>(declaration: &S) -> (Vec<u8>, u8) {
        use wz_codecs::declare::DeclareWire;
        let mut window = [0u8; 256];
        let len = DeclareWire::write_window(declaration, &mut window).expect("it fits");
        assert_eq!(DeclareWire::measure(declaration).len(), len, "the measure");
        (window[..len].to_vec(), DeclareWire::tag_of(declaration))
    }

    /// A declaration holds its envelope's one `ext_qos` entry and not a list of the codec's
    /// capacity, which every composer would build and move, and writes it as the lent `Declare`
    /// writes its envelope, with and without the interest it answers, and an envelope that carries
    /// none (the token reply's) as one with no chain. Turned red by an envelope held as a list
    /// again, by an entry other than the declare QoS, or by `qos: None` writing a chain.
    #[test]
    fn a_declarations_envelope_is_its_one_qos_entry_and_not_a_list() {
        assert!(
            core::mem::size_of::<DeclarationOf<'static, DeclFinal<'static>>>()
                < core::mem::size_of::<DeclFinal<'static>>()
                    + core::mem::size_of::<EnvelopeChain<'static>>()
        );
        for interest_id in [None, Some(0), Some(1 << 40)] {
            let (written, _) = one_kind(&DeclarationOf::new(interest_id, final_body()));
            let lent = envelope(
                interest_id,
                DeclareVariant::CodecZenohDeclFinal(final_body()),
            );
            assert_eq!(written, lent.encode_to_vec(), "{interest_id:?}");
        }
        let bare = DeclarationOf {
            header: wire_const::N_MID_DECLARE | wire_const::FLAG_N_DECLARE_I,
            interest_id: Some(7),
            qos: None,
            body: final_body(),
        };
        let lent = Declare {
            header: wire_const::N_MID_DECLARE | wire_const::FLAG_N_DECLARE_I,
            interest_id: Some(7),
            extensions: None,
            body: DeclareVariant::CodecZenohDeclFinal(final_body()),
        };
        assert_eq!(one_kind(&bare).0, lent.encode_to_vec());
    }

    /// A declaration of one kind is the lent `Declare` of that kind, byte for byte, and
    /// presents that kind's arm: the subscriber's, the queryable's and the token's, each with and
    /// without the interest it answers, and the final of an interest's answer.
    #[test]
    fn a_declaration_of_one_kind_is_written_as_the_declare_of_it() {
        const SUBSCRIBER: u8 = 2;
        const QUERYABLE: u8 = 4;
        const TOKEN: u8 = 6;
        const FINAL: u8 = 26;
        let mut compared = 0usize;
        for id in IDS {
            for (mapping, suffix) in keys() {
                assert_eq!(
                    one_kind(&subscriber_declaration(id, mapping, suffix).unwrap()),
                    (
                        declare_subscriber(id, mapping, suffix)
                            .unwrap()
                            .encode_to_vec(),
                        SUBSCRIBER
                    ),
                    "subscriber {id} {mapping} {suffix:?}"
                );
                assert_eq!(
                    one_kind(&token_declaration(id, mapping, suffix).unwrap()),
                    (
                        declare_token(id, mapping, suffix).unwrap().encode_to_vec(),
                        TOKEN
                    ),
                    "token {id} {mapping} {suffix:?}"
                );
                for info in infos() {
                    assert_eq!(
                        one_kind(&queryable_declaration(id, mapping, suffix, info).unwrap()),
                        (
                            declare_queryable(id, mapping, suffix, info)
                                .unwrap()
                                .encode_to_vec(),
                            QUERYABLE
                        ),
                        "queryable {id} {mapping} {suffix:?} {info:?}"
                    );
                    compared += 1;
                }
                compared += 2;
            }
            for keyexpr in ["a/b", "x/y/**"] {
                assert_eq!(
                    one_kind(&subscriber_reply_declaration(9, id, keyexpr).unwrap()),
                    (
                        declare_subscriber_reply_with_id(9, id, keyexpr)
                            .unwrap()
                            .encode_to_vec(),
                        SUBSCRIBER
                    ),
                    "subscriber reply {id} {keyexpr:?}"
                );
                compared += 1;
            }
            assert_eq!(
                one_kind(&final_reply_declaration(id)),
                (declare_final_reply(id).encode_to_vec(), FINAL),
                "final reply {id}"
            );
            compared += 1;
        }
        assert_eq!(
            compared,
            IDS.len() * (keys().len() * (2 + infos().len()) + 3)
        );
    }

    /// The answer to an interest in tokens, as a declaration of one kind, is the borrowed reply
    /// the token responder builds, byte for byte, and presents the token's arm; a keyexpr past the
    /// protocol's `u16` length is refused by both. Turned red by an envelope that carries the
    /// declare QoS or the `Z` flag, or a body of another header, id or key.
    #[cfg(feature = "liveliness-token")]
    #[test]
    fn a_token_reply_of_one_kind_is_the_borrowed_reply_of_the_responder() {
        use crate::declare::local_token::build_token_reply;
        const TOKEN: u8 = 6;
        let mut compared = 0usize;
        for token_id in IDS {
            for keyexpr in ["a/b", "x/y/**", "a/very/long/keyexpr/chunk/that/runs/on"] {
                for interest_id in [0, 42, 1 << 40] {
                    assert_eq!(
                        one_kind(&token_reply_declaration(token_id, keyexpr, interest_id).unwrap()),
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
        assert_eq!(
            token_reply_declaration(1, &past, 2).err(),
            build_token_reply(1, &past, 2).err()
        );
        assert_eq!(
            token_reply_declaration(1, &past, 2).err(),
            Some(CodecError::LengthOutOfRange)
        );
    }

    /// A suffix past the protocol's `u16` length is refused by a declaration of one kind as by
    /// the `Declare` of it.
    #[test]
    fn a_declaration_of_one_kind_refuses_what_the_declare_refuses() {
        let past = "k".repeat(usize::from(u16::MAX) + 1);
        let info = QueryableInfo::DEFAULT;
        assert_eq!(
            subscriber_declaration(1, 0, Some(&past)).err(),
            declare_subscriber(1, 0, Some(&past)).err()
        );
        assert_eq!(
            queryable_declaration(1, 0, Some(&past), info).err(),
            Some(CodecError::LengthOutOfRange)
        );
        assert_eq!(
            token_declaration(1, 0, Some(&past)).err(),
            Some(CodecError::LengthOutOfRange)
        );
        assert_eq!(
            subscriber_reply_declaration(1, 1, &past).err(),
            Some(CodecError::LengthOutOfRange)
        );
    }

    /// The kinds a lend-only session writes from its parts beside the four above, each as a
    /// declaration of that one kind: the key expression and its retraction, the retraction of a
    /// subscriber, a queryable and a token by its id alone and naming its key, and a queryable's
    /// answer to an interest. Each is the bytes of the owned builder a heap session sends, and
    /// presents that builder's arm.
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
            if let Some(id) = core::num::NonZero::new(mapping) {
                assert_eq!(
                    one_kind(&kexpr_declaration(id, suffix).unwrap()),
                    owned_of(&owned::build_declare_kexpr(mapping, suffix).unwrap()),
                    "keyexpr {mapping} {suffix:?}"
                );
                compared += 1;
            }
            assert_eq!(
                one_kind(&undeclare_kexpr_declaration(mapping)),
                owned_of(&owned::build_undeclare_kexpr(mapping)),
                "keyexpr retraction {mapping}"
            );
            compared += 1;
        }
        for id in IDS {
            assert_eq!(
                one_kind(&undeclare_subscriber_declaration(id, None)),
                owned_of(&owned::build_undeclare_subscriber(id)),
                "subscriber retraction {id}"
            );
            assert_eq!(
                one_kind(&undeclare_queryable_declaration(id, None)),
                owned_of(&owned::build_undeclare_queryable(id)),
                "queryable retraction {id}"
            );
            assert_eq!(
                one_kind(&undeclare_token_declaration(id, None)),
                owned_of(&owned::build_undeclare_token(id)),
                "token retraction {id}"
            );
            compared += 3;
            for (mapping, suffix) in named {
                let key = NamedKeyexpr::new(mapping, suffix, build_keys()).unwrap();
                assert_eq!(
                    one_kind(&undeclare_subscriber_declaration(id, Some(&key))),
                    owned_of(
                        &owned::build_undeclare_subscriber_on_wire(id, mapping, suffix).unwrap()
                    ),
                    "subscriber retraction {id} naming {mapping} {suffix:?}"
                );
                assert_eq!(
                    one_kind(&undeclare_queryable_declaration(id, Some(&key))),
                    owned_of(
                        &owned::build_undeclare_queryable_on_wire(id, mapping, suffix).unwrap()
                    ),
                    "queryable retraction {id} naming {mapping} {suffix:?}"
                );
                assert_eq!(
                    one_kind(&undeclare_token_declaration(id, Some(&key))),
                    owned_of(&owned::build_undeclare_token_on_wire(id, mapping, suffix).unwrap()),
                    "token retraction {id} naming {mapping} {suffix:?}"
                );
                compared += 3;
            }
            for keyexpr in ["a/b", "x/y/**"] {
                for info in infos() {
                    assert_eq!(
                        one_kind(&queryable_reply_declaration(9, id, keyexpr, info).unwrap()),
                        owned_of(
                            &owned::build_declare_queryable_reply_with_id(9, id, keyexpr, info)
                                .unwrap()
                        ),
                        "queryable reply {id} {keyexpr:?} {info:?}"
                    );
                    compared += 1;
                }
            }
        }
        assert_eq!(
            compared,
            4 + 5 + IDS.len() * (3 + 3 * 5 + 2 * infos().len())
        );
    }

    /// The entry of a named key lends the whole body the key was written into, and says
    /// its length.
    #[test]
    fn a_named_keyexprs_entry_is_its_body() {
        let body = crate::declare_ext_keyexpr::ext_wireexpr_body(7, "x/y/**");
        let key = NamedKeyexpr::new(7, "x/y/**", build_keys()).unwrap();
        match key.entry().body {
            ExtEntryVariant::CodecZenohExtZbuf(zbuf) => {
                assert_eq!(zbuf.value_len, body.len() as u64);
                assert_eq!(*zbuf.value, body.as_slice());
            }
            _ => panic!("an ext_keyexpr entry is a ZBuf"),
        }
    }

    /// A retraction that names its key carries the `Z` flag and the extension; one by its id
    /// alone carries neither, and a key suffix past the protocol's `u16` length is refused by
    /// the key expression's declaration as by its builder.
    #[test]
    fn a_lend_only_kind_refuses_and_names_as_its_builder_does() {
        let body = crate::declare_ext_keyexpr::ext_wireexpr_body(0, "a/b");
        let key = NamedKeyexpr::literal("a/b", build_keys()).unwrap();
        let (named, _) = one_kind(&undeclare_subscriber_declaration(1, Some(&key)));
        let (bare, _) = one_kind(&undeclare_subscriber_declaration(1, None));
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
            kexpr_declaration(core::num::NonZero::<crate::wire_id::ExprId>::MIN, &past).err(),
            Some(CodecError::LengthOutOfRange)
        );
        assert_eq!(
            queryable_reply_declaration(1, 1, &past, QueryableInfo::DEFAULT).err(),
            Some(CodecError::LengthOutOfRange)
        );
    }

    /// The declaration of a keyexpr that answers an interest is the owned reply's bytes and
    /// presents its arm, and a suffix past the protocol's `u16` length is refused as the
    /// keyexpr's own declaration refuses it. Turned red by a writer that answers with another
    /// header, interest id, mapping id or key than `build_declare_kexpr_reply`.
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
            for (mapping, suffix) in named {
                let id = core::num::NonZero::new(mapping).expect("a declared id");
                let owned = owned::build_declare_kexpr_reply(interest_id, mapping, suffix).unwrap();
                assert_eq!(
                    one_kind(&kexpr_reply_declaration(interest_id, id, suffix).unwrap()),
                    (owned_declare(&owned), DeclareWire::tag_of(&owned)),
                    "keyexpr {mapping} {suffix:?} answering {interest_id}"
                );
                compared += 1;
            }
        }
        assert_eq!(compared, IDS.len() * named.len());
        let past = "k".repeat(usize::from(u16::MAX) + 1);
        assert_eq!(
            kexpr_reply_declaration(1, core::num::NonZero::<crate::wire_id::ExprId>::MIN, &past)
                .err(),
            Some(CodecError::LengthOutOfRange)
        );
    }

    #[test]
    fn a_declaration_is_written_as_its_builder_writes_it() {
        let mut compared = 0usize;
        for id in IDS {
            for (mapping, suffix) in keys() {
                assert_eq!(
                    declare_subscriber(id, mapping, suffix)
                        .unwrap()
                        .encode_to_vec(),
                    owned_declare(&owned::build_declare_subscriber(id, mapping, suffix).unwrap()),
                    "subscriber {id} {mapping} {suffix:?}"
                );
                assert_eq!(
                    declare_token(id, mapping, suffix).unwrap().encode_to_vec(),
                    owned_declare(&owned::build_declare_token(id, mapping, suffix).unwrap()),
                    "token {id} {mapping} {suffix:?}"
                );
                for info in infos() {
                    let mut built = owned::build_declare_queryable(id, mapping, suffix).unwrap();
                    owned::set_declare_queryable_info(&mut built, info).expect("within the bound");
                    assert_eq!(
                        declare_queryable(id, mapping, suffix, info)
                            .unwrap()
                            .encode_to_vec(),
                        owned_declare(&built),
                        "queryable {id} {mapping} {suffix:?} {info:?}"
                    );
                    compared += 1;
                }
                if mapping != 0 {
                    assert_eq!(
                        declare_subscriber_nonlocal(id, mapping, suffix)
                            .unwrap()
                            .encode_to_vec(),
                        owned_declare(
                            &owned::build_declare_subscriber_nonlocal(id, mapping, suffix).unwrap()
                        ),
                        "nonlocal subscriber {id} {mapping} {suffix:?}"
                    );
                    assert_eq!(
                        declare_queryable_nonlocal(id, mapping, suffix)
                            .unwrap()
                            .encode_to_vec(),
                        owned_declare(
                            &owned::build_declare_queryable_nonlocal(id, mapping, suffix).unwrap()
                        ),
                        "nonlocal queryable {id} {mapping} {suffix:?}"
                    );
                    assert_eq!(
                        declare_token_nonlocal(id, mapping, suffix)
                            .unwrap()
                            .encode_to_vec(),
                        owned_declare(
                            &owned::build_declare_token_nonlocal(id, mapping, suffix).unwrap()
                        ),
                        "nonlocal token {id} {mapping} {suffix:?}"
                    );
                }
                compared += 2;
            }
            assert_eq!(
                undeclare_subscriber(id).encode_to_vec(),
                owned_declare(&owned::build_undeclare_subscriber(id))
            );
            assert_eq!(
                undeclare_queryable(id).encode_to_vec(),
                owned_declare(&owned::build_undeclare_queryable(id))
            );
            assert_eq!(
                undeclare_token(id).encode_to_vec(),
                owned_declare(&owned::build_undeclare_token(id))
            );
            compared += 3;
            if id != 0 {
                // A keyexpr's id is an `ExprId`; the entity id past its width
                // stands for the widest one.
                let kexpr =
                    crate::wire_id::ExprId::try_from(id).unwrap_or(crate::wire_id::ExprId::MAX);
                for suffix in ["a/b", "", "x/y/z/w"] {
                    assert_eq!(
                        declare_kexpr(core::num::NonZero::new(kexpr).unwrap(), suffix)
                            .unwrap()
                            .encode_to_vec(),
                        owned_declare(&owned::build_declare_kexpr(kexpr, suffix).unwrap()),
                        "kexpr {kexpr} {suffix:?}"
                    );
                    compared += 1;
                }
                assert_eq!(
                    undeclare_kexpr(kexpr).encode_to_vec(),
                    owned_declare(&owned::build_undeclare_kexpr(kexpr))
                );
                compared += 1;
            }
        }
        assert_eq!(
            declare_final().encode_to_vec(),
            owned_declare(&owned::build_declare_final())
        );
        assert!(compared > 100, "the matrix ran: {compared} comparisons");
    }

    #[test]
    fn an_answer_to_an_interest_is_written_as_its_builder_writes_it() {
        for interest_id in [0u64, 1, 4242] {
            assert_eq!(
                declare_token_reply(interest_id, "live/a")
                    .unwrap()
                    .encode_to_vec(),
                owned_declare(&owned::build_declare_token_reply(interest_id, "live/a").unwrap())
            );
            assert_eq!(
                declare_token_reply_with_id(interest_id, 9, "live/a")
                    .unwrap()
                    .encode_to_vec(),
                owned_declare(
                    &owned::build_declare_token_reply_with_id(interest_id, 9, "live/a").unwrap()
                )
            );
            assert_eq!(
                declare_subscriber_reply(interest_id, "s/a")
                    .unwrap()
                    .encode_to_vec(),
                owned_declare(&owned::build_declare_subscriber_reply(interest_id, "s/a").unwrap())
            );
            assert_eq!(
                declare_subscriber_reply_with_id(interest_id, 3, "s/a")
                    .unwrap()
                    .encode_to_vec(),
                owned_declare(
                    &owned::build_declare_subscriber_reply_with_id(interest_id, 3, "s/a").unwrap()
                )
            );
            for info in infos() {
                assert_eq!(
                    declare_queryable_reply(interest_id, "q/a", info)
                        .unwrap()
                        .encode_to_vec(),
                    owned_declare(
                        &owned::build_declare_queryable_reply(interest_id, "q/a", info).unwrap()
                    ),
                    "{info:?}"
                );
                assert_eq!(
                    declare_queryable_reply_with_id(interest_id, 6, "q/a", info)
                        .unwrap()
                        .encode_to_vec(),
                    owned_declare(
                        &owned::build_declare_queryable_reply_with_id(interest_id, 6, "q/a", info)
                            .unwrap()
                    ),
                    "{info:?}"
                );
            }
            assert_eq!(
                declare_final_reply(interest_id).encode_to_vec(),
                owned_declare(&owned::build_declare_final_reply(interest_id))
            );
        }
        // The I flag and the id are what the stamp adds, and they are on the wire.
        let bytes = declare_final_reply(77).encode_to_vec();
        assert_eq!(
            bytes[0] & wire_const::FLAG_N_DECLARE_I,
            wire_const::FLAG_N_DECLARE_I
        );
        assert_ne!(bytes, declare_final().encode_to_vec());
    }

    #[test]
    fn a_retraction_that_names_its_key_is_written_as_its_builder_writes_it() {
        for keyexpr in ["demo/data", "a", "x/y/z/**"] {
            let key = NamedKeyexpr::literal(keyexpr, build_keys()).unwrap();
            assert_eq!(
                undeclare_subscriber_naming(0, &key).encode_to_vec(),
                owned_declare(&owned::build_undeclare_subscriber_with_keyexpr(keyexpr).unwrap()),
                "{keyexpr}"
            );
            assert_eq!(
                undeclare_queryable_naming(0, &key).encode_to_vec(),
                owned_declare(&owned::build_undeclare_queryable_with_keyexpr(keyexpr).unwrap()),
                "{keyexpr}"
            );
            assert_eq!(
                undeclare_token_naming(0, &key).encode_to_vec(),
                owned_declare(&owned::build_undeclare_token_with_keyexpr(keyexpr).unwrap()),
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
                undeclare_subscriber_naming(id, &key).encode_to_vec(),
                owned_declare(
                    &owned::build_undeclare_subscriber_on_wire(id, mapping, suffix).unwrap()
                ),
                "{id} {mapping} {suffix:?}"
            );
            assert_eq!(
                undeclare_queryable_naming(id, &key).encode_to_vec(),
                owned_declare(
                    &owned::build_undeclare_queryable_on_wire(id, mapping, suffix).unwrap()
                ),
                "{id} {mapping} {suffix:?}"
            );
            assert_eq!(
                undeclare_token_naming(id, &key).encode_to_vec(),
                owned_declare(&owned::build_undeclare_token_on_wire(id, mapping, suffix).unwrap()),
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
            undeclare_token_naming(1, &key).encode_to_vec(),
            owned_declare(&owned::build_undeclare_token_on_wire(1, widest, &at_bound).unwrap())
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
        let refused = interest(
            1,
            crate::interest_build::InterestKinds::SUBSCRIBERS,
            false,
            false,
            false,
            0,
            Some("demo/key"),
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
                    response_final(request_id, qos).encode_to_vec(),
                    built.try_as_borrowed().expect("a view").encode_to_vec(),
                    "{request_id} {qos:?}"
                );
            }
        }
        // The default level writes no extension and the others do: the pair is what
        // makes the equality above mean something.
        assert_ne!(
            response_final(1, levels[0]).encode_to_vec(),
            response_final(1, levels[1]).encode_to_vec()
        );
    }

    /// A message written by one of the writers a link and a group both send with, into a vector.
    #[cfg(feature = "alloc")]
    fn written_by(writer: &dyn crate::tx_buf::WireWrite) -> Result<Vec<u8>, CodecError> {
        let mut bytes = Vec::new();
        writer.write_body(&mut crate::tx_buf::TxSink::new(&mut bytes))?;
        Ok(bytes)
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
                assert_eq!(
                    bytes,
                    response_final(request_id, qos).encode_to_vec(),
                    "{request_id} {qos:?}"
                );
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
            interest_exact(9, InterestKinds::TOKENS, true, true, Some((5, Some("a/b"))))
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
                one_kind(&final_reply_declaration(42)).0,
            ),
            (
                LentDeclaration::SubscriberReply {
                    interest_id: 1 << 40,
                    subscriber_id: 9,
                    keyexpr: "demo/s",
                },
                one_kind(&subscriber_reply_declaration(1 << 40, 9, "demo/s").unwrap()).0,
            ),
            (
                LentDeclaration::Subscriber {
                    id: 300,
                    mapping_id: 5,
                    suffix: Some("demo/s"),
                },
                one_kind(&subscriber_declaration(300, 5, Some("demo/s")).unwrap()).0,
            ),
        ];
        for (declaration, expected) in &cases {
            let bytes = written_by(declaration).expect("written");
            assert_eq!(&bytes, expected);
            assert_eq!(declaration.encoded_len(), bytes.len());
            assert_eq!(declaration.qos(), QOS_DECLARE);
        }
        #[cfg(feature = "liveliness-token")]
        {
            let reply = LentDeclaration::TokenReply {
                token_id: 3,
                keyexpr: "demo/t",
                interest_id: 42,
            };
            assert_eq!(
                written_by(&reply).expect("written"),
                one_kind(&token_reply_declaration(3, "demo/t", 42).unwrap()).0
            );
            assert_eq!(reply.qos(), QosLevel::DEFAULT);
        }
        let past = "k".repeat(usize::from(u16::MAX) + 1);
        let refused = LentDeclaration::SubscriberReply {
            interest_id: 1,
            subscriber_id: 2,
            keyexpr: &past,
        };
        assert_eq!(refused.encoded_len(), 0);
        let mut sink = Vec::new();
        assert!(refused
            .write_wire(&mut crate::tx_buf::TxSink::new(&mut sink))
            .is_err());
    }

    /// What is written decodes to the message it describes, field by field, and
    /// not merely to the same bytes as the builder: the id, the keyexpr the peer
    /// resolves, the completeness it reads off the info extension, and the QoS of
    /// the envelope.
    #[test]
    fn what_is_written_decodes_to_the_message_it_describes() {
        use wz_codecs::declare::DeclareOwnedVariant;
        use wz_codecs::lent::{Declare as DeclareView, Interest as InterestView};
        let declare = declare_queryable(4, 9, Some("q/k"), QueryableInfo::local(true)).unwrap();
        let bytes = declare.encode_to_vec();
        let mut cursor = sce_forge_runtime::codec::SceCursor::new(&bytes);
        let decoded = DeclareView::decode(&mut cursor)
            .expect("decodes")
            .try_into_owned_in::<crate::transport_profile::TransportStorage>()
            .expect("owns");
        assert_eq!(decoded.interest_id, None);
        assert_eq!(
            crate::declare_ext_qos::read_declare_qos(&decoded),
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
            crate::queryable_info::read_queryable_info(queryable.extensions.as_deref()).complete,
            "the completeness rides the info extension"
        );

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
        let keyexpr = body.keyexpr.as_ref().expect("a keyexpr");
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
        assert!(declare_subscriber(1, 0, Some(&at_bound)).is_ok());
        let refused = Some(CodecError::LengthOutOfRange);
        assert_eq!(declare_subscriber(1, 0, Some(&past_bound)).err(), refused);
        assert_eq!(
            declare_queryable(1, 0, Some(&past_bound), QueryableInfo::DEFAULT).err(),
            refused
        );
        assert_eq!(declare_token(1, 0, Some(&past_bound)).err(), refused);
        assert_eq!(
            declare_kexpr(
                core::num::NonZero::<crate::wire_id::ExprId>::MIN,
                &past_bound
            )
            .err(),
            refused
        );
        assert_eq!(
            declare_token_nonlocal(1, 3, Some(&past_bound)).err(),
            refused
        );
        assert_eq!(declare_token_reply(1, &past_bound).err(), refused);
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
            refused
        );
        // No suffix at all is not a refusal.
        assert!(declare_subscriber(1, 5, None).is_ok());
    }
}
