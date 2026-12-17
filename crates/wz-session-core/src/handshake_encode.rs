// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! Outbound transport-handshake / close frame encoders.
//!
//! `encode_init` (InitSyn / InitAck), `encode_open` (OpenSyn / OpenAck)
//! and `encode_close` build the transport-message wire bytes for the
//! unicast session handshake and graceful close. Each whole message (header,
//! body, extension chain) is written by its document
//! (`sources/codecs/transport_{init,open,close}.scxml`), handed the body and
//! the chain where the sender holds them; the header's derived flags are the
//! document's, not this file's. The codec
//! bodies are verified byte-identical to zenoh-pico's `_z_init_encode` /
//! `_z_open_encode` / `_z_close_encode` by the Layer 3 wire-interop
//! tests (`crates/wz-integration-tests/tests/layer3_{init_body,open_body,close}.rs`).
//!
//! Hoisted from `wz-runtime-tokio::session_glue` so both runtime profiles
//! share one outbound handshake encode SSOT — the MCU `#![no_std]`
//! profile cannot depend on the tokio crate. Pure (no runtime / no
//! tokio); owned `Vec` output makes it the alloc-profile encoder
//! (gated at the `lib.rs` module declaration). Semantically distinct
//! from `frame_encode` (which is the `T_MID_FRAME` data-plane envelope).

// Vec backs the heap wrappers of the codec-body encoders; `encode_keep_alive`
// (transport-keepalive) writes one byte into an array, so a keepalive-only
// subset must not carry the unused imports (CI denies warnings). `VecSink`
// is the heap `encode_close`'s alone: Init and Open are written through the
// buffer seam (`encode_init_into` / `encode_open_into`) whatever the buffer is.
#[cfg(all(
    feature = "alloc",
    any(
        feature = "codec-init-body",
        feature = "codec-open-body",
        feature = "codec-close"
    )
))]
use alloc::vec::Vec;

#[cfg(all(feature = "alloc", feature = "codec-close"))]
use sce_forge_runtime::codec::VecSink;
#[cfg(feature = "codec-init-body")]
use wz_codecs::whatami::WhatAmI;
use wz_codecs::wire_const;

/// The chain a handshake writer is handed: a slice, or a staged fixed chain.
#[cfg(any(feature = "codec-init-body", feature = "codec-open-body"))]
pub use crate::ext_chain::{ChainIter, ChainRef};
#[cfg(any(feature = "codec-init-body", feature = "codec-open-body"))]
use crate::session_init_params::SessionInitParams;
// The `_into` encoders write through the buffer seam, which every one of them
// reaches with `append_byte` and a sink over it. `TxBuf` is needed for the
// method call only when `EncodeBuf` is a concrete type (no lending); on a
// `dyn TxBuf` the methods resolve without the import.
#[cfg(any(feature = "codec-init-body", feature = "codec-open-body"))]
use crate::transport_profile::ExtEntryOwned;
#[cfg(any(
    feature = "codec-init-body",
    feature = "codec-open-body",
    feature = "codec-close"
))]
#[allow(unused_imports)]
use crate::tx_buf::{TxBuf, TxSink};
// Every handshake and close message is laid out over the session's one sink and stored by its one
// store, so the codec's writers of them are the layout's instances and no transmit sink is made a
// trait object of the codec.
#[cfg(any(
    feature = "codec-init-body",
    feature = "codec-open-body",
    feature = "codec-close"
))]
use crate::lent_layout::{store_tx, Layout};
#[cfg(any(
    feature = "codec-init-body",
    feature = "codec-open-body",
    feature = "codec-close"
))]
use sce_forge_runtime::codec::CodecError;

#[cfg(all(feature = "alloc", feature = "codec-close"))]
use wz_codecs::close::Close;
#[cfg(feature = "codec-close")]
use wz_codecs::close::CloseParts;
#[cfg(feature = "codec-init-body")]
use wz_codecs::init_body::{InitBodyParts, InitBodyS};
#[cfg(feature = "codec-open-body")]
use wz_codecs::open_body::OpenBodyParts;
#[cfg(feature = "codec-close")]
use wz_codecs::transport_close::{TransportCloseParts, TransportCloseSource, TransportCloseWire};
#[cfg(feature = "codec-init-body")]
use wz_codecs::transport_init::{TransportInitParts, TransportInitSource, TransportInitWire};
#[cfg(feature = "codec-open-body")]
use wz_codecs::transport_open::{TransportOpenParts, TransportOpenSource, TransportOpenWire};

#[cfg(any(feature = "codec-init-body", feature = "codec-open-body"))]
use sce_forge_runtime::codec::Bytes;
#[cfg(any(
    feature = "codec-init-body",
    feature = "codec-open-body",
    feature = "codec-close"
))]
use sce_forge_runtime::codec::{Bounded, FrameSlice};
#[cfg(any(
    feature = "codec-init-body",
    feature = "codec-open-body",
    feature = "codec-close"
))]
use wz_codecs::ext_entry::ExtEntryParts;

/// Build the wire bytes for an Init frame (InitSyn if `is_ack==false`,
/// InitAck if `is_ack==true`). The codec body is the wz `InitBody`,
/// verified byte-identical to zenoh-pico's `_z_init_encode` by
/// `crates/wz-integration-tests/tests/layer3_init_body.rs`. The
/// transport-message header is one byte: `(flags) | T_MID_INIT`.
#[cfg(all(feature = "alloc", feature = "codec-init-body"))]
pub fn encode_init(
    params: &SessionInitParams,
    is_ack: bool,
    extensions: &[ExtEntryOwned],
    cookie_override: Option<&[u8]>,
) -> Result<Vec<u8>, CodecError> {
    encode_init_with_caps(
        params,
        InitCaps::of(params),
        is_ack,
        extensions.into(),
        cookie_override,
    )
}

/// [`encode_init`] advertising `caps` rather than what `params` says as it
/// stands: the session's sender, whose advertisement is also capped by what
/// its link can receive (`SessionLinkActions::own_batch_advertisement`).
#[cfg(all(feature = "alloc", feature = "codec-init-body"))]
pub fn encode_init_with_caps(
    params: &SessionInitParams,
    caps: InitCaps,
    is_ack: bool,
    extensions: ChainRef<'_>,
    cookie_override: Option<&[u8]>,
) -> Result<Vec<u8>, CodecError> {
    // No reservation up front: the body is built inside `encode_init_into`, and
    // the codec's largest frame is no bound worth reserving, since a cookie may
    // be as long as upstream's u16 length lets it be. The vector grows to the
    // frame; a handshake is a few of these per session.
    let mut wire = Vec::new();
    crate::tx_buf::over_vec(&mut wire, |buf| {
        encode_init_into(buf, params, caps, is_ack, extensions, cookie_override)
    })?;
    Ok(wire)
}

/// The sizes an Init message advertises: the `sn_res` pair and the batch size.
///
/// Separate from [`SessionInitParams`] because the InitAck advertises the
/// SMALLER of this node's and the peer's (`InitAck.size <= InitSyn.size`, the
/// wire-spec invariant `SessionLinkActions::init_ack_params` enforces), and a
/// sender that had to clone the whole parameter bundle to say a different
/// number would copy a zid, a cookie and a signing key to do it. Naming the
/// three numbers lets the encoder read the bundle where it is.
#[cfg(feature = "codec-init-body")]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct InitCaps {
    /// `SessionInitParams::seq_num_res`: the frame sequence-number resolution.
    pub seq_num_res: u8,
    /// `SessionInitParams::req_id_res`: the request-id resolution.
    pub req_id_res: u8,
    /// The batch size on the wire, never the internal `0` = "unset" sentinel.
    pub batch_size: u16,
}

#[cfg(feature = "codec-init-body")]
impl InitCaps {
    /// What `params` advertises as it stands, as an InitSyn does.
    pub fn of(params: &SessionInitParams) -> Self {
        Self {
            seq_num_res: params.seq_num_res.wire_code(),
            req_id_res: params.req_id_res,
            // R311kj — the wire NEVER carries the internal 0 = "unset"
            // sentinel (a pico peer would adopt it and size a 0-byte TX
            // wbuf); the effective accessor is the advertisement SSOT.
            batch_size: params.effective_batch_size(),
        }
    }
}

/// `encode_init` into a buffer the caller chose: a heap `Vec` (what
/// `encode_init` passes) or the slot a link lent, so the frame is written once
/// where it will be sent and nothing is allocated to build it.
///
/// The whole message is written by its document (`sources/codecs/transport_init.scxml`):
/// the body is the codec's BORROWED view over the parameters' own zid and the
/// cookie, not an owned copy of either, the extension chain is read where it is
/// held, and the header's A, S and Z flags are derived from what is presented. A
/// buffer that cannot hold the frame refuses with `BufferOverflow` and keeps the
/// bytes it was given; the caller discards the buffer, or rolls back with
/// `TxBuf::truncate`.
///
/// `caps` is what the message advertises ([`InitCaps::of`] for an InitSyn, the
/// peer-capped value for an InitAck). The cookie rules are those of
/// `encode_init`'s: an InitSyn never carries one, an InitAck carries
/// `cookie_override` or, without one, the parameters' own.
#[cfg(feature = "codec-init-body")]
// Out of line: every Init send writes through this one body (`encode_init` and the lend-only
// send alike).
#[inline(never)]
pub fn encode_init_into(
    buf: &mut crate::tx_buf::EncodeBuf<'_>,
    params: &SessionInitParams,
    caps: InitCaps,
    is_ack: bool,
    extensions: ChainRef<'_>,
    cookie_override: Option<&[u8]>,
) -> Result<(), CodecError> {
    let region = region_name(params)?;
    let tail = region.as_ref().map(region_entry);
    with_parts(extensions, tail, |parts| {
        write_init(buf, params, caps, is_ack, parts, cookie_override)
    })
}

