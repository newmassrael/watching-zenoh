// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! Multicast JOIN datagram surface: encode (the periodic TX beacon),
//! decode (RX classify) and validate (the §3.2 rejection rules).
//!
//! R311kt — hoisted from `wz-runtime-tokio::multicast_glue` so both
//! runtime profiles share one JOIN wire SSOT: the three functions are
//! pure (codecs + [`MulticastParams`] + `TxSn` only — no socket, no
//! clock, no tokio), and the MCU `#![no_std]` multicast loop cannot
//! depend on the tokio crate. The exact multicast sibling of
//! [`crate::handshake_encode`] (the unicast INIT / OPEN / CLOSE encoders,
//! hoisted for the same reason). The tokio drive loop keeps the IO: it
//! calls `encode_join` on the beacon tick and [`decode_join`] /
//! [`judge_join`] in its RX classifier.
//!
//! Alloc note: `encode_join` returns an owned `Vec` and exists on the heap
//! profile only; [`encode_join_into`] writes the same datagram through a sink the
//! caller holds, and `MulticastParams` holds its zid as the session bytes of its
//! profile, so the rest of the module (the decode, the validation, the sink
//! encode) compiles with no allocator (fixed-memory step S9e).

#[cfg(feature = "alloc")]
use alloc::vec::Vec;

#[cfg(feature = "transport-qos")]
use sce_forge_runtime::codec::ArraySink;
#[cfg(feature = "alloc")]
use sce_forge_runtime::codec::VecSink;
use sce_forge_runtime::codec::{BoundedWrite, CodecError, SceSink, Vle};
use wz_codecs::join::Join;
pub use wz_codecs::join_life::JoinLife;
#[cfg(test)]
use wz_codecs::transport_join::TransportJoinWire;
use wz_codecs::whatami::WhatAmI;
use wz_codecs::wire_const;

use crate::lent_layout::{Entry, EntryBody};

use crate::multicast_dispatch::JoinBaseline;
use crate::multicast_params::{
    pack_res_cbyte, unpack_res_cbyte, GroupJoinRule, MulticastParams, PROTOCOL_DEFAULT_BATCH_SIZE,
    PROTOCOL_DEFAULT_RESOLUTION,
};
use crate::sn::MulticastTxConduits;

// R311y227 — the JOIN QoS-SN extension header byte: id `0x1` | M (mandatory,
// `0x10`) | ENC_ZBUF (`0x40`) = `0x51` — byte-identical to zenoh-pico
// `_Z_MSG_EXT_ID_JOIN_QOS` (protocol/ext.h:46) and zenoh's `join::ext::QoS::ID`.
// A qos JOIN carries this ZBUF ext (`[0x51][VLE(len)][Priority::NUM * 2 VLE SNs]`)
// after the base body. The QoS ext is emitted FIRST when a Patch ext follows it,
// matching pico's own order (transport.c @ `_Z_MSG_EXT_ID_JOIN_QOS` before
// `_Z_MSG_EXT_ID_JOIN_PATCH`); the chain-MORE bit (`0x80`) it then carries, and the
// header's `Z`, are the writer's, from where the entry stands ([`join_chain`]).
const JOIN_QOS_EXT_HEADER: u8 = crate::join_decode::JOIN_QOS_EXT_EID;

/// The JOIN Patch extension header byte — id `0x7`, Z64/ZINT encoding, NOT
/// mandatory, built from the SAME named constants the Init half reads
/// ([`crate::extpatch::peer_patch`]) rather than a fourth literal spelling of
/// one wire fact.
///
/// Both references carry this extension ON A JOIN, and both negotiate it PER
/// PEER off the beacon (read at the 1.10.0 pin, not inherited):
/// `commons/zenoh-protocol/src/transport/join.rs`
/// @ `pub type Patch = zextz64!(0x7, false);`, declared inside `join::ext`
/// with the comment "use the same id as Init"; and zenoh-pico
/// `include/zenoh-pico/protocol/ext.h` @ `_Z_MSG_EXT_ID_JOIN_PATCH`, which
/// spells the identical byte as `(0x07 | _Z_MSG_EXT_ENC_ZINT)`.
const JOIN_PATCH_EXT_HEADER: u8 = crate::extpatch::PATCH_EXT_ID | crate::ext_header::EXT_ENC_Z64;

/// The header of the extension a JOIN says its node's life in ([`JoinLife`]): wz's own id, a ZBuf.
/// The mandatory bit is not in it and is never to be: a member that does not know the extension would
/// refuse the whole JOIN by it, and hold its node for one that never came.
pub const JOIN_LIFE_EXT_HEADER: u8 = crate::ext_header::ext_identity(
    crate::ext_header::establishment_ext_id::JOIN_LIFE,
    false,
    crate::ext_header::EXT_ENC_ZBUF,
);

/// What a JOIN says of its node beside its parameters and the numbers it sends next, each where the
/// node says it.
#[derive(Debug, Clone, Default)]
pub struct JoinSays {
    /// The life the node is in and how many of its declarations it made or took back in it. One of
    /// the number 0 is said by no node, and is read as none.
    pub life: Option<JoinLife>,
    /// The digest of the list the node numbers the group's keys by
    /// (`crate::shared_key_ids::KeyIds::digest`), said in the extension a link's handshake says it in;
    /// a build without `group-key-form` says none.
    pub list: Option<u64>,
}

/// Frame a multicast JOIN datagram for `params`:
/// `[T_MID_JOIN][version][cbyte][zid][S: res-cbyte + batch][lease vle]`
/// `[next_sn_r vle][next_sn_be vle][extension chain]`, written by hand from the fields this
/// states, as zenoh-pico's `_z_join_encode` writes them; the tests hold every beacon to the bytes
/// the message's document (`sources/codecs/transport_join.scxml`) writes for them, and the
/// codec's writer takes this body's place once it writes a chain's known extensions from typed
/// fields (size register step `codec-tx-W`).
///
/// R311kq — the S-flag optionals (`sn_res` resolution cbyte +
/// `batch_size`) are present exactly when the config departs from the
/// protocol defaults ([`MulticastParams::join_advertises_caps`], zenoh-pico
/// `_z_t_msg_make_join` parity): an omitted optional is the wire statement
/// "I run the protocol defaults", so a non-default config MUST advertise
/// or every protocol-default peer would mis-read its caps. The `S` flag that
/// announces them follows from whether the body holds them.
///
/// R311kr — a whole-second lease rides the wire in SECONDS under the
/// `T` header flag ([`wire_const::FLAG_T_JOIN_T`]), pico `make_join`
/// parity (`lease % 1000 == 0` sets T, definitions/transport.c:113-115;
/// the codec then divides, codec/transport.c:59-62). The pico default
/// lease 10000ms therefore arrives as T=1 + VLE 10 — an encoder that
/// never set T was fine on its own wire (T=0 = milliseconds) but the
/// decode side MUST honor T or it mis-reads every pico beacon 1000x.
///
/// A1c — the JOIN advertises the LIVE per-channel `next_sn` from `tx_sn`
/// (the §3.2 `init_rx_seq` contract: receivers seed their RX baseline one
/// before these, so the next data frame this node mints is admitted).
///
/// [`MulticastParams::zid`] is a zid by its type, so the write the cbyte's length
/// nibble needs always holds.
#[cfg(feature = "alloc")]
pub fn encode_join(params: &MulticastParams, tx_sn: &MulticastTxConduits) -> Vec<u8> {
    let mut dgram = Vec::with_capacity(JOIN_MAX_BYTES);
    // The encoder refuses only what its sink refuses, and a `VecSink` grows.
    let Ok(()) = encode_join_into(params, tx_sn, &mut VecSink::new(&mut dgram));
    // A group that compresses (`transport/multicast/compression/enabled`) carries its beacon as
    // every other datagram, a batch with the `BatchHeader` in front. The sink forms below write
    // the bare JOIN; a build with no allocator does not compress.
    params.unframed_datagram(dgram)
}

/// `encode_join` into a sink the caller holds: the same datagram, byte for
/// byte, written through the codec's own sink seam and with nothing built on a
/// heap, so a node with no allocator can beacon from an array on its stack or a
/// slot its link lends (fixed-memory step S9d; this is the "sink-based encode"
/// the module header names as the MCU follow-up).
///
/// `encode_join` is this over a `VecSink`, so the two cannot disagree about a
/// byte, and the byte-for-byte pins against zenoh-pico (`layer3_join`,
/// `layer3_join_qos`) hold for both. `MulticastTxConduits` and the params are read
/// exactly as the owned form reads them. The one refusal is the sink's
/// (`CodecError::BufferOverflow` from a slice too small for the datagram): the
/// zid is a `SessionZid`, whose bytes the cbyte always states, and the QoS SNs
/// are written into an array the build proves holds their widest form, so no
/// field of the datagram can be refused. Nothing is truncated and nothing falls
/// back to a heap. [`JOIN_MAX_BYTES`] is a bound that fits every datagram this
/// function writes whatever the zid, QoS and patch settings.
///
/// It writes the bare JOIN whatever [`MulticastParams::compression`] says: the batch a
/// compressing group beacons in is built by `encode_join`, on a heap. A loop that holds no
/// allocator has no compressing group to join.
pub fn encode_join_into<S: SceSink>(
    params: &MulticastParams,
    tx_sn: &MulticastTxConduits,
    out: &mut S,
) -> Result<(), S::Error> {
    write_join(params, tx_sn, &JoinSays::default(), out)
}

