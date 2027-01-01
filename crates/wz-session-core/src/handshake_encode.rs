// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! Outbound transport-handshake / close frame encoders.
//!
//! `encode_init` (InitSyn / InitAck), `encode_open` (OpenSyn / OpenAck)
//! and `encode_close` build the transport-message wire bytes for the
//! unicast session handshake and graceful close. Each whole message (header,
//! body, extension chain) is written by hand from its fields where the sender
//! holds them, each extension entry from where it is held and the header's
//! flags from what follows it, as zenoh-pico writes them; the tests hold every
//! message to the bytes its document's writer
//! (`sources/codecs/transport_{init,open,close}.scxml`) writes for the same
//! fields, and the codec's writer takes the place of these bodies once it writes
//! a chain's known extensions from typed fields (size register step
//! `codec-tx-W`). The bodies are verified byte-identical to zenoh-pico's `_z_init_encode` /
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

#[cfg(feature = "codec-init-body")]
use wz_codecs::whatami::WhatAmI;
use wz_codecs::wire_const;

/// The chain a handshake writer is handed: a slice, or a staged fixed chain.
#[cfg(any(feature = "codec-init-body", feature = "codec-open-body"))]
pub use crate::ext_chain::{ChainIter, ChainRef};
#[cfg(any(feature = "codec-init-body", feature = "codec-open-body"))]
use crate::session_init_params::SessionInitParams;
#[cfg(all(
    feature = "alloc",
    any(feature = "codec-init-body", feature = "codec-open-body")
))]
use crate::transport_profile::ExtEntryOwned;
// Every handshake and close message is laid out over the one buffer of an outbound message, so
// each writer is one body for the count and the store.
#[cfg(any(feature = "codec-init-body", feature = "codec-open-body"))]
use crate::lent_layout::Entry;
#[cfg(any(
    feature = "codec-init-body",
    feature = "codec-open-body",
    feature = "codec-close"
))]
use crate::lent_layout::Layout;
// Every writer of an Init's chain is of an Init build; an Open's writer imports it in its body.
#[cfg(feature = "codec-init-body")]
use crate::lent_layout::EntryBody;
#[cfg(any(
    feature = "codec-init-body",
    feature = "codec-open-body",
    feature = "codec-close"
))]
use sce_forge_runtime::codec::CodecError;

#[cfg(feature = "codec-init-body")]
use wz_codecs::init_body::InitBodyS;

/// Build the wire bytes for an Init frame (InitSyn if `is_ack==false`,
/// InitAck if `is_ack==true`). The codec body is the wz `InitBody`,
/// verified byte-identical to zenoh-pico's `_z_init_encode` by
/// `crates/wz-integration-tests/tests/layer3_init_body.rs`. The
/// transport-message header is one byte: `(flags) | T_MID_INIT`.
#[cfg(all(feature = "alloc", feature = "codec-init-body"))]
pub fn encode_init<P, M>(
    params: &SessionInitParams<P, M>,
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
pub fn encode_init_with_caps<P, M>(
    params: &SessionInitParams<P, M>,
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
    crate::tx_buf::over_vec(&mut wire, |out| {
        encode_init_into(out, params, caps, is_ack, extensions, cookie_override)
    })?;
    Ok(wire)
}

/// The sizes an Init message advertises: the `sn_res` pair and the batch size, and, in a build with
/// the key-id dictionary, the digest of the session's.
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
    /// The digest of the key-id dictionary the session was opened with
    /// (`crate::shared_key_ids::KeyIds::digest`), `None` for a session with none, whose message
    /// says nothing of it.
    #[cfg(feature = "shared-key-ids")]
    pub dictionary: Option<u64>,
    /// The tag of the link (`crate::link_tag`), `None` for one that says none.
    #[cfg(feature = "datagram-close-tag")]
    pub tag: Option<core::num::NonZeroU32>,
}

#[cfg(feature = "codec-init-body")]
impl InitCaps {
    /// What `params` advertises as it stands, as an InitSyn does. The parameters hold no
    /// dictionary, so it says nothing of one.
    pub fn of<P, M>(params: &SessionInitParams<P, M>) -> Self {
        Self {
            seq_num_res: params.seq_num_res.wire_code(),
            req_id_res: params.req_id_res,
            // R311kj — the wire NEVER carries the internal 0 = "unset"
            // sentinel (a pico peer would adopt it and size a 0-byte TX
            // wbuf); the effective accessor is the advertisement SSOT.
            batch_size: params.effective_batch_size(),
            #[cfg(feature = "shared-key-ids")]
            dictionary: None,
            #[cfg(feature = "datagram-close-tag")]
            tag: None,
        }
    }
}

/// `encode_init` laid out next in `out`: the bytes of a heap `Vec` (what
/// `encode_init` passes) or the slot a link lent, so the frame is written once
/// where it will be sent and nothing is allocated to build it.
///
/// The whole message is written from its fields (`InitMessage`): the parameters' own zid
/// and cookie are read where they are, not copied, the extension chain is read where it is
/// held, and the header's A, S and Z flags are derived from what is written. Whether the
/// frame fitted is the layout's to answer (`Layout::stored`).
///
/// `caps` is what the message advertises ([`InitCaps::of`] for an InitSyn, the
/// peer-capped value for an InitAck). The cookie rules are those of
/// `encode_init`'s: an InitSyn never carries one, an InitAck carries
/// `cookie_override` or, without one, the parameters' own.
#[cfg(feature = "codec-init-body")]
// Out of line: every Init send writes through this one body (`encode_init` and the lend-only
// send alike).
#[inline(never)]
pub fn encode_init_into<P, M>(
    out: &mut Layout<'_>,
    params: &SessionInitParams<P, M>,
    caps: InitCaps,
    is_ack: bool,
    extensions: ChainRef<'_>,
    cookie_override: Option<&[u8]>,
) -> Result<(), CodecError> {
    let message = init_message(params, caps, is_ack, cookie_override)?;
    message.lay(
        out,
        extensions,
        &[
            region_entry(params),
            #[cfg(feature = "shared-key-ids")]
            dictionary_entry(caps),
            #[cfg(feature = "datagram-close-tag")]
            caps.tag.map(crate::link_tag::entry),
        ],
    );
    Ok(())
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
pub(crate) fn encode_init_patch_into<P, M>(
    out: &mut Layout<'_>,
    params: &SessionInitParams<P, M>,
    caps: InitCaps,
    is_ack: bool,
    cookie_override: Option<&[u8]>,
) -> Result<(), CodecError> {
    let message = init_message(params, caps, is_ack, cookie_override)?;
    let patch = Entry {
        header: crate::extpatch::PATCH_EXT_ID | crate::ext_header::EXT_ENC_Z64,
        body: EntryBody::Zint(u64::from(crate::extpatch::CURRENT_PATCH)),
    };
    // The digest of the build's key table follows the patch level, as a staged chain holds it
    // (`crate::extkeytable`).
    #[cfg(feature = "static-key-ids")]
    let table = crate::extkeytable::OWN_DIGEST.map(|digest| Entry {
        header: crate::extkeytable::KEY_TABLE_EXT_HEADER,
        body: EntryBody::Zint(digest),
    });
    #[cfg(not(feature = "static-key-ids"))]
    let table = None;
    message.lay(
        out,
        ChainRef::Slice(&[]),
        &[
            Some(patch),
            table,
            region_entry(params),
            #[cfg(feature = "shared-key-ids")]
            dictionary_entry(caps),
            #[cfg(feature = "datagram-close-tag")]
            caps.tag.map(crate::link_tag::entry),
        ],
    );
    Ok(())
}

/// The region name this node is configured with as the entry that closes an Init's chain, none
/// where it is configured with none. It is the node's configuration, not a staged entry: it is
/// written after the chain because its id (0x8) is the largest an Init carries, and the entry
/// before it is written with the continuation bit. A `RegionName` is within the ZBuf's length
/// by its type.
#[cfg(feature = "codec-init-body")]
fn region_entry<P, M>(params: &SessionInitParams<P, M>) -> Option<Entry<'_>> {
    params.region.as_ref().map(|name| Entry {
        header: crate::extregion::REGION_NAME_EXT_HEADER,
        body: EntryBody::Zbuf(name.as_str().as_bytes()),
    })
}

