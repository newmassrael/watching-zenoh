// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! R2760 — the accept cookie that CARRIES the acceptor's state.
//!
//! ## What this is for, and why the old cookie could not be it
//!
//! `session-unicast-accept`'s standing residual is that wz's acceptor is not
//! stateless: it builds a `SessionActions` and an engine before InitSyn and
//! holds them through the handshake, where zenoh holds nothing. Upstream can
//! hold nothing because its cookie CARRIES the negotiated state —
//! `io/zenoh-transport/src/unicast/establishment/cookie.rs` @
//! `pub(crate) struct Cookie` is zid, whatami, resolution, batch_size, nonce
//! and a `StateAccept` per extension, handed out in InitAck and returned in
//! OpenSyn.
//!
//! wz's cookie is `crate::signing_key::generate_cookie_hmac_sha256`, which
//! is `HMAC-SHA256(key, nonce ‖ peer_zid)[..16]` — a sixteen-byte TAG. It
//! proves the peer echoed something bound to its zid, and it can carry
//! nothing. That is the structure this module replaces: not where a check
//! happens, but what the cookie IS.
//!
//! ## What it carries, derived rather than chosen
//!
//! The payload is the acceptor's whole InitSyn-derived state, and that set was
//! MEASURED rather than mirrored from upstream. `SessionLinkActions`'s
//! `is_ack: false` arm populates exactly four slots, all pure functions of the
//! InitSyn body: `inbound_peer_zid` and `remote_peer_zid` (both `body.zid`),
//! `peer_whatami` (`body.whatami()`), and `inbound_peer_init_caps`
//! (`PeerInitCaps::from_init_body(body.sn_res, body.batch_size)`).
//!
//! ⚠ THE EXTENSION CHAIN IS NOT AMONG THEM, and checking that is what made
//! this module possible. The `init_syn_ext` / `init_ack_ext` / `open_syn_ext`
//! / `open_ack_ext` slots read like stores of what arrived; every one of their
//! eight consumers is SEND-side (`set_ext_chain`, both `encode_*_with_role`,
//! and five `stage_*` writers), and `init_syn_ext` is initialised to a local
//! `default_init_patch_ext_entry()`. A peer's offers reach the acceptor only
//! as OUTCOMES, through `negotiate_lowlatency_against_peer(peer_offered:
//! bool)` and its qos / compression / shm siblings, plus the `min()`-capped
//! patch level. So the extension half of the state is four bools and one
//! optional level — upstream's `StateAccept` shape, arrived at from wz's own
//! code.
//!
//! That matters for size. A raw extension chain would not fit: an extension
//! entry is as wide as its body, and a wz InitSyn may carry six extensions,
//! against the 128 bytes of a cookie a wz node stores (the `cookie` capacity
//! `deploy/codec_node.yaml` gives the `Node` profile). The protocol's bound
//! on the field is upstream's u16 length, and a growable profile holds any
//! cookie under it; the node's deployment refuses a longer one as
//! `CapacityExceeded`. The outcome form's width is summed from its members,
//! and `the_widest_cookie_fits_the_generated_field` holds the widest one under
//! that capacity — the number is measured there rather than written here,
//! because a number written here went stale the first time a member widened
//! (R2777).
//!
//! ## Where it is used (R2769, R2772, R2774)
//!
//! The acceptor mints this at InitAck, verifies and REBUILDS its negotiated
//! slots from it at OpenSyn, and in between returns those slots to its own
//! offer — so the negotiated half is carried rather than held. The session
//! object itself still lives across the handshake, as upstream's accept task
//! does; what upstream does not keep across that boundary is the negotiated
//! `State`, and that is the part this cookie now carries for wz too.

#[cfg(feature = "alloc")]
use alloc::vec::Vec;

#[cfg(feature = "alloc")]
use sce_forge_runtime::codec::VecSink;
use sce_forge_runtime::codec::{CodecError, SceCursor, SceSink, SliceSink};

use crate::accept_state::{AcceptState, NegotiatedExtensions};
use crate::session_zid::SessionZid;
use crate::signing_key::{cookie_payload_tag, cookie_payload_tag_verify, SigningKey};

/// Bytes of HMAC-SHA256 kept as the authentication tag.
///
/// Sixteen, matching `crate::signing_key::generate_cookie_hmac_sha256`'s
/// truncation rather than introducing a second width: the cookie's
/// anti-amplification job is unchanged and a reader comparing the two forms
/// should not have to ask why the tags differ.
pub const COOKIE_TAG_BYTES: usize = 16;

/// The widest zid the protocol admits (`InitBody`'s own 1..=16 bound).
const MAX_ZID_BYTES: usize = 16;

/// The fixed head: `nonce(8) ‖ whatami(1) ‖ sn_res(1) ‖ batch_size(2) ‖
/// zid_len(1)`. Everything after it is the zid, then the extension states.
const COOKIE_HEAD_BYTES: usize = 13;

/// The extension half's widest, taken from the group rather than written
/// down: the region name is written at its length, so a cookie's extension
/// half is at most this.
///
/// R2765 — a literal here would be a second copy of a fact the states already
/// own. R2774 moved the sum into the group itself, whose `WIDTH` adds its
/// members', so adding a member is one change in one place and the length
/// check cannot be left behind.
/// `crates/wz-session-core/src/accept_state.rs` @ `fn the_declared_width_is_what_each_state_writes`
/// holds each of those widths to what its `encode` actually appends.
const COOKIE_EXT_BYTES: usize = NegotiatedExtensions::WIDTH;

