// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! Shared `ext_keyexpr` declaration-extension codec — the SSOT for the
//! `_z_decl_ext_keyexpr` keyexpr extension a SOURCED `UndeclareSubscriber`
//! carries (P4 routing, c3c-3 debt A1 — subscription lifecycle).
//!
//! zenoh identifies a SOURCED subscription by its KEYEXPR, not a `SubscriberId`
//! (`id == 0`, "Sourced subscriptions do not use ids" — zenoh
//! `zenoh/src/net/routing/hat/peer/pubsub.rs` @ `fn sourced_subscribers`, and its
//! forget twin). The `DeclareSubscriber`
//! carries the keyexpr in its body `wire_expr`; the `UndeclareSubscriber` —
//! whose body is only `{ id }` — carries it in the optional `ext_wire_expr`
//! extension (zenoh `UndeclareSubscriber { id, ext_wire_expr }`), so a transit
//! linkstate peer can resolve WHICH interest to withdraw. This module is the
//! build / read seam for that one extension.
//!
//! Wire (zenoh-pico `_z_decl_ext_keyexpr_encode`,
//! `src/protocol/codec/declarations.c:38-50`): a ZBuf-encoded ext entry, header
//! `ENC_ZBUF (0x40) | FLAG_M (0x10) | id (0x0f) = 0x5f` (plus `FLAG_Z (0x80)`
//! when another ext follows), whose ZBuf body is
//! `[inner_header | id VLE | suffix bytes]` with
//! `inner_header = (is_local ? 2 : 0) | (has_suffix ? 1 : 0)`. The wz ext-entry
//! ZBUF arm carries the body as opaque bytes — the established wz extension
//! pattern (qos / timestamp / attachment all host-interpret their ZBuf body,
//! mirroring zenoh-pico's `_z_..._decode_extensions` callbacks); this module
//! builds / parses those bytes host-side.
//!
//! MVP scope (honest): LITERAL keyexpr only (mapping id 0 + suffix, is_local),
//! matching the rest of the linkstate-peer HAT (literal-only, exact-match). An
//! aliased (`id != 0`) keyexpr — a multi-byte inner id VLE — reads back as
//! `None`, the same tracked deferral as the data / declare `literal_keyexpr`
//! seams. The keyexpr length is NOT capped: this module is gated on `alloc`,
//! where the SCE owned `SceBytes` carrier is an unbounded `Vec<u8>` (R311nq);
//! the `ExtZbuf` `0x20`-element const is the NO-alloc `heapless` bound only,
//! which this full-node routing module never instantiates. `build` stays
//! fallible purely by `owned_bytes`'s profile-generic signature.

#[cfg(feature = "alloc")]
use alloc::string::String;
#[cfg(feature = "alloc")]
use alloc::vec::Vec;

#[cfg(feature = "alloc")]
use sce_forge_runtime::codec::CodecError;
#[cfg(feature = "alloc")]
use wz_codecs::ext_entry::{ExtEntryOwned, ExtEntryOwnedVariant};
#[cfg(feature = "alloc")]
use wz_codecs::ext_zbuf::ExtZbufOwned;

use crate::ext_nodeid::{EXT_ENC_ZBUF, EXT_FLAG_M};
use crate::ext_view::ExtEntryView;
use crate::vle::read_vle_u64;
use crate::wireexpr_resolve::MappingSpaces;
use wz_codecs::wire_expr_ext::WireExprExtView;

/// The `ext_keyexpr` extension id — zenoh `_z_decl_ext_keyexpr`, ext id `0x0f`.
pub const KEYEXPR_EXT_ID: u8 = 0x0f;
/// The `ext_keyexpr` header with no further extension following:
/// `id (0x0f) | M (0x10) | ZBuf (0x40)` = `0x5f`. The chain-continuation
/// `FLAG_Z` (0x80) is layered on by [`apply_chain_z_bits`](crate::ext_nodeid::apply_chain_z_bits) when the
/// entry is not the last in a chain — the shared per-entry `Z` SSOT.
pub const KEYEXPR_EXT_HEADER: u8 = KEYEXPR_EXT_ID | EXT_FLAG_M | EXT_ENC_ZBUF;

/// Inner-body flag (zenoh `_z_wireexpr_is_local`): the keyexpr was rooted in the
/// SENDER's own mapping table. A freshly built literal keyexpr (mapping 0) is
/// local.
pub(crate) const INNER_IS_LOCAL: u8 = 0x02;
/// Inner-body flag (zenoh `kelen != 0`): a suffix string follows the id.
pub(crate) const INNER_HAS_SUFFIX: u8 = 0x01;