/// The one writer of a beacon: [`encode_join_into`]'s, which says nothing more, and
/// [`encode_join_saying`]'s.
fn write_join<S: SceSink>(
    params: &MulticastParams,
    tx_sn: &MulticastTxConduits,
    says: &JoinSays,
    out: &mut S,
) -> Result<(), S::Error> {
    // R311ku — the unit projection SSOT (`crate::lease`) is shared with
    // the unicast OPEN encoder; both carry the same `_Z_FLAG_T_*_T` rule.
    let (lease_in_seconds, lease) = crate::lease::lease_to_wire(params.lease_ms);
    // A1c — the base `next_sn` is the DEFAULT (Data) conduit's LIVE SNs on a
    // non-qos beacon. R311y227 — a qos beacon writes the `{0, 0}` DECOY here
    // (zenoh `multicast/link.rs:487` sets `next_sn = PrioritySn::DEFAULT` when the
    // real per-priority SNs ride the `ext_qos`), so every qos decoder seeds from
    // the ext and IGNORES this base; a non-qos peer rejects the qos JOIN outright
    // (group-agreed), so the decoy is never consumed.
    let default_conduit = tx_sn.advertise_default();
    #[cfg(feature = "transport-qos")]
    let (base_r, base_be) = if params.is_qos {
        (0, 0)
    } else {
        (
            default_conduit.next_reliable,
            default_conduit.next_best_effort,
        )
    };
    #[cfg(not(feature = "transport-qos"))]
    let (base_r, base_be) = (
        default_conduit.next_reliable,
        default_conduit.next_best_effort,
    );
    let zid = params.zid.as_slice();
    // R2417 — this node's protocol PATCH level rides a JOIN transport extension
    // whenever it can emit the chain-boundary markers that level promises, which
    // on this transport is exactly `transport-fragmentation`: that feature is the
    // sole gate on `multicast_frame_or_fragments` re-framing an oversize frame at
    // all, and the chain it then builds carries the `0x2 First` marker on its
    // leading fragment (`frame_encode::FragmentChain`). Announcing a level whose
    // markers this build cannot emit would be worse than silence — a patch-1
    // receiver refuses a chain whose start marker never arrives ("First fragment
    // received without start marker"), so the announcement is gated on the emit
    // and not on the reassembly half.
    //
    // pico gates the same announcement on `Z_FEATURE_FRAGMENTATION`
    // (`src/protocol/definitions/transport.c` @ `_z_t_msg_make_join`, where
    // `has_patch` is `_patch != _Z_NO_PATCH` under that `#if`), and zenoh's
    // multicast beacon carries the level unconditionally --
    // `io/zenoh-transport/src/multicast/link.rs`
    // @ `ext_patch: PatchType::CURRENT`, a field of the `Join` its tx task
    // builds on every beacon interval.
    #[cfg(feature = "transport-fragmentation")]
    let patch = (crate::extpatch::CURRENT_PATCH != crate::extpatch::NO_PATCH)
        .then_some(u64::from(crate::extpatch::CURRENT_PATCH));
    #[cfg(not(feature = "transport-fragmentation"))]
    let patch: Option<u64> = None;
    // R311y227 — the per-priority QoS-SN advertisement rides a JOIN transport
    // extension when this node offers qos on the group.
    #[cfg(feature = "transport-qos")]
    let sns = params
        .is_qos
        .then(|| qos_sns(&tx_sn.advertise_per_priority()));
    #[cfg(feature = "transport-qos")]
    let qos: Option<&[u8]> = sns.as_ref().map(ArraySink::as_slice);
    #[cfg(not(feature = "transport-qos"))]
    let qos: Option<&[u8]> = None;
    let mut life = [0u8; JoinLife::MAX_ENCODED_BYTES];
    let life = says.life.as_ref().map(|said| life_body(said, &mut life));
    let chain = join_chain(qos, patch, says.list, life);
    let more = chain.iter().flatten().count();
    // `S` follows from the sizes the body states and `Z` from the chain, so a NON-qos beacon
    // that carries only the patch level still announces its chain (pico:
    // `if (next_sn._is_qos || has_patch) _Z_SET_FLAG(_Z_FLAG_T_Z)`). `T` is the lease's unit.
    let caps = params.join_advertises_caps();
    let mut header = wire_const::T_MID_JOIN;
    if lease_in_seconds {
        header |= wire_const::FLAG_T_JOIN_T;
    }
    if caps {
        header |= wire_const::FLAG_T_JOIN_S;
    }
    if more > 0 {
        header |= wire_const::FLAG_T_Z;
    }
    out.write_u8(header)?;
    // The protocol's, not a parameter: see `MulticastParams`.
    out.write_u8(wire_const::PROTOCOL_VERSION)?;
    // The role in the low two bits and the zid's length less one above them; a `SessionZid` is
    // one to sixteen bytes.
    out.write_u8(params.whatami.to_wire() | ((zid.len().wrapping_sub(1) as u8 & 0x0F) << 4))?;
    out.write_bytes(zid)?;
    if caps {
        out.write_u8(pack_res_cbyte(params.join_seq_num_res(), params.req_id_res))?;
        out.write_bytes(&params.batch_size.to_le_bytes())?;
    }
    out.write_vle_u64(lease)?;
    out.write_vle_u64(crate::sn::to_wire(base_r))?;
    out.write_vle_u64(crate::sn::to_wire(base_be))?;
    let mut left = more;
    for entry in chain.into_iter().flatten() {
        left = left.saturating_sub(1);
        entry.put(out, left > 0)?;
    }
    Ok(())
}

/// [`encode_join_into`] over a byte slice the caller holds: how many of `out`'s
/// bytes the datagram occupies. The beacon of a drive loop that keeps no heap, from
/// an array of [`JOIN_MAX_BYTES`] on its stack, where the loop does not name the
/// sink the codec writes through. `CodecError::BufferOverflow` when `out` is too
/// small.
///
/// Laid out over the one output every message written from its parts is laid out over
/// (`lent_layout::Layout`), so the Join's writer and its extension entries' are the
/// copies that output already holds, not a second set over a slice sink.
pub fn encode_join_into_slice(
    params: &MulticastParams,
    tx_sn: &MulticastTxConduits,
    out: &mut [u8],
) -> Result<usize, CodecError> {
    encode_join_saying(params, tx_sn, &JoinSays::default(), out)
}

/// [`encode_join_into_slice`] of the beacon that says `says` too, each in an extension that a decoder
/// that does not know it passes over.
pub fn encode_join_saying(
    params: &MulticastParams,
    tx_sn: &MulticastTxConduits,
    says: &JoinSays,
    out: &mut [u8],
) -> Result<usize, CodecError> {
    let room = out.len();
    let mut layout = crate::lent_layout::Layout::window(out);
    let Ok(()) = write_join(params, tx_sn, says, &mut layout);
    // A store past the window leaves no room counted: the datagram did not fit.
    let left = layout.left().ok_or(CodecError::BufferOverflow)?;
    Ok(room.wrapping_sub(left))
}

/// A bound on one JOIN datagram [`encode_join_into`] writes, for a caller that
/// holds an array for it: the flags byte, the longest base body the codec writes
/// (`Join::MAX_ENCODED_BYTES`), the QoS extension (header, length and
/// `Priority::NUM * 2` SNs of at most nine VLE bytes each), the Patch
/// extension (header and a one-byte level), the life's (`LIFE_EXT_BYTES`) and, in a build that
/// says a list, that one's (`LIST_EXT_BYTES`).
pub const JOIN_MAX_BYTES: usize =
    1 + Join::MAX_ENCODED_BYTES + 2 + QOS_EXT_BODY_BYTES + 2 + LIST_EXT_BYTES + LIFE_EXT_BYTES;

/// The extension that says a node's life, at its widest: its header, its length and its body.
const LIFE_EXT_BYTES: usize = 2 + JoinLife::MAX_ENCODED_BYTES;

/// The extension that says the digest of a list, at its widest: its header and a 64-bit VLE.
const LIST_EXT_BYTES: usize = if cfg!(feature = "group-key-form") {
    1 + <Vle<u64> as BoundedWrite>::MAX_BYTES
} else {
    0
};

/// A bound on one JOIN datagram this build writes: [`JOIN_MAX_BYTES`] less the extensions the
/// build cannot write, the QoS SNs without `transport-qos` and the patch level without
/// `transport-fragmentation`. What a beacon is written into; a member's JOIN, which another
/// build wrote, is bounded by [`JOIN_MAX_BYTES`].
pub const JOIN_WRITTEN_MAX_BYTES: usize = 1
    + Join::MAX_ENCODED_BYTES
    + if cfg!(feature = "transport-qos") {
        2 + QOS_EXT_BODY_BYTES
    } else {
        0
    }
    + if cfg!(feature = "transport-fragmentation") {
        2
    } else {
        0
    }
    + LIST_EXT_BYTES
    + LIFE_EXT_BYTES;

/// The body of the JOIN QoS extension as a write: for each priority its reliable
/// and its best-effort SN, each a 64-bit VLE.
type QosSns = [[Vle<u64>; 2]; crate::qos::Priority::NUM];

/// The body of the JOIN QoS extension at its widest, as its write states it.
const QOS_EXT_BODY_BYTES: usize = <QosSns as BoundedWrite>::MAX_BYTES;

/// R311y227 — the body of the JOIN QoS-SN extension (the zenoh `join::ext::QoS` /
/// pico `_Z_MSG_EXT_ID_JOIN_QOS` ZBuf): the LIVE per-priority `next_sn` each
/// conduit will mint (`reliable` then `best_effort` per `Priority`, ascending), so
/// a receiver seeds its per-priority RX baseline one before each. The ZBuf's
/// length in front of them is the document's (`ext_zbuf.scxml`).
#[cfg(feature = "transport-qos")]
fn qos_sns(
    conduits: &[crate::sn::TxSn; crate::qos::Priority::NUM],
) -> ArraySink<QOS_EXT_BODY_BYTES> {
    let sns: QosSns = conduits.each_ref().map(|c| {
        [
            Vle(crate::sn::to_wire(c.next_reliable)),
            Vle(crate::sn::to_wire(c.next_best_effort)),
        ]
    });
    ArraySink::written(&sns)
}

/// The chain a beacon carries, in zenoh-pico's order (`src/protocol/codec/transport.c` @
/// `_Z_MSG_EXT_ID_JOIN_QOS` before `_Z_MSG_EXT_ID_JOIN_PATCH`): the QoS SNs, then the patch
/// level, each where the beacon states it.
///
/// The chain-MORE bit of each entry is the writer's, from where the entry stands (pico's
/// `_Z_MSG_EXT_ID_JOIN_QOS | _Z_MSG_EXT_MORE(has_patch)`), so each header here is its
/// extension's identity alone.
///
/// R2417 — the Patch entry, `[0x27][VLE(level)]`, is byte-identical to pico's
/// `_z_uint8_encode(_Z_MSG_EXT_ID_JOIN_PATCH)` + `_z_zint64_encode(_patch)` and to
/// zenoh's `zextz64!(0x7, false)` Z64 body. It is the TX half of the negotiation
/// `join_patch` reads back: the level says "my fragment chains carry
/// `0x2 First` / `0x3 Drop`", which is why [`encode_join_into`] presents it on the
/// feature that makes those markers reach the wire rather than on the one that
/// reads them.
///
/// `list`, the digest of the list a node names a group's keys by, and `life`, the body of the life it
/// is in, go behind them: entries neither upstream knows, without the mandatory bit, which both
/// decoders pass over (`commons/zenoh-codec/src/transport/join.rs` @
/// `has_ext = extension::skip(reader, "Join", ext)?;`).
fn join_chain<'e>(
    qos: Option<&'e [u8]>,
    patch: Option<u64>,
    list: Option<u64>,
    life: Option<&'e [u8]>,
) -> [Option<Entry<'e>>; JOIN_ENTRIES] {
    #[cfg(not(feature = "group-key-form"))]
    let _ = list;
    [
        qos.map(|sns| Entry {
            header: JOIN_QOS_EXT_HEADER,
            body: EntryBody::Zbuf(sns),
        }),
        patch.map(|level| Entry {
            header: JOIN_PATCH_EXT_HEADER,
            body: EntryBody::Zint(level),
        }),
        #[cfg(feature = "group-key-form")]
        list.map(|digest| Entry {
            header: crate::extkeytable::DICTIONARY_EXT_HEADER,
            body: EntryBody::Zint(digest),
        }),
        life.map(|body| Entry {
            header: JOIN_LIFE_EXT_HEADER,
            body: EntryBody::Zbuf(body),
        }),
    ]
}

/// How many extensions a beacon of this build carries at most.
const JOIN_ENTRIES: usize = if cfg!(feature = "group-key-form") {
    4
} else {
    3
};

/// The body of the extension that says `said`, written in `room`.
fn life_body<'r>(said: &JoinLife, room: &'r mut [u8; JoinLife::MAX_ENCODED_BYTES]) -> &'r [u8] {
    let mut body = crate::lent_layout::Layout::window(room.as_mut_slice());
    let Ok(()) = said.encode(&mut body);
    // The room is the widest body's, so every one is stored.
    let len = body.stored().unwrap_or_default();
    room.get(..len).unwrap_or_default()
}

/// The life the announcer of a JOIN says it is in, wherever in the chain it stands, and `None` where it
/// says none: one that says the number 0, or a body that does not read, says none.
pub fn join_life(join: &wz_codecs::transport_join::TransportJoinView<'_>) -> Option<JoinLife> {
    use crate::ext_view::ExtEntryView as _;
    let said = crate::ext_view::last_by_eid_in(
        crate::ext_view::walked(join.extensions.as_option()),
        JOIN_LIFE_EXT_HEADER,
    )?;
    JoinLife::decode(&mut sce_forge_runtime::codec::SceCursor::new(
        said.plain_zbuf()?,
    ))
    .ok()
    .filter(|said| said.life != 0)
}