/// [`encode_init_into`] for a build that stages no handshake extension (`ext_chain`): the
/// chain is the patch level this node announces, [`crate::extpatch::CURRENT_PATCH`], the digest
/// of the build's key table where it has one, and the region name after them, presented from the
/// parameters with no chain held for them. The bytes are those [`encode_init_into`] writes for
/// the chain a session's Init roles start with ([`crate::extpatch::encode_patch_ext`], then
/// `crate::extkeytable::encode_key_table_ext` of the build's digest), which is what such a build
/// staged on both Init roles.
#[cfg(any(
    all(
        not(wz_ext_chains),
        feature = "storage-profile",
        feature = "session-unicast",
        feature = "codec-init-body",
        feature = "session-unicast-open"
    ),
    all(
        test,
        feature = "alloc",
        feature = "codec-init-body",
        feature = "codec-open-body"
    )
))]
pub(crate) fn encode_init_patch_into(
    buf: &mut crate::tx_buf::EncodeBuf<'_>,
    params: &SessionInitParams,
    caps: InitCaps,
    is_ack: bool,
    cookie_override: Option<&[u8]>,
) -> Result<(), CodecError> {
    let level = wz_codecs::ext_zint::ExtZintParts {
        value: u64::from(crate::extpatch::CURRENT_PATCH),
    };
    let patch = ExtEntryParts {
        header: crate::extpatch::PATCH_EXT_ID | crate::ext_header::EXT_ENC_Z64,
        body: wz_codecs::ext_entry::ExtEntryPartsBody::CodecZenohExtZint(level),
    };
    let region = region_name(params)?;
    // The digest of the build's key table follows the patch level, as a staged chain holds it
    // (`crate::extkeytable`).
    #[cfg(feature = "static-key-ids")]
    if let Some(table) = crate::extkeytable::own_entry_parts() {
        return match region.as_ref().map(region_entry) {
            Some(region) => write_init(
                buf,
                params,
                caps,
                is_ack,
                &[patch, table, region],
                cookie_override,
            ),
            None => write_init(buf, params, caps, is_ack, &[patch, table], cookie_override),
        };
    }
    match region.as_ref().map(region_entry) {
        Some(region) => write_init(buf, params, caps, is_ack, &[patch, region], cookie_override),
        None => write_init(buf, params, caps, is_ack, &[patch], cookie_override),
    }
}

/// The region name this node is configured with, as the body its entry is written from. It is
/// the node's configuration, not a staged entry: it is presented after the chain because its id
/// (0x8) is the largest an Init carries, and the extension writer sets the continuation bit of
/// whatever entry precedes it.
#[cfg(feature = "codec-init-body")]
fn region_name(params: &SessionInitParams) -> Result<Option<Bytes<'_, 4294967295>>, CodecError> {
    params
        .region
        .as_ref()
        .map(|name| Bytes::try_from(name.as_str().as_bytes()))
        .transpose()
}

/// The region name's entry ([`region_name`]), the last of an Init's chain.
#[cfg(feature = "codec-init-body")]
fn region_entry<'e>(name: &'e Bytes<'e, 4294967295>) -> ExtEntryParts<'e> {
    ExtEntryParts {
        header: crate::extregion::REGION_NAME_EXT_HEADER,
        body: wz_codecs::ext_entry::ExtEntryPartsBody::CodecZenohExtZbuf(
            wz_codecs::ext_zbuf::ExtZbufParts {
                value: Bounded::lent(name),
            },
        ),
    }
}

/// The Init with `chain` as its extensions, written by its document into `buf`.
#[cfg(feature = "codec-init-body")]
fn write_init(
    buf: &mut crate::tx_buf::EncodeBuf<'_>,
    params: &SessionInitParams,
    caps: InitCaps,
    is_ack: bool,
    chain: &[ExtEntryParts<'_>],
    cookie_override: Option<&[u8]>,
) -> Result<(), CodecError> {
    let message = init_message(params, caps, is_ack, chain, cookie_override)?;
    let parts = TransportInitParts::of(&message);
    store_tx(&mut TxSink::new(&mut *buf), true, &|out: &mut Layout<
        '_,
    >| {
        let Ok(()) = TransportInitWire::encode_form(&parts, out);
        Ok(())
    })
}

/// What a lend-only handshake send asks its link to lend: the most an Init or an Open can be on
/// the wire, so each is written once into the slot, with nothing measured first. Every transport
/// message travels in one batch, and the widest batch the wire frames is upstream's
/// `BatchSize::MAX` ([`crate::session_init_params::RX_BUFFER_SIZE`]): the Init body's own codec
/// bound (`InitBody::MAX_ENCODED_BYTES`, a cookie of a u16 length) is past it, and an Open body
/// has no bound of its own. A link lends up to this much
/// ([`crate::link::BoxedLinkDriver::tx_lend`]); a message longer than the slot it lent is
/// refused by the write.
#[cfg(feature = "tx-lend-only")]
pub const HANDSHAKE_LEND_WANT: usize = crate::session_init_params::RX_BUFFER_SIZE;

/// The extension chain of a transport message as its document is handed it: the
/// entries a sender holds, read where they are, each presented as the parts the
/// chains of every other message the session writes are presented as
/// (`ExtEntryParts`), so one compiled extension writer serves them all. No entry
/// is no chain, so the encode clears the header's Z flag; it sets each entry's own
/// Z but the last's, whatever the held header says.
#[cfg(any(feature = "codec-init-body", feature = "codec-open-body"))]
struct HeldChain<'e>(Option<Bounded<FrameSlice<'e, ExtEntryParts<'e>>, { usize::MAX }, 1>>);

#[cfg(any(feature = "codec-init-body", feature = "codec-open-body"))]
impl<'e> HeldChain<'e> {
    fn of(entries: &'e [ExtEntryParts<'e>]) -> Self {
        Self(Bounded::new(FrameSlice::new(entries)))
    }

    fn entries(&self) -> Option<Bounded<FrameSlice<'e, ExtEntryParts<'e>>, { usize::MAX }, 1>> {
        self.0
    }
}

/// The body of one held entry as the parts its writer reads, borrowed from the entry.
#[cfg(any(feature = "codec-init-body", feature = "codec-open-body"))]
#[derive(Clone, Copy)]
pub(crate) enum HeldBody<'e> {
    Unit,
    Zint(u64),
    Zbuf(Bytes<'e, 4294967295>),
    Unknown(wz_codecs::ext_entry::ExtEntryUnknownTag),
}

/// The body of a unit entry, and of an entry whose encoding the grammar cannot name.
#[cfg(any(feature = "codec-init-body", feature = "codec-open-body"))]
const NO_BODY: wz_codecs::ext_unit::ExtUnitParts = wz_codecs::ext_unit::ExtUnitParts {};

#[cfg(any(feature = "codec-init-body", feature = "codec-open-body"))]
impl<'e> HeldBody<'e> {
    pub(crate) fn of(entry: &'e ExtEntryOwned) -> Self {
        use crate::transport_profile::ExtEntryOwnedVariant as Body;
        match &entry.body {
            Body::CodecZenohExtUnit(_) => Self::Unit,
            Body::CodecZenohExtZint(z) => Self::Zint(z.value),
            Body::CodecZenohExtZbuf(z) => Self::Zbuf(z.value.as_bytes()),
            Body::Default { tag, .. } => Self::Unknown(*tag),
        }
    }

    pub(crate) fn parts(&self, header: u8) -> ExtEntryParts<'_> {
        use wz_codecs::ext_entry::ExtEntryPartsBody as Body;
        let body = match self {
            Self::Unit => Body::CodecZenohExtUnit(NO_BODY),
            Self::Zint(value) => {
                Body::CodecZenohExtZint(wz_codecs::ext_zint::ExtZintParts { value: *value })
            }
            Self::Zbuf(value) => Body::CodecZenohExtZbuf(wz_codecs::ext_zbuf::ExtZbufParts {
                value: Bounded::lent(value),
            }),
            Self::Unknown(tag) => Body::Default {
                tag: *tag,
                body: NO_BODY,
            },
        };
        ExtEntryParts { header, body }
    }
}

/// The parts of an entry no write reads: what the holder of a chain's parts starts as.
#[cfg(any(feature = "codec-init-body", feature = "codec-open-body"))]
const EMPTY_PARTS: ExtEntryParts<'static> = ExtEntryParts {
    header: 0,
    body: wz_codecs::ext_entry::ExtEntryPartsBody::CodecZenohExtUnit(NO_BODY),
};

/// The longest extension chain a handshake encoder presents from holders on the stack: the most
/// entries a chain a session stages holds, one per place of the staged chain, counted where the
/// staged chain is declared (`ext_chain`) and held there to its places. The patch level and the
/// remote bound share one place, as they share id 0x7. Every chain a session sends is at most this
/// long, so a handshake it sends costs the heap nothing in either storage profile; what a longer
/// chain meets is [`HANDSHAKE_CHAIN_MAX`]. The holders of the parts have one place more, for the
/// region name an Init writes after its chain.
#[cfg(any(feature = "codec-init-body", feature = "codec-open-body"))]
pub use crate::ext_chain::STAGED_CHAIN_MAX;

/// The longest extension chain the handshake encoders write at all: [`STAGED_CHAIN_MAX`] where
/// the store does not grow (no allocator, or the session's storage fixed at its open), a longer
/// chain being refused with `CodecError::CapacityExceeded` before a byte is written, and no bound
/// where it does, a longer chain being presented from holders on the heap. Only a caller of the
/// public encoders hands in a chain past [`STAGED_CHAIN_MAX`]; this is the bound it is held to,
/// stated where a caller reads it, and `with_parts` is compiled by the same condition.
#[cfg(any(feature = "codec-init-body", feature = "codec-open-body"))]
pub const HANDSHAKE_CHAIN_MAX: Option<usize> = if cfg!(any(
    not(feature = "alloc"),
    feature = "session-fixed-storage"
)) {
    Some(STAGED_CHAIN_MAX)
} else {
    None
};