/// The bytes of a cookie beside its zid and its multilink member.
#[cfg(feature = "alloc")]
const COOKIE_FIXED_BYTES: usize = COOKIE_HEAD_BYTES + COOKIE_EXT_BYTES + COOKIE_TAG_BYTES;

/// The acceptor's InitSyn-derived state, as the cookie carries it.
///
/// Every field is something the acceptor learned from the peer's InitSyn and
/// would otherwise have to REMEMBER between InitAck and OpenSyn. There is
/// nothing here that wz does not already hold in a `SessionLinkActions` slot.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AcceptCookieState {
    /// The peer's claimed zid (`body.zid`). Feeds both
    /// `inbound_peer_zid` and `remote_peer_zid`, which take the same value.
    pub peer_zid: SessionZid,
    /// The peer's WhatAmI as the raw 2-bit wire form (`body.whatami()`).
    pub peer_whatami: u8,
    /// The peer's packed `sn_res` byte, as `PeerInitCaps` reads it.
    pub sn_res: u8,
    /// The peer's advertised batch size.
    pub batch_size: u16,
    /// The anti-amplification nonce this cookie is bound to — the same role it
    /// has in the tag-only form.
    pub nonce: u64,
    /// Every extension state, each its own type, as one group.
    ///
    /// R2765 replaced a private four-bit `flags` byte with per-extension
    /// states, because a bitset can hold an outcome bool and cannot hold
    /// `PatchAcceptState`'s `Option<u8>`. R2774 made them one group, so the
    /// session writes all of them from one value on the way back in.
    ///
    /// THE ORDER IS wz's OWN. The payload is private — an initiator receives
    /// opaque bytes and echoes them back — so nothing off this node parses it,
    /// and upstream is the oracle for WHICH state must survive, not for the
    /// sequence. Upstream's relative order is followed anyway, so that the
    /// insertion point for the state wz does not yet carry (multilink) is
    /// unambiguous rather than a choice made twice — R2779 put the auth
    /// challenges after shm, and R2780 the region name last, for exactly that
    /// reason.
    pub negotiated: NegotiatedExtensions,
    /// R2783 — the multilink accept state, AFTER the group rather than inside
    /// it at upstream's position (between qos and shm).
    ///
    /// The group is bounded by contract (`AcceptState::WIDTH`), which is
    /// what lets the no-alloc Inline profile bound the cookie, and this state
    /// cannot be: it holds the initiator's public key, whose encoding is
    /// variable. So it is the cookie's one self-delimiting member, and the
    /// order note above yields to that -- the order was wz's own to choose
    /// and was followed only while nothing forced it. One byte when
    /// multilink is off, which is the only arm a build without
    /// `transport-multilink` can mint, so an Inline acceptor's cookie grows by
    /// that one byte and no more.
    pub multilink: MultilinkAcceptState,
}

/// R2783 — the multilink accept state: the challenge the acceptor issued and
/// the initiator's ephemeral public key (its encoded ZPublicKey bytes), or
/// `None` when multilink is off for the handshake.
///
/// Upstream's `ext::multilink::StateAccept` is the same pair behind the same
/// `Option` --
/// `io/zenoh-transport/src/unicast/establishment/ext/multilink.rs` @ `pubkey: Option<(pubkey::StateAccept, ZPublicKey)>,`
/// -- and it keeps the key where the auth plane's pubkey state does not
/// because a multilink link is bound to its session by that key AFTER
/// OpenSyn.
///
/// Wire form: `0` alone for `None`; `1 ‖ challenge(8, LE) ‖ key_len(2, LE) ‖
/// key(key_len)` for `Some`.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct MultilinkAcceptState(pub Option<(u64, MultilinkKey)>);

/// The initiator's encoded public key, as the accept state holds it: a growable
/// `Vec` on the heap profile.
#[cfg(feature = "alloc")]
pub type MultilinkKey = Vec<u8>;

/// The initiator's encoded public key, as the accept state holds it: NOTHING, on a
/// build with no allocator.
///
/// Multilink needs `std` (the aggregation link set is a `std::sync::Mutex`), so a
/// build that links no allocator cannot offer it, and the one arm of the accept
/// state it can mint is `None`. The type says so: a `MultilinkAcceptState` whose
/// key is this has no `Some` to build, and a cookie that claims one is refused as
/// malformed rather than carried in a buffer it was never sized for.
#[cfg(not(feature = "alloc"))]
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MultilinkKey {}

#[cfg(not(feature = "alloc"))]
impl MultilinkKey {
    /// The key's bytes; unreachable, as no value of this type exists.
    pub fn as_slice(&self) -> &[u8] {
        match *self {}
    }
}

/// Write the multilink member into `w`: the one byte `0` for `None`, else `1 ‖
/// challenge(8, LE) ‖ key_len(2, LE) ‖ key`. `None` for a key too long to carry
/// its length in the two bytes the member gives it, or for a sink that refuses.
fn write_multilink<S: SceSink>(multilink: Option<(u64, &[u8])>, w: &mut S) -> Option<()> {
    match multilink {
        None => w.write_u8(0).ok()?,
        Some((challenge, key)) => {
            let len = u16::try_from(key.len()).ok()?;
            w.write_u8(1).ok()?;
            w.write_bytes(&challenge.to_le_bytes()).ok()?;
            w.write_bytes(&len.to_le_bytes()).ok()?;
            w.write_bytes(key).ok()?;
        }
    }
    Some(())
}