/// Build the `ext_keyexpr` extension entry for a LITERAL keyexpr — the keyexpr
/// a sourced `UndeclareSubscriber` retracts. Mirrors zenoh-pico
/// `_z_decl_ext_keyexpr_encode` for a local literal (mapping id 0): the ZBuf
/// body is `[inner_header | VLE(0) | suffix bytes]`. Fallible only by the
/// profile-generic `owned_bytes` signature; on the `alloc` carrier this module
/// is gated to, the owned ZBuf is unbounded (R311nq `SceBytes`), so a literal
/// keyexpr is never length-rejected.
#[cfg(feature = "alloc")]
pub fn build_ext_keyexpr(literal: &str) -> Result<ExtEntryOwned, CodecError> {
    build_ext_wireexpr(0, literal)
}

/// Build the `ext_keyexpr` extension entry for a key named through the SENDER's
/// own mapping table — `mapping_id` (0 for none) plus `suffix`.
///
/// The general form [`build_ext_keyexpr`] is the `mapping_id == 0` case of:
/// zenoh-pico's `_z_decl_ext_keyexpr_encode` writes
/// `[inner_header | VLE(id) | suffix]` for whatever wire expression it is
/// handed, and `_z_liveliness_send_undeclare_token` hands it the token's
/// ALIASED key (`vendor/zenoh-pico/src/net/liveliness.c` @
/// `_z_declaration_t declaration = _z_make_undecl_token(id, &wireexpr);`). So a
/// token declared on an id retracts on that id, and the body is two bytes —
/// `[is_local, id]` — when the declaration covers the whole key and the suffix
/// is empty. `has_suffix` follows the suffix, as upstream's `kelen != 0` does.
#[cfg(feature = "alloc")]
pub fn build_ext_wireexpr(
    mapping_id: crate::wire_id::ExprId,
    suffix: &str,
) -> Result<ExtEntryOwned, CodecError> {
    let body = ext_wireexpr_body(mapping_id, suffix);
    let value_len = body.len() as u64;
    // alloc carrier: `owned_bytes` is the unbounded `SceBytes` Vec (R311nq), so
    // no length cap; the `?` covers only the profile-generic signature.
    let value = crate::codec_owned::owned_bytes(&body)?;
    Ok(ExtEntryOwned {
        header: KEYEXPR_EXT_HEADER,
        body: ExtEntryOwnedVariant::CodecZenohExtZbuf(ExtZbufOwned { value_len, value }),
    })
}

/// The `ZBuf` body of the extension [`build_ext_wireexpr`] makes, `[inner header | VLE(id) |
/// suffix]`, on the heap: [`ext_wireexpr_body_into`]'s bytes.
#[cfg(feature = "alloc")]
pub fn ext_wireexpr_body(mapping_id: crate::wire_id::ExprId, suffix: &str) -> Vec<u8> {
    // The header, an id of at most ten VLE bytes, and the suffix: the body always fits.
    let mut body = alloc::vec![0u8; suffix.len().saturating_add(11)];
    let len = ext_wireexpr_body_into(mapping_id, suffix, &mut body).unwrap_or(0);
    body.truncate(len);
    body
}

/// The `ZBuf` body of the extension `build_ext_wireexpr` makes, `[inner header | VLE(id) |
/// suffix]`, written into `out`: how many bytes it took, or `None` when `out` is too short for
/// it. The one writer of the body: the owned entry's (`ext_wireexpr_body`) and a retraction
/// written from its parts into storage of its own (`crate::lent_control`) are its bytes.
pub fn ext_wireexpr_body_into(
    mapping_id: crate::wire_id::ExprId,
    suffix: &str,
    out: &mut [u8],
) -> Option<usize> {
    let has_suffix = if suffix.is_empty() {
        0
    } else {
        INNER_HAS_SUFFIX
    };
    // Laid out over the session's one sink, whose VLE is the one every codec writer laid out
    // over it writes.
    let room = out.len();
    let mut body = crate::lent_layout::Layout::window(out);
    body.byte(INNER_IS_LOCAL | has_suffix);
    body.vle(u64::from(mapping_id));
    body.bytes(suffix.as_bytes());
    let left = body.left()?;
    Some(room.wrapping_sub(left))
}

/// The key an undeclaration names in its `ext_keyexpr` extension: its id (0 for a literal), the space
/// the id is of, and its suffix, as the wire holds them. What every reader of the
/// extension reads, whichever form it came in: the body a view kept, read once by its codec
/// ([`Self::kept`]), or the entry of an owned chain ([`Self::of_chain`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ExtKeyexpr<'a> {
    id: crate::wire_id::ExprId,
    /// Whether the id is of the sender's space (`M=1`), or of its reader's.
    senders: bool,
    /// `None` where the body says that no suffix follows its id.
    suffix: Option<&'a [u8]>,
}