/// Present `entries` as parts in the holders the caller gives, then `tail` after them, and
/// answer the parts that were filled. Out of line and not generic, so the projection is compiled
/// once whatever the caller writes the parts with.
#[cfg(any(feature = "codec-init-body", feature = "codec-open-body"))]
#[inline(never)]
fn project_parts<'b, 'p>(
    entries: ChainRef<'b>,
    tail: Option<ExtEntryParts<'b>>,
    bodies: &'b mut [HeldBody<'b>],
    parts: &'p mut [ExtEntryParts<'b>],
) -> &'p [ExtEntryParts<'b>] {
    for (slot, entry) in bodies.iter_mut().zip(entries.iter()) {
        *slot = HeldBody::of(entry);
    }
    let bodies: &'b [HeldBody<'b>] = bodies;
    let mut filled = entries.len().min(bodies.len()).min(parts.len());
    for ((slot, body), entry) in parts.iter_mut().zip(bodies).zip(entries.iter()) {
        *slot = body.parts(entry.header);
    }
    if let (Some(tail), Some(slot)) = (tail, parts.get_mut(filled)) {
        *slot = tail;
        filled = filled.saturating_add(1);
    }
    parts.get(..filled).unwrap_or(&[])
}

/// Run `write` over `entries` presented as parts ([`HeldChain`]), and `tail` after them: in
/// holders on the stack for any chain a session stages, so a handshake a lend-only session sends
/// costs the heap nothing in either storage profile. A longer chain, which only a caller of the
/// public encoders can hand in, is refused where the store does not grow and presented from
/// holders of its own length on the heap where it does ([`HANDSHAKE_CHAIN_MAX`] states which, by
/// this function's own condition). `write` is called at one place, so each caller's writer is
/// compiled once.
#[cfg(any(feature = "codec-init-body", feature = "codec-open-body"))]
fn with_parts<R>(
    entries: ChainRef<'_>,
    tail: Option<ExtEntryParts<'_>>,
    write: impl FnOnce(&[ExtEntryParts<'_>]) -> Result<R, CodecError>,
) -> Result<R, CodecError> {
    let mut stack_bodies = [HeldBody::Unit; STAGED_CHAIN_MAX];
    let mut stack_parts = [EMPTY_PARTS; STAGED_CHAIN_MAX + 1];
    #[cfg(all(feature = "alloc", not(feature = "session-fixed-storage")))]
    let (mut long_bodies, mut long_parts) = (alloc::vec::Vec::new(), alloc::vec::Vec::new());
    let (bodies, parts): (&mut [HeldBody<'_>], &mut [ExtEntryParts<'_>]) =
        if entries.len() <= STAGED_CHAIN_MAX {
            (&mut stack_bodies[..], &mut stack_parts[..])
        } else {
            #[cfg(all(feature = "alloc", not(feature = "session-fixed-storage")))]
            {
                long_bodies.resize(entries.len(), HeldBody::Unit);
                long_parts.resize(entries.len().saturating_add(1), EMPTY_PARTS);
                (long_bodies.as_mut_slice(), long_parts.as_mut_slice())
            }
            #[cfg(any(not(feature = "alloc"), feature = "session-fixed-storage"))]
            {
                return Err(CodecError::CapacityExceeded);
            }
        };
    write(project_parts(entries, tail, bodies, parts))
}

/// The size parameters an Init leaves out, with S clear: 32-bit sequence numbers and request
/// ids, and a batch of 65535 bytes. Both upstreams write the sizes only where one differs from
/// these (`commons/zenoh-codec/src/transport/init.rs` @
/// `if resolution != &Resolution::default() || batch_size != &batch_size::UNICAST {`, and
/// `vendor/zenoh-pico/src/protocol/definitions/transport.c` @
/// `if ((msg._body._init._batch_size != _Z_DEFAULT_UNICAST_BATCH_SIZE) ||`), and a reader takes
/// these where S is clear.
#[cfg(feature = "codec-init-body")]
const INIT_S_IMPLIED: InitBodyS = InitBodyS {
    sn_res: pack_sn_res(
        crate::policy::SnResolution::Bits32.wire_code(),
        crate::policy::SnResolution::Bits32.wire_code(),
    ),
    batch_size: u16::MAX,
};

/// An Init message as `transport_init` writes it: the body, and the chain where
/// it is held. The header presents the message id alone; A and S follow from the
/// body (a cookie, the size parameters) and Z from the chain.
#[cfg(feature = "codec-init-body")]
struct InitMessage<'p, 'e> {
    cbyte: u8,
    zid: Bytes<'p, 16, 1>,
    cookie: Option<Bytes<'p, 65535>>,
    s: InitBodyS,
    extensions: HeldChain<'e>,
}

#[cfg(feature = "codec-init-body")]
impl TransportInitSource for InitMessage<'_, '_> {
    fn header(&self) -> u8 {
        wire_const::T_MID_INIT
    }

    fn body(&self) -> InitBodyParts<'_> {
        InitBodyParts {
            // The protocol's, not a parameter: see `SessionInitParams`.
            version: wire_const::PROTOCOL_VERSION,
            cbyte: self.cbyte,
            zid: Bounded::lent(&self.zid),
            cookie: self.cookie.as_ref().map(Bounded::lent).into(),
            s: (self.s != INIT_S_IMPLIED).then_some(self.s),
        }
    }

    fn extensions(&self) -> Option<Bounded<FrameSlice<'_, ExtEntryParts<'_>>, { usize::MAX }, 1>> {
        self.extensions.entries()
    }
}

/// The Init message [`encode_init_into`] writes.
/// `LengthOutOfRange` for a zid outside the protocol's 1..=16 bytes or a cookie
/// past its `u16` length.
#[cfg(feature = "codec-init-body")]
fn init_message<'p, 'e>(
    params: &'p SessionInitParams,
    caps: InitCaps,
    is_ack: bool,
    extensions: &'e [ExtEntryParts<'e>],
    cookie_override: Option<&'p [u8]>,
) -> Result<InitMessage<'p, 'e>, CodecError> {
    // R86 — cookie carrier rules: InitSyn (is_ack=false) never
    // carries a cookie regardless of override. InitAck (is_ack=true)
    // uses cookie_override when supplied (production peer_zid binding
    // path from send_init_ack_with_cookie) and falls back to
    // params.cookie otherwise. cookie_override is silently ignored on
    // InitSyn because the wire-spec forbids the field there.
    let cookie: Option<&[u8]> = if is_ack {
        Some(cookie_override.unwrap_or(&params.cookie))
    } else {
        None
    };
    // A `SessionZid` is 1..=16 bytes, the lengths `init_cbyte` can pack.
    Ok(InitMessage {
        cbyte: init_cbyte(params.whatami, params.zid.len()),
        zid: Bytes::try_from(params.zid.as_slice())?,
        cookie: cookie.map(Bytes::try_from).transpose()?,
        s: InitBodyS {
            sn_res: pack_sn_res(caps.seq_num_res, caps.req_id_res),
            batch_size: caps.batch_size,
        },
        extensions: HeldChain::of(extensions),
    })
}

/// Build the wire bytes for an Open frame (OpenSyn / OpenAck). Body
/// is the wz `OpenBody`, verified byte-identical to zenoh-pico's
/// `_z_open_encode` by `tests/layer3_open_body.rs`.
///
/// `cookie_override` carries the OpenSyn echo path (RFC §5.M): when
/// the Initiator receives a peer InitAck via `handle_inbound`, the
/// captured cookie bytes are passed here so OpenSyn echoes them
/// verbatim. `None` falls back to `params.cookie` for tests that
/// drive OpenSyn directly without an inbound parse cycle. The
/// argument is ignored when `is_ack=true` (OpenAck carries no
/// cookie field per transport.c:300-302).
#[cfg(all(feature = "alloc", feature = "codec-open-body"))]
pub fn encode_open(
    params: &SessionInitParams,
    is_ack: bool,
    cookie_override: Option<&[u8]>,
    extensions: &[ExtEntryOwned],
) -> Result<Vec<u8>, CodecError> {
    encode_open_chain(params, is_ack, cookie_override, extensions.into())
}

/// [`encode_open`] of a chain as its writers read it: a staged chain, or a slice.
#[cfg(all(feature = "alloc", feature = "codec-open-body"))]
pub(crate) fn encode_open_chain(
    params: &SessionInitParams,
    is_ack: bool,
    cookie_override: Option<&[u8]>,
    extensions: ChainRef<'_>,
) -> Result<Vec<u8>, CodecError> {
    // No reservation up front, for the reason `encode_init_with_caps` gives: an
    // Open body has no largest frame at all, its cookie length being a `usize`.
    let mut wire = Vec::new();
    crate::tx_buf::over_vec(&mut wire, |buf| {
        encode_open_into(
            buf,
            params,
            params.initial_sn,
            is_ack,
            cookie_override,
            extensions,
        )
    })?;
    Ok(wire)
}

/// `encode_open` into a buffer the caller chose, with the Open body's
/// `initial_sn` named instead of read from `params`.
///
/// The ring origin is DERIVED at the Open seam (R311y816:
/// `SessionLinkActions::encode_open_with_role` computes it from the two zids and
/// the negotiated mask), and a sender that had to put it into a clone of the
/// parameter bundle to say so would copy the zid, the cookie and the signing key
/// for one number. Taking it as an argument leaves the bundle where it is. See
/// [`encode_init_into`] for the buffer contract; the whole message is written by
/// its document (`sources/codecs/transport_open.scxml`).
#[cfg(feature = "codec-open-body")]
pub fn encode_open_into(
    buf: &mut crate::tx_buf::EncodeBuf<'_>,
    params: &SessionInitParams,
    initial_sn: u64,
    is_ack: bool,
    cookie_override: Option<&[u8]>,
    extensions: ChainRef<'_>,
) -> Result<(), CodecError> {
    with_parts(extensions, None, |parts| {
        let message = open_message(params, initial_sn, is_ack, cookie_override, parts)?;
        let parts = TransportOpenParts::of(&message);
        store_tx(&mut TxSink::new(&mut *buf), true, &|out: &mut Layout<
            '_,
        >| {
            let Ok(()) = TransportOpenWire::encode_form(&parts, out);
            Ok(())
        })
    })
}