impl MultilinkAcceptState {
    /// Read the member from `tail`, which must be EXACTLY the member: it is
    /// the cookie's last one, so anything left over is a mint this reader
    /// disagrees with.
    fn decode(tail: &[u8]) -> Result<Self, CookieError> {
        match tail.split_first() {
            Some((0, [])) => Ok(Self(None)),
            Some((1, rest)) => {
                let (challenge, rest) = rest
                    .split_first_chunk::<8>()
                    .ok_or(CookieError::Malformed)?;
                let (len, key) = rest
                    .split_first_chunk::<2>()
                    .ok_or(CookieError::Malformed)?;
                let challenge = u64::from_le_bytes(*challenge);
                if key.len() != usize::from(u16::from_le_bytes(*len)) {
                    return Err(CookieError::Malformed);
                }
                #[cfg(feature = "alloc")]
                {
                    Ok(Self(Some((challenge, key.to_vec()))))
                }
                // A build with no allocator minted no key, so a cookie that
                // carries one was not minted by it.
                #[cfg(not(feature = "alloc"))]
                {
                    let _ = challenge;
                    Err(CookieError::Malformed)
                }
            }
            _ => Err(CookieError::Malformed),
        }
    }
}

/// Why a cookie did not decode.
///
/// ⚠ `Tampered` and `Malformed` are DISTINCT, and collapsing them would lose
/// the only thing a reader can act on: a bad tag is an attacker or a key
/// rotation, while a bad length is this code disagreeing with itself. The
/// tag is checked FIRST, so a malformed verdict is only ever reached for
/// bytes this key actually signed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CookieError {
    /// The tag did not verify against this key.
    Tampered,
    /// The tag verified and the payload still did not parse.
    Malformed,
}

/// Serialise the acceptor's state and authenticate it.
///
/// Layout: `nonce(8) ‖ whatami(1) ‖ sn_res(1) ‖ batch_size(2) ‖
/// zid_len(1) ‖ zid(zid_len) ‖ extensions(at most COOKIE_EXT_BYTES) ‖
/// multilink(1 or 11 + key_len) ‖ tag(16)`.
/// Little-endian throughout, matching every other wz wire integer.
///
/// The TAG COVERS THE WHOLE PAYLOAD, not just the zid as the tag-only form
/// did. That is the difference between a cookie a peer may echo and a cookie a
/// peer may REWRITE: every field here is state the acceptor will act on, so
/// each one has to be under the MAC or the peer chooses it.
///
/// Returns `None` when `peer_zid` is outside the protocol's 1..=16, because a
/// cookie for a zid the wire cannot carry is not a value this function should
/// invent.
///
/// The heap profile's form (it returns a `Vec`); [`encode_accept_cookie_into`] is the
/// same cookie written into an array the caller holds.
#[cfg(feature = "alloc")]
pub fn encode_accept_cookie(key: &SigningKey, state: &AcceptCookieState) -> Option<Vec<u8>> {
    let view = AcceptCookieView {
        peer_zid: state.peer_zid.as_slice(),
        peer_whatami: state.peer_whatami,
        sn_res: state.sn_res,
        batch_size: state.batch_size,
        nonce: state.nonce,
        negotiated: state.negotiated,
        multilink: state.multilink.0.as_ref().map(|(c, k)| (*c, k.as_slice())),
    };
    let mut out = Vec::with_capacity(COOKIE_FIXED_BYTES.saturating_add(view.peer_zid.len()));
    // `VecSink` grows, so a refused write cannot happen here; the payload writer
    // is the one the fixed-buffer mint runs, where it can.
    write_cookie_payload(&view, &mut VecSink::new(&mut out))?;
    let t = cookie_payload_tag(key, &out);
    out.extend_from_slice(&t);
    Some(out)
}

/// [`AcceptCookieState`] as a VIEW: the same members, with the two variable ones
/// (the peer's zid, the multilink key) borrowed from where the session holds
/// them instead of owned, so a cookie can be minted without the copy that
/// owning them takes.
///
/// What [`encode_accept_cookie_into`] writes, byte for byte what
/// `encode_accept_cookie` writes for the owned form of the same values (the
/// owned form builds one of these and runs the same writer).
#[derive(Debug, Clone, Copy)]
pub struct AcceptCookieView<'a> {
    /// The peer's claimed zid, 1..=16 bytes.
    pub peer_zid: &'a [u8],
    /// The peer's WhatAmI as the raw 2-bit wire form.
    pub peer_whatami: u8,
    /// The peer's packed `sn_res` byte.
    pub sn_res: u8,
    /// The peer's advertised batch size.
    pub batch_size: u16,
    /// The nonce this cookie is bound to.
    pub nonce: u64,
    /// Every extension state.
    pub negotiated: NegotiatedExtensions,
    /// The multilink member: the challenge issued and the initiator's key.
    pub multilink: Option<(u64, &'a [u8])>,
}