impl<'a> ExtKeyexpr<'a> {
    /// The key of the extension an undeclaration's view kept as its read judged it.
    pub fn kept(ext: &WireExprExtView<'a>) -> Self {
        Self {
            id: ext.expr.scope,
            senders: ext.expr.flags & INNER_IS_LOCAL != 0,
            suffix: ext
                .expr
                .suffix
                .as_option()
                .map(|suffix| suffix.into_inner().as_slice()),
        }
    }

    /// The key the `ext_keyexpr` entry of a chain names, or `None` for a chain without one, an
    /// entry that is not a plain `ZBuf`, or a body that ends inside its id. The id is narrowed to
    /// an `ExprId` as upstream narrows it ([`crate::wire_id::declared_expr_id`]).
    ///
    /// The entry is told by its identity, the header without the chain flag, as
    /// upstream tells it (`ext::WireExprExt::ID`): a ZBuf of the same id that is not
    /// mandatory is another extension. A repeated one is read by its last entry, as
    /// upstream's undeclaration decoders read it
    /// (`commons/zenoh-codec/src/network/declare.rs` @ `ext_wire_expr = we;`), which
    /// is the one rule every reader of a received chain picks an entry by
    /// ([`crate::ext_view::last_by_eid`]), and the one a view keeps an entry by.
    pub fn of_chain<E: ExtEntryView>(exts: Option<&'a [E]>) -> Option<Self> {
        let body = crate::ext_view::last_by_eid(exts?, KEYEXPR_EXT_HEADER)?.plain_zbuf()?;
        let (&inner_header, rest) = body.split_first()?;
        let (id, consumed) = read_vle_u64(rest)?;
        let behind = rest.get(consumed..)?;
        Some(Self {
            id: crate::wire_id::declared_expr_id(id),
            senders: inner_header & INNER_IS_LOCAL != 0,
            suffix: (inner_header & INNER_HAS_SUFFIX != 0).then_some(behind),
        })
    }

    /// The key `key` said whole.
    pub(crate) fn whole(key: &'a str) -> Self {
        Self {
            id: 0,
            senders: false,
            suffix: Some(key.as_bytes()),
        }
    }

    /// The key it names in `spaces` as its two texts on end
    /// ([`ViewedParts::named`](crate::wireexpr_resolve::ViewedParts::named)).
    pub(crate) fn named<'k, PS: crate::bounded::Storage, OS: crate::bounded::Storage>(
        self,
        spaces: &MappingSpaces<'k, PS, OS>,
    ) -> Option<(&'k str, &'a str)> {
        let (senders, id, suffix) = self.parts()?;
        crate::wireexpr_resolve::ViewedParts {
            id,
            suffix: Some(suffix),
            senders,
        }
        .named(spaces)
    }

    /// Whether it is named by an id of its reader's space.
    pub fn names_ours(&self) -> bool {
        self.id != 0 && !self.senders
    }

    /// Whether the id is of the sender's space, the id, and the suffix, empty for none; `None` for a
    /// suffix that is not text: for a reader that keeps the parts and resolves them later
    /// (`crate::wireexpr_resolve::resolve_parts_in`).
    pub fn parts(self) -> Option<(bool, crate::wire_id::ExprId, &'a str)> {
        Some((
            self.senders,
            self.id,
            core::str::from_utf8(self.suffix.unwrap_or_default()).ok()?,
        ))
    }
}

/// Read the LITERAL keyexpr from an `ext_keyexpr` extension in `exts`. `None`
/// when absent, when the entry is not a ZBuf body, or when the keyexpr is
/// aliased (a non-zero inner mapping id) rather than a literal — the
/// linkstate-peer HAT is literal-only here, the same deferral as the data /
/// declare literal seams. Borrows the suffix out of the ext body (no
/// allocation). The alias-capable superset is [`resolve_ext_keyexpr`]. Heap profile
/// only: it reads the owned chain, a `Vec`.
#[cfg(feature = "alloc")]
pub fn read_ext_keyexpr(exts: Option<&[ExtEntryOwned]>) -> Option<&str> {
    match ExtKeyexpr::of_chain(exts)? {
        ExtKeyexpr {
            id: 0,
            suffix: Some(suffix),
            ..
        } => core::str::from_utf8(suffix).ok(),
        // no suffix, or an aliased mapping id → literal-only defer
        _ => None,
    }
}