/// The digest of the list the announcer of a JOIN names its group's keys by, `None` where its beacon
/// says none: read by the rule a link's handshake is
/// ([`crate::extkeytable::peer_dictionary_in`]), wherever in the chain it stands.
#[cfg(feature = "group-key-form")]
pub fn join_list(join: &wz_codecs::transport_join::TransportJoinView<'_>) -> Option<u64> {
    crate::extkeytable::peer_dictionary_in(crate::ext_view::walked(join.extensions.as_option()))
}

/// R2417 — the announcer's protocol PATCH level from the beacon `bytes`, read as the
/// receive reads it ([`join_patch`] of the view [`crate::join_decode::read_join`]
/// makes), or [`crate::extpatch::NO_PATCH`] when it does not read: the tests' reader
/// of a datagram they hold whole.
#[cfg(all(test, feature = "reassembly"))]
pub fn decode_join_patch(bytes: &[u8]) -> u8 {
    crate::join_decode::read_join(bytes)
        .map_or(crate::extpatch::NO_PATCH, |(join, _)| join_patch(&join))
}

/// R2417 — the announcer's protocol PATCH level from a JOIN read already
/// ([`crate::join_decode::read_join`]), or [`crate::extpatch::NO_PATCH`] when the
/// beacon carries none (no `Z` header flag, an unparseable chain, or a chain with no
/// `0x7` entry). The receive arm reads the beacon once and takes its body, its QoS
/// SNs and its patch level off that one view.
///
/// ## Why this walks the whole chain rather than peeking one ext
///
/// The Patch ext has no fixed position: pico emits it after the QoS ext on a qos
/// beacon and as the ONLY ext on a non-qos one, and it sets the `Z` header flag
/// in both cases (`_z_t_msg_make_join`: `next_sn._is_qos || has_patch`). A reader
/// that assumed a position would therefore see a patch level from exactly one of
/// the two beacon shapes.
///
/// So the chain is the one the message's document reads
/// ([`crate::join_decode::read_join`], under the depth bound a node reads of a
/// transport chain), walked entry by entry where it lies and never owned, so a
/// build with no allocator reads it too; each entry is matched by
/// [`crate::extpatch::peer_patch_in`], the rule [`crate::extpatch::peer_patch`]
/// applies to an owned Init chain, so a beacon that carries the patch level twice
/// announces its last entry's, as upstream's decoder reads it
/// (`commons/zenoh-codec/src/transport/join.rs` @ `ext_patch = p;`). The Init and
/// Join halves of one wire fact are read by one rule each way.
#[cfg(feature = "reassembly")]
pub fn join_patch(join: &wz_codecs::transport_join::TransportJoinView<'_>) -> u8 {
    crate::extpatch::peer_patch_in(crate::ext_view::walked(join.extensions.as_option()))
}

/// R311y227 — the announcer's per-priority next-SN pairs from a JOIN's QoS-SN
/// extension, or `None` when the JOIN carries none (a non-qos beacon) or does
/// not read ([`crate::join_decode::read_join`]).
///
/// The extension is found in the chain the message's document reads by its
/// identity, wherever it stands, as upstream finds it
/// (`commons/zenoh-codec/src/transport/join.rs` @ `match iext::eid(ext) {`) and
/// as the passive observer finds it in the same chain owned; its body is read by
/// the one reader both use ([`crate::join_decode::qos_next_sns`]).
#[cfg(feature = "transport-qos")]
pub fn decode_join_qos(
    bytes: &[u8],
) -> Option<[crate::sn::MulticastRxPair; crate::qos::Priority::NUM]> {
    let (join, _) = crate::join_decode::read_join(bytes)?;
    join_qos(&join)
}

/// [`decode_join_qos`] of a JOIN read already ([`crate::join_decode::read_join`]), as
/// the patch level is read off the same view (`join_patch`).
#[cfg(feature = "transport-qos")]
pub fn join_qos(
    join: &wz_codecs::transport_join::TransportJoinView<'_>,
) -> Option<[crate::sn::MulticastRxPair; crate::qos::Priority::NUM]> {
    use crate::ext_view::ExtEntryView as _;
    let qos = crate::ext_view::last_by_eid_in(
        crate::ext_view::walked(join.extensions.as_option()),
        crate::join_decode::JOIN_QOS_EXT_EID,
    )?;
    let sns = crate::join_decode::qos_next_sns(qos.plain_zbuf()?)?;
    Some(
        sns.map(|[reliable, best_effort]| crate::sn::MulticastRxPair {
            reliable: crate::sn::from_wire(reliable),
            best_effort: crate::sn::from_wire(best_effort),
        }),
    )
}

/// The JOIN `dgram` holds with its extension chain taken away, written back by its
/// document, which clears `Z` for a chain that is not there: the beacon of a peer
/// that announces nothing, with this beacon's header and body.
#[cfg(test)]
pub(crate) fn join_without_chain(dgram: &[u8]) -> std::vec::Vec<u8> {
    let (join, _) = crate::join_decode::read_join(dgram).expect("a JOIN");
    let silent = wz_codecs::transport_join::TransportJoinView {
        extensions: Default::default(),
        ..join
    };
    let mut slot = [0u8; JOIN_MAX_BYTES];
    let len = TransportJoinWire::write_window(&silent, &mut slot).expect("a JOIN fits its bound");
    slot[..len].to_vec()
}

// R311y605 — the DECODE half now lives in [`crate::join_decode`], gated on
// `codec-join` alone, because the passive observer's `parse_inbound` is a second
// consumer and is not a multicast participant. Re-exported here so every
// existing `multicast_join::decode_join` caller is unchanged, and so this
// module still reads as the JOIN wire SSOT it is.
pub use crate::join_decode::{decode_join, decode_join_named, decode_join_zid};

/// §3.2 rejection rules for an inbound JOIN announcement, ahead of
/// [`MulticastDispatcher::ingest_join`](crate::multicast_dispatch::MulticastDispatcher::ingest_join)
/// (the dispatcher's documented contract: "the caller has already
/// validated the Join"). Mirrors zenoh-pico's checks — version
/// (`_z_multicast_handle_join_inner` proto-version guard) and the
/// seq-num / req-id resolution compatibility from the same pico
/// incompatible-config guard (multicast has no negotiation, so peers must
/// already agree; R311kq req-id). The batch size is told apart by
/// [`join_batch_shared`], as the two rules read it at different JOINs.
///
/// R311kq — omitted-optional semantics are pico's decode semantics: an
/// absent `sn_res` / `batch_size` means the PROTOCOL defaults
/// ([`PROTOCOL_DEFAULT_RESOLUTION`] / [`PROTOCOL_DEFAULT_BATCH_SIZE`],
/// codec/transport.c:155-157), NOT this node's local config — a
/// non-default announcer advertises (S=1). The advertised resolution
/// cbyte packs `seq_num_res` (bits 0-1) + `req_id_res` (bits 2-3); the
/// codec carries it opaque, so it is decomposed here
/// ([`unpack_res_cbyte`]) — comparing the whole byte against the 2-bit
/// `seq_num_res` would refuse every compatible S=1 announcer.
/// Returns the admitted baselines (per-channel SN + the announcer's
/// advertised lease, both stored per peer by `ingest_join` — R311ks), or
/// the term the announcement does not share with this node when it must be
/// ignored (counted, not a peer-FSM transition). The lease is NOT validated — any
/// advertisement is accepted (pico parity; the Router caps the hold
/// window locally).
///
/// A Join of another protocol version is ignored, as both references do
/// (zenoh `io/zenoh-transport/src/multicast/rx.rs` @
/// `if join.version != self.manager.config.version {`, pico
/// `src/transport/multicast/rx.c` @ `if (msg->_version != Z_PROTO_VERSION) {`).
/// The version compared against is the protocol's own, which neither reference
/// lets a node configure.
///
/// A Join whose role is no role the protocol defines is ignored too: zenoh does not read it as a
/// Join at all (`commons/zenoh-codec/src/transport/join.rs` @ `_ => return Err(DidntRead),`),
/// so no member of an unknown role exists, in any walk of the members.
///
/// The one judge of a Join, for both rules a node may follow ([`GroupJoinRule`]):
/// `peer_offers_qos` says whether the Join offers per-priority conduits, which
/// zenoh's rule refuses a node that offers none. What becomes of a KNOWN member
/// whose Join is refused is the rule's too, and is the caller's to carry out
/// (`dispatch_multicast_message`).
pub fn judge_join(
    join: &Join<'_>,
    params: &MulticastParams,
    peer_offers_qos: bool,
) -> Result<JoinBaseline, JoinMismatch> {
    if join.version != wz_codecs::wire_const::PROTOCOL_VERSION {
        return Err(JoinMismatch::Version);
    }
    let Some(whatami) = WhatAmI::from_wire(join.whatami()) else {
        return Err(JoinMismatch::Role);
    };
    let res_cbyte = join.s.map_or(
        pack_res_cbyte(PROTOCOL_DEFAULT_RESOLUTION, PROTOCOL_DEFAULT_RESOLUTION),
        |s| s.sn_res,
    );
    let (seq_num_res, req_id_res) = unpack_res_cbyte(res_cbyte);
    if seq_num_res != params.seq_num_res || req_id_res != params.req_id_res {
        return Err(JoinMismatch::Resolution);
    }
    if params.join_rule() == GroupJoinRule::Zenoh && peer_offers_qos && !params.is_qos {
        return Err(JoinMismatch::Qos);
    }
    Ok(JoinBaseline {
        sn_res: seq_num_res,
        next_sn_reliable: join.next_sn_reliable,
        next_sn_best_effort: join.next_sn_best_effort,
        // Always milliseconds here — decode_join projected the wire
        // T-flag seconds form back before this point (R311kr).
        lease_ms: join.lease,
        // The announcer's node role, for the member view and the on-group
        // Designated-Router election (§5.21 I3b): one of the protocol's, as a
        // Join of another is refused above.
        whatami,
    })
}

/// Whether a Join states the node's own batch size, an absent one standing for the protocol's
/// default (R311ko). Both rules admit no node of another; zenoh-pico lets a member that states
/// another go (`vendor/zenoh-pico/src/transport/multicast/rx.c` @
/// `(msg->_batch_size != Z_BATCH_MULTICAST_SIZE)) {`), while zenoh reads it at a node's admission
/// alone (`io/zenoh-transport/src/multicast/rx.rs` @ `if join.batch_size != batch_size {`).
pub fn join_batch_shared(join: &Join<'_>, params: &MulticastParams) -> bool {
    join.s.map_or(PROTOCOL_DEFAULT_BATCH_SIZE, |s| s.batch_size) == params.batch_size
}