/// The widest cookie [`encode_accept_cookie_into`] can write without a multilink
/// member: head, a 16-byte zid, the extension states, the member's one byte and
/// the tag. It is the buffer a fixed-memory acceptor reserves for the mint, and
/// it is held under the generated `cookie` field's cap of 128 by
/// `the_widest_cookie_fits_the_generated_field`. A multilink key is variable and
/// has no place in a fixed buffer this wide: such a cookie is refused (`None`),
/// which the acceptor reads as "no cookie", the fail-closed answer.
pub const ACCEPT_COOKIE_MAX_BYTES: usize =
    COOKIE_HEAD_BYTES + MAX_ZID_BYTES + COOKIE_EXT_BYTES + 1 + COOKIE_TAG_BYTES;

/// The buffer a lend-only acceptor mints its cookie into: [`ACCEPT_COOKIE_MAX_BYTES`], and where the
/// build offers multilink, whose member carries the initiator's key, the build's cookie bound
/// (`session_init_params::COOKIE_MAX`), the most of a cookie a session of fixed storage keeps: a
/// longer cookie would be refused by such a peer, and by this acceptor at the echo where its own
/// storage is fixed, so it is refused at the mint (`None`) instead.
#[cfg(any(
    all(test, feature = "transport-multilink"),
    all(
        feature = "tx-lend-only",
        feature = "codec-init-body",
        feature = "session-unicast-accept"
    )
))]
pub(crate) const LENT_MINT_COOKIE_BYTES: usize = {
    #[cfg(feature = "transport-multilink")]
    let bound = crate::session_init_params::COOKIE_MAX;
    #[cfg(not(feature = "transport-multilink"))]
    let bound = ACCEPT_COOKIE_MAX_BYTES;
    if bound > ACCEPT_COOKIE_MAX_BYTES {
        bound
    } else {
        ACCEPT_COOKIE_MAX_BYTES
    }
};

/// The payload of the cookie, written to any sink: `None` when `peer_zid` is
/// outside the protocol's 1..=16, when a state refuses its own encoding, or when
/// the sink does.
fn write_cookie_payload<S: SceSink>(view: &AcceptCookieView<'_>, w: &mut S) -> Option<()>
where
    CodecError: From<S::Error>,
{
    let zid_len = view.peer_zid.len();
    if zid_len == 0 || zid_len > MAX_ZID_BYTES {
        return None;
    }
    w.write_bytes(&view.nonce.to_le_bytes()).ok()?;
    w.write_u8(view.peer_whatami).ok()?;
    w.write_u8(view.sn_res).ok()?;
    w.write_bytes(&view.batch_size.to_le_bytes()).ok()?;
    w.write_u8(zid_len as u8).ok()?;
    w.write_bytes(view.peer_zid).ok()?;
    view.negotiated.encode(w).ok()?;
    write_multilink(view.multilink, w)
}

/// `encode_accept_cookie` into a buffer the caller owns: the cookie is
/// written to the front of `out` and the written prefix is returned, so a
/// fixed-memory acceptor mints one into a stack array and allocates nothing.
///
/// `None` when `encode_accept_cookie` would answer `None`, and when the
/// cookie does not fit `out`. Nothing of a refused cookie is meaningful in
/// `out`.
pub fn encode_accept_cookie_into<'o>(
    key: &SigningKey,
    view: &AcceptCookieView<'_>,
    out: &'o mut [u8],
) -> Option<&'o [u8]> {
    let mut sink = SliceSink::new(&mut *out);
    write_cookie_payload(view, &mut sink)?;
    let n = sink.position();
    let end = n.checked_add(COOKIE_TAG_BYTES)?;
    let t = cookie_payload_tag(key, out.get(..n)?);
    out.get_mut(n..end)?.copy_from_slice(&t);
    out.get(..end)
}