/// R2220 — rewrite the LITERAL a `ext_keyexpr` entry carries, in place.
///
/// The write twin of [`read_ext_keyexpr`], and it exists for exactly one caller:
/// the namespace EGRESS decorator, which must prefix the keyexpr an
/// `UndeclareQueryable` retracts, because upstream does
/// (`handle_namespace_egress(&mut m.ext_wire_expr.wire_expr, false)`, zenoh
/// `net/routing/namespace.rs:71-73`).
///
/// Only the ZBuf BODY is replaced; the entry keeps its own `header` verbatim and
/// its position in the vec. That is what makes this chain-safe without knowing
/// anything about the chain: the per-entry `Z` continuation bit lives in that
/// header ([`crate::ext_nodeid::apply_chain_z_bits`] owns it), so rewriting the
/// body cannot make a terminal entry look like a continued one or the reverse.
///
/// `Ok(false)` when there is nothing to rewrite — no `ext_keyexpr` entry, a
/// non-ZBuf body, or an ALIASED keyexpr. That is exactly the population
/// [`read_ext_keyexpr`] answers `None` for, and it is upstream's own
/// no-op condition too: an already-optimized keyexpr carries its namespace from
/// the declaration that defined it, so `handle_namespace_egress` leaves it alone.
#[cfg(feature = "alloc")]
pub fn set_ext_keyexpr_literal(
    exts: &mut Vec<ExtEntryOwned>,
    literal: &str,
) -> Result<bool, CodecError> {
    // The entry rewritten is the one every reader reads, the last of its identity
    // (`crate::ext_view::last_index_by_eid`), so the peer the rewritten chain
    // goes to reads the rewritten literal.
    let Some(index) = crate::ext_view::last_index_by_eid(exts.as_slice(), KEYEXPR_EXT_HEADER)
    else {
        return Ok(false);
    };
    // The literal gate is `read_ext_keyexpr`'s rather than a second copy of it:
    // an aliased id has no literal to rewrite. Both select the entry by the same
    // rule, so they cannot be looking at different ones.
    if read_ext_keyexpr(Some(exts.as_slice())).is_none() {
        return Ok(false);
    }
    let Some(entry) = exts.get_mut(index) else {
        return Ok(false);
    };
    if !matches!(entry.body, ExtEntryOwnedVariant::CodecZenohExtZbuf(_)) {
        return Ok(false);
    }
    entry.body = build_ext_keyexpr(literal)?.body;
    Ok(true)
}

/// Resolve the keyexpr an `ext_keyexpr` extension carries against a peer mapping
/// `table` (c3c-3 B1b) — the
/// [`resolve_wireexpr`](crate::wireexpr_resolve::resolve_wireexpr) analogue for
/// the `UndeclareSubscriber` ext form. `id == 0` is the literal suffix verbatim;
/// `id != 0` is the key the space its mapping bit names holds under it, with the suffix after it, by
/// the one rule of a message's wireexpr. `None` when the ext is absent / malformed,
/// or when an aliased id has no table entry (the peer referenced a mapping it
/// never declared on this link). Unlike [`read_ext_keyexpr`] (literal-only) this
/// resolves an ALIASED ext, so a transit linkstate peer can withdraw the right
/// interest for an aliased undeclare (the withdrawal twin of the declare side's
/// `resolve_wireexpr`).
///
/// `table` is the peer's table in whichever form the build keeps it: a plain
/// `&HashMap` (a router face), which holds no id of ours, or the [`MappingSpaces`] a session holds.
#[cfg(feature = "alloc")]
pub fn resolve_ext_keyexpr<'a, PS: crate::bounded::Storage, OS: crate::bounded::Storage>(
    exts: Option<&[ExtEntryOwned]>,
    table: impl Into<MappingSpaces<'a, PS, OS>>,
) -> Option<String> {
    let (senders, id, suffix) = ExtKeyexpr::of_chain(exts)?.parts()?;
    let spaces: MappingSpaces<'a, PS, OS> = table.into();
    crate::wireexpr_resolve::resolve_parts_in(senders, id, Some(suffix), spaces)
}

/// [`resolve_ext_keyexpr`] without a `String`: the answer is lent from the
/// extension (a literal) or composed in `out` (an alias plus its suffix), so a
/// session on the fixed backing resolves an undeclaration a peer sent without
/// touching the heap. [`KeyexprPastBound`](crate::wireexpr_resolve::KeyexprPastBound)
/// is the one answer a bounded buffer adds: the composed keyexpr does not fit.
/// Heap profile only: it reads the owned chain's entries; the borrowed chain's form is
/// [`resolve_ext_keyexpr_in`].
#[cfg(feature = "alloc")]
pub fn resolve_ext_keyexpr_into<'k, PS: crate::bounded::Storage, OS: crate::bounded::Storage>(
    exts: Option<&'k [ExtEntryOwned]>,
    table: impl Into<MappingSpaces<'k, PS, OS>>,
    out: &'k mut crate::wireexpr_resolve::KeyexprBuf,
) -> Result<Option<&'k str>, crate::wireexpr_resolve::KeyexprPastBound> {
    resolve_ext_keyexpr_in(ExtKeyexpr::of_chain(exts), table, out.into())
}