/// The term a refused Join does not share with the node that judged it ([`judge_join`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum JoinMismatch {
    /// Another protocol version.
    Version,
    /// A role the protocol does not define.
    Role,
    /// Another sequence-number or request-id resolution.
    Resolution,
    /// Per-priority conduits offered to a node of zenoh's rule that offers none.
    Qos,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sn;
    use std::vec::Vec;
    use wz_codecs::join::JoinS;
    use wz_codecs::whatami::WhatAmI;

    fn params(zid: &[u8]) -> MulticastParams {
        MulticastParams {
            whatami: WhatAmI::Peer,
            zid: crate::session_zid::SessionZid::new(zid)
                .expect("a 1 to 16 byte zid, not all zero"),
            lease_ms: 5_000,
            join_interval_ms: 1,
            seq_num_res: 0x02,
            req_id_res: 0x02,
            batch_size: 2_048,
            is_qos: false,
            compression: false,
            tx_queue: crate::session_init_params::TxQueueConf::of_snapshot(
                &crate::policy::SessionPolicy::defaults(),
                &crate::limits::SessionLimits::BUILD,
            ),
            link_rx: crate::session_init_params::LinkRxConf::default(),
            max_sessions: None,
            policy: crate::policy::SessionPolicy::defaults(),
            limits: crate::limits::SessionLimits::BUILD,
        }
    }

    /// The judge's verdict on a Join that offers no per-priority conduits, as the baseline it
    /// admits with.
    fn validate_join(join: &Join<'_>, params: &MulticastParams) -> Option<JoinBaseline> {
        judge_join(join, params, false).ok()
    }

    /// A Join of another batch size than the node's own is told apart from its other terms, which
    /// it does not move: zenoh's 8,192-byte multicast batch and zenoh-pico's 2,048 are not read by
    /// each other. Turned red by a batch size the judge refuses, or one told shared.
    #[test]
    #[cfg(feature = "alloc")]
    fn a_join_of_another_batch_size_is_told_apart_by_either_rule() {
        let zid = [0x01, 0x02, 0x03, 0x04];
        let mut theirs = params(&zid);
        theirs.batch_size = 8_192;
        let bytes = encode_join(
            &theirs,
            &MulticastTxConduits::new(sn::mask_from_res(theirs.seq_num_res)),
        );
        let join = decode_join(&bytes).expect("a Join");
        for rule in [GroupJoinRule::Zenoh, GroupJoinRule::Pico] {
            let Some(mut ours) = params(&[0xAA]).under_rule(rule) else {
                continue;
            };
            assert!(!join_batch_shared(&join, &ours), "{rule:?}");
            assert!(judge_join(&join, &ours, false).is_ok(), "{rule:?}");
            ours.batch_size = 8_192;
            assert!(join_batch_shared(&join, &ours), "{rule:?}, same batch");
        }
    }

    /// A Join that offers per-priority conduits, to a node that offers none: zenoh's rule refuses
    /// it, zenoh-pico's has no such rule and admits it, and a node that offers them admits it
    /// under either.
    #[test]
    #[cfg(feature = "alloc")]
    fn a_qos_join_to_a_node_without_qos_is_refused_by_zenohs_rule_only() {
        let zid = [0x01, 0x02, 0x03, 0x04];
        let bytes = encode_join(
            &params(&zid),
            &MulticastTxConduits::new(sn::mask_from_res(0x02)),
        );
        let join = decode_join(&bytes).expect("a Join");
        if let Some(pico) = params(&[0xAA]).under_rule(GroupJoinRule::Pico) {
            assert!(judge_join(&join, &pico, true).is_ok(), "zenoh-pico's rule");
        }
        // zenoh's rule is judged only in a build whose domain of `group-join-rule` holds it.
        let Some(mut ours) = params(&[0xAA]).under_rule(GroupJoinRule::Zenoh) else {
            return;
        };
        assert_eq!(
            judge_join(&join, &ours, true).err(),
            Some(JoinMismatch::Qos)
        );
        ours.is_qos = true;
        assert!(judge_join(&join, &ours, true).is_ok(), "a node with QoS");
    }

    /// `encode_join_into` an array of the caller's own writes the datagram
    /// `encode_join` writes, byte for byte, across the settings that change its
    /// shape: the zid width, a protocol-default config (no S optionals) against a
    /// departing one, a whole-second lease (the `T` flag) against a millisecond one,
    /// and, where the build emits them, the QoS and Patch extensions with SNs that
    /// are one and several VLE bytes wide. A sink one byte short is REFUSED, never
    /// cut, and every datagram fits [`JOIN_WRITTEN_MAX_BYTES`], the bound of what the build
    /// writes. Turned red by a bound that leaves out an extension the build writes.
    #[test]
    #[cfg(feature = "alloc")]
    fn encode_join_into_writes_the_datagram_encode_join_writes() {
        use sce_forge_runtime::codec::SliceSink;
        let mut compared = 0usize;
        let mut widest = 0usize;
        for zid_len in [1usize, 4, 16] {
            let zid = std::vec![0x5a; zid_len];
            for config in [protocol_default_params(&zid), params(&zid)] {
                for lease_ms in [10_000u64, 5_001] {
                    for is_qos in [false, true] {
                        let p = MulticastParams {
                            lease_ms,
                            is_qos,
                            ..config.clone()
                        };
                        for advance in [0usize, 1, 200] {
                            let mut tx = MulticastTxConduits::new(sn::mask_from_res(p.seq_num_res));
                            for _ in 0..advance {
                                for wire in 0..crate::qos::Priority::NUM as u8 {
                                    let priority = crate::qos::Priority::from_wire(wire);
                                    tx.mint(priority, true);
                                    tx.mint(priority, false);
                                }
                            }
                            let owned = encode_join(&p, &tx);
                            let mut slot = [0u8; JOIN_MAX_BYTES];
                            let mut sink = SliceSink::new(&mut slot);
                            encode_join_into(&p, &tx, &mut sink).expect("fits its bound");
                            let written = sink.position();
                            assert_eq!(
                                &slot[..written],
                                &owned[..],
                                "zid {zid_len} lease {lease_ms} qos {is_qos} advance {advance}"
                            );
                            // An oracle that is not this encoder: what the decoders
                            // read back out of the written datagram is what the
                            // params and the conduits said.
                            assert_eq!(decode_join_zid(&slot[..written]), Some(&zid[..]));
                            #[cfg(feature = "transport-qos")]
                            if is_qos {
                                let advertised = tx.advertise_per_priority();
                                let read = decode_join_qos(&slot[..written]).expect("a qos JOIN");
                                for (priority, (seen, said)) in
                                    read.iter().zip(advertised.iter()).enumerate()
                                {
                                    assert_eq!(
                                        (seen.reliable, seen.best_effort),
                                        (said.next_reliable, said.next_best_effort),
                                        "priority {priority}, advance {advance}"
                                    );
                                }
                            }
                            // The extension that FOLLOWS the QoS body is what shows a
                            // body length that is one off: it is read from where the
                            // length says the body ends.
                            #[cfg(all(
                                feature = "transport-fragmentation",
                                feature = "reassembly"
                            ))]
                            assert_eq!(
                                decode_join_patch(&slot[..written]),
                                crate::extpatch::CURRENT_PATCH,
                                "the patch level after the body is read back"
                            );
                            widest = widest.max(written);
                            // One byte short of the datagram is refused, not cut.
                            let mut short = std::vec![0u8; written - 1];
                            let mut sink = SliceSink::new(&mut short);
                            assert_eq!(
                                encode_join_into(&p, &tx, &mut sink),
                                Err(CodecError::BufferOverflow),
                                "a sink one byte short is refused"
                            );
                            compared += 1;
                        }
                    }
                }
            }
        }
        assert_eq!(compared, 3 * 2 * 2 * 2 * 3, "the matrix ran");
        assert!(
            widest <= JOIN_WRITTEN_MAX_BYTES,
            "the build's bound fits the widest datagram it wrote ({widest})"
        );
    }

    /// The datagram the slice writer lays out is the one a slice sink is written with for the same
    /// params and conduits, at the same length, for a one- and a sixteen-byte zid, a default and a
    /// departing config, and conduits fresh and moved; a slice one byte short of it is refused,
    /// never cut. Turned red by a slice writer that reports another length than it laid out
    /// (`room.wrapping_sub(left)`), or that answers a short slice with a datagram.
    #[test]
    fn the_slice_writer_writes_the_sinks_datagram_and_refuses_one_byte_short() {
        use sce_forge_runtime::codec::SliceSink;
        let mut compared = 0usize;
        for zid in [&[0x01u8][..], &[0x5a; 16][..]] {
            for p in [protocol_default_params(zid), params(zid)] {
                for advance in [0usize, 200] {
                    let mut tx = MulticastTxConduits::new(sn::mask_from_res(p.seq_num_res));
                    for _ in 0..advance {
                        tx.mint(crate::qos::Priority::from_wire(0), true);
                    }
                    let mut expected = [0u8; JOIN_MAX_BYTES];
                    let mut sink = SliceSink::new(&mut expected);
                    encode_join_into(&p, &tx, &mut sink).expect("fits its bound");
                    let len = sink.position();
                    let mut slot = [0u8; JOIN_MAX_BYTES];
                    let written =
                        encode_join_into_slice(&p, &tx, &mut slot).expect("fits its bound");
                    assert_eq!(written, len, "the length laid out");
                    assert_eq!(&slot[..written], &expected[..len], "the bytes laid out");
                    let mut short = [0u8; JOIN_MAX_BYTES];
                    assert_eq!(
                        encode_join_into_slice(&p, &tx, &mut short[..len - 1]),
                        Err(CodecError::BufferOverflow),
                        "a slice one byte short is refused"
                    );
                    compared += 1;
                }
            }
        }
        assert_eq!(compared, 2 * 2 * 2, "the matrix ran");
    }

    /// The QoS body is written into an array the build proves holds its widest form: SNs at the
    /// top of a 64-bit word take nine bytes each and fill the array, at the top of a 32-bit word
    /// five, SNs of 0 take one byte each, and in each the bytes are those the codec's own VLE
    /// writes, reliable before best-effort, priority by priority.
    #[cfg(feature = "transport-qos")]
    #[test]
    fn the_qos_body_holds_the_widest_sns_and_writes_what_the_vle_writes() {
        use sce_forge_runtime::codec::SliceSink;
        let top = crate::sn::Sn::MAX;
        let widest = [crate::sn::TxSn {
            mask: top,
            next_reliable: top,
            next_best_effort: top - 1,
        }; crate::qos::Priority::NUM];
        let fresh = [crate::sn::TxSn::new(top); crate::qos::Priority::NUM];
        let widest_len = if crate::sn::SN_RESOLUTION_HAS_64 {
            QOS_EXT_BODY_BYTES
        } else {
            crate::qos::Priority::NUM * 2 * 5
        };
        for (conduits, len) in [(widest, widest_len), (fresh, crate::qos::Priority::NUM * 2)] {
            let body = qos_sns(&conduits);
            let mut expected = [0u8; QOS_EXT_BODY_BYTES];
            let mut sink = SliceSink::new(&mut expected);
            for c in &conduits {
                sink.write_vle_u64(crate::sn::to_wire(c.next_reliable))
                    .expect("room for the SN");
                sink.write_vle_u64(crate::sn::to_wire(c.next_best_effort))
                    .expect("room for the SN");
            }
            assert_eq!(body.as_slice(), sink.into_written());
            assert_eq!(body.len(), len);
        }
        assert_eq!(QOS_EXT_BODY_BYTES, crate::qos::Priority::NUM * 2 * 9);
    }

    /// A compressing group's beacon is a batch of the one JOIN: the `BatchHeader` in front, and
    /// what it gives back is the datagram a plain group sends.
    #[cfg(feature = "transport-compression")]
    #[test]
    #[cfg(feature = "alloc")]
    fn a_compressing_groups_beacon_is_the_plain_beacon_as_a_batch() {
        let plain = params(&[0xAA, 0xBB, 0xCC, 0xDD]);
        let squeezing = MulticastParams {
            compression: true,
            ..params(&[0xAA, 0xBB, 0xCC, 0xDD])
        };
        let tx = MulticastTxConduits::new(sn::mask_from_res(plain.seq_num_res));
        let bare = encode_join(&plain, &tx);
        let wrapped = encode_join(&squeezing, &tx);
        assert_eq!(wrapped, crate::compression::compress_batch(&bare));
        assert_eq!(
            crate::compression::decompress_batch(&wrapped, usize::from(squeezing.batch_size))
                .as_deref(),
            Some(&bare[..])
        );
    }

    /// A fresh announcer's JOIN datagram (both advertised next SNs = 0) —
    /// the wire-shape fixtures only need SOME valid beacon. Written by the
    /// encoder every build has (into an array of [`JOIN_MAX_BYTES`]), so the
    /// fixtures run in a build without the heap encoder too.
    fn join0(p: &MulticastParams) -> Vec<u8> {
        let mut out = [0u8; JOIN_MAX_BYTES];
        let len = encode_join_into_slice(
            p,
            &MulticastTxConduits::new(sn::mask_from_res(p.seq_num_res)),
            &mut out,
        )
        .expect("a JOIN fits its bound");
        out[..len].to_vec()
    }

    /// A params bundle at the PROTOCOL defaults (8192 / 0x02 / 0x02) —
    /// the only config whose JOIN is minimal (S=0) under the R311kq
    /// pico `make_join` parity.
    fn protocol_default_params(zid: &[u8]) -> MulticastParams {
        MulticastParams {
            batch_size: PROTOCOL_DEFAULT_BATCH_SIZE,
            ..params(zid)
        }
    }

    /// The beacon a fresh announcer sends, laid out byte by byte in the order
    /// both references write a Join (`commons/zenoh-codec/src/transport/join.rs`
    /// @ `impl<W> WCodec<&Join, &mut W> for Zenoh080`, zenoh-pico
    /// `_z_join_encode`): an oracle that is neither this encoder nor the
    /// document it writes through. The chain is the one this build emits: the
    /// QoS SNs where it offers per-priority conduits, then the patch level where
    /// it emits fragment chains with their markers.
    #[test]
    #[cfg(feature = "alloc")]
    fn a_beacon_is_the_bytes_both_references_lay_out() {
        let qos = cfg!(feature = "transport-qos");
        let patch = cfg!(feature = "transport-fragmentation");
        let mut p = params(&[0x01, 0x02, 0x03, 0x04]);
        p.is_qos = qos;
        let tx = MulticastTxConduits::new(sn::mask_from_res(p.seq_num_res));
        let mut expected = std::vec![
            // mid 0x07; T, a lease of whole seconds; S, a batch size off the
            // protocol's; Z, when a chain follows
            0x07 | 0x20 | 0x40 | if qos || patch { 0x80 } else { 0x00 },
            0x09, // the protocol version
            0x31, // whatami peer, and the zid length less one in the high nibble
            0x01,
            0x02,
            0x03,
            0x04,
            0x0a, // the SN resolution 2, the request id resolution 2 above it
            0x00,
            0x08, // the batch size 2048, little endian
            0x05, // the lease, 5 s
            0x00, // next reliable SN; under QoS the decoy upstream writes
            0x00, // next best-effort SN, likewise
        ];
        if qos {
            // id 1, mandatory, a ZBuf, chained when the patch level follows; a
            // length of 16; eight priorities of two one-byte SNs, all 0
            expected.push(if patch { 0xd1 } else { 0x51 });
            expected.push(16);
            expected.extend_from_slice(&[0x00; 16]);
        }
        if patch {
            // id 7, a z64, not mandatory, the last entry; level 1
            expected.extend_from_slice(&[0x27, 0x01]);
        }
        assert_eq!(encode_join(&p, &tx), expected);
    }

    /// A JOIN whose chain ends in a mandatory entry of an identity no rule names is no JOIN to a
    /// reader of a group, as upstream's decoder refuses it, while an observer reads it whole; the
    /// same entry not mandatory is read by both. Turned red by a document of the JOIN that states
    /// no admission, or an observer that refuses what a participant does.
    #[test]
    fn a_join_whose_chain_a_participant_refuses_is_read_by_an_observer_alone() {
        let silent = join_without_chain(&join0(&params(&[0x5A, 0x01])));
        let mut beacon = silent.clone();
        beacon[0] |= wire_const::FLAG_T_Z;
        beacon.push(0x0f | crate::ext_header::EXT_FLAG_M);
        let mut cursor = sce_forge_runtime::codec::SceCursor::new(&beacon).observing();
        let observed = cursor
            .read_frame(|reader| {
                wz_codecs::transport_join::TransportJoinView::read_with(
                    reader,
                    &mut wz_codecs::Observer,
                )
            })
            .expect("an observer reads the JOIN");
        assert_eq!(cursor.remaining(), 0, "an observer reads it whole");
        assert!(observed.extensions.is_some(), "its chain with it");
        assert!(crate::join_decode::read_join(&beacon).is_none());

        *beacon.last_mut().expect("the entry") &= !crate::ext_header::EXT_FLAG_M;
        let (read, len) = crate::join_decode::read_join(&beacon).expect("read_join reads it");
        assert_eq!(len, beacon.len());
        assert!(read.extensions.is_some(), "the chain is read, not left out");
    }

    /// A zid the cbyte cannot state never reaches the encoder: the cbyte holds
    /// the zid's length less one, so an empty zid has none, and
    /// `MulticastParams::zid` is a `SessionZid`, which refuses one where the
    /// parameters are made. A one-byte zid, the shortest there is, is written.
    #[test]
    fn a_join_of_no_zid_is_refused_where_its_params_are_made() {
        assert_eq!(
            crate::session_zid::SessionZid::new(&[]),
            Err(crate::session_zid::ZidError::LengthOutOfRange { len: 0 })
        );
        let tx = MulticastTxConduits::new(sn::mask_from_res(0x02));
        let mut slot = [0u8; JOIN_MAX_BYTES];
        let written = encode_join_into_slice(&params(&[0x01]), &tx, &mut slot).expect("written");
        assert_eq!(decode_join_zid(&slot[..written]), Some(&[0x01u8][..]));
    }

    /// `encode_join` frames a JOIN whose MID is `T_MID_JOIN` and whose
    /// body round-trips back to the announcer zid through
    /// `decode_join_zid` (the fixture batch 2048 is non-default, so the
    /// header also carries S — masked out of the MID compare).
    #[test]
    fn encode_join_round_trips_zid() {
        let zid = [0xAA, 0xBB, 0xCC, 0xDD];
        let dgram = join0(&params(&zid));
        assert_eq!(dgram[0] & 0x1f, wire_const::T_MID_JOIN);
        assert_eq!(decode_join_zid(&dgram), Some(&zid[..]));
    }

    /// R311kq — a protocol-default config emits the minimal JOIN BODY (S=0,
    /// no optionals): omitted IS the honest advertisement of the
    /// protocol defaults (pico `make_join` sets S only off-default).
    /// The fixture's whole-second lease (5000ms) still rides the T flag
    /// (R311kr) — T is the lease UNIT, orthogonal to the S caps.
    ///
    /// R2417 — "minimal" is about the BODY optionals and no longer about the
    /// whole datagram: a `transport-fragmentation` build now announces its
    /// patch level in an extension, so the `Z` flag rides even at the protocol
    /// defaults (pico does the same — its `_z_t_msg_make_join` sets `Z` on
    /// `next_sn._is_qos || has_patch`, and `has_patch` is unconditional under
    /// `Z_FEATURE_FRAGMENTATION`). The mask below therefore admits Z, and the
    /// clause it protects — that S and the two optionals stay off — is
    /// unchanged and still asserted.
    #[test]
    fn encode_join_is_minimal_at_protocol_defaults() {
        let p = protocol_default_params(&[0x01, 0x02, 0x03, 0x04]);
        let dgram = join0(&p);
        assert_eq!(dgram[0] & wire_const::FLAG_T_JOIN_S, 0, "no S flag");
        assert_eq!(
            dgram[0]
                & !(wire_const::FLAG_T_JOIN_S | wire_const::FLAG_T_JOIN_T | wire_const::FLAG_T_Z),
            wire_const::T_MID_JOIN
        );
        let join = decode_join(&dgram).expect("JOIN decodes");
        assert_eq!(join.s, None);
        assert!(
            validate_join(&join, &p).is_some(),
            "protocol-default group admits the minimal JOIN"
        );
    }

    /// R311kq — a non-default config (batch 2048) advertises S=1 with
    /// the packed resolution cbyte (seq 0x02 | req 0x02 << 2 = 0x0A) +
    /// batch, and a same-config group admits it through the cbyte
    /// decomposition (the pre-R311kq whole-byte compare refused every
    /// compatible S=1 announcer).
    #[test]
    fn encode_join_advertises_non_default_caps() {
        let zid = [0x01, 0x02, 0x03, 0x04];
        let p = params(&zid);
        let dgram = join0(&p);
        assert_ne!(dgram[0] & wire_const::FLAG_T_JOIN_S, 0, "S flag set");
        let join = decode_join(&dgram).expect("JOIN decodes");
        assert_eq!(join.s.map(|s| s.sn_res), Some(0x0A), "seq 2 | req 2 << 2");
        assert_eq!(join.s.map(|s| s.batch_size), Some(2_048));
        assert!(
            validate_join(&join, &p).is_some(),
            "same-config group admits the advertised caps"
        );
    }

    /// A Join states the group's own width under `join-sn-resolution` = `own` and the protocol
    /// default under `default`, the batch beside it either way; a group at the default width
    /// writes the same Join under both. `default` is a value of a build that carries zenoh's
    /// session rules alone, and one that does not refuses it. Turned red by `encode_join_into`
    /// packing `params.seq_num_res` in place of [`MulticastParams::join_seq_num_res`].
    #[test]
    fn a_join_states_the_width_its_policy_names() {
        use crate::policy::JoinSnResolution;
        let selected = |mut p: MulticastParams, value| {
            p.policy
                .select_join_sn_resolution(value)
                .is_ok()
                .then_some(p)
        };
        let narrow = |value| {
            selected(
                MulticastParams {
                    seq_num_res: 0x00,
                    ..protocol_default_params(&[0x01, 0x02, 0x03, 0x04])
                },
                value,
            )
        };
        let stated = |p: &MulticastParams| {
            decode_join(&join0(p))
                .expect("JOIN decodes")
                .s
                .map(|s| unpack_res_cbyte(s.sn_res).0)
        };
        let own = narrow(JoinSnResolution::Own).expect("own is every build's");
        assert_eq!(stated(&own), Some(own.seq_num_res), "the group's own width");
        #[cfg(not(feature = "carries-zenoh-session-rules"))]
        assert!(
            narrow(JoinSnResolution::Default).is_none(),
            "a build without zenoh's session rules refuses `default`"
        );
        if let Some(default) = narrow(JoinSnResolution::Default) {
            assert_eq!(
                stated(&default),
                None,
                "the default width at the default batch is the minimal Join"
            );
            let batched = MulticastParams {
                batch_size: 2_048,
                ..default
            };
            assert_eq!(
                stated(&batched),
                Some(PROTOCOL_DEFAULT_RESOLUTION),
                "the default width beside a batch of its own"
            );
        }
        for value in [JoinSnResolution::Own, JoinSnResolution::Default] {
            let Some(wide) = selected(protocol_default_params(&[0x01, 0x02, 0x03, 0x04]), value)
            else {
                continue;
            };
            assert_eq!(
                join0(&wide),
                join0(&protocol_default_params(&[0x01, 0x02, 0x03, 0x04])),
                "a group at the default width writes one Join under {}",
                value.id()
            );
        }
    }

    // ── R2417: the JOIN's protocol PATCH level (id 0x7), the per-peer
    //    negotiation both references run off the beacon ──

    /// R2417 — the beacon ANNOUNCES this node's patch level, and it reads back
    /// as that level through the production decoder.
    ///
    /// Both halves matter and neither implies the other: the bytes pin the wire
    /// form against the two references (header `0x27` = id 7 | Z64, not
    /// mandatory; then a VLE level), and the round trip pins that
    /// [`decode_join_patch`] finds it where [`encode_join`] put it. A test that
    /// only round-tripped would pass on any self-consistent private spelling.
    #[test]
    #[cfg(all(feature = "transport-fragmentation", feature = "reassembly"))]
    fn a_beacon_announces_this_nodes_patch_level() {
        let p = protocol_default_params(&[0x01, 0x02, 0x03, 0x04]);
        let dgram = join0(&p);
        assert_ne!(
            dgram[0] & wire_const::FLAG_T_Z,
            0,
            "an announcing beacon sets Z: an extension chain follows"
        );
        assert_eq!(
            &dgram[dgram.len() - 2..],
            &[JOIN_PATCH_EXT_HEADER, crate::extpatch::CURRENT_PATCH],
            "the chain ends with [0x27][VLE(level)] and no chain-MORE bit -- \
             pico's `_z_uint8_encode(_Z_MSG_EXT_ID_JOIN_PATCH)` + \
             `_z_zint64_encode(_patch)`, and zenoh's `zextz64!(0x7, false)`"
        );
        assert_eq!(
            decode_join_patch(&dgram),
            crate::extpatch::CURRENT_PATCH,
            "the announced level reads back through the production decoder"
        );
    }

    /// R2417 — a qos beacon carries BOTH extensions, and each decoder reads its
    /// own off the same datagram.
    ///
    /// This is the case a positional reader gets wrong. The Patch ext is second
    /// here and FIRST on the non-qos beacon above, so a decoder that peeked at
    /// one offset would report a level from exactly one of the two shapes. The
    /// chain-MORE bit on the QoS header is what makes the walk reach the second
    /// entry at all, which is why it is asserted as a byte rather than inferred
    /// from the patch level being found.
    #[test]
    #[cfg(all(
        feature = "transport-qos",
        feature = "transport-fragmentation",
        feature = "reassembly"
    ))]
    fn a_qos_beacon_chains_the_patch_ext_behind_the_qos_ext() {
        let mut p = params(&[0x01, 0x02, 0x03, 0x04]);
        p.is_qos = true;
        let dgram = join0(&p);
        let (join, _) = crate::join_decode::read_join(&dgram).expect("a JOIN");
        let first = crate::ext_view::walked(join.extensions.as_option())
            .next()
            .expect("a chain");
        assert_eq!(
            first.header,
            JOIN_QOS_EXT_HEADER | crate::ext_header::EXT_FLAG_Z,
            "the QoS ext chains to the Patch ext behind it -- pico's \
             `_Z_MSG_EXT_ID_JOIN_QOS | _Z_MSG_EXT_MORE(has_patch)`"
        );
        assert!(
            decode_join_qos(&dgram).is_some(),
            "the qos advertisement is still readable with the chain grown"
        );
        assert_eq!(
            decode_join_patch(&dgram),
            crate::extpatch::CURRENT_PATCH,
            "and so is the patch level BEHIND it"
        );
    }

    /// A beacon that says the digest of its list says it last, in an extension of its own, and the
    /// rest of it is the beacon that says none, byte for byte but for the marks that a chain goes on:
    /// each reader of that one reads the same of it. The widest digest fits the bound of a beacon.
    /// The CONTROL is the beacon that says none, which reads as none. Turned red by a digest written
    /// as an extension a reader must know (`extkeytable`), or ahead of the entries both references
    /// read.
    #[test]
    #[cfg(feature = "group-key-form")]
    fn a_beacon_says_the_digest_of_its_list_behind_every_other_extension() {
        for qos in [false, cfg!(feature = "transport-qos")] {
            let mut p = params(&[0x5a; 16]);
            p.is_qos = qos;
            let tx = MulticastTxConduits::new(sn::mask_from_res(p.seq_num_res));
            let said = |list| {
                let mut out = [0; JOIN_MAX_BYTES];
                let len = encode_join_saying(
                    &p,
                    &tx,
                    &JoinSays {
                        list,
                        ..JoinSays::default()
                    },
                    &mut out,
                )
                .expect("fits its bound");
                out[..len].to_vec()
            };
            let none = said(None);
            assert_eq!(
                none,
                join0(&p),
                "a session that says none beacons as before"
            );
            for digest in [1, u64::MAX] {
                let with = said(Some(digest));
                let (join, len) = crate::join_decode::read_join(&with).expect("a JOIN");
                assert_eq!(len, with.len());
                assert_eq!(join_list(&join), Some(digest));
                #[cfg(feature = "reassembly")]
                assert_eq!(join_patch_of(&with), join_patch_of(&none));
                #[cfg(feature = "transport-qos")]
                assert_eq!(decode_join_qos(&with), decode_join_qos(&none));
                let last = crate::ext_view::walked(join.extensions.as_option())
                    .last()
                    .expect("a chain");
                // Without the mandatory bit, 0x10, on which zenoh-pico leaves the group and zenoh the
                // member: neither passes over an extension it does not know that carries it.
                assert_eq!(last.header, 0x2e, "0xe, a 64-bit integer, not mandatory");
            }
            let (join, _) = crate::join_decode::read_join(&none).expect("a JOIN");
            assert_eq!(join_list(&join), None, "CONTROL");
        }
    }

    /// The JOIN that says the life of its node, in the bytes that were tried on members that do not
    /// know the extension: it stands last, the rest of the beacon is the one that says none, and it reads back as said. No number and
    /// no count sets the mandatory bit, on which every member that does not know the extension refuses
    /// the JOIN whole, so its node is never met. The CONTROLs: a beacon that says none reads as none,
    /// and so does one that says the number 0. Turned red by the bit set in `JOIN_LIFE_EXT_HEADER`,
    /// or by a field of the document moved.
    #[test]
    fn a_beacon_says_its_nodes_life_in_an_extension_any_member_may_pass_over() {
        let edges = [0, 1, 127, 128, 16_383, 16_384, 0x9abc_def0, u32::MAX];
        for qos in [false, cfg!(feature = "transport-qos")] {
            let mut p = params(&[0x5a; 16]);
            p.is_qos = qos;
            let tx = MulticastTxConduits::new(sn::mask_from_res(p.seq_num_res));
            let said = |life| {
                let mut out = [0; JOIN_MAX_BYTES];
                let says = JoinSays {
                    life,
                    ..JoinSays::default()
                };
                let len = encode_join_saying(&p, &tx, &says, &mut out).expect("fits its bound");
                out[..len].to_vec()
            };
            let none = said(None);
            assert_eq!(none, join0(&p), "a node that says none beacons as before");
            for life in edges {
                for changes in edges {
                    let with = said(Some(JoinLife { life, changes }));
                    let (join, len) = crate::join_decode::read_join(&with).expect("a JOIN");
                    assert_eq!(len, with.len());
                    let read = join_life(&join).map(|said| (said.life, said.changes));
                    assert_eq!(read, (life != 0).then_some((life, changes)));
                    let last = crate::ext_view::walked(join.extensions.as_option())
                        .last()
                        .expect("a chain");
                    assert_eq!(last.header, 0x49, "0x9, a byte bundle, not mandatory");
                    assert_eq!(last.header & crate::ext_header::EXT_FLAG_M, 0);
                    #[cfg(feature = "transport-qos")]
                    assert_eq!(decode_join_qos(&with), decode_join_qos(&none));
                }
            }
            let (join, _) = crate::join_decode::read_join(&none).expect("a JOIN");
            assert!(join_life(&join).is_none(), "CONTROL");
            // As laid out for the members it was tried on.
            let one = said(Some(JoinLife {
                life: 0x9abc_def0,
                changes: 1,
            }));
            let tail = [0x49, 0x06, 0xf0, 0xbd, 0xf3, 0xd5, 0x09, 0x01];
            assert_eq!(one[one.len() - tail.len()..], tail);
        }
    }

    /// The JOINs that members which do not know the extension were tried on, whole: behind no other
    /// extension, behind the patch level, at its widest, and behind an extension this build does not
    /// write. Each is read as said, the number 0 as said by none, and this build writes those of its
    /// form byte for byte. The CONTROL is the beacon that says no life, which is the same up to its
    /// chain. Turned red by a field of `join_life` moved or widened, by the life written ahead of the
    /// patch level, or by a life of the number 0 read as one (`join_life`).
    #[test]
    fn the_joins_the_members_were_tried_on_are_written_and_read_whole() {
        const PATCH: [u8; 2] = [0xa7, 0x01];
        let zid: Vec<u8> = (1..=16).collect();
        let mut body = std::vec![0xa7, 0x09, 0xf1];
        body.extend(&zid);
        body.extend([0x0a, 0x00, 0x00]);
        let whole = |chain: &[&[u8]]| [&body[..], &chain.concat()].concat();
        let one = [0x49, 0x06, 0xf0, 0xbd, 0xf3, 0xd5, 0x09, 0x01];
        let widest = [
            0x49, 0x0a, 0xff, 0xff, 0xff, 0xff, 0x0f, 0xff, 0xff, 0xff, 0xff, 0x0f,
        ];
        // Another extension of wz's own (`establishment_ext_id::CREDIT`), which stands ahead of the life.
        let window = [0xcd, 0x05, 0x80, 0x80, 0x10, 0x88, 0x27];
        let read = |dgram: &[u8]| {
            let (join, len) = crate::join_decode::read_join(dgram).expect("a JOIN");
            assert_eq!(len, dgram.len());
            join_life(&join).map(|said| (said.life, said.changes))
        };
        let said = Some((0x9abc_def0, 1));
        assert_eq!(read(&whole(&[&one])), said);
        assert_eq!(read(&whole(&[&PATCH, &one])), said);
        assert_eq!(read(&whole(&[&PATCH, &widest])), Some((u32::MAX, u32::MAX)));
        assert_eq!(read(&whole(&[&PATCH, &window, &one])), said);
        let mut last = window;
        last[0] &= !crate::ext_header::EXT_FLAG_Z;
        assert_eq!(read(&whole(&[&PATCH, &last])), None, "CONTROL");
        assert_eq!(read(&whole(&[&[0x49, 0x02, 0x00, 0x01]])), None, "no life");

        let mut p = protocol_default_params(&zid);
        p.lease_ms = 10_000;
        let tx = MulticastTxConduits::new(sn::mask_from_res(p.seq_num_res));
        let written = |life, changes| {
            let mut out = [0; JOIN_MAX_BYTES];
            let says = JoinSays {
                life: Some(JoinLife { life, changes }),
                ..JoinSays::default()
            };
            let len = encode_join_saying(&p, &tx, &says, &mut out).expect("fits its bound");
            out[..len].to_vec()
        };
        let ahead: &[u8] = if cfg!(feature = "transport-fragmentation") {
            &PATCH
        } else {
            &[]
        };
        assert_eq!(written(0x9abc_def0, 1), whole(&[ahead, &one]));
        assert_eq!(written(u32::MAX, u32::MAX), whole(&[ahead, &widest]));
        let none = join0(&p);
        assert_eq!(none[1..body.len()], body[1..], "CONTROL");
    }

    /// The patch level `dgram` says.
    #[cfg(all(feature = "group-key-form", feature = "reassembly"))]
    fn join_patch_of(dgram: &[u8]) -> u8 {
        let (join, _) = crate::join_decode::read_join(dgram).expect("a JOIN");
        join_patch(&join)
    }

    /// R2417 — a beacon that announces nothing reads as
    /// [`crate::extpatch::NO_PATCH`], which is the state the marker rules must
    /// stay off for.
    ///
    /// The fixture is the real beacon with its chain REMOVED and `Z` cleared —
    /// the wire a peer built without fragmentation support emits (pico with
    /// `Z_FEATURE_FRAGMENTATION == 0`: `has_patch` false, so no ext and no `Z`).
    /// Deriving it from the production encoder rather than hand-writing a
    /// datagram keeps the body shape honest; only the announcement is taken
    /// away.
    #[test]
    #[cfg(all(feature = "transport-fragmentation", feature = "reassembly"))]
    fn a_beacon_that_announces_nothing_reads_as_no_patch() {
        let p = protocol_default_params(&[0x01, 0x02, 0x03, 0x04]);
        let dgram = join0(&p);
        let silent = join_without_chain(&dgram);
        assert_eq!(silent[0] & wire_const::FLAG_T_Z, 0, "no chain, no Z");
        assert_eq!(
            decode_join_patch(&silent),
            crate::extpatch::NO_PATCH,
            "no chain means no announcement, not a default level"
        );
        // And the SAME truncation with `Z` still set is a chain that is not
        // there: a decoder that walked past the body would read body-adjacent
        // bytes as an ext header. It must refuse, not invent.
        let mut lying = silent;
        lying[0] |= wire_const::FLAG_T_Z;
        assert_eq!(
            decode_join_patch(&lying),
            crate::extpatch::NO_PATCH,
            "an unparseable chain is an absent announcement, never a level"
        );
    }

    /// Every reader of a received JOIN reads the chain its document reads, so a
    /// JOIN whose `Z` announces a chain that is not there, or whose last entry
    /// announces one more, is no JOIN to any of them, its body included; a
    /// terminated chain is read whatever its length, as upstream reads it to
    /// its end (`commons/zenoh-codec/src/transport/join.rs` @ `while has_ext {`).
    #[test]
    fn every_reader_refuses_a_join_whose_chain_does_not_read() {
        use crate::ext_header::EXT_FLAG_Z;
        let join_message_len =
            |bytes: &[u8]| crate::join_decode::read_join(bytes).map(|(_, len)| len);
        let silent = join_without_chain(&join0(&protocol_default_params(&[0x01, 0x02])));
        // The body, then `entries` unit extensions of id 0xf, chained, the last
        // one clearing `Z` when `terminated`.
        let with_units = |entries: usize, terminated: bool| {
            let mut bytes = silent.clone();
            bytes[0] |= wire_const::FLAG_T_Z;
            for i in 0..entries {
                bytes.push(if i + 1 < entries || !terminated {
                    0x0f | EXT_FLAG_Z
                } else {
                    0x0f
                });
            }
            bytes
        };
        for entries in [1, 8, 9, 40] {
            let read = with_units(entries, true);
            assert_eq!(
                join_message_len(&read),
                Some(read.len()),
                "{entries} entries"
            );
            assert_eq!(
                decode_join_zid(&read),
                Some(&[0x01u8, 0x02][..]),
                "{entries} entries"
            );
        }
        let unterminated = with_units(9, false);
        let not_there = with_units(0, true);
        for (refused, what) in [(&unterminated, "unterminated"), (&not_there, "not there")] {
            assert_eq!(join_message_len(refused), None, "{what}");
            assert!(decode_join(refused).is_none(), "{what}");
            #[cfg(feature = "transport-qos")]
            assert!(decode_join_qos(refused).is_none(), "{what}");
            #[cfg(feature = "reassembly")]
            assert_eq!(
                decode_join_patch(refused),
                crate::extpatch::NO_PATCH,
                "{what}"
            );
        }
    }

    /// The QoS SNs and the patch level are found by their extensions' identity
    /// wherever the chain holds them, as upstream finds them: the beacon's own
    /// chain behind an entry of another id reads as the beacon does.
    #[cfg(feature = "transport-qos")]
    #[test]
    #[cfg(feature = "alloc")]
    fn a_joins_extensions_are_read_wherever_the_chain_holds_them() {
        use crate::qos::Priority;
        let mut p = params(&[0x01, 0x02, 0x03, 0x04]);
        p.is_qos = true;
        let mut tx = MulticastTxConduits::new(sn::mask_from_res(p.seq_num_res));
        for _ in 0..3 {
            tx.mint(Priority::Data, true);
        }
        let dgram = encode_join(&p, &tx);
        let silent = join_without_chain(&dgram);
        let mut behind = silent.clone();
        behind[0] |= wire_const::FLAG_T_Z;
        behind.push(0x0f | crate::ext_header::EXT_FLAG_Z);
        behind.extend_from_slice(&dgram[silent.len()..]);
        let read = decode_join_qos(&behind).expect("the QoS SNs, second in the chain");
        assert_eq!(Some(read), decode_join_qos(&dgram));
        assert_eq!(read[Priority::Data as usize].reliable, 3);
        #[cfg(all(feature = "transport-fragmentation", feature = "reassembly"))]
        assert_eq!(
            decode_join_patch(&behind),
            crate::extpatch::CURRENT_PATCH,
            "the patch level, third"
        );
    }

    /// R311kr — pico `make_join` lease-unit parity: a whole-second lease
    /// sets the T header flag and rides the wire in SECONDS (the pico
    /// default 10000ms beacon is T=1 + a one-byte VLE 10); `decode_join`
    /// projects it back so consumers always see milliseconds. The
    /// pre-R311kr decoder ignored T and read that beacon as 10ms.
    #[test]
    fn encode_join_whole_second_lease_rides_t_flag() {
        let mut p = protocol_default_params(&[0x01, 0x02, 0x03, 0x04]);
        p.lease_ms = 10_000;
        let dgram = join0(&p);
        assert_ne!(dgram[0] & wire_const::FLAG_T_JOIN_T, 0, "T flag set");
        // header(1) + version(1) + cbyte(1) + zid(4) -> lease VLE at 7;
        // 10 fits one VLE byte, so the raw wire value is visible here.
        assert_eq!(dgram[7], 10, "wire VLE carries seconds");
        let join = decode_join(&dgram).expect("JOIN decodes");
        assert_eq!(join.lease, 10_000, "lease projected back to ms");
    }

    /// R311kr — a sub-second-granularity lease cannot ride the seconds
    /// form: T stays clear and the lease VLE carries raw milliseconds
    /// (pico `make_join` sets T only when `lease % 1000 == 0`).
    #[test]
    fn encode_join_fractional_lease_stays_in_ms() {
        let mut p = protocol_default_params(&[0x01, 0x02, 0x03, 0x04]);
        p.lease_ms = 1_500;
        let dgram = join0(&p);
        assert_eq!(dgram[0] & wire_const::FLAG_T_JOIN_T, 0, "T flag clear");
        let join = decode_join(&dgram).expect("JOIN decodes");
        assert_eq!(join.lease, 1_500);
    }

    /// R311ks — the wire-advertised lease flows through `validate_join`
    /// into the admitted baseline (zenoh-pico `entry->_lease =
    /// msg->_lease`, multicast/rx.c:393), already projected to ms by
    /// `decode_join` (the 7s lease rides the T-flag seconds form).
    #[test]
    fn validate_join_passes_advertised_lease() {
        let mut p = protocol_default_params(&[0x01, 0x02, 0x03, 0x04]);
        p.lease_ms = 7_000;
        let dgram = join0(&p);
        let join = decode_join(&dgram).expect("JOIN decodes");
        let baseline = validate_join(&join, &p).expect("admitted");
        assert_eq!(baseline.lease_ms, 7_000);
    }

    /// R311kq — pico omitted-optional semantics: a minimal JOIN means
    /// the PROTOCOL defaults, so a non-default group (batch 2048) does not
    /// share its batch size (`_z_multicast_handle_join_inner` compares the
    /// decoded default 8192 against the local config).
    #[test]
    fn a_minimal_join_in_a_non_default_group_shares_no_batch_size() {
        let zid = [0x01, 0x02, 0x03, 0x04];
        let minimal = join0(&protocol_default_params(&zid));
        let join = decode_join(&minimal).expect("JOIN decodes");
        assert!(
            !join_batch_shared(&join, &params(&zid)),
            "omitted batch means 8192, not the local 2048"
        );
    }

    /// R311kq — the req-id bits of the resolution cbyte are checked too:
    /// seq matches (0x02) but req differs (0x01) -> refused (pico checks
    /// `_req_id_res != Z_REQ_RESOLUTION` in the same guard).
    #[test]
    fn validate_join_rejects_mismatched_req_id_res() {
        let p = params(&[0x01, 0x02, 0x03, 0x04]);
        let mut join = Join::new();
        join.version = wz_codecs::wire_const::PROTOCOL_VERSION;
        join.set_whatami(p.whatami.to_wire());
        join.set_zid_len_m1(3);
        join.zid = sce_forge_runtime::codec::Bytes::try_from(&[0x05u8, 0x06, 0x07, 0x08] as &[u8])
            .unwrap();
        join.s = Some(JoinS {
            sn_res: pack_res_cbyte(0x02, 0x01), // seq ok, req off
            batch_size: p.batch_size,
        });
        join.lease = p.lease_ms;
        assert!(validate_join(&join, &p).is_none(), "req-id mismatch");
    }

    /// A Join whose role is none the protocol defines (the fourth code of the two bits) is refused
    /// before anything else is judged, so no member of an unknown role is admitted. The CONTROL is
    /// the same Join as a peer, which is admitted. Turned red by a judge that admits a Join of an
    /// unknown role (`judge_join`).
    #[test]
    fn a_join_of_a_role_the_protocol_does_not_define_is_refused() {
        let p = params(&[0x01, 0x02, 0x03, 0x04]);
        let zid = [0x05, 0x06, 0x07, 0x08];
        let join_as = |code: u8| {
            let mut join = Join::new();
            join.version = wz_codecs::wire_const::PROTOCOL_VERSION;
            join.set_whatami(code);
            join.set_zid_len_m1(3);
            join.zid = sce_forge_runtime::codec::Bytes::try_from(&zid[..]).unwrap();
            join.s = Some(JoinS {
                sn_res: pack_res_cbyte(p.seq_num_res, p.req_id_res),
                batch_size: p.batch_size,
            });
            join.lease = p.lease_ms;
            join
        };
        assert!(
            judge_join(&join_as(WhatAmI::Peer.to_wire()), &p, false).is_ok(),
            "CONTROL: a peer"
        );
        assert_eq!(
            judge_join(&join_as(0b11), &p, false).err(),
            Some(JoinMismatch::Role)
        );
    }

    /// A Join of another protocol version is refused whatever else it agrees
    /// on, and the same Join at the protocol's version is admitted: the pair
    /// is what shows the version is the term refused.
    #[test]
    fn validate_join_refuses_another_protocol_version() {
        let p = params(&[0x01, 0x02, 0x03, 0x04]);
        let zid = [0x05, 0x06, 0x07, 0x08];
        let join_of = |version: u8| {
            let mut join = Join::new();
            join.version = version;
            join.set_whatami(p.whatami.to_wire());
            join.set_zid_len_m1(3);
            join.zid = sce_forge_runtime::codec::Bytes::try_from(&zid[..]).unwrap();
            join.s = Some(JoinS {
                sn_res: pack_res_cbyte(p.seq_num_res, p.req_id_res),
                batch_size: p.batch_size,
            });
            join.lease = p.lease_ms;
            join
        };
        assert!(validate_join(&join_of(wz_codecs::wire_const::PROTOCOL_VERSION), &p).is_some());
        for version in [0x00, 0x05, 0x08, 0x0a] {
            assert!(
                validate_join(&join_of(version), &p).is_none(),
                "{version:#04x}"
            );
        }
    }

    /// `decode_join_zid` rejects a datagram whose MID is not `T_MID_JOIN`.
    #[test]
    fn decode_rejects_non_join_mid() {
        // A T_MID_KEEP_ALIVE (0x04) datagram, not a JOIN (the const is
        // ungated since R311kx, so the fixture can name it directly).
        let dgram = [wz_codecs::wire_const::T_MID_KEEP_ALIVE, 0x00];
        assert_eq!(decode_join_zid(&dgram), None);
        assert_eq!(decode_join_zid(&[]), None);
    }

    /// A JOIN whose zid is zero is no JOIN: it is refused where it is read, and the same
    /// JOIN naming a zid is read with that zid as the member's identity.
    #[test]
    #[cfg(feature = "alloc")]
    fn a_join_naming_a_zero_zid_is_refused_where_it_is_read() {
        let p = params(&[0x01]);
        let named = encode_join(
            &p,
            &MulticastTxConduits::new(sn::mask_from_res(p.seq_num_res)),
        );
        let (_, zid) = decode_join_named(&named).expect("a Join naming a zid");
        assert_eq!(zid, [0x01]);
        // Header, version, cbyte, then the one byte of the zid.
        assert_eq!(
            named[3], 0x01,
            "the zid's byte is where the fixture writes it"
        );
        let mut zero = named.clone();
        zero[3] = 0x00;
        assert!(decode_join_named(&zero).is_none());
        assert!(decode_join(&zero).is_none());
        assert_eq!(decode_join_zid(&zero), None);
    }

    /// R311y227 — the qos JOIN round-trips its per-priority next-SN advertisement:
    /// `encode_join` sets the Z header flag + the `{0,0}` base decoy + the QoS ext
    /// (`0x51` ZBUF), and `decode_join_qos` recovers all `Priority::NUM` DISTINCT
    /// pairs exactly. A non-qos JOIN clears Z and carries no qos ext.
    #[cfg(feature = "transport-qos")]
    #[test]
    #[cfg(feature = "alloc")]
    fn encode_join_qos_round_trips_per_priority_sns() {
        use crate::qos::Priority;
        let mut p = params(&[0x01, 0x02, 0x03, 0x04]);
        p.is_qos = true;
        let mut tx = MulticastTxConduits::new(sn::mask_from_res(p.seq_num_res));
        // Mint a DISTINCT number of reliable SNs per priority so the round-trip
        // proves each conduit's own advertisement (not a shared origin).
        for pri in [
            Priority::Control,
            Priority::RealTime,
            Priority::Data,
            Priority::Background,
        ] {
            for _ in 0..=(pri as usize) {
                tx.mint(pri, true);
            }
        }
        let expected = tx.advertise_per_priority();
        let dgram = encode_join(&p, &tx);
        assert_ne!(
            dgram[0] & wire_const::FLAG_T_Z,
            0,
            "a qos JOIN sets the Z (extensions-follow) header flag"
        );
        let base = decode_join(&dgram).expect("base body decodes");
        assert_eq!(
            (base.next_sn_reliable, base.next_sn_best_effort),
            (0, 0),
            "the base next_sn is the {{0,0}} decoy under qos"
        );
        let pairs = decode_join_qos(&dgram).expect("the qos ext decodes");
        for i in 0..Priority::NUM {
            assert_eq!(
                pairs[i].reliable, expected[i].next_reliable,
                "conduit {i} reliable SN round-trips"
            );
            assert_eq!(
                pairs[i].best_effort, expected[i].next_best_effort,
                "conduit {i} best-effort SN round-trips"
            );
        }
        // R311y894 — the DISSECTOR is a second reader of these same bytes, and
        // this is where the two are tied together. `dissect`'s own fixture for
        // the table is hand-laid VLEs; what makes that fixture honest is this
        // leg, which never lays a byte: the datagram is `encode_join`'s, and
        // the walked numbers are compared against `decode_join_qos`'s. A walker
        // that agreed with my reading of the layout and not with the producer
        // fails HERE and nowhere else.
        #[cfg(feature = "dissect")]
        {
            use crate::dissect::{dissect_transport_message, FieldValue};
            let walked =
                dissect_transport_message(&dgram, 0).expect("the walker rejected a produced JOIN");
            assert_eq!(
                walked.span.end,
                dgram.len(),
                "the walk must account for every byte the producer wrote"
            );
            let table = walked
                .find("extensions")
                .and_then(|e| e.find("qos"))
                .expect("the per-priority SN table must be walked, not shown as hex");
            let rows: Vec<_> = match &table.value {
                FieldValue::Nested(children) => children
                    .iter()
                    .filter(|c| c.name == "priority_sn")
                    .collect(),
                other => panic!("the qos body must be a group of rows, not {other:?}"),
            };
            assert_eq!(rows.len(), Priority::NUM, "one row per priority");
            for (i, row) in rows.iter().enumerate() {
                let uint = |name: &str| match row.find(name).map(|f| &f.value) {
                    Some(FieldValue::Uint(v)) => *v,
                    other => panic!("{name} of row {i} is not a uint: {other:?}"),
                };
                assert_eq!(
                    uint("next_sn_reliable"),
                    pairs[i].reliable,
                    "row {i} reliable SN agrees with decode_join_qos"
                );
                assert_eq!(
                    uint("next_sn_best_effort"),
                    pairs[i].best_effort,
                    "row {i} best-effort SN agrees with decode_join_qos"
                );
            }
        }

        // A non-qos JOIN carries no qos ext. R2417 — it no longer clears Z:
        // the `Z` flag says "an extension chain follows", and a non-qos beacon
        // still announces its patch level, so what distinguishes the two
        // beacons is the CHAIN CONTENT rather than the header bit. That is
        // exactly what `decode_join_qos` reads, and it is the assertion that
        // survived: a reader keyed on `Z` alone would have called this beacon
        // qos.
        let mut p2 = params(&[0x01, 0x02, 0x03, 0x04]);
        p2.is_qos = false;
        let dgram2 = encode_join(
            &p2,
            &MulticastTxConduits::new(sn::mask_from_res(p2.seq_num_res)),
        );
        assert!(
            decode_join_qos(&dgram2).is_none(),
            "a non-qos JOIN carries no qos ext"
        );
    }

    /// A richer JOIN with the S flag set (sn_res + batch_size present) still
    /// yields the announcer zid: the `s`-flag projection reads bit 6
    /// (`FLAG_T_JOIN_S`), so the optional fields stay aligned and the body
    /// decodes whole.
    #[test]
    fn decode_join_with_s_flag_extracts_zid() {
        let zid = [0x11, 0x22, 0x33];
        let mut join = Join::new();
        join.version = 0x09;
        join.set_whatami(WhatAmI::Peer.to_wire());
        join.set_zid_len_m1((zid.len() - 1) as u8);
        join.zid = sce_forge_runtime::codec::Bytes::try_from(&zid[..]).unwrap();
        // The group makes the encode write sn_res + batch_size.
        join.s = Some(JoinS {
            sn_res: 0x00,
            batch_size: 0xFFFF,
        });
        join.lease = 5_000;
        let body = join.encode_to_vec();
        let mut dgram = std::vec![wire_const::T_MID_JOIN | wire_const::FLAG_T_JOIN_S];
        dgram.extend_from_slice(&body);
        assert_eq!(decode_join_zid(&dgram), Some(&zid[..]));
    }

    /// Every Join written here is the Join its document
    /// (`sources/codecs/transport_join.scxml`) reads: the view reads the datagram
    /// whole and writes it back byte for byte, and the readers here read the same
    /// flags, body, lease (projected to milliseconds) and length out of it,
    /// across the settings that change its shape.
    #[cfg(feature = "alloc")]
    #[test]
    #[cfg(feature = "alloc")]
    fn every_join_written_here_is_the_join_the_document_reads() {
        use wz_codecs::transport_join::TransportJoinView;
        let mut compared = 0usize;
        for zid_len in [1usize, 4, 16] {
            let zid = std::vec![0x5a; zid_len];
            for config in [protocol_default_params(&zid), params(&zid)] {
                for lease_ms in [10_000u64, 5_001] {
                    for is_qos in [false, true] {
                        let p = MulticastParams {
                            lease_ms,
                            is_qos,
                            ..config.clone()
                        };
                        let tx = MulticastTxConduits::new(sn::mask_from_res(p.seq_num_res));
                        let dgram = encode_join(&p, &tx);
                        let mut cursor = sce_forge_runtime::codec::SceCursor::new(&dgram);
                        let view = TransportJoinView::decode(&mut cursor).expect("decodes");
                        assert_eq!(cursor.remaining(), 0, "the view reads the Join whole");
                        assert_eq!(view.encode_to_vec(), dgram, "and writes it back");
                        assert_eq!(
                            crate::join_decode::read_join(&dgram).map(|(_, len)| len),
                            Some(dgram.len())
                        );
                        let join = crate::join_decode::decode_join(&dgram).expect("decodes");
                        assert_eq!(join.zid.into_inner(), view.body.zid.into_inner());
                        assert_eq!(
                            join.lease,
                            crate::lease::lease_from_wire(
                                view.header & wire_const::FLAG_T_JOIN_T != 0,
                                view.body.lease
                            )
                        );
                        assert_eq!(join.next_sn_reliable, view.body.next_sn_reliable);
                        assert_eq!(join.next_sn_best_effort, view.body.next_sn_best_effort);
                        assert_eq!(join.s.is_some(), view.body.s.is_some());
                        compared += 1;
                    }
                }
            }
        }
        assert_eq!(compared, 3 * 2 * 2 * 2);
    }

    /// A JOIN that carries the patch level is read to the same member by every reader of it: the
    /// participant's (`read_join`, and the body and level off its view), the datagram's
    /// projections, and the observer's owned decode (`parse_inbound_consuming`), whose level is
    /// read off its owned chain; with the level the chain's only entry, behind the QoS SNs, and
    /// behind an entry of another id. Turned red by a reader whose body, chain or length differs
    /// from another's, as a decode with no chain hook or a patch reader that peeks one place did.
    #[test]
    #[cfg(all(feature = "alloc", feature = "transport-fragmentation"))]
    fn a_join_with_a_patch_is_read_to_the_same_member_by_every_reader() {
        let zid = [0x01u8, 0x02, 0x03, 0x04];
        let mut beacons = Vec::new();
        for is_qos in [false, true] {
            let dgram = join0(&MulticastParams {
                is_qos,
                ..params(&zid)
            });
            let silent = join_without_chain(&dgram);
            let mut behind = silent.clone();
            behind[0] |= wire_const::FLAG_T_Z;
            behind.push(0x0f | crate::ext_header::EXT_FLAG_Z);
            behind.extend_from_slice(&dgram[silent.len()..]);
            beacons.push(dgram);
            beacons.push(behind);
        }
        for beacon in &beacons {
            let (view, len) =
                crate::join_decode::read_join(beacon).expect("the participant reads it");
            assert_eq!(len, beacon.len());
            let (join, member) = crate::join_decode::named_body(&view).expect("it names a member");
            assert_eq!(member.as_slice(), &zid[..]);
            let patch = join_patch(&view);
            assert_eq!(patch, crate::extpatch::CURRENT_PATCH);
            assert_eq!(decode_join_patch(beacon), patch);
            let (named, by_datagram) = decode_join_named(beacon).expect("the datagram names it");
            assert!(by_datagram == member);
            assert_eq!(named.lease, join.lease);
            let entries = crate::ext_view::walked(view.extensions.as_option()).count();
            match crate::inbound::parse_inbound_consuming(beacon).expect("the observer reads it") {
                (
                    crate::inbound::InboundFrame::Join {
                        has_ext,
                        body,
                        extensions,
                    },
                    used,
                ) => {
                    assert_eq!(used, beacon.len());
                    assert!(has_ext);
                    assert_eq!(body.zid.as_ref(), &zid[..]);
                    assert_eq!(body.lease, join.lease);
                    assert_eq!(body.next_sn_reliable, join.next_sn_reliable);
                    assert_eq!(body.next_sn_best_effort, join.next_sn_best_effort);
                    assert_eq!(extensions.len(), entries);
                    assert_eq!(crate::extpatch::peer_patch(&extensions), patch);
                }
                (other, _) => panic!("not a Join: {other:?}"),
            }
        }
        assert_eq!(beacons.len(), 4);
    }
}