/// The digest `caps` advertises of the session's key-id dictionary (`crate::extkeytable`), none for
/// a session opened with none. The session's own, as the region name is, so no staged chain holds
/// it; written last, where upstream's own entries come first.
#[cfg(all(feature = "codec-init-body", feature = "shared-key-ids"))]
fn dictionary_entry(caps: InitCaps) -> Option<Entry<'static>> {
    caps.dictionary.map(|digest| Entry {
        header: crate::extkeytable::DICTIONARY_EXT_HEADER,
        body: EntryBody::Zint(digest),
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

/// The most entries a handshake chain a session stages holds: one per place of the staged chain,
/// counted where the staged chain is declared (`ext_chain`). A chain of any length is written,
/// read where it is held; this is the length a session's own chains reach.
#[cfg(any(feature = "codec-init-body", feature = "codec-open-body"))]
pub use crate::ext_chain::STAGED_CHAIN_MAX;

/// The extension chain of a transport message: the entries `held` holds, read where they are,
/// then those of `after` there are, each with the continuation bit set but the last's, whatever
/// the held header says. One body every handshake chain is written by, not generic, so it is
/// compiled once whoever sends it.
#[cfg(any(feature = "codec-init-body", feature = "codec-open-body"))]
#[inline(never)]
fn lay_chain(out: &mut Layout<'_>, held: ChainRef<'_>, after: &[Option<Entry<'_>>]) {
    let mut left = held.len().saturating_add(after.iter().flatten().count());
    for entry in held
        .iter()
        .map(Entry::of)
        .chain(after.iter().flatten().copied())
    {
        left = left.saturating_sub(1);
        out.entry(entry, left > 0);
    }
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

/// The fields of an Init message, borrowed where the parameters hold them. The header presents
/// the message id; A and S follow from the fields (a cookie, sizes other than the implied ones)
/// and Z from the chain written after them.
#[cfg(feature = "codec-init-body")]
struct InitMessage<'p> {
    cbyte: u8,
    zid: &'p [u8],
    cookie: Option<&'p [u8]>,
    s: InitBodyS,
}

#[cfg(feature = "codec-init-body")]
impl InitMessage<'_> {
    /// The message, with `chain` and then `after` as its extensions: `_z_init_encode`'s fields
    /// behind the header, the sizes only where one is not the implied one, the cookie as its
    /// length and its bytes.
    fn lay(&self, out: &mut Layout<'_>, chain: ChainRef<'_>, after: &[Option<Entry<'_>>]) {
        let s = (self.s != INIT_S_IMPLIED).then_some(self.s);
        let mut header = wire_const::T_MID_INIT;
        if self.cookie.is_some() {
            header |= wire_const::FLAG_T_INIT_A;
        }
        if s.is_some() {
            header |= wire_const::FLAG_T_INIT_S;
        }
        if !chain.is_empty() || after.iter().any(Option::is_some) {
            header |= wire_const::FLAG_T_Z;
        }
        out.byte(header);
        // The protocol's, not a parameter: see `SessionInitParams`.
        out.byte(wire_const::PROTOCOL_VERSION);
        out.byte(self.cbyte);
        out.bytes(self.zid);
        if let Some(s) = s {
            out.byte(s.sn_res);
            out.bytes(&s.batch_size.to_le_bytes());
        }
        if let Some(cookie) = self.cookie {
            out.zbuf(cookie);
        }
        lay_chain(out, chain, after);
    }
}

/// The Init message [`encode_init_into`] writes.
/// `LengthOutOfRange` for a zid outside the protocol's 1..=16 bytes or a cookie
/// past its `u16` length, before a byte is written.
#[cfg(feature = "codec-init-body")]
fn init_message<'p, P, M>(
    params: &'p SessionInitParams<P, M>,
    caps: InitCaps,
    is_ack: bool,
    cookie_override: Option<&'p [u8]>,
) -> Result<InitMessage<'p>, CodecError> {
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
    let zid = params.zid.as_slice_apart();
    if !(1..=16).contains(&zid.len()) || cookie.is_some_and(|c| u16::try_from(c.len()).is_err()) {
        return Err(CodecError::LengthOutOfRange);
    }
    // A `SessionZid` is 1..=16 bytes, the lengths `init_cbyte` can pack.
    Ok(InitMessage {
        cbyte: init_cbyte(params.whatami, zid.len()),
        zid,
        cookie,
        s: InitBodyS {
            sn_res: pack_sn_res(caps.seq_num_res, caps.req_id_res),
            batch_size: caps.batch_size,
        },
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
pub fn encode_open<P, M>(
    params: &SessionInitParams<P, M>,
    is_ack: bool,
    cookie_override: Option<&[u8]>,
    extensions: &[ExtEntryOwned],
) -> Result<Vec<u8>, CodecError> {
    encode_open_chain(
        params,
        is_ack,
        cookie_override,
        extensions.into(),
        #[cfg(feature = "datagram-close-tag")]
        None,
    )
}

/// [`encode_open`] of a chain as its writers read it, a staged chain or a slice, with the tag of
/// the link behind it where the Open says one (`crate::link_tag`).
#[cfg(all(feature = "alloc", feature = "codec-open-body"))]
pub(crate) fn encode_open_chain<P, M>(
    params: &SessionInitParams<P, M>,
    is_ack: bool,
    cookie_override: Option<&[u8]>,
    extensions: ChainRef<'_>,
    #[cfg(feature = "datagram-close-tag")] tag: Option<core::num::NonZeroU32>,
) -> Result<Vec<u8>, CodecError> {
    // No reservation up front, for the reason `encode_init_with_caps` gives: an
    // Open body has no largest frame at all, its cookie length being a `usize`.
    let mut wire = Vec::new();
    crate::tx_buf::over_vec(&mut wire, |out| {
        lay_open(
            out,
            params,
            params.initial_sn,
            is_ack,
            cookie_override,
            extensions,
            #[cfg(feature = "datagram-close-tag")]
            tag,
        );
        Ok(())
    })?;
    Ok(wire)
}

/// `encode_open` laid out next in `out`, with the Open body's
/// `initial_sn` named instead of read from `params`.
///
/// The ring origin is DERIVED at the Open seam (R311y816:
/// `SessionLinkActions::encode_open_with_role` computes it from the two zids and
/// the negotiated mask), and a sender that had to put it into a clone of the
/// parameter bundle to say so would copy the zid, the cookie and the signing key
/// for one number. Taking it as an argument leaves the bundle where it is. See
/// [`encode_init_into`] for where it is laid out; the whole message is written from its
/// fields (`OpenMessage`).
#[cfg(feature = "codec-open-body")]
pub fn encode_open_into<P, M>(
    out: &mut Layout<'_>,
    params: &SessionInitParams<P, M>,
    initial_sn: u64,
    is_ack: bool,
    cookie_override: Option<&[u8]>,
    extensions: ChainRef<'_>,
) {
    lay_open(
        out,
        params,
        initial_sn,
        is_ack,
        cookie_override,
        extensions,
        #[cfg(feature = "datagram-close-tag")]
        None,
    );
}

/// [`encode_open_into`] with the tag of the link behind the chain, where the Open says one
/// (`crate::link_tag`).
#[cfg(feature = "codec-open-body")]
fn lay_open<P, M>(
    out: &mut Layout<'_>,
    params: &SessionInitParams<P, M>,
    initial_sn: u64,
    is_ack: bool,
    cookie_override: Option<&[u8]>,
    extensions: ChainRef<'_>,
    #[cfg(feature = "datagram-close-tag")] tag: Option<core::num::NonZeroU32>,
) {
    let message = open_message(params, initial_sn, is_ack, cookie_override);
    let has_ext = !extensions.is_empty();
    #[cfg(feature = "datagram-close-tag")]
    let has_ext = has_ext || tag.is_some();
    out.byte(message.header(has_ext));
    message.lay_body(out);
    lay_chain(
        out,
        extensions,
        &[
            #[cfg(feature = "datagram-close-tag")]
            tag.map(crate::link_tag::entry),
        ],
    );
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
/// Z is `has_ext`, since this half is handed no chain; A, T and the message id follow from
/// the fields as the Open written whole has them (`OpenMessage::header`).
// Its callers: the lend-only Open send in `session_actions`, whose gate this
// carries, the count of the least batch (`SessionLinkActions::peer_batch_holds_session`), and the
// test that holds its two halves to the Open written whole.
#[cfg(any(
    all(
        wz_frame_admission,
        feature = "session-unicast",
        feature = "codec-init-body",
        feature = "codec-open-body"
    ),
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
pub(crate) fn encode_open_head_into<P, M>(
    out: &mut Layout<'_>,
    params: &SessionInitParams<P, M>,
    // The lease of the node a taken link answers by its statement, in place of the session's;
    // a build that answers no node announces the session's and carries no argument for it.
    #[cfg(all(feature = "link-settings", feature = "session-unicast-accept"))] lease_ms: u64,
    initial_sn: u64,
    is_ack: bool,
    cookie_override: Option<&[u8]>,
    has_ext: bool,
) {
    let message = open_message(params, initial_sn, is_ack, cookie_override);
    #[cfg(all(feature = "link-settings", feature = "session-unicast-accept"))]
    let message = {
        let (lease_in_seconds, lease) = crate::lease::lease_to_wire(lease_ms);
        OpenMessage {
            lease_in_seconds,
            lease,
            ..message
        }
    };
    out.byte(message.header(has_ext));
    message.lay_body(out);
}

/// The extension chain of a held Open written after its head
/// (`encode_open_head_into`), by the one body every handshake chain is written by
/// ([`lay_chain`]), with the continuation bit set on every entry but the last.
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
    out: &mut Layout<'_>,
    entries: ChainRef<'_>,
    // The tag of the link, behind the chain held (`crate::link_tag`).
    #[cfg(feature = "datagram-close-tag")] tag: Option<core::num::NonZeroU32>,
) {
    lay_chain(
        out,
        entries,
        &[
            #[cfg(feature = "datagram-close-tag")]
            tag.map(crate::link_tag::entry),
        ],
    );
}

/// `encode_held_chain_into` for a build that stages no handshake extension (`ext_chain`): the
/// chain of its Open is the bound this node announces for the peer, when it announces one,
/// presented from the value with no chain held for it. The bytes are those
/// `encode_held_chain_into` writes for the chain of that one entry
/// ([`crate::extbound::encode_remote_bound_ext`]), and nothing for none, which is what such a
/// build staged on the Open it sent. A build without `handshake-regions` announces no bound, and has
/// use for it only for the tag of a link, the entry behind the bound (`crate::link_tag`).
#[cfg(any(
    all(
        not(wz_ext_chains),
        feature = "storage-profile",
        feature = "session-unicast",
        feature = "codec-open-body",
        feature = "session-unicast-open",
        any(feature = "handshake-regions", feature = "datagram-close-tag")
    ),
    all(
        test,
        feature = "alloc",
        feature = "codec-init-body",
        feature = "codec-open-body"
    )
))]
pub(crate) fn encode_open_bound_into(
    out: &mut Layout<'_>,
    bound: Option<crate::extbound::Bound>,
    #[cfg(feature = "datagram-close-tag")] tag: Option<core::num::NonZeroU32>,
) {
    use crate::lent_layout::EntryBody;
    let entry = bound.map(|bound| Entry {
        header: crate::extbound::REMOTE_BOUND_EXT_HEADER,
        body: EntryBody::Zint(u64::from(bound as u8)),
    });
    #[cfg(feature = "datagram-close-tag")]
    lay_chain(
        out,
        ChainRef::Slice(&[]),
        &[entry, tag.map(crate::link_tag::entry)],
    );
    // The chain's one entry, so its continuation bit is clear.
    #[cfg(not(feature = "datagram-close-tag"))]
    if let Some(entry) = entry {
        out.entry(entry, false);
    }
}

/// The fields of an Open message, borrowed where the parameters hold them. The header presents
/// the message id and the lease unit (T); A follows from the fields (no cookie) and Z from the
/// chain written after them.
#[cfg(feature = "codec-open-body")]
struct OpenMessage<'p> {
    lease_in_seconds: bool,
    lease: u64,
    initial_sn: u64,
    cookie: Option<&'p [u8]>,
}

