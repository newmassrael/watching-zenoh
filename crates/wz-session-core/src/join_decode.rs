// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The JOIN datagram DECODE, gated on nothing but `codec-join`.
//!
//! R311y605 — hoisted out of [`crate::multicast_join`], which is gated on
//! `session-multicast` because its encode half needs `MulticastParams` and its
//! validate half needs the dispatcher's baseline. The decode half needs neither:
//! it is the message's document (`sources/codecs/transport_join.scxml`) plus the
//! one projection of the lease's unit.
//!
//! The hoist exists because a SECOND consumer arrived that is not a multicast
//! participant. [`crate::inbound::parse_inbound`] is the transport-message
//! parser the PASSIVE observer reads a capture through, and it reported every
//! JOIN as `Unknown { mid: 0x07 }` — so an analyzer looking at zenoh's
//! multicast session group, where JOIN is how a peer announces its zid, lease
//! and initial sequence numbers, saw the announcement traffic as unnamed bytes.
//!
//! Every reader here starts from [`read_join`], which
//! reads the header, the body and the extension chain as the document does. The S bit selects two OPTIONAL
//! body fields and the T bit changes the lease's UNIT, adjacent bits with
//! unrelated meanings; the document reads the first and
//! [`decode_join`] projects
//! the second, so neither is read twice, and where the body ends and the chain
//! starts is never computed outside the document.

use crate::ext_admit::TransportReadHook;
use sce_forge_runtime::codec::{CodecError, SceCursor};
use wz_codecs::join::Join;
use wz_codecs::transport_join::TransportJoinView;
use wz_codecs::wire_const;

/// The JOIN at the front of `bytes` as its document reads it: the header, the
/// body (with the lease as the wire carries it) and the extension chain, and how
/// many of `bytes` they occupy.
///
/// `None` for another message id or a JOIN that does not decode. The document
/// reads the chain to the entry whose `Z` flag is clear, whatever its length,
/// as the Join arm of [`crate::inbound::parse_inbound`] does.
pub fn read_join(bytes: &[u8]) -> Option<(TransportJoinView<'_>, usize)> {
    if bytes.first()? & 0x1f != wire_const::T_MID_JOIN {
        return None;
    }
    let mut cursor = SceCursor::new(bytes);
    let view = join_at(&mut cursor, None).ok()?;
    // The cursor reads within `bytes`, so what remains is at most them.
    Some((view, bytes.len().saturating_sub(cursor.remaining())))
}

/// The JOIN at `cursor`'s position as its document reads it, each entry of its chain shown to
/// the crate's one chain hook: `hook`, the one a unit's read holds for the message its header
/// names, or, for a caller that holds none, one made here (`ext_admit::transport_read_hook`).
/// The view is built as its read returns it, with no default of it made first; on a refusal the
/// cursor does not move. The one read of a JOIN the crate makes: out of line, so a datagram's read
/// ([`read_join`]) and a unit's (`crate::inbound::read_control`) share its body rather than each
/// holding a copy, and so is the making of the hook, which is a value of some hundreds of bytes.
#[inline(never)]
pub(crate) fn join_at<'a>(
    cursor: &mut SceCursor<'a>,
    hook: Option<&mut TransportReadHook<'a>>,
) -> Result<TransportJoinView<'a>, CodecError> {
    let mut made;
    let hook = match hook {
        Some(hook) => hook,
        None => {
            made = crate::ext_admit::transport_read_hook(wire_const::T_MID_JOIN);
            &mut made
        }
    };
    cursor.read_frame(|reader| TransportJoinView::read_with(reader, hook))
}

/// How many bytes the JOIN at the front of `bytes` occupies: its header, its base
/// body and its extension chain, which the header's Z flag says is there.
///
/// What a walk over a batched datagram needs to reach the message behind a JOIN,
/// read by [`read_join`], so no second statement of where a JOIN ends exists.
/// `None` where [`read_join`] reads none.
pub fn join_message_len(bytes: &[u8]) -> Option<usize> {
    read_join(bytes).map(|(_, len)| len)
}