/// What [`encode_open_into`] writes before the extension chain: the header byte,
/// whose Z flag says whether a chain follows (`has_ext`), and the body with the
/// cookie. The chain is written after it by `encode_held_chain_into`.
///
/// The two halves are separate for the lend-only send, which holds the cookie and
/// the chain under two session mutexes and takes them one after the other: the
/// chain is written where it is staged, and not copied out of its slot to be
/// handed to an encoder that needs both at once.
///
/// The header byte is the one place this file still writes a transport header:
/// the document derives Z from the chain it is handed, and this half is handed
/// none. A, T and the message id are the document's own derivation of the body
/// ([`open_head_byte`]).
// Its callers: the lend-only Open send in `session_actions`, whose gate this
// carries, and the test that holds its two halves to the Open written whole.
#[cfg(any(
    all(
        feature = "tx-lend-only",
        feature = "session-unicast",
        feature = "codec-open-body",
        any(feature = "session-unicast-open", feature = "session-unicast-accept")
    ),
    all(
        test,
        feature = "alloc",
        feature = "codec-init-body",
        feature = "codec-open-body"
    )
))]
// Out of line: the lend-only Open writes its head from two arms (an echoed cookie and none).
#[inline(never)]
pub(crate) fn encode_open_head_into(
    buf: &mut crate::tx_buf::EncodeBuf<'_>,
    params: &SessionInitParams,
    // The lease of the node a taken link answers by its statement, in place of the session's;
    // a build that answers no node announces the session's and carries no argument for it.
    #[cfg(all(feature = "link-settings", feature = "session-unicast-accept"))] lease_ms: u64,
    initial_sn: u64,
    is_ack: bool,
    cookie_override: Option<&[u8]>,
    has_ext: bool,
) -> Result<(), CodecError> {
    let message = open_message(params, initial_sn, is_ack, cookie_override, &[])?;
    #[cfg(all(feature = "link-settings", feature = "session-unicast-accept"))]
    let message = {
        let (lease_in_seconds, lease) = crate::lease::lease_to_wire(lease_ms);
        OpenMessage {
            lease_in_seconds,
            lease,
            ..message
        }
    };
    let head = open_head_byte(&message, has_ext);
    let body = TransportOpenSource::body(&message);
    store_tx(&mut TxSink::new(&mut *buf), true, &|out: &mut Layout<
        '_,
    >| {
        out.byte(head);
        let Ok(()) = body.encode(out);
        Ok(())
    })
}

/// The extension chain of a held Open written after its head
/// (`encode_open_head_into`), each entry presented as parts ([`HeldChain`]) so the
/// chain is written by the one extension writer every other chain is written by,
/// with the continuation bit set on every entry but the last.
#[cfg(any(
    all(
        feature = "tx-lend-only",
        feature = "session-unicast",
        feature = "codec-open-body",
        any(feature = "session-unicast-open", feature = "session-unicast-accept"),
        wz_ext_chains
    ),
    all(
        test,
        feature = "alloc",
        feature = "codec-init-body",
        feature = "codec-open-body"
    )
))]
pub(crate) fn encode_held_chain_into(
    buf: &mut crate::tx_buf::EncodeBuf<'_>,
    entries: ChainRef<'_>,
) -> Result<(), CodecError> {
    with_parts(entries, None, |parts| {
        let last = parts.len().wrapping_sub(1);
        store_tx(&mut TxSink::new(&mut *buf), true, &|out: &mut Layout<
            '_,
        >| {
            for (at, part) in parts.iter().enumerate() {
                let mut part = part.clone();
                if at == last {
                    part.header &= !crate::ext_header::EXT_FLAG_Z;
                } else {
                    part.header |= crate::ext_header::EXT_FLAG_Z;
                }
                let Ok(()) = wz_codecs::ext_entry::ExtEntryWire::encode_form(&part, out);
            }
            Ok(())
        })
    })
}

/// `encode_held_chain_into` for a build that stages no handshake extension (`ext_chain`): the
/// chain of its Open is the bound this node announces for the peer, when it announces one,
/// presented from the value with no chain held for it. The bytes are those
/// `encode_held_chain_into` writes for the chain of that one entry
/// ([`crate::extbound::encode_remote_bound_ext`]), and nothing for none, which is what such a
/// build staged on the Open it sent. A build without `handshake-regions` announces no bound and
/// writes no chain on its Open, so it has no use for it.
#[cfg(any(
    all(
        not(wz_ext_chains),
        feature = "storage-profile",
        feature = "session-unicast",
        feature = "codec-open-body",
        feature = "session-unicast-open",
        feature = "handshake-regions"
    ),
    all(
        test,
        feature = "alloc",
        feature = "codec-init-body",
        feature = "codec-open-body"
    )
))]
pub(crate) fn encode_open_bound_into(
    buf: &mut crate::tx_buf::EncodeBuf<'_>,
    bound: Option<crate::extbound::Bound>,
) -> Result<(), CodecError> {
    let Some(bound) = bound else {
        return Ok(());
    };
    let value = wz_codecs::ext_zint::ExtZintParts {
        value: u64::from(bound as u8),
    };
    // The chain's last entry, so its continuation bit is clear, as the header constant has it.
    let entry = ExtEntryParts {
        header: crate::extbound::REMOTE_BOUND_EXT_HEADER,
        body: wz_codecs::ext_entry::ExtEntryPartsBody::CodecZenohExtZint(value),
    };
    store_tx(&mut TxSink::new(&mut *buf), true, &|out: &mut Layout<
        '_,
    >| {
        let Ok(()) = wz_codecs::ext_entry::ExtEntryWire::encode_form(&entry, out);
        Ok(())
    })
}

/// The header byte of the head [`encode_open_head_into`] writes: what
/// `transport_open` would write for `message` with a chain when `has_ext`.
#[cfg(any(
    all(
        feature = "tx-lend-only",
        feature = "session-unicast",
        feature = "codec-open-body",
        any(feature = "session-unicast-open", feature = "session-unicast-accept")
    ),
    all(
        test,
        feature = "alloc",
        feature = "codec-init-body",
        feature = "codec-open-body"
    )
))]
fn open_head_byte(message: &OpenMessage<'_, '_>, has_ext: bool) -> u8 {
    let mut header = TransportOpenSource::header(message);
    if wz_codecs::open_body::OpenBodyWire::input_a(&TransportOpenSource::body(message)) {
        header |= wire_const::FLAG_T_OPEN_A;
    }
    if has_ext {
        header |= wire_const::FLAG_T_Z;
    }
    header
}

/// An Open message as `transport_open` writes it: the body, and the chain where
/// it is held. The header presents the message id and the lease unit (T); A
/// follows from the body (no cookie) and Z from the chain.
#[cfg(feature = "codec-open-body")]
struct OpenMessage<'p, 'e> {
    lease_in_seconds: bool,
    lease: u64,
    initial_sn: u64,
    cookie: Option<Bytes<'p, { usize::MAX }>>,
    extensions: HeldChain<'e>,
}

#[cfg(feature = "codec-open-body")]
impl TransportOpenSource for OpenMessage<'_, '_> {
    fn header(&self) -> u8 {
        if self.lease_in_seconds {
            wire_const::T_MID_OPEN | wire_const::FLAG_T_OPEN_T
        } else {
            wire_const::T_MID_OPEN
        }
    }

    fn body(&self) -> OpenBodyParts<'_> {
        OpenBodyParts {
            lease: self.lease,
            initial_sn: self.initial_sn,
            cookie: self.cookie.as_ref().map(Bounded::lent).into(),
        }
    }

    fn extensions(&self) -> Option<Bounded<FrameSlice<'_, ExtEntryParts<'_>>, { usize::MAX }, 1>> {
        self.extensions.entries()
    }
}

/// The Open message [`encode_open_into`] writes, and whose head
/// `encode_open_head_into` writes.
/// `LengthOutOfRange` for a cookie past the protocol's `u32` length.
#[cfg(feature = "codec-open-body")]
fn open_message<'p, 'e>(
    params: &'p SessionInitParams,
    initial_sn: u64,
    is_ack: bool,
    cookie_override: Option<&'p [u8]>,
    extensions: &'e [ExtEntryParts<'e>],
) -> Result<OpenMessage<'p, 'e>, CodecError> {
    // R311ku — the T flag is DERIVED, not configured: a whole-second
    // lease compacts to the seconds form, pico `_z_t_msg_make_open_syn`
    // / `_ack` parity (definitions/transport.c:196-214; the pre-ku
    // manual `lease_in_seconds` knob let wz send `T=0 + VLE 10000`
    // where pico always compacts to `T=1 + VLE 10`).
    let (lease_in_seconds, wire_lease) = crate::lease::lease_to_wire(params.lease_ms);

    let cookie_bytes: &[u8] = if !is_ack {
        cookie_override.unwrap_or(&params.cookie)
    } else {
        &[]
    };
    Ok(OpenMessage {
        lease_in_seconds,
        lease: wire_lease,
        initial_sn,
        cookie: if !is_ack {
            Some(Bytes::try_from(cookie_bytes)?)
        } else {
            None
        },
        extensions: HeldChain::of(extensions),
    })
}