#[cfg(feature = "codec-open-body")]
impl OpenMessage<'_> {
    /// The header, with Z where `has_ext` says a chain follows.
    fn header(&self, has_ext: bool) -> u8 {
        let mut header = wire_const::T_MID_OPEN;
        if self.lease_in_seconds {
            header |= wire_const::FLAG_T_OPEN_T;
        }
        if self.cookie.is_none() {
            header |= wire_const::FLAG_T_OPEN_A;
        }
        if has_ext {
            header |= wire_const::FLAG_T_Z;
        }
        header
    }

    /// The fields behind the header, as `_z_open_encode` writes them: the lease, the initial
    /// sequence number, and the cookie as its length and its bytes where there is one.
    fn lay_body(&self, out: &mut Layout<'_>) {
        out.vle(self.lease);
        out.vle(self.initial_sn);
        if let Some(cookie) = self.cookie {
            out.zbuf(cookie);
        }
    }
}

/// The Open message [`encode_open_into`] writes, and whose head
/// `encode_open_head_into` writes.
#[cfg(feature = "codec-open-body")]
fn open_message<'p, P, M>(
    params: &'p SessionInitParams<P, M>,
    initial_sn: u64,
    is_ack: bool,
    cookie_override: Option<&'p [u8]>,
) -> OpenMessage<'p> {
    // R311ku — the T flag is DERIVED, not configured: a whole-second
    // lease compacts to the seconds form, pico `_z_t_msg_make_open_syn`
    // / `_ack` parity (definitions/transport.c:196-214; the pre-ku
    // manual `lease_in_seconds` knob let wz send `T=0 + VLE 10000`
    // where pico always compacts to `T=1 + VLE 10`).
    let (lease_in_seconds, lease) = crate::lease::lease_to_wire(params.lease_ms);
    OpenMessage {
        lease_in_seconds,
        lease,
        initial_sn,
        // An OpenSyn echoes the cookie; an OpenAck carries none.
        cookie: (!is_ack).then(|| cookie_override.unwrap_or(&params.cookie)),
    }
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
/// The heap form, for a caller that keeps the bytes; a session hands its Close over from the
/// stack (`write_close`).
#[cfg(all(feature = "alloc", feature = "codec-close"))]
pub fn encode_close(reason: u8, session: bool) -> Vec<u8> {
    close_bytes(reason, session).to_vec()
}