/// If `bytes` is a multicast JOIN datagram, its body (a borrowed view into
/// `bytes`), read by [`read_join`], so a JOIN whose extension chain does not
/// decode is no JOIN here either. The returned `lease`
/// is ALWAYS milliseconds — the `T` header flag's seconds form is projected back
/// here (R311kr, pico decode parity, codec/transport.c:161-164:
/// `_lease = _lease * 1000`; the projection itself is [`crate::lease`], shared
/// with the unicast OPEN), so consumers never see the wire unit. The caller
/// validates the announcement (§3.2 rejection rules —
/// `crate::multicast_join::judge_join`) before feeding it to
/// [`MulticastDispatcher::ingest_join`](crate::multicast_dispatch::MulticastDispatcher::ingest_join).
pub fn decode_join(bytes: &[u8]) -> Option<Join<'_>> {
    decode_join_named(bytes).map(|(join, _)| join)
}

/// [`decode_join`] with the zid the JOIN names as a
/// [`SessionZid`](crate::session_zid::SessionZid), which is what a group admits
/// its member under. A JOIN whose zid is zero is no JOIN, refused here where it
/// is read as zenoh's decoder refuses it: it reads the bytes of an id and
/// refuses the message when they are not a non-zero id
/// (`commons/zenoh-codec/src/core/zenohid.rs` @
/// `ZenohIdProto::try_from(&id[..size]).map_err(|_| DidntRead)`).
pub fn decode_join_named(bytes: &[u8]) -> Option<(Join<'_>, crate::session_zid::SessionZid)> {
    let (view, _) = read_join(bytes)?;
    named_body(&view)
}

/// What [`decode_join_named`] reads, off a JOIN [`read_join`] read already: its body, the lease
/// in milliseconds, with the zid it names. A reader that also reads the JOIN's extension chain
/// reads the message once and takes the body and the chain off the same view.
pub fn named_body<'a>(
    view: &TransportJoinView<'a>,
) -> Option<(Join<'a>, crate::session_zid::SessionZid)> {
    let mut join = view.body.clone();
    join.lease = crate::lease::lease_from_wire(view.t(), join.lease);
    let zid = crate::session_zid::SessionZid::new(join.zid.into_inner()).ok()?;
    Some((join, zid))
}

/// If `bytes` is a multicast JOIN datagram, decode it and return the
/// announcer's zid (a sub-slice borrow of `bytes`). Returns `None` where
/// [`decode_join`] does. Thin projection of [`decode_join`].
pub fn decode_join_zid(bytes: &[u8]) -> Option<&[u8]> {
    decode_join(bytes).map(|join| join.zid.into_inner())
}

/// The identity of the JOIN QoS extension: id `0x1`, mandatory, a ZBuf
/// (`commons/zenoh-protocol/src/transport/join.rs` @ `pub type QoS = zextzbuf!(0x1, true);`),
/// which is zenoh-pico's `_Z_MSG_EXT_ID_JOIN_QOS` (protocol/ext.h:46). Compared
/// against [`crate::ext_header::ext_eid`] of a received header, so a chained and
/// an unchained one are the same extension.
pub const JOIN_QOS_EXT_EID: u8 =
    crate::ext_header::ext_identity(0x1, true, crate::ext_header::EXT_ENC_ZBUF);

/// The next SNs a JOIN QoS extension states, one `[reliable, best_effort]` pair per priority
/// as the wire carries them, read off the extension's ZBuf BODY (the bytes behind its header
/// and length).
///
/// Upstream writes `Priority::NUM` pairs of VLE `(reliable, best_effort)` in
/// priority order (`commons/zenoh-codec/src/transport/join.rs` @
/// `for p in ext_qos.iter_mut() {`), and with the extension present the body's
/// own `next_sn` is not read: a receiver seeds every priority from the extension
/// (`io/zenoh-transport/src/multicast/transport.rs` @ `let next_sns = match join.ext_qos.as_ref() {`).
/// `None` when the body holds fewer than `Priority::NUM` pairs.
///
/// One reader for the multicast participant, which finds the body in the
/// datagram (`crate::multicast_join::decode_join_qos`), and for the passive
/// observer, which finds it in the decoded extension chain.
pub fn qos_next_sns(body: &[u8]) -> Option<[[u64; 2]; crate::qos::Priority::NUM]> {
    let mut inner = SceCursor::new(body);
    let mut pairs = [[0u64; 2]; crate::qos::Priority::NUM];
    for [reliable, best_effort] in pairs.iter_mut() {
        *reliable = inner.read_vle_u64().ok()?;
        *best_effort = inner.read_vle_u64().ok()?;
    }
    Some(pairs)
}