/// Build the wire bytes for a Close frame. Body is the wz `Close`
/// (single reason byte), verified byte-identical to zenoh-pico's
/// `_z_close_encode` by `tests/layer3_close.rs`.
///
/// `session` selects the `_Z_FLAG_T_CLOSE_S` flag: `true` = graceful WHOLE-
/// SESSION close (S=1, the peer tears the logical transport down), the shape
/// every pre-multilink caller uses. `false` = LINK-ONLY close (S=0) — the
/// R311y205 transport-multilink case where one physical link of an aggregated
/// session is dropped (over the `max_links` limit, or a per-link teardown)
/// while the logical session survives on its other links. zenoh distinguishes
/// these with the same S flag (`close.rs`); pico's `_z_close_encode` carries it.
///
/// R311y839 — the last sentence here used to read "the
/// [`send_close_with_reason`](crate::session_actions::SessionLinkActions::send_close_with_reason)
/// wrapper passes `session = true`, so every existing call site is
/// byte-identical". It no longer does, and neither does the FSM's `Closing`
/// emit: both DERIVE the flag from the link set at emit time, because both tear
/// down ONE link and only the last one is the session. The receivers act on the
/// difference — zenoh branches `delete()` vs `del_link(link)`
/// (`io/zenoh-transport/src/unicast/universal/rx.rs:60-73`), which is why a
/// per-link teardown announcing S=1 made a peer drop links wz was still using.
///
/// # Why `#[inline(never)]`, which is the MEASURED half
///
/// R2450 — TO GIVE `codec-close` A NAME THE ELISION GATE CAN SEE BY
/// CONSTRUCTION, rather than by the optimizer's grace. R311y822 moved this
/// codec's truthfulness claim off its byte delta and onto a by-name witness
/// (`CODEC_ELISION_WITNESS[codec-close]` in
/// `scripts/measure-codec-footprint.sh`), because a delta between two 2.7MB
/// binaries tracks the CALLER's inline boundary at this magnitude rather than
/// the codec. But it pinned this name while the name merely HAPPENED to exist:
/// the per-symbol diff it recorded reads
/// `-86 wz_session_core::handshake_encode::encode_close (86 -> 0)`, so the
/// function was out-of-line that day and nothing held it there.
///
/// It did not stay. An 86-byte body reached from three call sites sits on the
/// inline knife edge, and a `wz-runtime-tokio` change touching neither this
/// file nor this feature pushed it across: hosted Layer F shard 1/4 has redded
/// `WITNESS MISSING codec-close` on every completed run since the
/// `15730672`..`249dc6d2` window (2026-09-05), which grew the runtime's spawn
/// and writer-queue paths. Reproduced locally at `64f5a737`, and the cause is
/// not ambiguous: the baseline symbol table holds 7455 names, both siblings
/// `encode_init` and `encode_open` are among them, and this one is absent — so
/// the codec is reachable and the table is readable, and inlining is the whole
/// of it.
///
/// The attribute is the repair R311y878 made for `decode_keep_alive` and
/// R311y802 made for `declare_envelope_extensions`, load-bearing for the
/// reason both record: out-of-line, the inlining decision cannot FLIP between
/// the baseline and the minus build, so the name the catalog's claim is
/// checked by exists in one and not in the other.
#[cfg(all(feature = "alloc", feature = "codec-close"))]
#[inline(never)]
pub fn encode_close(reason: u8, session: bool) -> Vec<u8> {
    let mut wire = Vec::with_capacity(Close::MAX_ENCODED_BYTES.saturating_add(1));
    // A growing vector refuses no write: its sink's error has no value.
    match TransportCloseWire::encode_form(
        &TransportCloseParts::of(&CloseMessage::new(reason, session)),
        &mut VecSink::new(&mut wire),
    ) {
        Ok(()) => {}
        Err(never) => match never {},
    }
    wire
}

/// A Close as `transport_close` writes it: the scope (S) on the header, the
/// reason as the body, and no chain, since a Close declares no extension of its
/// own; Z is derived from that.
#[cfg(feature = "codec-close")]
struct CloseMessage {
    session: bool,
    reason: u8,
}

#[cfg(feature = "codec-close")]
impl CloseMessage {
    const fn new(reason: u8, session: bool) -> Self {
        Self { session, reason }
    }
}

#[cfg(feature = "codec-close")]
impl TransportCloseSource for CloseMessage {
    fn header(&self) -> u8 {
        if self.session {
            wire_const::T_MID_CLOSE | wire_const::FLAG_T_CLOSE_S
        } else {
            wire_const::T_MID_CLOSE
        }
    }

    fn body(&self) -> CloseParts {
        CloseParts {
            reason: self.reason,
        }
    }

    fn extensions(&self) -> Option<Bounded<FrameSlice<'_, ExtEntryParts<'_>>, { usize::MAX }, 1>> {
        None
    }
}

/// `encode_close` into a buffer the caller chose: the slot a link lent, so a
/// close is two bytes written where they will be sent and not a vector built to
/// be copied. The same two bytes (header with the S flag, then the reason); a
/// buffer with no room for them refuses with `BufferOverflow`.
///
/// Not `#[inline(never)]`: that attribute on `encode_close` gives the
/// codec-elision gate a by-name witness in the heap profile, and this form is
/// the lend-only profile's, which that gate does not build.
#[cfg(feature = "codec-close")]
pub fn encode_close_into(
    buf: &mut crate::tx_buf::EncodeBuf<'_>,
    reason: u8,
    session: bool,
) -> Result<(), CodecError> {
    write_close(&mut TxSink::new(buf), reason, session)
}

/// The Close [`encode_close_into`] writes, through `sink`: a sender with a slot of its own
/// opens the sink over the slot, and no second handle of it is made.
#[cfg(feature = "codec-close")]
pub(crate) fn write_close(
    sink: &mut TxSink<'_>,
    reason: u8,
    session: bool,
) -> Result<(), CodecError> {
    let message = CloseMessage::new(reason, session);
    let parts = TransportCloseParts::of(&message);
    store_tx(sink, true, &|out: &mut Layout<'_>| {
        let Ok(()) = TransportCloseWire::encode_form(&parts, out);
        Ok(())
    })
}

/// R311y782 — the wire bytes a multicast group member puts on the group when
/// it LEAVES voluntarily. Reason GENERIC, S flag CLEAR (link-only).
///
/// Named here rather than left as two literals at each drive loop's stop arm
/// because both arguments are protocol decisions whose upstreams DISAGREE, and
/// a caller choosing them inline is a caller choosing them differently:
///
/// - zenoh sends `Close { reason: GENERIC, session: false }` — S=0 — from
///   `TransportMulticastInner::close`
///   (`io/zenoh-transport/src/multicast/transport.rs:204-229`; the reason comes
///   from its only two callers, `multicast/mod.rs:108` and
///   `multicast/manager.rs:185`, both `close::reason::GENERIC`).
/// - zenoh-pico's multicast close-send passes `link_only = false`, which SETS
///   the S flag (`_z_multicast_send_close`,
///   `src/transport/multicast/transport.c:164-175` ->
///   `_z_t_msg_make_close`, `src/protocol/definitions/transport.c:228-238`) —
///   the OPPOSITE bit.
///
/// wz follows zenoh, and the tie-break is REACHABILITY rather than taste:
/// pico's multicast close-send is dead code in the vendored tree. Its only
/// callers are `_z_send_close` and `_z_transport_close`
/// (`src/transport/transport.c:60-79`), and nothing in the library calls
/// either — so zenoh is the only upstream that actually puts a multicast Close
/// on the wire, and matching observed traffic beats matching an unreachable
/// declaration.
///
/// The bit is unobservable to both upstreams' receivers in any case, which is
/// why the divergence is survivable at all: zenoh's multicast RX destructures
/// `Close { reason, .. }` and discards `session`
/// (`io/zenoh-transport/src/multicast/rx.rs:310-313`), and pico's drops the
/// peer on the MID alone (`src/transport/multicast/rx.c:513-536`). wz's own
/// receiver reads neither field — [`crate::multicast_rx`] classifies on the
/// MID and hands `close_by_src` back to the loop. Recorded rather than
/// resolved by guesswork, so a later round that finds a receiver which DOES
/// read the flag knows exactly which choice to revisit.
///
/// Contrast [`encode_close`]'s `session = true` unicast callers: there the
/// whole logical session is torn down, and the S bit is the only thing
/// separating that from dropping one link of an aggregated session.
#[cfg(all(feature = "alloc", feature = "codec-close"))]
pub fn encode_multicast_close() -> Vec<u8> {
    encode_close(MULTICAST_CLOSE_REASON, MULTICAST_CLOSE_SESSION)
}

/// The reason a group member's voluntary departure carries: see
/// [`encode_multicast_close`] for why both constants are what they are.
#[cfg(feature = "codec-close")]
const MULTICAST_CLOSE_REASON: u8 = crate::close_reason::CloseReason::Generic as u8;

/// The scope of that Close: link-only, the S flag clear.
#[cfg(feature = "codec-close")]
const MULTICAST_CLOSE_SESSION: bool = false;

/// `encode_multicast_close` into a byte slice the caller holds: how many of `out`'s
/// bytes the datagram occupies (two). The departing Close of a drive loop that keeps
/// no heap, written into an array on its stack. The reason and the scope are
/// `encode_multicast_close`'s own constants, so the two cannot send different
/// departures; `CodecError::BufferOverflow` when `out` has no room for them.
#[cfg(feature = "codec-close")]
pub fn encode_multicast_close_into_slice(out: &mut [u8]) -> Result<usize, CodecError> {
    TransportCloseWire::write_window(
        &TransportCloseParts::of(&CloseMessage::new(
            MULTICAST_CLOSE_REASON,
            MULTICAST_CLOSE_SESSION,
        )),
        out,
    )
}

/// R311kx — wire bytes for a KeepAlive transport message: the bare
/// 1-byte header (MID 0x04, no flags) over a zero-byte body — zenoh-pico
/// `_z_keep_alive_encode` writes nothing and the header alone marks the
/// message on the wire (`_z_t_msg_make_keep_alive`; the empty-body codec
/// parity is pinned by `tests/layer3_keep_alive.rs`). An array (no alloc):
/// a KeepAlive this node sends carries no chain, so it is the one byte its
/// document (`sources/codecs/transport_keep_alive.scxml`) writes for it.
#[cfg(feature = "transport-keepalive")]
pub fn encode_keep_alive() -> [u8; 1] {
    // Its message id with no flag and no chain: a test holds the byte to the document's writer.
    [wire_const::T_MID_KEEP_ALIVE]
}

/// Pack the `cbyte` field: the 2-bit whatami wire form (via
/// [`WhatAmI::to_wire`], the `_z_whatami_to_uint8` SSOT,
/// transport.c:31-37) in the low bits + `(zid_len - 1) << 4`
/// (transport.c:189-192) in the high nibble.
#[cfg(feature = "codec-init-body")]
fn init_cbyte(whatami: WhatAmI, zid_len: usize) -> u8 {
    debug_assert!(
        (1..=16).contains(&zid_len),
        "zid_len must be 1..=16 (wire constraint, transport.h)"
    );
    // A zid is one to sixteen bytes, so the length less one fits the nibble.
    whatami.to_wire() | (((zid_len as u8).wrapping_sub(1) & 0x0F) << 4)
}