/// Verify and parse a cookie this node minted.
///
/// ⚠ THE TAG IS CHECKED BEFORE ANY FIELD IS READ, and `verify_slice` is the
/// `hmac` crate's constant-time comparison rather than `==`. Parsing first
/// would let a peer steer this code with bytes it never signed, and a
/// short-circuiting compare would leak the tag a byte at a time to anyone
/// willing to retry.
pub fn decode_accept_cookie(
    key: &SigningKey,
    bytes: &[u8],
) -> Result<AcceptCookieState, CookieError> {
    let Some((payload, got)) = bytes.split_last_chunk::<COOKIE_TAG_BYTES>() else {
        return Err(CookieError::Tampered);
    };
    // Constant-time, and the key stays inside `signing_key`: see
    // `cookie_payload_tag_verify` for why this is an operation rather than an
    // accessor.
    if !cookie_payload_tag_verify(key, payload, got.as_slice()) {
        return Err(CookieError::Tampered);
    }

    // Past this line the bytes are ours, so a failure is THIS code's
    // disagreement with itself rather than an attacker's.
    // The head, `COOKIE_HEAD_BYTES` of it, read a field at a time.
    let (nonce, rest) = payload
        .split_first_chunk::<8>()
        .ok_or(CookieError::Malformed)?;
    let (&[peer_whatami, sn_res], rest) = rest
        .split_first_chunk::<2>()
        .ok_or(CookieError::Malformed)?;
    let (batch_size, rest) = rest
        .split_first_chunk::<2>()
        .ok_or(CookieError::Malformed)?;
    let (&zid_len, rest) = rest.split_first().ok_or(CookieError::Malformed)?;
    let nonce = u64::from_le_bytes(*nonce);
    let batch_size = u16::from_le_bytes(*batch_size);
    let zid_len = usize::from(zid_len);
    if zid_len == 0 || zid_len > MAX_ZID_BYTES {
        return Err(CookieError::Malformed);
    }
    let (Some(zid), Some(rest)) = (rest.get(..zid_len), rest.get(zid_len..)) else {
        return Err(CookieError::Malformed);
    };
    // R2783 — the multilink member makes the tail variable: the extension
    // states delimit themselves, the region name by its length, and the
    // member's own decode holds the rest to exactly what it wrote (an empty
    // tail is refused there).
    let mut cursor = SceCursor::new(rest);
    let negotiated =
        NegotiatedExtensions::decode(&mut cursor).map_err(|_| CookieError::Malformed)?;
    let read = rest
        .len()
        .checked_sub(cursor.remaining())
        .ok_or(CookieError::Malformed)?;
    let tail = rest.get(read..).ok_or(CookieError::Malformed)?;
    let multilink = MultilinkAcceptState::decode(tail)?;
    Ok(AcceptCookieState {
        // The tag verified, so these are bytes this node wrote from a zid; a
        // payload that names none is still refused rather than trusted.
        peer_zid: SessionZid::new(zid).map_err(|_| CookieError::Malformed)?,
        peer_whatami,
        sn_res,
        batch_size,
        nonce,
        negotiated,
        multilink,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::accept_state::{
        AuthAcceptState, CompressionAcceptState, LowlatencyAcceptState, PatchAcceptState,
        QosAcceptState, RegionAcceptState, ShmAcceptState,
    };
    use crate::extregion::RegionName;
    use crate::qos::Priority;
    use crate::reliability::Reliability;
    use alloc::vec;
    use alloc::vec::Vec;

    fn key() -> SigningKey {
        SigningKey::from_slice(&[7u8; 32]).expect("32 bytes is the RFC §5.M minimum")
    }

    /// The cookie for `s`, minted by the view form every profile has into a
    /// buffer wide enough for a multilink key. On the heap profile the owned
    /// form must mint the same bytes.
    fn mint(k: &SigningKey, s: &AcceptCookieState) -> Option<Vec<u8>> {
        let view = AcceptCookieView {
            peer_zid: s.peer_zid.as_slice(),
            peer_whatami: s.peer_whatami,
            sn_res: s.sn_res,
            batch_size: s.batch_size,
            nonce: s.nonce,
            negotiated: s.negotiated,
            multilink: s.multilink.0.as_ref().map(|(c, ml)| (*c, ml.as_slice())),
        };
        let mut out = [0u8; 256];
        let minted = encode_accept_cookie_into(k, &view, &mut out).map(<[u8]>::to_vec);
        #[cfg(feature = "alloc")]
        assert_eq!(minted, encode_accept_cookie(k, s), "the two forms differ");
        minted
    }

    fn state() -> AcceptCookieState {
        // A challenge and a key the length of an encoded RSA-512 public key, the
        // size wz's multilink identity uses, so the variable member is exercised
        // at the width it really has.
        #[cfg(feature = "alloc")]
        let multilink = MultilinkAcceptState(Some((0x9999_AAAA_BBBB_CCCC, vec![0x5A; 69])));
        // A build with no allocator holds no multilink key, so `None` is the one
        // member it can carry.
        #[cfg(not(feature = "alloc"))]
        let multilink = MultilinkAcceptState(None);
        AcceptCookieState {
            peer_zid: SessionZid::from([0xAB; 4]),
            peer_whatami: 1,
            sn_res: 2,
            batch_size: 65_535,
            nonce: 0x0123_4567_89AB_CDEF,
            negotiated: NegotiatedExtensions {
                // ALTERNATING on purpose. Every adjacent pair differs, so a
                // codec that transposed two NEIGHBOURING members shows up; the
                // first fixture had the four as false, false, true, true,
                // where both adjacent swaps were invisible. (A symmetric
                // transposition — both sides swapped — is a pure relabelling
                // of a payload nothing off this node parses, and is correctly
                // unobservable.)
                // QoS carries a band AND a class here, so the widest QoS
                // state is the one the round trip and the size check see.
                qos: QosAcceptState::Qos {
                    priorities: Some((Priority::RealTime, Priority::Data)),
                    reliability: Some(Reliability::BestEffort),
                },
                shm: ShmAcceptState(false),
                // Both methods issued a challenge, so the auth state is at its
                // widest, and the two values differ, so a codec that swapped
                // the slots would not round-trip.
                auth: AuthAcceptState {
                    pubkey: Some(0x1111_2222_3333_4444),
                    usrpwd: Some(0x5555_6666_7777_8888),
                },
                lowlatency: LowlatencyAcceptState(true),
                compression: CompressionAcceptState(false),
                // A level the bitset could not have carried, and NOT zero:
                // `Some(0)` and `None` are the pair the patch state exists to
                // keep apart, so the fixture uses a third value and
                // `the_patch_level_is_not_a_flag` drives that pair directly.
                patch: PatchAcceptState(Some(3)),
                region: RegionAcceptState::new(Some(
                    &RegionName::new("eu-west").expect("a valid region name"),
                )),
                // After a region that is present, so an adjacent swap shows.
                #[cfg(feature = "static-key-ids")]
                key_table: crate::accept_state::KeyTableAcceptState(false),
            },
            multilink,
        }
    }

    /// EVERY field survives the round trip, which is the whole claim: a cookie
    /// that carried only some of them would let the acceptor rebuild a state
    /// that is not the one it had.
    ///
    /// Asserted as ONE `assert_eq!` on the struct rather than field by field,
    /// so a field ADDED to `AcceptCookieState` and forgotten in the codec
    /// fails here instead of being silently unchecked.
    #[test]
    fn every_field_survives_the_round_trip() {
        let k = key();
        let wire = mint(&k, &state()).expect("a 4-byte zid encodes");
        let back = decode_accept_cookie(&k, &wire).expect("our own cookie verifies");
        assert_eq!(back, state());
    }

    /// The cookie fits what a wz node stores of the field that has to carry it.
    ///
    /// `InitBody`'s `cookie` is bounded by upstream's u16 length, and a wz node
    /// with no allocator stores 128 bytes of it (the `Node` deployment's
    /// capacity, `deploy/codec_node.yaml`) — so a cookie that fit only on AP
    /// would strand such a peer. The widest zid the protocol admits is the
    /// worst case and is what this measures.
    ///
    /// R2783 — with the multilink member OFF, and that is not a convenience.
    /// Only a peer that offers multilink can be handed a cookie carrying it,
    /// and offering it takes `transport-multilink`, which implies
    /// `session-extauth`, which implies `alloc` (wz-session-core's own
    /// Cargo.toml) -- the profile on which the carrier grows. So every cookie a
    /// peer with no allocator can receive has the one-byte `None`, and that is
    /// the cookie this bounds. The `Some` arm's size is the round trip's to
    /// check, and it is.
    #[test]
    fn the_widest_cookie_fits_the_generated_field() {
        let k = key();
        let mut s = state();
        s.peer_zid = SessionZid::from([0xFF; MAX_ZID_BYTES]);
        s.multilink = MultilinkAcceptState(None);
        let longest = "z".repeat(crate::extregion::MAX_REGION_NAME_LEN);
        s.negotiated.region =
            RegionAcceptState::new(Some(&RegionName::new(&longest).expect("a region name")));
        let wire = mint(&k, &s).expect("a 16-byte zid encodes");
        assert_eq!(
            wire.len(),
            COOKIE_HEAD_BYTES + MAX_ZID_BYTES + COOKIE_EXT_BYTES + 1 + COOKIE_TAG_BYTES
        );
        assert!(
            wire.len() <= 128,
            "the widest cookie is {} bytes and a node stores 128 of the field",
            wire.len()
        );
    }

    /// A FLIPPED PAYLOAD BYTE IS REFUSED, and this is the arm the tag exists
    /// for: every field is state the acceptor acts on, so a peer that could
    /// rewrite one would be choosing it.
    ///
    /// The loop covers EVERY payload byte rather than one: a MAC that covered
    /// only the zid — which is what the tag-only form did — would pass a test
    /// that flipped the zid alone.
    ///
    /// CONTROL, run both ways because the first attempt was not a control at
    /// all. Narrowing the tag to the zid on the SIGNING side alone reds
    /// `every_field_survives_the_round_trip` instead of this test — an
    /// encode/decode asymmetry, not the property under test. Narrowing BOTH
    /// sides keeps the round trip green and reds this test at
    /// "payload byte 0 was not under the MAC", byte 0 being the nonce. That
    /// is the claim: the tag covers the whole payload, and the tag-only form
    /// covered the zid.
    #[test]
    fn a_flipped_byte_anywhere_in_the_payload_is_refused() {
        let k = key();
        let wire = mint(&k, &state()).expect("encodes");
        let payload_len = wire.len() - COOKIE_TAG_BYTES;
        for i in 0..payload_len {
            let mut bad = wire.clone();
            bad[i] ^= 0x01;
            assert_eq!(
                decode_accept_cookie(&k, &bad),
                Err(CookieError::Tampered),
                "payload byte {i} was not under the MAC"
            );
        }
    }

    /// A cookie minted under one key does not verify under another.
    #[test]
    fn another_key_does_not_verify() {
        let wire = mint(&key(), &state()).expect("encodes");
        let other = SigningKey::from_slice(&[9u8; 32]).expect("32 bytes");
        assert_eq!(
            decode_accept_cookie(&other, &wire),
            Err(CookieError::Tampered)
        );
    }

    /// A zid the wire cannot carry is refused at encode rather than minted. The owned state
    /// holds a `SessionZid` and cannot name one; the view borrows bytes, and refuses them.
    #[test]
    fn a_zid_outside_the_protocol_bound_does_not_encode() {
        let k = key();
        let s = state();
        let mut out = [0u8; ACCEPT_COOKIE_MAX_BYTES + 1];
        for zid in [&[][..], &[0x11; MAX_ZID_BYTES + 1][..]] {
            let view = AcceptCookieView {
                peer_zid: zid,
                peer_whatami: s.peer_whatami,
                sn_res: s.sn_res,
                batch_size: s.batch_size,
                nonce: s.nonce,
                negotiated: s.negotiated,
                multilink: None,
            };
            assert!(encode_accept_cookie_into(&k, &view, &mut out).is_none());
        }
    }

    /// The cookie of an initiator of the widest zid that offers a multilink key of upstream's width
    /// and announced no region fits the buffer a lend-only acceptor mints into, no more than a
    /// session of fixed storage keeps of a cookie, and reads back whole; the cookie with the longest
    /// region name is minted there exactly when it fits. Turned red by a region name padded to its
    /// longest, which takes every such cookie past that bound, and by a buffer of the cookie
    /// without its member (`ACCEPT_COOKIE_MAX_BYTES`), which refuses every multilink cookie.
    #[cfg(feature = "transport-multilink")]
    #[test]
    fn a_multilink_cookie_fits_the_buffer_a_lend_only_acceptor_mints_into() {
        fn into_lent_buffer(k: &SigningKey, s: &AcceptCookieState) -> Option<Vec<u8>> {
            let mut out = [0u8; LENT_MINT_COOKIE_BYTES];
            let view = AcceptCookieView {
                peer_zid: s.peer_zid.as_slice(),
                peer_whatami: s.peer_whatami,
                sn_res: s.sn_res,
                batch_size: s.batch_size,
                nonce: s.nonce,
                negotiated: s.negotiated,
                multilink: s.multilink.0.as_ref().map(|(c, ml)| (*c, ml.as_slice())),
            };
            encode_accept_cookie_into(k, &view, &mut out).map(<[u8]>::to_vec)
        }
        let k = key();
        let mut s = state();
        s.peer_zid = SessionZid::from([0xFF; MAX_ZID_BYTES]);
        s.negotiated.region = RegionAcceptState::new(None);
        let wire = into_lent_buffer(&k, &s).expect("the widest zid, the key and no region fit");
        assert!(
            wire.len() <= crate::session_init_params::COOKIE_MAX,
            "a cookie of {} bytes, past what a session of fixed storage keeps",
            wire.len()
        );
        assert_eq!(decode_accept_cookie(&k, &wire), Ok(s.clone()));
        let longest = "z".repeat(crate::extregion::MAX_REGION_NAME_LEN);
        s.negotiated.region =
            RegionAcceptState::new(Some(&RegionName::new(&longest).expect("a region name")));
        let whole = mint(&k, &s).expect("the widest cookie fits the test's buffer");
        assert_eq!(
            into_lent_buffer(&k, &s).is_some(),
            whole.len() <= LENT_MINT_COOKIE_BYTES
        );
    }

    /// A payload whose zid bytes are all zero is refused at decode, as a zid
    /// no node has, even under a valid tag.
    #[test]
    fn a_cookie_naming_a_zero_zid_is_malformed() {
        let k = key();
        let s = state();
        let view = AcceptCookieView {
            peer_zid: &[0, 0, 0, 0],
            peer_whatami: s.peer_whatami,
            sn_res: s.sn_res,
            batch_size: s.batch_size,
            nonce: s.nonce,
            negotiated: s.negotiated,
            multilink: None,
        };
        let mut out = [0u8; ACCEPT_COOKIE_MAX_BYTES];
        let wire = encode_accept_cookie_into(&k, &view, &mut out).expect("the view writes");
        assert_eq!(decode_accept_cookie(&k, wire), Err(CookieError::Malformed));
    }

    /// THE CLAIM THIS ROUND EXISTS FOR: the cookie carries a state a BIT
    /// cannot hold.
    ///
    /// `None` and `Some(0)` are the pair
    /// `crates/wz-session-core/src/session_actions.rs` @ `pub fn patch_was_negotiated`
    /// separates, and any encoding with one bit per extension makes them the
    /// same cookie. Driving both through the whole carrier is what says the
    /// delegation reached this member rather than a flag standing in for it.
    #[test]
    fn the_patch_level_is_not_a_flag() {
        let k = key();
        let mut absent = state();
        absent.negotiated.patch = PatchAcceptState(None);
        let mut zero = state();
        zero.negotiated.patch = PatchAcceptState(Some(0));

        let wire_absent = mint(&k, &absent).expect("encodes");
        let wire_zero = mint(&k, &zero).expect("encodes");
        assert_ne!(
            wire_absent, wire_zero,
            "an absent patch level and a negotiated level 0 must not mint the \
             same cookie -- a rebuilt acceptor would answer \
             patch_was_negotiated() wrongly"
        );

        assert_eq!(
            decode_accept_cookie(&k, &wire_absent)
                .expect("verifies")
                .negotiated
                .patch,
            PatchAcceptState(None)
        );
        assert_eq!(
            decode_accept_cookie(&k, &wire_zero)
                .expect("verifies")
                .negotiated
                .patch,
            PatchAcceptState(Some(0))
        );
    }

    /// EVERY extension is carried INDEPENDENTLY, which a shared bitset with a
    /// wrong shift would not be.
    ///
    /// Flipping one member at a time and requiring only that member to change
    /// is the anti-vacuity arm for `every_field_survives_the_round_trip`: a
    /// codec that wrote the same state five times would pass the round trip
    /// and fail here.
    #[test]
    fn each_extension_moves_on_its_own() {
        let k = key();
        let base = state();
        let mut seen = Vec::new();
        let flips = [
            AcceptCookieState {
                negotiated: NegotiatedExtensions {
                    // The fixture negotiates QoS with a band, so the flip is
                    // to no QoS at all.
                    qos: QosAcceptState::NoQos,
                    ..base.negotiated
                },
                ..state()
            },
            AcceptCookieState {
                negotiated: NegotiatedExtensions {
                    shm: ShmAcceptState(!base.negotiated.shm.0),
                    ..base.negotiated
                },
                ..state()
            },
            AcceptCookieState {
                negotiated: NegotiatedExtensions {
                    auth: AuthAcceptState {
                        usrpwd: None,
                        ..base.negotiated.auth
                    },
                    ..base.negotiated
                },
                ..state()
            },
            AcceptCookieState {
                negotiated: NegotiatedExtensions {
                    lowlatency: LowlatencyAcceptState(!base.negotiated.lowlatency.0),
                    ..base.negotiated
                },
                ..state()
            },
            AcceptCookieState {
                negotiated: NegotiatedExtensions {
                    compression: CompressionAcceptState(!base.negotiated.compression.0),
                    ..base.negotiated
                },
                ..state()
            },
            AcceptCookieState {
                negotiated: NegotiatedExtensions {
                    patch: PatchAcceptState(None),
                    ..base.negotiated
                },
                ..state()
            },
            AcceptCookieState {
                negotiated: NegotiatedExtensions {
                    region: RegionAcceptState::default(),
                    ..base.negotiated
                },
                ..state()
            },
            #[cfg(feature = "static-key-ids")]
            AcceptCookieState {
                negotiated: NegotiatedExtensions {
                    key_table: crate::accept_state::KeyTableAcceptState(
                        !base.negotiated.key_table.0,
                    ),
                    ..base.negotiated
                },
                ..state()
            },
        ];
        #[cfg(feature = "alloc")]
        let multilink_flips = [
            AcceptCookieState {
                multilink: MultilinkAcceptState(None),
                ..state()
            },
            AcceptCookieState {
                multilink: MultilinkAcceptState(Some((0x9999_AAAA_BBBB_CCCC, vec![0xA5; 69]))),
                ..state()
            },
        ];
        // A build with no allocator has one multilink member, `None`, which the
        // base already holds, so there is no other to flip it to.
        #[cfg(not(feature = "alloc"))]
        let multilink_flips: [AcceptCookieState; 0] = [];
        for flipped in flips.into_iter().chain(multilink_flips) {
            let wire = mint(&k, &flipped).expect("encodes");
            let back = decode_accept_cookie(&k, &wire).expect("verifies");
            assert_eq!(back, flipped, "the flipped member did not survive");
            assert_ne!(back, base, "flipping a member changed nothing");
            assert!(
                !seen.contains(&wire),
                "two different states minted the same cookie"
            );
            seen.push(wire);
        }
    }

    /// A cookie with the right tag and the wrong LENGTH is `Malformed`, not
    /// `Tampered`.
    ///
    /// The distinction is the one `CookieError`'s own note keeps: a bad tag is
    /// an attacker, a bad length is this code disagreeing with itself. The
    /// bytes here are re-signed so the tag verifies and only the length is
    /// wrong, which is the only way to reach that arm.
    #[test]
    fn a_correctly_signed_cookie_of_the_wrong_length_is_malformed() {
        let k = key();
        let wire = mint(&k, &state()).expect("encodes");
        let payload = &wire[..wire.len() - COOKIE_TAG_BYTES];
        for len in [payload.len() - 1, payload.len() + 1] {
            let mut short = payload.to_vec();
            short.resize(len, 0);
            let t = cookie_payload_tag(&k, &short);
            short.extend_from_slice(&t);
            assert_eq!(
                decode_accept_cookie(&k, &short),
                Err(CookieError::Malformed),
                "a {len}-byte payload under a valid tag must be Malformed"
            );
        }
    }

    /// R2783 — the multilink member's reader refuses every tail it did not
    /// write, each under a VALID tag so only the member's own decode can say
    /// no: an unknown presence byte, a `Some` cut short of its length field,
    /// and a key length that disagrees with the bytes after it. And the
    /// CONTROL: the two tails it did write read back.
    #[test]
    fn the_multilink_member_refuses_a_tail_it_did_not_write() {
        let k = key();
        let mut none = state();
        none.multilink = MultilinkAcceptState(None);
        let wire = mint(&k, &none).expect("encodes");
        let head = &wire[..wire.len() - COOKIE_TAG_BYTES - 1];
        let signed = |tail: &[u8]| {
            let mut p = head.to_vec();
            p.extend_from_slice(tail);
            let t = cookie_payload_tag(&k, &p);
            p.extend_from_slice(&t);
            p
        };
        let mut long_key = vec![1u8];
        long_key.extend_from_slice(&7u64.to_le_bytes());
        long_key.extend_from_slice(&3u16.to_le_bytes());
        long_key.extend_from_slice(&[9, 9, 9, 9]);
        for (name, tail) in [
            ("an unknown presence byte", vec![2u8]),
            ("a Some with no length field", vec![1u8, 0, 0, 0]),
            ("a key longer than its length", long_key),
        ] {
            assert_eq!(
                decode_accept_cookie(&k, &signed(&tail)),
                Err(CookieError::Malformed),
                "{name} must be Malformed"
            );
        }
        assert_eq!(
            decode_accept_cookie(&k, &signed(&[0])).map(|s| s.multilink),
            Ok(MultilinkAcceptState(None))
        );
        let mut some = vec![1u8];
        some.extend_from_slice(&7u64.to_le_bytes());
        some.extend_from_slice(&2u16.to_le_bytes());
        some.extend_from_slice(&[4, 5]);
        #[cfg(feature = "alloc")]
        assert_eq!(
            decode_accept_cookie(&k, &signed(&some)).map(|s| s.multilink),
            Ok(MultilinkAcceptState(Some((7, vec![4, 5]))))
        );
        // A build with no allocator mints no key, so a key in a cookie it reads
        // is not one it wrote.
        #[cfg(not(feature = "alloc"))]
        assert_eq!(
            decode_accept_cookie(&k, &signed(&some)).map(|s| s.multilink),
            Err(CookieError::Malformed)
        );
    }
}