/// `resolve_ext_keyexpr_into` of the key an undeclaration names, whichever form of the
/// extension it was read from. The one body both forms resolve through.
pub fn resolve_ext_keyexpr_in<'k, PS: crate::bounded::Storage, OS: crate::bounded::Storage>(
    named: Option<ExtKeyexpr<'k>>,
    table: impl Into<MappingSpaces<'k, PS, OS>>,
    out: crate::wireexpr_resolve::KeyexprOut<'k>,
) -> Result<Option<&'k str>, crate::wireexpr_resolve::KeyexprPastBound> {
    let Some((senders, id, suffix)) = named.and_then(ExtKeyexpr::parts) else {
        return Ok(None);
    };
    crate::wireexpr_resolve::resolve_plain_parts(senders, id, Some(suffix), table.into(), out)
}

#[cfg(all(test, feature = "alloc"))]
mod tests {
    use super::*;

    /// The key an undeclaration's view keeps is the one a walk of its chain picks and the owned
    /// chain's reader reads: that of the last entry of the keyexpr identity, none for a chain
    /// without one, and none for a ZBuf of the same id that is not mandatory; an id alone and a
    /// suffix after an id read alike. Over the three undeclarations that name their key so. Turned
    /// red by a document that keeps the first entry of the identity, or keeps an entry by its id
    /// alone, and by a key read off the view with its id or its suffix left out.
    #[test]
    fn an_undeclarations_kept_key_is_the_walks() {
        use crate::ext_view::{last_by_eid_in, walked};
        use sce_forge_runtime::codec::SceCursor;
        const Z: u8 = 0x80;
        let key = |suffix: u8| {
            [
                KEYEXPR_EXT_HEADER,
                3,
                INNER_IS_LOCAL | INNER_HAS_SUFFIX,
                0,
                suffix,
            ]
        };
        let chained = |suffix: u8| {
            let mut entry = key(suffix);
            entry[0] |= Z;
            entry
        };
        // Whether the id is the sender's, the id and the suffix a kept key names.
        type Names = Option<(bool, u16, &'static str)>;
        // (the chain after the id, what the kept key names)
        let chains: [(alloc::vec::Vec<u8>, Names); 7] = [
            (vec![], None),
            (key(b'a').to_vec(), Some((true, 0, "a"))),
            (
                [&chained(b'a')[..], &key(b'b')[..]].concat(),
                Some((true, 0, "b")),
            ),
            (vec![KEYEXPR_EXT_ID | EXT_ENC_ZBUF, 1, 0], None),
            (
                [&chained(b'a')[..], &[0x0C][..]].concat(),
                Some((true, 0, "a")),
            ),
            // The id 300 alone, and with a suffix after it.
            (
                vec![KEYEXPR_EXT_HEADER, 3, INNER_IS_LOCAL, 0xAC, 0x02],
                Some((true, 300, "")),
            ),
            (
                vec![KEYEXPR_EXT_HEADER, 4, INNER_HAS_SUFFIX, 0xAC, 0x02, b'c'],
                Some((false, 300, "c")),
            ),
        ];
        let said = |named: Option<ExtKeyexpr<'_>>| {
            let (senders, id, suffix) = named?.parts()?;
            Some((senders, id, String::from(suffix)))
        };
        macro_rules! kept_and_walked {
            ($view:ty, $wire:expr) => {{
                let view = <$view>::decode(&mut SceCursor::new($wire)).expect("it reads");
                let walked =
                    last_by_eid_in(walked(view.extensions.as_option()), KEYEXPR_EXT_HEADER);
                (
                    said(view.wire_expr.as_option().map(ExtKeyexpr::kept)),
                    said(ExtKeyexpr::of_chain(
                        walked.as_ref().map(core::slice::from_ref),
                    )),
                )
            }};
        }
        let mut named = 0usize;
        for (chain, names) in &chains {
            for mid in [
                wz_codecs::wire_const::D_MID_UNDECL_SUBSCRIBER,
                wz_codecs::wire_const::D_MID_UNDECL_QUERYABLE,
                wz_codecs::wire_const::D_MID_UNDECL_TOKEN,
            ] {
                let header = if chain.is_empty() { mid } else { mid | Z };
                let wire = [&[header, 0x05][..], &chain[..]].concat();
                let (kept, walked) = match mid {
                    wz_codecs::wire_const::D_MID_UNDECL_SUBSCRIBER => kept_and_walked!(
                        wz_codecs::undecl_subscriber::UndeclSubscriberView<'_>,
                        &wire
                    ),
                    wz_codecs::wire_const::D_MID_UNDECL_QUERYABLE => kept_and_walked!(
                        wz_codecs::undecl_queryable::UndeclQueryableView<'_>,
                        &wire
                    ),
                    _ => kept_and_walked!(wz_codecs::undecl_token::UndeclTokenView<'_>, &wire),
                };
                assert_eq!(kept, walked, "{wire:02x?}");
                assert_eq!(
                    kept,
                    names.map(|(senders, id, suffix)| (senders, id, String::from(suffix))),
                    "{wire:02x?}"
                );
                named += usize::from(kept.is_some());
            }
        }
        assert_eq!(
            named, 15,
            "five chains name a key, in each of three undeclarations"
        );
    }

    /// The body written into storage of the caller's is the owned body's bytes, and storage one
    /// byte short of it takes none.
    #[cfg(feature = "alloc")]
    #[test]
    fn the_body_written_into_storage_is_the_owned_body_and_short_storage_takes_none() {
        let mut buf = [0u8; 32];
        let len = ext_wireexpr_body_into(300, "demo/k", &mut buf).expect("it fits");
        assert_eq!(&buf[..len], ext_wireexpr_body(300, "demo/k").as_slice());
        assert_eq!(
            ext_wireexpr_body_into(300, "demo/k", &mut buf[..len - 1]),
            None
        );
        let mut small = [0u8; 4];
        let len = ext_wireexpr_body_into(5, "", &mut small).expect("it fits");
        assert_eq!(&small[..len], ext_wireexpr_body(5, "").as_slice());
    }
    use alloc::vec;
    use hashbrown::HashMap;

    #[test]
    fn build_emits_pico_ext_keyexpr_shape() {
        let ext = build_ext_keyexpr("demo/sub").expect("build literal ext");
        // header = id 0x0f | M 0x10 | ZBuf 0x40 = 0x5f (terminal: chain-Z layered
        // on by apply_chain_z_bits only when another ext follows).
        assert_eq!(ext.header, 0x5f);
        let ExtEntryOwnedVariant::CodecZenohExtZbuf(z) = &ext.body else {
            panic!("ext_keyexpr must be a ZBuf-bodied ext");
        };
        // ZBuf body: inner_header 0x03 (local + suffix), VLE(id 0) = 0x00, then
        // the literal suffix bytes.
        let mut expected = vec![0x03u8, 0x00];
        expected.extend_from_slice(b"demo/sub");
        assert_eq!(z.value.as_slice(), expected.as_slice());
        assert_eq!(z.value_len, expected.len() as u64);
    }

    /// The keyexpr extension is told by its identity, `0x5F`
    /// (`zextzbuf!(0x0f, true)`), and not by the id field: upstream matches
    /// `iext::eid(ext)` against `WireExprExt::ID`
    /// (`commons/zenoh-codec/src/network/declare.rs` @ `ext::WireExprExt::ID => {`),
    /// so a ZBuf of id 15 with the mandatory bit clear is an unknown extension
    /// there. It is neither read nor rewritten, and the chain flag is no part of
    /// the identity.
    #[test]
    fn the_keyexpr_ext_is_told_by_its_identity_not_its_id() {
        use crate::ext_header::{lookalike_headers, EXT_FLAG_Z};
        let built = build_ext_keyexpr("demo/sub").unwrap();
        let mut chained = built.clone();
        chained.header |= EXT_FLAG_Z;
        assert_eq!(read_ext_keyexpr(Some(&[chained])), Some("demo/sub"));
        for header in lookalike_headers(KEYEXPR_EXT_HEADER).filter(|h| (h >> 5) & 3 == 2) {
            let mut look = built.clone();
            look.header = header;
            assert_eq!(
                read_ext_keyexpr(Some(&[look.clone()])),
                None,
                "{header:#04x} shares only the id with the keyexpr ext"
            );
            let mut exts = vec![look];
            assert_eq!(
                set_ext_keyexpr_literal(&mut exts, "other/key"),
                Ok(false),
                "{header:#04x} is not rewritten"
            );
        }
    }

    #[test]
    fn read_recovers_the_built_literal() {
        let ext = build_ext_keyexpr("demo/sub").unwrap();
        assert_eq!(read_ext_keyexpr(Some(&[ext])), Some("demo/sub"));
    }

    #[test]
    fn read_absent_or_other_ext_is_none() {
        assert_eq!(read_ext_keyexpr(None), None);
        // A non-keyexpr ext id (0x03 ext_nodeid-shaped) is skipped.
        let other = ExtEntryOwned {
            header: 0x33,
            body: ExtEntryOwnedVariant::CodecZenohExtZint(wz_codecs::ext_zint::ExtZint {
                value: 5,
            }),
        };
        assert_eq!(read_ext_keyexpr(Some(&[other])), None);
    }

    #[test]
    fn read_aliased_mapping_is_none_literal_only() {
        // An aliased keyexpr (inner mapping id != 0) is the literal-only MVP
        // deferral — read as None rather than mis-resolved.
        let aliased = ExtEntryOwned {
            header: KEYEXPR_EXT_HEADER,
            body: ExtEntryOwnedVariant::CodecZenohExtZbuf(ExtZbufOwned {
                value_len: 3,
                value: crate::codec_owned::owned_bytes(&[0x03, 0x07, b'x']).unwrap(),
            }),
        };
        assert_eq!(read_ext_keyexpr(Some(&[aliased])), None);
    }

    #[test]
    fn build_and_read_round_trip_a_long_keyexpr() {
        // The alloc owned carrier (SceBytes, R311nq) is unbounded, so a keyexpr
        // past the no-alloc 32-element heapless bound still round-trips — there
        // is no length cap on this full-node routing profile.
        let long = "x".repeat(45);
        let ext = build_ext_keyexpr(&long).expect("alloc carrier is unbounded");
        assert_eq!(read_ext_keyexpr(Some(&[ext])), Some(long.as_str()));
    }

    #[test]
    fn resolve_recovers_a_literal_with_an_empty_table() {
        // id == 0 resolves to the suffix verbatim, no table lookup (B1b).
        let ext = build_ext_keyexpr("demo/sub").unwrap();
        let table = HashMap::new();
        assert_eq!(
            resolve_ext_keyexpr(Some(&[ext]), &table),
            Some(String::from("demo/sub"))
        );
    }

    #[test]
    fn resolve_composes_an_aliased_ext_via_the_table() {
        // Aliased ext: inner_header 0x03 (local + suffix), VLE id 0x07, suffix "x".
        // table{7 -> "demo/"} resolves it to "demo/x" (table base + per-msg suffix).
        let aliased = ExtEntryOwned {
            header: KEYEXPR_EXT_HEADER,
            body: ExtEntryOwnedVariant::CodecZenohExtZbuf(ExtZbufOwned {
                value_len: 3,
                value: crate::codec_owned::owned_bytes(&[0x03, 0x07, b'x']).unwrap(),
            }),
        };
        let mut table = HashMap::new();
        table.insert(7u64, String::from("demo/"));
        assert_eq!(
            resolve_ext_keyexpr(Some(&[aliased]), &table),
            Some(String::from("demo/x"))
        );
    }

    #[test]
    fn resolve_an_unknown_alias_is_none() {
        // An aliased id with no table entry (never declared on this link) is None.
        let aliased = ExtEntryOwned {
            header: KEYEXPR_EXT_HEADER,
            body: ExtEntryOwnedVariant::CodecZenohExtZbuf(ExtZbufOwned {
                value_len: 3,
                value: crate::codec_owned::owned_bytes(&[0x03, 0x09, b'x']).unwrap(),
            }),
        };
        let table = HashMap::new();
        assert_eq!(resolve_ext_keyexpr(Some(&[aliased]), &table), None);
    }

    #[test]
    fn resolve_composes_a_multi_byte_aliased_ext() {
        // A multi-byte VLE inner id (129 = [0x81, 0x01]) resolves via the table —
        // the > 127 id path the single-byte tests never reached (M1).
        let aliased = ExtEntryOwned {
            header: KEYEXPR_EXT_HEADER,
            body: ExtEntryOwnedVariant::CodecZenohExtZbuf(ExtZbufOwned {
                value_len: 3,
                // [inner_header 0x02 (local, no suffix), VLE id 129 = 0x81 0x01].
                value: crate::codec_owned::owned_bytes(&[0x02, 0x81, 0x01]).unwrap(),
            }),
        };
        let mut table = HashMap::new();
        table.insert(129u64, String::from("demo/sub"));
        assert_eq!(
            resolve_ext_keyexpr(Some(&[aliased]), &table),
            Some(String::from("demo/sub"))
        );
    }

    /// Upstream reads the extension's scope as a plain `ExprLen`, which
    /// narrows: an id of `0x1_0007` names id 7, as it does there.
    #[test]
    fn an_ext_id_wider_than_the_scope_names_the_id_upstream_narrows_it_to() {
        let wide = ExtEntryOwned {
            header: KEYEXPR_EXT_HEADER,
            body: ExtEntryOwnedVariant::CodecZenohExtZbuf(ExtZbufOwned {
                value_len: 5,
                // [inner_header 0x03 (local + suffix), VLE 0x1_0007, "x"].
                value: crate::codec_owned::owned_bytes(&[0x03, 0x87, 0x80, 0x04, b'x']).unwrap(),
            }),
        };
        let mut table = HashMap::new();
        table.insert(7u64, String::from("demo/"));
        assert_eq!(
            resolve_ext_keyexpr(Some(&[wide]), &table),
            Some(String::from("demo/x"))
        );
    }

    #[test]
    fn resolve_a_truncated_id_vle_is_none() {
        // The inner-id VLE's continuation bit is set but the body ends -> the
        // shared decoder rejects it -> None (not a panic / wrong id).
        let truncated = ExtEntryOwned {
            header: KEYEXPR_EXT_HEADER,
            body: ExtEntryOwnedVariant::CodecZenohExtZbuf(ExtZbufOwned {
                value_len: 2,
                value: crate::codec_owned::owned_bytes(&[0x02, 0x81]).unwrap(),
            }),
        };
        let table = HashMap::new();
        assert_eq!(resolve_ext_keyexpr(Some(&[truncated]), &table), None);
    }

    /// An aliased `ext_keyexpr` (id 7, suffix `x`) whose mapping bit says the id is the sender's.
    fn aliased_ext() -> Vec<ExtEntryOwned> {
        vec![ExtEntryOwned {
            header: KEYEXPR_EXT_HEADER,
            body: ExtEntryOwnedVariant::CodecZenohExtZbuf(ExtZbufOwned {
                value_len: 3,
                value: crate::codec_owned::owned_bytes(&[0x03, 0x07, b'x']).unwrap(),
            }),
        }]
    }

    /// The own-space witness of this plane (R311y740). The extension's mapping bit names the
    /// PEER's table, so the discriminator is the collision: our
    /// space holds id 7 as `ours/` and the peer's holds it as `theirs/`, and a
    /// resolution that read OUR space would answer `ours/x` with confidence. Both
    /// forms read the peer's half.
    #[test]
    fn an_own_space_with_a_colliding_id_never_answers_the_ext_keyexpr() {
        let mut peer = HashMap::new();
        peer.insert(7u64, String::from("theirs/"));
        let mut own: HashMap<crate::wire_id::ExprId, String> = HashMap::new();
        own.insert(7, String::from("ours/"));
        let spaces = MappingSpaces::with_own(&peer, &own);
        let exts = aliased_ext();
        assert_eq!(
            resolve_ext_keyexpr(Some(&exts), spaces),
            Some(String::from("theirs/x")),
            "the extension reads the peer's table"
        );
        let mut out = crate::wireexpr_resolve::KeyexprBuf::new();
        assert_eq!(
            resolve_ext_keyexpr_into(Some(&exts), spaces, &mut out).expect("fits"),
            Some("theirs/x"),
            "so does the form that composes into a buffer"
        );
    }

    /// An `ext_keyexpr` whose mapping bit is clear names its key by an id of ours: our space's literal
    /// where the peer's holds another under the id, and nothing where ours holds none. Turned red by
    /// the bit not read (`ExtKeyexpr::senders`).
    #[test]
    fn an_ext_keyexpr_of_our_space_is_read_in_ours_and_never_in_the_peers() {
        let mut peer = HashMap::new();
        peer.insert(7u64, String::from("theirs/"));
        let mut own: HashMap<crate::wire_id::ExprId, String> = HashMap::new();
        let ours = |suffix: &[u8]| {
            let mut body = vec![u8::from(!suffix.is_empty()), 0x07];
            body.extend_from_slice(suffix);
            vec![ExtEntryOwned {
                header: KEYEXPR_EXT_HEADER,
                body: ExtEntryOwnedVariant::CodecZenohExtZbuf(ExtZbufOwned {
                    value_len: body.len() as u64,
                    value: crate::codec_owned::owned_bytes(&body).unwrap(),
                }),
            }]
        };
        let (with, alone) = (ours(b"x"), ours(b""));
        let read = |exts: &[ExtEntryOwned], own: &HashMap<crate::wire_id::ExprId, String>| {
            let spaces = MappingSpaces::with_own(&peer, own);
            let mut out = crate::wireexpr_resolve::KeyexprBuf::new();
            let copied = resolve_ext_keyexpr(Some(exts), spaces);
            let lent = resolve_ext_keyexpr_into(Some(exts), spaces, &mut out).expect("fits");
            assert_eq!(copied.as_deref(), lent, "both forms read it alike");
            copied
        };
        assert_eq!(read(&with, &own), None, "ours holds no such id");
        own.insert(7, String::from("ours/"));
        assert_eq!(read(&with, &own).as_deref(), Some("ours/x"));
        assert_eq!(read(&alone, &own).as_deref(), Some("ours/"));
    }

    /// The anti-vacuity twin: with no own space supplied the same fixture
    /// resolves the same peer literal, and with the peer's table empty and only
    /// our space holding the id it resolves NOTHING. The first shows the
    /// witness above does not depend on the own space; the second that the
    /// fixture would notice a read of it.
    #[test]
    fn without_an_own_space_the_ext_keyexpr_reads_the_same_peer_literal_and_never_ours() {
        let mut peer = HashMap::new();
        peer.insert(7u64, String::from("theirs/"));
        let exts = aliased_ext();
        assert_eq!(
            resolve_ext_keyexpr(Some(&exts), MappingSpaces::peer_only(&peer)),
            Some(String::from("theirs/x"))
        );
        let none = HashMap::new();
        let mut own: HashMap<crate::wire_id::ExprId, String> = HashMap::new();
        own.insert(7, String::from("ours/"));
        assert_eq!(
            resolve_ext_keyexpr(Some(&exts), MappingSpaces::with_own(&none, &own)),
            None,
            "an id only OUR space holds is not the peer's"
        );
    }
}