/// Pack `sn_res` per transport.c:196-197:
/// `(seq_num_res & 0x03) | ((req_id_res & 0x03) << 2)`.
#[cfg(feature = "codec-init-body")]
const fn pack_sn_res(seq_num_res: u8, req_id_res: u8) -> u8 {
    (seq_num_res & 0x03) | ((req_id_res & 0x03) << 2)
}

#[cfg(all(test, feature = "codec-init-body"))]
mod tests {
    use super::{init_cbyte, pack_sn_res};
    use wz_codecs::whatami::WhatAmI;

    /// A minimal params bundle for the OPEN lease-unit fixtures and the Init's sizes. Its signing
    /// key is the heap profile's, so it is built where `alloc` is.
    #[cfg(feature = "alloc")]
    fn open_params(lease_ms: u64) -> crate::session_init_params::SessionInitParams {
        use alloc::vec;
        crate::session_init_params::SessionInitParams {
            whatami: WhatAmI::Peer,
            zid: crate::session_zid::SessionZid::from_array([0x01; 4]),
            seq_num_res: crate::policy::SnResolution::Bits8,
            req_id_res: 0,
            batch_size: 0,
            lease_ms,
            keep_alive: crate::session_init_params::KeepAliveConf::default(),
            initial_sn: 0,
            cookie: crate::session_init_params::cookie_bytes([]),
            tx_queue: crate::session_init_params::TxQueueConf::of_snapshot(
                &crate::policy::SessionPolicy::defaults(),
                &crate::limits::SessionLimits::BUILD,
            ),
            link_rx: crate::session_init_params::LinkRxConf::default(),
            cookie_signing_key: crate::signing_key::SigningKey::new(vec![0xAB; 32])
                .expect("32-byte test key")
                .into(),
            policy: crate::policy::SessionPolicy::defaults(),
            limits: crate::limits::SessionLimits::BUILD,
            region: None,
            key_gate: crate::session_init_params::OutboundKeyGate::Canon,
        }
    }