/// A Close as `_z_close_encode` writes it: the header with the scope (S), then the reason. A
/// Close declares no extension of its own, so Z is clear.
#[cfg(feature = "codec-close")]
const fn close_bytes(reason: u8, session: bool) -> [u8; crate::close_reason::CLOSE_BYTES] {
    let header = if session {
        wire_const::T_MID_CLOSE | wire_const::FLAG_T_CLOSE_S
    } else {
        wire_const::T_MID_CLOSE
    };
    [header, reason]
}

/// `encode_close` laid out next in `out`: the bytes of a record or a slot, so a close is two bytes
/// written where they will be sent and not a vector built to be copied.
///
/// Out of line, as the codec's one body every Close of a session is written by: the
/// codec-elision gate judges `codec-close` by this name (`CODEC_ELISION_WITNESS` in
/// `scripts/measure-codec-footprint.sh`), present in the baseline build and absent where the
/// codec is off, and an inlined body would leave the name to its callers' inlining.
#[cfg(feature = "codec-close")]
#[inline(never)]
pub fn write_close(out: &mut Layout<'_>, reason: u8, session: bool) {
    out.bytes(&close_bytes(reason, session));
}

/// [`write_close`] of a link whose Close says `tag` (`crate::link_tag`), the one entry of its chain;
/// the two bytes alone for one that says none.
#[cfg(feature = "datagram-close-tag")]
pub fn write_close_of_link(
    out: &mut Layout<'_>,
    reason: u8,
    session: bool,
    tag: Option<core::num::NonZeroU32>,
) {
    let Some(tag) = tag else {
        return write_close(out, reason, session);
    };
    let [header, reason] = close_bytes(reason, session);
    out.byte(header | wire_const::FLAG_T_Z);
    out.byte(reason);
    out.entry(crate::link_tag::entry(tag), false);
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

/// The Close a session begins in its group with, ahead of its first JOIN in one datagram
/// (`SessionLinkActions::send_join`): what stood at this address before is over. No node leaves a group
/// by its reason, zenoh's going by GENERIC alone and zenoh-pico's by no Close, so a member that knows it
/// reads the two as one (`crate::multicast_rx`). It carries no extension: zenoh-pico reads a Close by its
/// reason alone, and what is left of it as another message.
// Where it is sent (`SessionLinkActions::join_group`) or read (`crate::multicast_rx`).
#[cfg(all(
    feature = "session-multicast",
    feature = "codec-join",
    feature = "codec-close",
    feature = "storage-profile",
    any(
        feature = "codec-frame",
        all(feature = "transport-keepalive", wz_data_send)
    )
))]
pub(crate) const MULTICAST_FORMER_CLOSE: [u8; crate::close_reason::CLOSE_BYTES] = close_bytes(
    crate::close_reason::CloseReason::Expired as u8,
    MULTICAST_CLOSE_SESSION,
);

/// The scope of a group's Close: link-only, the S flag clear.
#[cfg(feature = "codec-close")]
const MULTICAST_CLOSE_SESSION: bool = false;