    /// An Init's Z flag says exactly whether its extension chain was written, at every patch
    /// level the chain can carry, and an InitAck that answers a peer that announced no patch
    /// still writes the patch entry (at level 0) behind a set Z. zenoh-pico 1.10.2 lowers its
    /// InitAck's level to the peer's and keeps Z, then writes no entry for level 0
    /// (`src/transport/unicast/transport.c:239-241`), so a peer that announced no patch reads
    /// a Z with nothing behind it. Here the flag is derived from the chain the encoder is given,
    /// so the two cannot part.
    #[cfg(all(
        feature = "alloc",
        feature = "codec-init-body",
        feature = "codec-open-body"
    ))]
    #[test]
    fn an_init_sets_z_exactly_when_its_patch_entry_is_written() {
        use crate::extpatch::{encode_patch_ext_at, CURRENT_PATCH, NO_PATCH, PATCH_EXT_ID};
        let params = open_params(10_000);
        let entry_header = PATCH_EXT_ID | crate::ext_header::EXT_ENC_Z64;
        for is_ack in [false, true] {
            for level in [NO_PATCH, CURRENT_PATCH] {
                let chain = [encode_patch_ext_at(level)];
                let wire = super::encode_init(&params, is_ack, &chain, None).expect("encodes");
                assert_ne!(
                    wire[0] & wire_const::FLAG_T_Z,
                    0,
                    "is_ack={is_ack} level={level}: a written entry sets Z"
                );
                assert_eq!(
                    &wire[wire.len() - 2..],
                    &[entry_header, level],
                    "is_ack={is_ack} level={level}: the entry closes the message, last in its chain"
                );
            }
            let bare = super::encode_init(&params, is_ack, &[], None).expect("encodes");
            assert_eq!(
                bare[0] & wire_const::FLAG_T_Z,
                0,
                "is_ack={is_ack}: no chain, no Z"
            );
        }
    }

    /// The entry announcing the build's key table, which a session's Init roles start with beside
    /// the patch level; none in a build without one.
    #[cfg(all(
        feature = "alloc",
        feature = "codec-init-body",
        feature = "codec-open-body"
    ))]
    fn own_key_table() -> Option<crate::transport_profile::ExtEntryOwned> {
        #[cfg(feature = "static-key-ids")]
        {
            crate::extkeytable::OWN_DIGEST.map(crate::extkeytable::encode_key_table_ext)
        }
        #[cfg(not(feature = "static-key-ids"))]
        {
            None
        }
    }

    /// The region a session is opened with closes every Init it writes, the entry before it
    /// gaining the continuation bit and the header its Z when the chain is otherwise empty, with
    /// the rest of the message unchanged; a session opened with none writes no entry, and an Open
    /// never carries one.
    #[cfg(all(
        feature = "alloc",
        feature = "codec-init-body",
        feature = "codec-open-body"
    ))]
    #[test]
    fn an_init_ends_with_the_region_the_session_was_opened_with() {
        use crate::ext_header::{EXT_ENC_Z64, EXT_FLAG_Z};
        use crate::extpatch::{encode_patch_ext_at, CURRENT_PATCH, PATCH_EXT_ID};
        use crate::extregion::{RegionName, REGION_NAME_EXT_HEADER};
        let bare = open_params(10_000);
        let mut named = open_params(10_000);
        named.region = Some(RegionName::new("north").expect("a valid region name"));
        let entry: &[u8] = &[REGION_NAME_EXT_HEADER, 5, b'n', b'o', b'r', b't', b'h'];
        for is_ack in [false, true] {
            let chain = [encode_patch_ext_at(CURRENT_PATCH)];
            let without = super::encode_init(&bare, is_ack, &chain, None).expect("encodes");
            let with = super::encode_init(&named, is_ack, &chain, None).expect("encodes");
            // A build that stages no handshake extension writes the same Init from the parameters,
            // the chain it presents being the one a session's Init roles start with: the patch
            // level and, in a build made with key ids of its own, their table's digest.
            let seeded: alloc::vec::Vec<_> = core::iter::once(encode_patch_ext_at(CURRENT_PATCH))
                .chain(own_key_table())
                .collect();
            for params in [&bare, &named] {
                let wire = super::encode_init(params, is_ack, &seeded, None).expect("encodes");
                let mut direct = alloc::vec::Vec::new();
                crate::tx_buf::over_vec(&mut direct, |buf| {
                    super::encode_init_patch_into(
                        buf,
                        params,
                        super::InitCaps::of(params),
                        is_ack,
                        None,
                    )
                })
                .expect("encodes");
                assert_eq!(
                    direct, wire,
                    "is_ack={is_ack}: the patch level written from the parameters is its chain"
                );
            }
            let patch_at = without.len() - 2;
            assert_eq!(
                &with[..patch_at],
                &without[..patch_at],
                "is_ack={is_ack}: the head and the body are the ones written without a region"
            );
            assert_eq!(
                &with[patch_at..patch_at + 2],
                &[PATCH_EXT_ID | EXT_ENC_Z64 | EXT_FLAG_Z, CURRENT_PATCH],
                "is_ack={is_ack}: the patch entry is followed by another"
            );
            assert_eq!(
                &with[patch_at + 2..],
                entry,
                "is_ack={is_ack}: the region closes the message"
            );

            let none = super::encode_init(&bare, is_ack, &[], None).expect("encodes");
            let alone = super::encode_init(&named, is_ack, &[], None).expect("encodes");
            assert_eq!(
                none[0] & wire_const::FLAG_T_Z,
                0,
                "is_ack={is_ack}: nothing, no Z"
            );
            assert_eq!(
                alone[0],
                none[0] | wire_const::FLAG_T_Z,
                "is_ack={is_ack}: a region alone sets Z"
            );
            assert_eq!(
                &alone[1..none.len()],
                &none[1..],
                "is_ack={is_ack}: the same body"
            );
            assert_eq!(
                &alone[none.len()..],
                entry,
                "is_ack={is_ack}: then the region"
            );
        }
        for is_ack in [false, true] {
            assert_eq!(
                super::encode_open(&named, is_ack, None, &[]).expect("encodes"),
                super::encode_open(&bare, is_ack, None, &[]).expect("encodes"),
                "is_ack={is_ack}: an Open carries no region"
            );
        }
    }

    /// The chains the handshake encoders' tests hand in, by boundary value on the longest a
    /// session stages: entry `i` is the patch level `i`, so the entry that closes a message
    /// names how long its chain is, and the lengths are none, one, one under the longest, the
    /// longest and one past it. Read from the bound, so a build that moves it moves them.
    #[cfg(all(feature = "alloc", feature = "codec-open-body"))]
    fn bounded_chains() -> (
        alloc::vec::Vec<crate::transport_profile::ExtEntryOwned>,
        [usize; 5],
    ) {
        let longest = super::STAGED_CHAIN_MAX;
        let past = (0..=longest)
            .map(|at| {
                crate::extpatch::encode_patch_ext_at(u8::try_from(at).expect("a handful of places"))
            })
            .collect();
        (past, [0, 1, longest - 1, longest, longest + 1])
    }

    /// A chain as long as a session stages, and every shorter one, is presented from holders on
    /// the stack in every build; one entry longer, which only a caller of the public encoders
    /// hands in, is written from holders on the heap where the store grows, every entry in order
    /// with the last closing the message, and refused where the store does not grow, as
    /// `HANDSHAKE_CHAIN_MAX` states.
    #[cfg(all(feature = "alloc", feature = "codec-open-body"))]
    #[test]
    fn a_chain_past_what_a_session_stages_is_written_from_the_heap_or_refused() {
        use crate::extpatch::PATCH_EXT_ID;
        let params = open_params(10_000);
        let entry_header = PATCH_EXT_ID | crate::ext_header::EXT_ENC_Z64;
        let longest = super::STAGED_CHAIN_MAX;
        let refuses_past = cfg!(feature = "session-fixed-storage");
        assert_eq!(
            super::HANDSHAKE_CHAIN_MAX,
            refuses_past.then_some(longest),
            "the bound the encoders state is the one they hold"
        );
        let (past, lengths) = bounded_chains();
        let bare = super::encode_init(&params, false, &[], None).expect("no chain");
        for len in lengths {
            let written = super::encode_init(&params, false, &past[..len], None);
            if refuses_past && len > longest {
                assert_eq!(
                    written,
                    Err(sce_forge_runtime::codec::CodecError::CapacityExceeded),
                    "{len} entries, longer than any a session stages, are refused where the \
                     store does not grow"
                );
                continue;
            }
            let wire = written.expect("a chain the build writes");
            assert_eq!(
                wire.len(),
                bare.len() + 2 * len,
                "{len} entries: two bytes each after the bare Init"
            );
            assert_eq!(
                wire[0] & wire_const::FLAG_T_Z != 0,
                len > 0,
                "{len} entries: the Z flag says whether a chain follows"
            );
            if let Some(last) = len.checked_sub(1) {
                assert_eq!(
                    &wire[wire.len() - 2..],
                    &[
                        entry_header,
                        u8::try_from(last).expect("a handful of places")
                    ],
                    "{len} entries: the last closes the message"
                );
            }
        }
    }

    /// R311ku — encode_open derives the `_Z_FLAG_T_OPEN_T` flag from the
    /// lease value itself (pico `_z_t_msg_make_open_syn/_ack` parity,
    /// definitions/transport.c:196-214): a whole-second lease compacts
    /// to the seconds form (10000ms -> T=1 + VLE 10), a fractional one
    /// stays raw ms with T clear. The pre-ku manual `lease_in_seconds`
    /// knob let wz emit the non-compact form pico never sends.
    #[cfg(all(feature = "alloc", feature = "codec-open-body"))]
    #[test]
    fn encode_open_derives_t_flag_from_lease() {
        // OpenAck (no cookie field): [header][lease vle][initial_sn vle].
        let ack = super::encode_open(&open_params(10_000), true, None, &[]).expect("encodes");
        assert_ne!(ack[0] & wire_const::FLAG_T_OPEN_T, 0, "T derived");
        assert_eq!(ack[1], 10, "wire VLE carries seconds");
        let ack = super::encode_open(&open_params(1_500), true, None, &[]).expect("encodes");
        assert_eq!(ack[0] & wire_const::FLAG_T_OPEN_T, 0, "T clear");
    }

    /// R311ku — the RX boundary inverts the projection: an OpenAck
    /// carrying the compact seconds form parses back to `body.lease`
    /// in MILLISECONDS (`parse_inbound` applies `lease_from_wire`, the
    /// same boundary rule as `multicast_join::decode_join`) — no
    /// consumer ever sees the wire unit.
    #[cfg(all(feature = "alloc", feature = "codec-open-body"))]
    #[test]
    fn parse_inbound_projects_open_lease_to_ms() {
        let ack = super::encode_open(&open_params(10_000), true, None, &[]).expect("encodes");
        match crate::inbound::parse_inbound(&ack) {
            Ok(crate::inbound::InboundFrame::Open { body, .. }) => {
                assert_eq!(body.lease, 10_000, "seconds form projected back to ms");
            }
            // InboundFrame intentionally derives no Debug (sce-codegen
            // bodies only derive Default) — a variant name suffices here.
            Ok(_) => panic!("expected Open, got another variant"),
            Err(e) => panic!("expected Open, got parse error {e:?}"),
        }
    }
    #[cfg(all(feature = "alloc", feature = "codec-open-body"))]
    use wz_codecs::wire_const;

    /// The inputs of the widest message of each kind, with every extension zenoh 1.10.2 states on
    /// it at its widest, the widest zid, region name and cookie: the parameters, the cookie, and
    /// the chains of the InitSyn, the InitAck, the OpenSyn and the OpenAck, the shared-memory and
    /// multilink bodies at the widest each message carries.
    #[cfg(all(
        feature = "alloc",
        feature = "codec-open-body",
        not(feature = "session-fixed-storage")
    ))]
    fn widest_handshakes() -> (
        crate::session_init_params::SessionInitParams,
        alloc::vec::Vec<u8>,
        [alloc::vec::Vec<crate::transport_profile::ExtEntryOwned>; 4],
    ) {
        use crate::ext_header::establishment_ext_id as id;
        use crate::ext_header::{EXT_ENC_Z64, EXT_ENC_ZBUF};
        use crate::transport_profile::{ExtEntryOwned, ExtEntryOwnedVariant, ExtZbufOwned};
        let unit = |header: u8| ExtEntryOwned {
            header,
            body: ExtEntryOwnedVariant::CodecZenohExtUnit(wz_codecs::ext_unit::ExtUnit::default()),
        };
        let z64 = |header: u8| ExtEntryOwned {
            header: header | EXT_ENC_Z64,
            body: ExtEntryOwnedVariant::CodecZenohExtZint(wz_codecs::ext_zint::ExtZint {
                value: u64::MAX,
            }),
        };
        let zbuf = |header: u8, len: usize| ExtEntryOwned {
            header: header | EXT_ENC_ZBUF,
            body: ExtEntryOwnedVariant::CodecZenohExtZbuf(ExtZbufOwned {
                value_len: len as u64,
                value: crate::codec_owned::owned_bytes(&alloc::vec![0xa5; len])
                    .expect("within the bound"),
            }),
        };
        let mut params = open_params(u64::MAX);
        params.zid =
            crate::session_zid::SessionZid::from_array([0xc3; crate::session_zid::ZID_MAX]);
        params.region = Some(
            crate::extregion::RegionName::new(&"r".repeat(crate::extregion::MAX_REGION_NAME_LEN))
                .expect("the longest region name"),
        );
        params.initial_sn = u64::from(u32::MAX);
        let cookie = alloc::vec![0x5a; crate::caps::HANDSHAKE_COOKIE_BYTES];
        let init = |shm: usize, multilink: usize| {
            alloc::vec![
                unit(id::QOS),
                z64(id::QOS),
                zbuf(id::SHM, shm),
                zbuf(id::MULTILINK, multilink),
                unit(id::LOWLATENCY),
                unit(id::COMPRESSION),
                z64(id::PATCH),
            ]
        };
        let open = |shm: usize, multilink: ExtEntryOwned| {
            alloc::vec![
                unit(id::QOS),
                zbuf(id::SHM, shm),
                multilink,
                unit(id::LOWLATENCY),
                unit(id::COMPRESSION),
                z64(crate::extbound::REMOTE_BOUND_EXT_HEADER),
            ]
        };
        (
            params,
            cookie,
            [
                init(5, 69),
                init(14, 134),
                open(34, zbuf(id::MULTILINK, 65)),
                open(25, unit(id::MULTILINK)),
            ],
        )
    }

    /// The widest message of each kind, written by this node's encoders from the inputs
    /// `widest_handshakes` gives, is as long as the bound counts it (`crate::handshake_bound`),
    /// so a link whose buffers hold the bound carries any handshake of that release. Turned red by
    /// a bound that counts a field at another width than the codec writes it, or a header or a
    /// length the bound leaves out.
    #[cfg(all(
        feature = "alloc",
        feature = "codec-open-body",
        not(feature = "session-fixed-storage")
    ))]
    #[test]
    fn the_widest_handshake_messages_are_as_long_as_their_bound() {
        use crate::handshake_bound::{
            HANDSHAKE_MESSAGE_MAX_BYTES, INIT_ACK_MAX_BYTES, INIT_SYN_MAX_BYTES,
            OPEN_ACK_MAX_BYTES, OPEN_SYN_MAX_BYTES,
        };
        let (params, cookie, [init_syn, init_ack, open_syn, open_ack]) = widest_handshakes();
        let init_syn = super::encode_init(&params, false, &init_syn, None).expect("encodes");
        let init_ack =
            super::encode_init(&params, true, &init_ack, Some(&cookie)).expect("encodes");
        let open_syn =
            super::encode_open(&params, false, Some(&cookie), &open_syn).expect("encodes");
        let open_ack = super::encode_open(&params, true, None, &open_ack).expect("encodes");
        assert_eq!(init_syn.len(), INIT_SYN_MAX_BYTES, "InitSyn");
        assert_eq!(init_ack.len(), INIT_ACK_MAX_BYTES, "InitAck");
        assert_eq!(open_syn.len(), OPEN_SYN_MAX_BYTES, "OpenSyn");
        assert_eq!(open_ack.len(), OPEN_ACK_MAX_BYTES, "OpenAck");
        assert_eq!(
            HANDSHAKE_MESSAGE_MAX_BYTES,
            [
                init_syn.len(),
                init_ack.len(),
                open_syn.len(),
                open_ack.len()
            ]
            .into_iter()
            .max()
            .expect("four messages"),
            "the bound is the widest of the four"
        );
    }

    /// Each widest handshake message is counted as long as one pass writes it into room enough
    /// for it, and the vector the message encoders give, counted and then filled
    /// (`crate::tx_buf::over_vec`), holds that pass's bytes. Turned red by a field the count
    /// measures at another width than the write stores it, or a fill that keeps a byte the write
    /// gave back.
    #[cfg(all(
        feature = "alloc",
        feature = "codec-open-body",
        feature = "transport-tx-lend",
        not(feature = "session-fixed-storage")
    ))]
    #[test]
    fn the_widest_handshake_messages_are_counted_as_long_as_they_are_written() {
        use crate::handshake_bound::HANDSHAKE_MESSAGE_MAX_BYTES;
        use crate::tx_buf::{CountTxBuf, EncodeBuf, SliceTxBuf, TxBuf};
        use sce_forge_runtime::codec::CodecError;
        type Write<'w> = &'w dyn Fn(&mut EncodeBuf<'_>) -> Result<(), CodecError>;
        let (params, cookie, [init_syn, init_ack, open_syn, open_ack]) = widest_handshakes();
        let caps = super::InitCaps::of(&params);
        let cookie = Some(cookie.as_slice());
        let sn = params.initial_sn;
        let writes: [(&str, Write<'_>, alloc::vec::Vec<u8>); 4] = [
            (
                "InitSyn",
                &|buf: &mut EncodeBuf<'_>| {
                    super::encode_init_into(
                        buf,
                        &params,
                        caps,
                        false,
                        init_syn.as_slice().into(),
                        None,
                    )
                },
                super::encode_init(&params, false, &init_syn, None).expect("InitSyn"),
            ),
            (
                "InitAck",
                &|buf: &mut EncodeBuf<'_>| {
                    super::encode_init_into(
                        buf,
                        &params,
                        caps,
                        true,
                        init_ack.as_slice().into(),
                        cookie,
                    )
                },
                super::encode_init(&params, true, &init_ack, cookie).expect("InitAck"),
            ),
            (
                "OpenSyn",
                &|buf: &mut EncodeBuf<'_>| {
                    super::encode_open_into(
                        buf,
                        &params,
                        sn,
                        false,
                        cookie,
                        open_syn.as_slice().into(),
                    )
                },
                super::encode_open(&params, false, cookie, &open_syn).expect("OpenSyn"),
            ),
            (
                "OpenAck",
                &|buf: &mut EncodeBuf<'_>| {
                    super::encode_open_into(
                        buf,
                        &params,
                        sn,
                        true,
                        None,
                        open_ack.as_slice().into(),
                    )
                },
                super::encode_open(&params, true, None, &open_ack).expect("OpenAck"),
            ),
        ];
        for (name, write, made) in writes {
            let mut count = CountTxBuf::new();
            write(&mut EncodeBuf::from(&mut count)).expect(name);
            let mut room = alloc::vec![0u8; HANDSHAKE_MESSAGE_MAX_BYTES];
            let mut slot = SliceTxBuf::new(&mut room);
            write(&mut EncodeBuf::from(&mut slot)).expect(name);
            assert_eq!(
                count.len(),
                slot.len(),
                "{name}: counted as long as it is written"
            );
            assert_eq!(
                made.as_slice(),
                slot.as_slice(),
                "{name}: the vector holds the pass's bytes"
            );
        }
    }

    /// The Open the lend-only send writes in two steps, the head and then the
    /// chain where it is staged, is the Open written whole: the Z flag follows the
    /// chain's presence, and the cookie and the chain land where the one encoder
    /// puts them.
    #[cfg(all(feature = "alloc", feature = "codec-open-body"))]
    #[test]
    fn an_open_written_head_then_chain_is_the_open_written_whole() {
        let params = open_params(10_000);
        let (past, lengths) = bounded_chains();
        let echoed = [0x5Au8; 12];
        for is_ack in [false, true] {
            for len in lengths {
                let chain = &past[..len];
                for cookie in [None, Some(&echoed[..])] {
                    let mut whole = alloc::vec::Vec::new();
                    let whole_written = crate::tx_buf::over_vec(&mut whole, |buf| {
                        super::encode_open_into(buf, &params, 1234, is_ack, cookie, chain.into())
                    });
                    let mut split = alloc::vec::Vec::new();
                    crate::tx_buf::over_vec(&mut split, |buf| {
                        super::encode_open_head_into(
                            buf,
                            &params,
                            #[cfg(all(
                                feature = "link-settings",
                                feature = "session-unicast-accept"
                            ))]
                            params.lease_ms,
                            1234,
                            is_ack,
                            cookie,
                            !chain.is_empty(),
                        )
                    })
                    .expect("head");
                    let chain_written = crate::tx_buf::over_vec(&mut split, |buf| {
                        super::encode_held_chain_into(buf, chain.into())
                    });
                    if cfg!(feature = "session-fixed-storage") && len > super::STAGED_CHAIN_MAX {
                        // Past the bound: both forms refuse the chain itself, as each writes it
                        // through the one presentation (`with_parts`).
                        let refused = Err(sce_forge_runtime::codec::CodecError::CapacityExceeded);
                        assert_eq!(whole_written, refused, "ack {is_ack}, {len} ext(s): whole");
                        assert_eq!(chain_written, refused, "ack {is_ack}, {len} ext(s): chain");
                        continue;
                    }
                    whole_written.expect("whole");
                    chain_written.expect("chain");
                    assert_eq!(split, whole, "ack {is_ack}, {} ext(s)", chain.len());
                    assert_eq!(
                        whole[0] & wire_const::FLAG_T_Z != 0,
                        !chain.is_empty(),
                        "the Z flag says whether a chain follows"
                    );
                }
            }
        }
        // A build that stages no handshake extension writes the bound it announces from the value:
        // the chain of its one entry, closing the Open, and nothing for none.
        use crate::extbound::{encode_remote_bound_ext, Bound, REMOTE_BOUND_EXT_HEADER};
        for (bound, wire) in [
            (None, &[][..]),
            (Some(Bound::North), &[REMOTE_BOUND_EXT_HEADER, 0][..]),
            (Some(Bound::South), &[REMOTE_BOUND_EXT_HEADER, 1][..]),
        ] {
            let held: alloc::vec::Vec<_> = bound.map(encode_remote_bound_ext).into_iter().collect();
            let mut staged = alloc::vec::Vec::new();
            crate::tx_buf::over_vec(&mut staged, |buf| {
                super::encode_held_chain_into(buf, held.as_slice().into())
            })
            .expect("held");
            let mut direct = alloc::vec::Vec::new();
            crate::tx_buf::over_vec(&mut direct, |buf| super::encode_open_bound_into(buf, bound))
                .expect("direct");
            assert_eq!(
                direct, staged,
                "bound {bound:?}: the held chain of its one entry"
            );
            assert_eq!(direct, wire, "bound {bound:?}");
        }
    }

    /// init_cbyte must match zenoh-pico's transport.c:189-192
    /// packing exactly — Layer 3 byte-equiv depends on this.
    #[test]
    fn init_cbyte_packs_whatami_and_zid_len() {
        // Peer.to_wire() = 0x01, zid_len_m1 = 3 → cbyte = 0x01 | (3 << 4) = 0x31
        assert_eq!(init_cbyte(WhatAmI::Peer, 4), 0x31);
        // Router.to_wire() = 0x00, zid_len_m1 = 0 → cbyte = 0
        assert_eq!(init_cbyte(WhatAmI::Router, 1), 0x00);
        // Client.to_wire() = 0x02, zid_len_m1 = 15 → cbyte = 0x02 | (15 << 4) = 0xF2
        assert_eq!(init_cbyte(WhatAmI::Client, 16), 0xF2);
    }

    /// pack_sn_res must match transport.c:196-197 packing exactly.
    /// An Init writes its sizes behind S only where one of them is not the default a reader takes
    /// without them, as both upstreams' encoders do: the default sizes leave S clear and three
    /// bytes shorter, and each size apart from its default sets S. Turned red by an encoder that
    /// sets S whatever the sizes (`s: Some(self.s)` in `InitMessage::body`).
    #[cfg(feature = "alloc")]
    #[test]
    fn an_init_states_its_sizes_only_where_one_is_not_the_default() {
        use wz_codecs::wire_const::FLAG_T_INIT_S;
        let params = open_params(10_000);
        let encoded = |seq_num_res: u8, req_id_res: u8, batch_size: u16, is_ack: bool| {
            let caps = super::InitCaps {
                seq_num_res,
                req_id_res,
                batch_size,
            };
            let none: &[crate::transport_profile::ExtEntryOwned] = &[];
            super::encode_init_with_caps(&params, caps, is_ack, none.into(), None).expect("encodes")
        };
        for is_ack in [false, true] {
            let implied = encoded(2, 2, u16::MAX, is_ack);
            assert_eq!(
                implied[0] & FLAG_T_INIT_S,
                0,
                "the default sizes leave S clear"
            );
            for (seq, req, batch) in [(2, 2, 2048), (1, 2, u16::MAX), (2, 3, u16::MAX)] {
                let stated = encoded(seq, req, batch, is_ack);
                assert_eq!(
                    stated[0] & FLAG_T_INIT_S,
                    FLAG_T_INIT_S,
                    "sizes {seq}/{req}/{batch} other than the default set S"
                );
                assert_eq!(
                    stated.len(),
                    implied.len() + 3,
                    "S states the resolution byte and the two-byte batch"
                );
            }
        }
    }

    #[test]
    fn pack_sn_res_layout_matches_transport_h() {
        assert_eq!(pack_sn_res(0, 0), 0x00);
        assert_eq!(pack_sn_res(3, 0), 0x03);
        assert_eq!(pack_sn_res(0, 3), 0x0C);
        assert_eq!(pack_sn_res(3, 3), 0x0F);
        assert_eq!(pack_sn_res(2, 1), 0x06);
    }
}

// Under the sender's own feature, which is the one place it is built without
// the receive arm of `codec-keep-alive`.
#[cfg(all(test, feature = "transport-keepalive"))]
mod keep_alive_tests {
    use sce_forge_runtime::codec::Maybe;
    use wz_codecs::transport_keep_alive::{TransportKeepAliveParts, TransportKeepAliveWire};
    use wz_codecs::wire_const;

    /// A KeepAlive as `transport_keep_alive` writes it for this node: the
    /// message id, and no chain, so Z is derived clear.
    const KEEP_ALIVE: TransportKeepAliveParts<'static> = TransportKeepAliveParts {
        header: wire_const::T_MID_KEEP_ALIVE,
        extensions: Maybe::none(),
    };

    /// The KeepAlive a node sends is its message id alone: no flag, no chain,
    /// which upstream writes for a KeepAlive
    /// (`commons/zenoh-codec/src/transport/keepalive.rs` @
    /// `impl<W> WCodec<&KeepAlive, &mut W> for Zenoh080`).
    #[test]
    fn the_keep_alive_sent_is_its_message_id_alone() {
        assert_eq!(super::encode_keep_alive(), [0x04]);
        let mut frame = [0u8; 1];
        TransportKeepAliveWire::write_window(&KEEP_ALIVE, &mut frame)
            .expect("a KeepAlive with no chain is its one header byte");
        assert_eq!(
            frame,
            super::encode_keep_alive(),
            "the document's writer agrees"
        );
    }
}