/// `encode_multicast_close` into a byte slice the caller holds: how many of `out`'s
/// bytes the datagram occupies (two). The departing Close of a drive loop that keeps
/// no heap, written into an array on its stack. The reason and the scope are
/// `encode_multicast_close`'s own constants, so the two cannot send different
/// departures; `CodecError::BufferOverflow` when `out` has no room for them.
#[cfg(feature = "codec-close")]
pub fn encode_multicast_close_into_slice(out: &mut [u8]) -> Result<usize, CodecError> {
    let close = close_bytes(MULTICAST_CLOSE_REASON, MULTICAST_CLOSE_SESSION);
    out.get_mut(..close.len())
        .ok_or(CodecError::BufferOverflow)?
        .copy_from_slice(&close);
    Ok(close.len())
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
    pub(super) fn open_params(lease_ms: u64) -> crate::session_init_params::SessionInitParams {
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
                crate::tx_buf::over_vec(&mut direct, |out| {
                    super::encode_init_patch_into(
                        out,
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
        let longest = crate::ext_chain::STAGED_CHAIN_MAX;
        let past = (0..=longest)
            .map(|at| {
                crate::extpatch::encode_patch_ext_at(u8::try_from(at).expect("a handful of places"))
            })
            .collect();
        (past, [0, 1, longest - 1, longest, longest + 1])
    }

    /// A chain of every length, as long as a session stages, shorter, and longer, which only a
    /// caller of the public encoders hands in, is written in every build, every entry in order
    /// where it is held with the last closing the message: the chain is read where it is held,
    /// so no build holds it again to write it and none refuses a longer one. Turned red by a
    /// writer that holds the entries in a place of a fixed length again.
    #[cfg(all(feature = "alloc", feature = "codec-open-body"))]
    #[test]
    fn a_chain_of_any_length_is_written_whole() {
        use crate::extpatch::PATCH_EXT_ID;
        let params = open_params(10_000);
        let entry_header = PATCH_EXT_ID | crate::ext_header::EXT_ENC_Z64;
        let (past, lengths) = bounded_chains();
        let bare = super::encode_init(&params, false, &[], None).expect("no chain");
        for len in lengths {
            let wire = super::encode_init(&params, false, &past[..len], None)
                .expect("a chain of any length is written");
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

    /// The one writer of a handshake chain writes a chain of every length into a window the
    /// caller holds, in every build, one with no allocator and one whose storage is fixed at the
    /// open among them: each entry where it is held, the continuation bit on every entry but the
    /// last, nothing past the chain. Turned red by a writer that refuses a chain longer than the
    /// places a session stages, or sets the continuation bit on the last entry.
    #[test]
    fn a_chain_longer_than_a_session_stages_is_written_in_place() {
        use crate::ext_header::{EXT_ENC_Z64, EXT_FLAG_Z};
        use crate::extpatch::{encode_patch_ext_at, PATCH_EXT_ID};
        const LONGEST: usize = crate::ext_chain::STAGED_CHAIN_MAX;
        let held: [crate::transport_profile::ExtEntryOwned; LONGEST + 3] =
            core::array::from_fn(|at| {
                encode_patch_ext_at(u8::try_from(at).expect("a handful of places"))
            });
        for len in [0, 1, LONGEST, LONGEST + 1, LONGEST + 3] {
            let mut room = [0u8; 2 * (LONGEST + 3) + 1];
            let left = {
                let mut out = crate::lent_layout::Layout::window(&mut room);
                super::lay_chain(&mut out, super::ChainRef::Slice(&held[..len]), &[]);
                out.left().expect("the window holds the chain")
            };
            assert_eq!(left, room.len() - 2 * len, "{len} entries: two bytes each");
            for (at, entry) in room[..2 * len].chunks(2).enumerate() {
                let more = if at + 1 < len { EXT_FLAG_Z } else { 0 };
                assert_eq!(
                    entry,
                    [
                        PATCH_EXT_ID | EXT_ENC_Z64 | more,
                        u8::try_from(at).expect("a place")
                    ],
                    "{len} entries: entry {at}"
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

    /// What the widest Init of `params` advertises: its sizes, and the widest digest of a dictionary
    /// in a build that announces one.
    #[cfg(all(
        feature = "alloc",
        feature = "codec-open-body",
        not(feature = "session-fixed-storage")
    ))]
    fn widest_caps(params: &crate::session_init_params::SessionInitParams) -> super::InitCaps {
        super::InitCaps {
            #[cfg(feature = "shared-key-ids")]
            dictionary: Some(u64::MAX),
            #[cfg(feature = "datagram-close-tag")]
            tag: Some(core::num::NonZeroU32::MAX),
            ..super::InitCaps::of(params)
        }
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
        let caps = widest_caps(&params);
        let init = |is_ack: bool, chain: &[_], cookie: Option<&[u8]>| {
            super::encode_init_with_caps(&params, caps, is_ack, chain.into(), cookie)
                .expect("encodes")
        };
        let init_syn = init(false, &init_syn, None);
        let init_ack = init(true, &init_ack, Some(&cookie));
        let open = |is_ack: bool, cookie: Option<&[u8]>, chain: &[_]| {
            super::encode_open_chain(
                &params,
                is_ack,
                cookie,
                chain.into(),
                #[cfg(feature = "datagram-close-tag")]
                Some(core::num::NonZeroU32::MAX),
            )
            .expect("encodes")
        };
        let open_syn = open(false, Some(&cookie), &open_syn);
        let open_ack = open(true, None, &open_ack);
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
    /// measures at another width than the write stores it.
    #[cfg(all(
        feature = "alloc",
        feature = "codec-open-body",
        not(feature = "session-fixed-storage")
    ))]
    #[test]
    fn the_widest_handshake_messages_are_counted_as_long_as_they_are_written() {
        use crate::handshake_bound::HANDSHAKE_MESSAGE_MAX_BYTES;
        use crate::tx_buf::{over_slice, Layout};
        use sce_forge_runtime::codec::CodecError;
        type Write<'w> = &'w dyn Fn(&mut Layout<'_>) -> Result<(), CodecError>;
        let (params, cookie, [init_syn, init_ack, open_syn, open_ack]) = widest_handshakes();
        let caps = widest_caps(&params);
        let cookie = Some(cookie.as_slice());
        let sn = params.initial_sn;
        let writes: [(&str, Write<'_>, alloc::vec::Vec<u8>); 4] = [
            (
                "InitSyn",
                &|out: &mut Layout<'_>| {
                    super::encode_init_into(
                        out,
                        &params,
                        caps,
                        false,
                        init_syn.as_slice().into(),
                        None,
                    )
                },
                super::encode_init_with_caps(
                    &params,
                    caps,
                    false,
                    init_syn.as_slice().into(),
                    None,
                )
                .expect("InitSyn"),
            ),
            (
                "InitAck",
                &|out: &mut Layout<'_>| {
                    super::encode_init_into(
                        out,
                        &params,
                        caps,
                        true,
                        init_ack.as_slice().into(),
                        cookie,
                    )
                },
                super::encode_init_with_caps(
                    &params,
                    caps,
                    true,
                    init_ack.as_slice().into(),
                    cookie,
                )
                .expect("InitAck"),
            ),
            (
                "OpenSyn",
                &|out: &mut Layout<'_>| {
                    super::encode_open_into(
                        out,
                        &params,
                        sn,
                        false,
                        cookie,
                        open_syn.as_slice().into(),
                    );
                    Ok(())
                },
                super::encode_open(&params, false, cookie, &open_syn).expect("OpenSyn"),
            ),
            (
                "OpenAck",
                &|out: &mut Layout<'_>| {
                    super::encode_open_into(
                        out,
                        &params,
                        sn,
                        true,
                        None,
                        open_ack.as_slice().into(),
                    );
                    Ok(())
                },
                super::encode_open(&params, true, None, &open_ack).expect("OpenAck"),
            ),
        ];
        for (name, write, made) in writes {
            let mut count = Layout::count();
            write(&mut count).expect(name);
            let mut room = alloc::vec![0u8; HANDSHAKE_MESSAGE_MAX_BYTES];
            let len = over_slice(&mut room, write).expect(name);
            assert_eq!(
                count.counted(),
                len,
                "{name}: counted as long as it is written"
            );
            assert_eq!(
                made.as_slice(),
                &room[..len],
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
                    let whole_written = crate::tx_buf::over_vec(&mut whole, |out| {
                        super::encode_open_into(out, &params, 1234, is_ack, cookie, chain.into());
                        Ok(())
                    });
                    let mut split = alloc::vec::Vec::new();
                    crate::tx_buf::over_vec(&mut split, |out| {
                        super::encode_open_head_into(
                            out,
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
                        );
                        Ok(())
                    })
                    .expect("head");
                    let chain_written = crate::tx_buf::over_vec(&mut split, |out| {
                        super::encode_held_chain_into(
                            out,
                            chain.into(),
                            #[cfg(feature = "datagram-close-tag")]
                            None,
                        );
                        Ok(())
                    });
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
            crate::tx_buf::over_vec(&mut staged, |out| {
                super::encode_held_chain_into(
                    out,
                    held.as_slice().into(),
                    #[cfg(feature = "datagram-close-tag")]
                    None,
                );
                Ok(())
            })
            .expect("held");
            let mut direct = alloc::vec::Vec::new();
            crate::tx_buf::over_vec(&mut direct, |out| {
                super::encode_open_bound_into(
                    out,
                    bound,
                    #[cfg(feature = "datagram-close-tag")]
                    None,
                );
                Ok(())
            })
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
                #[cfg(feature = "shared-key-ids")]
                dictionary: None,
                #[cfg(feature = "datagram-close-tag")]
                tag: None,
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

/// The handshake messages written by the codec's generated writers from the codec's parts: what
/// the tests hold the hand-written bodies to, and what they hold the codec's writer to once it
/// takes their place (size register step `codec-tx-W`).
#[cfg(all(
    test,
    feature = "alloc",
    feature = "codec-init-body",
    feature = "codec-open-body",
    feature = "codec-close"
))]
mod codec_oracle {
    use super::*;
    use crate::transport_profile::ExtEntryOwnedVariant;
    use alloc::vec::Vec;
    use sce_forge_runtime::codec::{Bounded, Bytes, FrameSlice, Maybe, VecSink};
    use wz_codecs::ext_entry::{ExtEntryParts, ExtEntryPartsBody};

    type ZbufBytes<'a> = Bytes<'a, 4294967295>;

    /// The ZBuf bodies of `chain`, held so the parts can lend them.
    fn zbufs(chain: &[ExtEntryOwned]) -> Vec<Option<ZbufBytes<'_>>> {
        chain
            .iter()
            .map(|entry| match &entry.body {
                ExtEntryOwnedVariant::CodecZenohExtZbuf(z) => Some(z.value.as_bytes()),
                _ => None,
            })
            .collect()
    }

    /// `chain` as the codec's parts, each ZBuf body lent from `zbufs`.
    fn parts<'a>(
        chain: &'a [ExtEntryOwned],
        zbufs: &'a [Option<ZbufBytes<'a>>],
    ) -> Vec<ExtEntryParts<'a>> {
        const NO_BODY: wz_codecs::ext_unit::ExtUnitParts = wz_codecs::ext_unit::ExtUnitParts {};
        chain
            .iter()
            .zip(zbufs)
            .map(|(entry, zbuf)| ExtEntryParts {
                header: entry.header,
                body: match (&entry.body, zbuf) {
                    (ExtEntryOwnedVariant::CodecZenohExtUnit(_), _) => {
                        ExtEntryPartsBody::CodecZenohExtUnit(NO_BODY)
                    }
                    (ExtEntryOwnedVariant::CodecZenohExtZint(z), _) => {
                        ExtEntryPartsBody::CodecZenohExtZint(wz_codecs::ext_zint::ExtZintParts {
                            value: z.value,
                        })
                    }
                    (_, Some(bytes)) => {
                        ExtEntryPartsBody::CodecZenohExtZbuf(wz_codecs::ext_zbuf::ExtZbufParts {
                            value: Bounded::lent(bytes),
                        })
                    }
                    (ExtEntryOwnedVariant::Default { tag, .. }, _) => ExtEntryPartsBody::Default {
                        tag: *tag,
                        body: NO_BODY,
                    },
                    (ExtEntryOwnedVariant::CodecZenohExtZbuf(_), None) => {
                        unreachable!("every ZBuf body is held")
                    }
                },
            })
            .collect()
    }

    fn held<'a>(
        parts: &'a [ExtEntryParts<'a>],
    ) -> Maybe<Bounded<FrameSlice<'a, ExtEntryParts<'a>>, { usize::MAX }, 1>> {
        Bounded::new(FrameSlice::new(parts)).into()
    }

    fn entry(header: u8, body: ExtEntryOwnedVariant) -> ExtEntryOwned {
        ExtEntryOwned { header, body }
    }

    fn zbuf(header: u8, len: usize) -> ExtEntryOwned {
        entry(
            header | crate::ext_header::EXT_ENC_ZBUF,
            ExtEntryOwnedVariant::CodecZenohExtZbuf(crate::transport_profile::ExtZbufOwned {
                value_len: len as u64,
                value: crate::codec_owned::owned_bytes(&alloc::vec![0xa5; len])
                    .expect("within the bound"),
            }),
        )
    }

    /// The chains the oracle is asked over: none, the patch level alone, and every body an entry
    /// can hold, with held headers whose encoding and continuation bits are wrong for their place.
    fn chains() -> [Vec<ExtEntryOwned>; 3] {
        use crate::ext_header::{EXT_ENC_Z64, EXT_FLAG_M, EXT_FLAG_Z};
        let unknown = entry(
            0x0B | crate::ext_header::EXT_ENC_MASK,
            ExtEntryOwnedVariant::Default {
                tag: wz_codecs::ext_entry::ExtEntryUnknownTag::new(3).expect("an unnamed tag"),
                body: wz_codecs::ext_unit::ExtUnit::default(),
            },
        );
        [
            Vec::new(),
            alloc::vec![crate::extpatch::encode_patch_ext_at(
                crate::extpatch::CURRENT_PATCH
            )],
            alloc::vec![
                entry(
                    0x01 | EXT_FLAG_M | EXT_FLAG_Z,
                    ExtEntryOwnedVariant::CodecZenohExtUnit(wz_codecs::ext_unit::ExtUnit::default())
                ),
                entry(
                    0x02 | EXT_ENC_Z64,
                    ExtEntryOwnedVariant::CodecZenohExtZint(wz_codecs::ext_zint::ExtZint {
                        value: u64::MAX,
                    })
                ),
                zbuf(0x04, 0),
                zbuf(0x05 | EXT_FLAG_M, 200),
                unknown,
                entry(
                    0x07 | EXT_ENC_Z64 | EXT_FLAG_Z,
                    ExtEntryOwnedVariant::CodecZenohExtZint(wz_codecs::ext_zint::ExtZint {
                        value: 1,
                    })
                ),
            ],
        ]
    }

    /// The Init the codec's writer writes for `params` with `chain` (the region the parameters
    /// name after it, then the dictionary's digest and the link's tag the sizes state), from the
    /// fields `init_message` reads.
    fn codec_init(
        params: &SessionInitParams,
        caps: InitCaps,
        is_ack: bool,
        chain: &[ExtEntryOwned],
        cookie_override: Option<&[u8]>,
    ) -> Vec<u8> {
        let mut chain = chain.to_vec();
        if let Some(region) = &params.region {
            chain.push(entry(
                crate::extregion::REGION_NAME_EXT_HEADER,
                ExtEntryOwnedVariant::CodecZenohExtZbuf(crate::transport_profile::ExtZbufOwned {
                    value_len: region.as_str().len() as u64,
                    value: crate::codec_owned::owned_bytes(region.as_str().as_bytes())
                        .expect("a region name"),
                }),
            ));
        }
        #[cfg(feature = "shared-key-ids")]
        if let Some(value) = caps.dictionary {
            chain.push(entry(
                crate::extkeytable::DICTIONARY_EXT_HEADER,
                ExtEntryOwnedVariant::CodecZenohExtZint(wz_codecs::ext_zint::ExtZint { value }),
            ));
        }
        #[cfg(feature = "datagram-close-tag")]
        if let Some(tag) = caps.tag {
            chain.push(tag_entry(tag));
        }
        let held_zbufs = zbufs(&chain);
        let parts = parts(&chain, &held_zbufs);
        let zid: Bytes<'_, 16, 1> = Bytes::try_from(params.zid.as_slice()).expect("a zid");
        let cookie: Option<Bytes<'_, 65535>> = is_ack
            .then(|| Bytes::try_from(cookie_override.unwrap_or(&params.cookie)).expect("a cookie"));
        let s = InitBodyS {
            sn_res: pack_sn_res(caps.seq_num_res, caps.req_id_res),
            batch_size: caps.batch_size,
        };
        let message = wz_codecs::transport_init::TransportInitParts {
            header: wire_const::T_MID_INIT,
            body: wz_codecs::init_body::InitBodyParts {
                version: wire_const::PROTOCOL_VERSION,
                cbyte: init_cbyte(params.whatami, params.zid.len()),
                zid: Bounded::lent(&zid),
                cookie: cookie.as_ref().map(Bounded::lent).into(),
                s: (s != INIT_S_IMPLIED).then_some(s),
            },
            extensions: held(&parts),
        };
        let mut wire = Vec::new();
        let Ok(()) = wz_codecs::transport_init::TransportInitWire::encode_form(
            &message,
            &mut VecSink::new(&mut wire),
        );
        wire
    }

    /// The entry that says `tag`, held as a chain of the codec's holds one.
    #[cfg(feature = "datagram-close-tag")]
    fn tag_entry(tag: core::num::NonZeroU32) -> ExtEntryOwned {
        entry(
            crate::link_tag::LINK_TAG_EXT_HEADER,
            ExtEntryOwnedVariant::CodecZenohExtZint(wz_codecs::ext_zint::ExtZint {
                value: u64::from(tag.get()),
            }),
        )
    }

    /// An Open and a Close that say the tag of their link are the codec writer's bytes with the tag's
    /// entry closing the chain, however the Open's chain is written, and the reader of the tag reads
    /// it off each. Turned red by a header whose Z does not say that the entry follows, or an entry
    /// ahead of it with no word of another behind.
    #[cfg(feature = "datagram-close-tag")]
    #[test]
    fn an_open_and_a_close_carry_the_tag_behind_their_chain() {
        use crate::link_tag::said;
        let tag = core::num::NonZeroU32::new(0x1234_5678);
        let params = params(4, 10_000, None);
        let written = |write: &dyn Fn(&mut Layout<'_>)| {
            let mut wire = Vec::new();
            crate::tx_buf::over_vec(&mut wire, |out| {
                write(out);
                Ok(())
            })
            .expect("written");
            wire
        };
        for is_ack in [false, true] {
            for held in chains() {
                let mut chain = held.to_vec();
                chain.extend(tag.map(tag_entry));
                let whole = codec_open(&params, params.initial_sn, is_ack, None, &chain);
                let hand = encode_open_chain(&params, is_ack, None, held.as_slice().into(), tag);
                assert_eq!(hand.expect("encodes"), whole);
                // The last of the chains holds an entry of the reserved encoding, which has no length
                // to read past.
                assert_eq!(said(&whole), tag.filter(|_| held.len() < 2));
                let behind =
                    written(&|out| encode_held_chain_into(out, held.as_slice().into(), tag));
                assert!(whole.ends_with(&behind) && !behind.is_empty());
            }
        }
        use crate::extbound::{encode_remote_bound_ext, Bound};
        for bound in [None, Some(Bound::South)] {
            let held: Vec<_> = bound.map(encode_remote_bound_ext).into_iter().collect();
            assert_eq!(
                written(&|out| encode_open_bound_into(out, bound, tag)),
                written(&|out| encode_held_chain_into(out, held.as_slice().into(), tag)),
                "bound {bound:?}"
            );
        }
        for session in [false, true] {
            let close = written(&|out| write_close_of_link(out, 5, session, tag));
            let mut plain = encode_close(5, session);
            assert_eq!(
                written(&|out| write_close_of_link(out, 5, session, None)),
                plain,
                "a link with no tag writes the Close it always wrote"
            );
            plain[0] |= wire_const::FLAG_T_Z;
            assert_eq!(close[..2], plain[..]);
            assert_eq!(said(&close), tag);
        }
    }

    /// The Open the codec's writer writes, from the fields `open_message` reads.
    fn codec_open(
        params: &SessionInitParams,
        initial_sn: u64,
        is_ack: bool,
        cookie_override: Option<&[u8]>,
        chain: &[ExtEntryOwned],
    ) -> Vec<u8> {
        let held_zbufs = zbufs(chain);
        let parts = parts(chain, &held_zbufs);
        let (in_seconds, lease) = crate::lease::lease_to_wire(params.lease_ms);
        let cookie: Option<Bytes<'_, { usize::MAX }>> = (!is_ack)
            .then(|| Bytes::try_from(cookie_override.unwrap_or(&params.cookie)).expect("a cookie"));
        let message = wz_codecs::transport_open::TransportOpenParts {
            header: if in_seconds {
                wire_const::T_MID_OPEN | wire_const::FLAG_T_OPEN_T
            } else {
                wire_const::T_MID_OPEN
            },
            body: wz_codecs::open_body::OpenBodyParts {
                lease,
                initial_sn,
                cookie: cookie.as_ref().map(Bounded::lent).into(),
            },
            extensions: held(&parts),
        };
        let mut wire = Vec::new();
        let Ok(()) = wz_codecs::transport_open::TransportOpenWire::encode_form(
            &message,
            &mut VecSink::new(&mut wire),
        );
        wire
    }

    fn params(zid_len: usize, lease_ms: u64, region: Option<&str>) -> SessionInitParams {
        let mut params = super::tests::open_params(lease_ms);
        let zid = [0xc3u8; crate::session_zid::ZID_MAX];
        params.zid = crate::session_zid::SessionZid::new(&zid[..zid_len]).expect("a zid");
        params.region =
            region.map(|name| crate::extregion::RegionName::new(name).expect("a region name"));
        params.cookie = crate::session_init_params::cookie_bytes([0x11, 0x22, 0x33]);
        params
    }

    /// An Init states a zid by its bytes up to the last non-zero one, and their length, whatever
    /// zeros the zid was made with after it. Turned red by an Init that carries a zid's padding,
    /// or whose length counts it.
    #[test]
    fn an_init_states_a_zid_by_its_bytes_up_to_the_last_non_zero_one() {
        let stated = |zid: &[u8]| {
            let mut params = params(1, 10_000, None);
            params.zid = crate::session_zid::SessionZid::new(zid).expect("a zid");
            encode_init(&params, false, &[], None).expect("an Init fits")
        };
        let short = stated(&[0x0a, 0x00, 0x0b]);
        let cbyte = init_cbyte(params(1, 10_000, None).whatami, 3);
        assert!(
            short.windows(4).any(|at| at == [cbyte, 0x0a, 0x00, 0x0b]),
            "the length and the zid's three bytes: {short:02x?}"
        );
        let mut padded = [0u8; crate::session_zid::ZID_MAX];
        padded[..3].copy_from_slice(&[0x0a, 0x00, 0x0b]);
        assert_eq!(stated(&padded), short);
    }

    /// Every Init the hand writer writes is the codec writer's bytes for the same fields: each
    /// role, cookie, size statement, zid length, region and chain, the held entries' encoding and
    /// continuation bits stated again by where they stand. Turned red by a writer that keeps a held
    /// header's `Z` or encoding, sets S for the implied sizes, or writes the region before the
    /// chain, or the dictionary's digest or the link's tag anywhere but behind it, in that order.
    #[test]
    fn an_init_is_the_codecs_bytes_for_its_fields() {
        let long_cookie = [0x5au8; 300];
        let mut compared = 0usize;
        for zid_len in [1, crate::session_zid::ZID_MAX] {
            for region in [None, Some("north")] {
                let params = params(zid_len, 10_000, region);
                for caps in [
                    InitCaps {
                        seq_num_res: 2,
                        req_id_res: 2,
                        batch_size: u16::MAX,
                        #[cfg(feature = "shared-key-ids")]
                        dictionary: None,
                        #[cfg(feature = "datagram-close-tag")]
                        tag: None,
                    },
                    InitCaps {
                        seq_num_res: 1,
                        req_id_res: 2,
                        batch_size: 2048,
                        #[cfg(feature = "shared-key-ids")]
                        dictionary: Some(0x0123_4567_89ab_cdef),
                        #[cfg(feature = "datagram-close-tag")]
                        tag: core::num::NonZeroU32::new(0x1234_5678),
                    },
                ] {
                    for is_ack in [false, true] {
                        for cookie in [None, Some(&[][..]), Some(&long_cookie[..])] {
                            for chain in chains() {
                                let mut hand = Vec::new();
                                crate::tx_buf::over_vec(&mut hand, |out| {
                                    encode_init_into(
                                        out,
                                        &params,
                                        caps,
                                        is_ack,
                                        chain.as_slice().into(),
                                        cookie,
                                    )
                                })
                                .expect("written");
                                assert_eq!(
                                    hand,
                                    codec_init(&params, caps, is_ack, &chain, cookie),
                                    "zid {zid_len} region {region:?} {caps:?} ack {is_ack} \
                                     cookie {:?} {} entries",
                                    cookie.map(<[u8]>::len),
                                    chain.len()
                                );
                                compared += 1;
                            }
                        }
                    }
                }
            }
        }
        assert_eq!(compared, 2 * 2 * 2 * 2 * 3 * 3);
    }

    /// Every Open the hand writer writes is the codec writer's bytes for the same fields, and its
    /// head and chain written apart are the same bytes: each role, lease unit, sequence number,
    /// cookie and chain. Turned red by an A flag read off the role rather than the cookie, or a
    /// lease written in another unit than its T flag says.
    #[test]
    fn an_open_is_the_codecs_bytes_for_its_fields() {
        let mut compared = 0usize;
        for lease_ms in [10_000, 1_500, u64::MAX] {
            let params = params(4, lease_ms, None);
            for initial_sn in [0, 1 << 40] {
                for is_ack in [false, true] {
                    for cookie in [None, Some(&[][..]), Some(&[0x5a; 300][..])] {
                        for chain in chains() {
                            let mut hand = Vec::new();
                            crate::tx_buf::over_vec(&mut hand, |out| {
                                encode_open_into(
                                    out,
                                    &params,
                                    initial_sn,
                                    is_ack,
                                    cookie,
                                    chain.as_slice().into(),
                                );
                                Ok(())
                            })
                            .expect("written");
                            assert_eq!(
                                hand,
                                codec_open(&params, initial_sn, is_ack, cookie, &chain),
                                "lease {lease_ms} sn {initial_sn} ack {is_ack} cookie {:?} {} \
                                 entries",
                                cookie.map(<[u8]>::len),
                                chain.len()
                            );
                            compared += 1;
                        }
                    }
                }
            }
        }
        assert_eq!(compared, 3 * 2 * 2 * 3 * 3);
    }

    /// A Close is the codec writer's two bytes for its reason and scope, through every form a
    /// sender writes it by, and a slice with no room for them is refused. Turned red by a Close
    /// whose S flag is read the other way.
    #[test]
    fn a_close_is_the_codecs_bytes_for_its_fields() {
        for reason in [0u8, 1, 0xff] {
            for session in [false, true] {
                let message = wz_codecs::transport_close::TransportCloseParts {
                    header: if session {
                        wire_const::T_MID_CLOSE | wire_const::FLAG_T_CLOSE_S
                    } else {
                        wire_const::T_MID_CLOSE
                    },
                    body: wz_codecs::close::CloseParts { reason },
                    extensions: Maybe::none(),
                };
                let mut codec = Vec::new();
                let Ok(()) = wz_codecs::transport_close::TransportCloseWire::encode_form(
                    &message,
                    &mut VecSink::new(&mut codec),
                );
                assert_eq!(encode_close(reason, session), codec, "{reason} {session}");
                let mut lent = Vec::new();
                crate::tx_buf::over_vec(&mut lent, |out| {
                    write_close(out, reason, session);
                    Ok(())
                })
                .expect("written");
                assert_eq!(lent, codec, "{reason} {session}: into a buffer");
            }
        }
        let mut room = [0u8; 2];
        assert_eq!(encode_multicast_close_into_slice(&mut room), Ok(2));
        assert_eq!(room.to_vec(), encode_multicast_close());
        assert_eq!(
            encode_multicast_close_into_slice(&mut [0u8; 1]),
            Err(CodecError::BufferOverflow)
        );
    }
}

// Under the sender's own feature.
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
