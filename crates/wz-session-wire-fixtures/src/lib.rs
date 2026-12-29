// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

#![no_std]

//! Synthetic zenoh session handshake wire bytes — the single SSOT for the
//! hand-crafted frames the session-FSM drive tests and the MCU acceptor e2e
//! route through the production `parse_inbound` / FSM decoders.
//!
//! These are the "independent oracle": the bytes are hand-rolled here per
//! the zenoh-pico transport layout, deliberately NOT produced by the wz
//! encoder, so a drive test that feeds them through the production DECODER
//! is checking the decoder against an independent source. The byte layouts
//! are themselves verified byte-identical against zenoh-pico by the
//! `wz-integration-tests` `layer3_*` codec tests; this crate is the one
//! place they live.
//!
//! Hosting them once (rather than the pre-Stage-5 copy in each of the three
//! `wz-runtime-tokio` session-FSM test files + a fourth in
//! `wz-mcu-session-acceptor`) keeps the wire format a single editable point:
//! a spec change touches one definition, not four drifting ones.

#[cfg(test)]
use wz_test_panics as _;

// The `Vec`-returning forms are behind `alloc` (on by default); the forms of
// `fixed` write into a buffer the caller's stack holds and need no allocator, which
// is what an image on the fixed-memory profile drives its reactive peer with
// (fixed-memory step S9c).
#[cfg(feature = "alloc")]
extern crate alloc;

#[cfg(feature = "alloc")]
use alloc::vec;
#[cfg(feature = "alloc")]
use alloc::vec::Vec;

pub mod fixed;
#[cfg(feature = "alloc")]
pub mod opening;

// ── Transport-header constants (zenoh-pico transport.h; mirror the private
//    `wz_session_core` / session_glue `wire_const`). Public so a test that
//    hand-builds a one-off variant (a different zid, a forged cookie) reuses
//    the same MID/flag vocabulary instead of redeclaring it.

/// `_Z_MID_T_INIT`.
pub const T_MID_INIT: u8 = 0x01;
/// `_Z_MID_T_OPEN`.
pub const T_MID_OPEN: u8 = 0x02;
/// `_Z_MID_T_KEEP_ALIVE`.
pub const T_MID_KEEP_ALIVE: u8 = 0x04;
/// `_Z_MID_T_FRAME`.
pub const T_MID_FRAME: u8 = 0x05;
/// `_Z_MID_T_FRAGMENT` (transport.h §5.M).
pub const T_MID_FRAGMENT: u8 = 0x06;
/// `_Z_FLAG_T_FRAGMENT_R` — reliable fragment channel (1<<5).
pub const FLAG_T_FRAGMENT_R: u8 = 0x20;
/// `_Z_FLAG_T_FRAGMENT_M` — more-fragments-follow bit (1<<6).
pub const FLAG_T_FRAGMENT_M: u8 = 0x40;
/// `_Z_FLAG_T_INIT_S` — InitSyn present / sizing fields follow.
pub const FLAG_T_INIT_S: u8 = 0x40;
/// `_Z_FLAG_T_INIT_A` — InitAck (the `A` discriminator on the INIT MID).
pub const FLAG_T_INIT_A: u8 = 0x20;
/// `_Z_FLAG_T_FRAME_R` — reliable Frame.
pub const FLAG_T_FRAME_R: u8 = 0x20;

/// The protocol version every crafted Init announces: zenoh's own
/// (`commons/zenoh-protocol/src/lib.rs` @ `pub const VERSION: u8 = 0x09;`;
/// zenoh-pico's `Z_PROTO_VERSION`). A passive reader refuses an Init of any
/// other version, so a fixture announcing another one is not zenoh wire and
/// cannot stand in front of that reader.
pub const PROTOCOL_VERSION: u8 = 0x09;

/// The Initiator zid the crafted `InitSyn` advertises (cbyte high nibble = 3
/// => 4-byte zid). The Accepting side binds its minted cookie to these bytes
/// (R86), so a test computing the expected cookie passes THIS to the HMAC.
pub const FIXTURE_PEER_ZID: [u8; 4] = [0xB0, 0xB1, 0xB2, 0xB3];

/// The responder zid the crafted `InitAck` carries (distinct from
/// [`FIXTURE_PEER_ZID`] so an Initiator-side test can tell the two apart).
pub const FIXTURE_LISTENER_ZID: [u8; 4] = [0xA0, 0xA1, 0xA2, 0xA3];

/// The batch size a crafted Init states where its caller names none: the most the field holds, so it
/// bounds nothing. A smaller one is no neutral value, and 0 is a peer that takes no batch at all,
/// which a session refuses.
pub const FIXTURE_BATCH_SIZE: u16 = u16::MAX;

/// Minimal `InitSyn` (parent flag `FLAG_T_INIT_S`, no `_A` so no cookie):
/// version, cbyte (whatami=Peer wire 0x01 | (zid_len-1)<<4), 4-byte
/// [`FIXTURE_PEER_ZID`], sn_res, batch_size LE u16.
#[cfg(feature = "alloc")]
pub fn craft_initsyn_wire() -> Vec<u8> {
    let mut wire = vec![
        FLAG_T_INIT_S | T_MID_INIT,
        PROTOCOL_VERSION,
        0x31, // cbyte: whatami=Peer wire(0x01), zid_len=4 (high nibble = 3)
    ];
    wire.extend_from_slice(&FIXTURE_PEER_ZID);
    wire.push(0x00); // sn_res (seq=0, req=0)
    wire.extend_from_slice(&FIXTURE_BATCH_SIZE.to_le_bytes());
    wire
}

/// `InitAck` (parent flags `FLAG_T_INIT_S | FLAG_T_INIT_A`) carrying
/// [`FIXTURE_LISTENER_ZID`] and a single-byte-VLE-length `cookie`. Cookie
/// fields are gated by `FLAG_T_INIT_A` per zenoh-pico transport.h §5.M.
#[cfg(feature = "alloc")]
pub fn craft_initack_wire(cookie: &[u8]) -> Vec<u8> {
    assert!(
        cookie.len() < 0x80,
        "fixture: single-byte VLE cookie_len only"
    );
    let mut wire = vec![
        FLAG_T_INIT_S | FLAG_T_INIT_A | T_MID_INIT,
        PROTOCOL_VERSION,
        0x31, // cbyte: whatami=Peer, zid_len=4
    ];
    wire.extend_from_slice(&FIXTURE_LISTENER_ZID);
    wire.push(0x00); // sn_res
    wire.extend_from_slice(&FIXTURE_BATCH_SIZE.to_le_bytes());
    wire.push(cookie.len() as u8); // VLE cookie_len (< 0x80 single byte)
    wire.extend_from_slice(cookie);
    wire
}

/// R311kc — [`craft_initack_wire`] with an explicit sizing advertisement:
/// the packed `sn_res` byte (`(seq & 0x03) | ((req & 0x03) << 2)`) and the
/// LE `batch_size` are caller-supplied so the InitAck params-validation
/// tests can craft an acceptor that ENLARGES a parameter beyond the
/// initiator's InitSyn (the pico
/// `_Z_ERR_TRANSPORT_OPEN_SN_RESOLUTION` rejection condition,
/// unicast/transport.c:123-140). `craft_initack_wire` keeps the smallest
/// resolutions and [`FIXTURE_BATCH_SIZE`], which the conforming-handshake
/// tests rely on.
#[cfg(feature = "alloc")]
pub fn craft_initack_wire_with_caps(cookie: &[u8], sn_res_byte: u8, batch_size: u16) -> Vec<u8> {
    assert!(
        cookie.len() < 0x80,
        "fixture: single-byte VLE cookie_len only"
    );
    let mut wire = vec![
        FLAG_T_INIT_S | FLAG_T_INIT_A | T_MID_INIT,
        PROTOCOL_VERSION,
        0x31, // cbyte: whatami=Peer, zid_len=4
    ];
    wire.extend_from_slice(&FIXTURE_LISTENER_ZID);
    wire.push(sn_res_byte);
    wire.extend_from_slice(&batch_size.to_le_bytes());
    wire.push(cookie.len() as u8); // VLE cookie_len (< 0x80 single byte)
    wire.extend_from_slice(cookie);
    wire
}

/// `_Z_FLAG_T_Z` — the transport header's chain-continuation bit: an ext
/// chain follows the message body.
pub const FLAG_T_Z: u8 = 0x80;

/// `_Z_MSG_EXT_ID_INIT_PATCH | _Z_MSG_EXT_ENC_ZINT` — the `0x7` protocol
/// patch extension's header byte in the establishment ext space, with the
/// mandatory bit CLEAR and the chain-continuation bit CLEAR (a lone,
/// final entry). Both references spell it this way: zenoh
/// `init::ext::Patch = zextz64!(0x7, false)`
/// (`commons/zenoh-protocol/src/transport/init.rs:174`), zenoh-pico
/// `_Z_MSG_EXT_ID_INIT_PATCH (0x07 | _Z_MSG_EXT_ENC_ZINT)`
/// (`include/zenoh-pico/protocol/ext.h:48`).
pub const EXT_HDR_INIT_PATCH_ZINT: u8 = 0x27;

/// R311y817 — the `0x7` PATCH ext as a lone terminal chain entry: header
/// byte then the level as a single-byte VLE. Appended to an Init whose
/// parent header carries [`FLAG_T_Z`].
#[cfg(feature = "alloc")]
fn patch_ext_chain(level: u8) -> [u8; 2] {
    assert!(level < 0x80, "fixture: single-byte VLE patch level only");
    [EXT_HDR_INIT_PATCH_ZINT, level]
}

/// R2539 — `init::ext::RegionName = zextzbuf!(0x8, false)` as a header
/// byte: id `0x8`, ZBUF encoding (`0x40`), M clear.
///
/// Read at the pin from `commons/zenoh-protocol/src/transport/init.rs`
/// @ `pub type RegionName = zextzbuf!(0x8, false)`. zenoh-pico has no
/// region identity at all, so there is no second spelling to reconcile.
pub const EXT_HDR_INIT_REGION_ZBUF: u8 = 0x48;

/// R2539 — the `0x8` REGION-NAME ext as a lone terminal chain entry:
/// header byte, single-byte VLE length, then the RAW bytes.
///
/// Takes bytes rather than `&str` deliberately: the value a peer puts on
/// the wire is not required to be valid UTF-8, and refusing that is one of
/// the three arms upstream's `ext_to_name` has. A fixture that could only
/// express valid names could not present the input that fails.
#[cfg(feature = "alloc")]
fn region_ext_chain(value: &[u8]) -> Vec<u8> {
    assert!(value.len() < 0x80, "fixture: single-byte VLE length only");
    let mut out = Vec::with_capacity(2 + value.len());
    out.push(EXT_HDR_INIT_REGION_ZBUF);
    out.push(value.len() as u8);
    out.extend_from_slice(value);
    out
}

/// R2539 — [`craft_initsyn_wire`] carrying a `0x8` REGION-NAME extension
/// whose ZBuf body is `value`, verbatim.
///
/// Caps are those [`craft_initsyn_wire`] states, which is what makes a
/// rejection this fixture produces DISCRIMINATING: it cannot be the
/// size-parameter rule firing, because none of the three sizes moved.
#[cfg(feature = "alloc")]
pub fn craft_initsyn_wire_with_region(value: &[u8]) -> Vec<u8> {
    let mut wire = vec![
        FLAG_T_Z | FLAG_T_INIT_S | T_MID_INIT,
        PROTOCOL_VERSION,
        0x31, // cbyte: whatami=Peer wire(0x01), zid_len=4 (high nibble = 3)
    ];
    wire.extend_from_slice(&FIXTURE_PEER_ZID);
    wire.push(0x00); // sn_res (seq=0, req=0)
    wire.extend_from_slice(&FIXTURE_BATCH_SIZE.to_le_bytes());
    wire.extend_from_slice(&region_ext_chain(value));
    wire
}

/// R311y817 — [`craft_initack_wire`] carrying a `0x7` PATCH extension at
/// `patch_level`, so an initiator-side test can present the acceptor
/// announcement both references REFUSE when it exceeds the InitSyn's
/// (zenoh `PatchFsm::recv_init_ack`'s `bail!` at
/// `unicast/establishment/ext/patch.rs:78-84`; zenoh-pico's
/// `_Z_ERR_GENERIC` at `unicast/transport.c:142-148`).
///
/// Caps are those [`craft_initsyn_wire`] states, which is what makes
/// this fixture DISCRIMINATING: a rejection it produces cannot be the
/// size-parameter rule firing, because none of the three sizes moved.
#[cfg(feature = "alloc")]
pub fn craft_initack_wire_with_patch(cookie: &[u8], patch_level: u8) -> Vec<u8> {
    assert!(
        cookie.len() < 0x80,
        "fixture: single-byte VLE cookie_len only"
    );
    let mut wire = vec![
        FLAG_T_Z | FLAG_T_INIT_S | FLAG_T_INIT_A | T_MID_INIT,
        PROTOCOL_VERSION,
        0x31, // cbyte: whatami=Peer, zid_len=4
    ];
    wire.extend_from_slice(&FIXTURE_LISTENER_ZID);
    wire.push(0x00); // sn_res (seq=0, req=0) — the conforming advertisement
    wire.extend_from_slice(&FIXTURE_BATCH_SIZE.to_le_bytes());
    wire.push(cookie.len() as u8); // VLE cookie_len (< 0x80 single byte)
    wire.extend_from_slice(cookie);
    wire.extend_from_slice(&patch_ext_chain(patch_level));
    wire
}

/// R311y817 — [`craft_initsyn_wire`] carrying a `0x7` PATCH extension at
/// `patch_level`. The ACCEPTOR-role counterpart of
/// [`craft_initack_wire_with_patch`], and the fixture that pins the
/// asymmetry: neither reference refuses an initiator for announcing a
/// level above its own — zenoh's `AcceptFsm::recv_init_syn` stores it
/// unexamined (`ext/patch.rs:168-175`) and answers the `min`, and pico
/// caps with the same `min` (`unicast/transport.c:237-241`).
#[cfg(feature = "alloc")]
pub fn craft_initsyn_wire_with_patch(patch_level: u8) -> Vec<u8> {
    let mut wire = vec![
        FLAG_T_Z | FLAG_T_INIT_S | T_MID_INIT,
        PROTOCOL_VERSION,
        0x31, // cbyte: whatami=Peer wire(0x01), zid_len=4 (high nibble = 3)
    ];
    wire.extend_from_slice(&FIXTURE_PEER_ZID);
    wire.push(0x00); // sn_res (seq=0, req=0)
    wire.extend_from_slice(&FIXTURE_BATCH_SIZE.to_le_bytes());
    wire.extend_from_slice(&patch_ext_chain(patch_level));
    wire
}

/// `init::ext::QoSLink = zextz64!(0x1, false)` as a header byte: id `0x1`,
/// z64 encoding (`0x20`), mandatory bit and chain-continuation bit CLEAR.
/// The same id as the unit `QoS` form, told apart by the encoding.
pub const EXT_HDR_INIT_QOS_LINK_Z64: u8 = 0x21;

/// [`craft_initsyn_wire`] carrying a `0x1` `QoSLink` extension whose z64 body
/// is `value`, so an acceptor-side test can present a body upstream's
/// `State::try_from_u64` refuses (a reserved tag, `0b1000`) as well as one it
/// reads.
///
/// Caps are those [`craft_initsyn_wire`] states, so a rejection this
/// fixture produces cannot be the size-parameter rule firing.
#[cfg(feature = "alloc")]
pub fn craft_initsyn_wire_with_qos_link(value: u8) -> Vec<u8> {
    assert!(value < 0x80, "fixture: single-byte VLE QoSLink body only");
    let mut wire = vec![
        FLAG_T_Z | FLAG_T_INIT_S | T_MID_INIT,
        PROTOCOL_VERSION,
        0x31, // cbyte: whatami=Peer wire(0x01), zid_len=4 (high nibble = 3)
    ];
    wire.extend_from_slice(&FIXTURE_PEER_ZID);
    wire.push(0x00); // sn_res (seq=0, req=0)
    wire.extend_from_slice(&FIXTURE_BATCH_SIZE.to_le_bytes());
    wire.extend_from_slice(&[EXT_HDR_INIT_QOS_LINK_Z64, value]);
    wire
}

/// `init::ext::MultiLink = zextzbuf!(0x4, false)` as a header byte: id `0x4`,
/// ZBUF encoding (`0x40`), mandatory bit and chain-continuation bit CLEAR.
/// The identity `wz_session_core::extmultilink::MULTILINK_EXT_EID` reads.
pub const EXT_HDR_INIT_MULTILINK_ZBUF: u8 = 0x44;

/// `init::ext::Shm` and `open::ext::Shm`, both `zextzbuf!(0x2, false)`, as a
/// header byte: id `0x2`, ZBUF encoding (`0x40`), M and Z clear. One byte for
/// both carriers, as `wz_session_core::extshm::SHM_ZBUF_EXT_HEADER` is.
pub const EXT_HDR_SHM_ZBUF: u8 = 0x42;

/// A ZBuf extension as a lone terminal chain entry: `header`, the VLE length
/// of `body`, then `body` verbatim. The length is written as a full VLE, so a
/// body past 127 bytes (an RSA public key) is framed as a peer frames it.
#[cfg(feature = "alloc")]
fn zbuf_ext_chain(header: u8, body: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(2 + body.len());
    out.push(header);
    let mut len = body.len();
    loop {
        let byte = (len & 0x7f) as u8;
        len >>= 7;
        if len == 0 {
            out.push(byte);
            break;
        }
        out.push(byte | 0x80);
    }
    out.extend_from_slice(body);
    out
}

/// [`craft_initsyn_wire`] carrying a `0x4` MultiLink extension whose ZBuf body
/// is `body`, verbatim, so an acceptor-side test can present an initiator key
/// the responder cannot read as well as one it can.
///
/// Caps are those [`craft_initsyn_wire`] states, so a rejection this
/// fixture produces cannot be the size-parameter rule firing.
#[cfg(feature = "alloc")]
pub fn craft_initsyn_wire_with_multilink(body: &[u8]) -> Vec<u8> {
    let mut wire = craft_initsyn_wire();
    wire[0] |= FLAG_T_Z;
    wire.extend_from_slice(&zbuf_ext_chain(EXT_HDR_INIT_MULTILINK_ZBUF, body));
    wire
}

/// [`craft_initack_wire`] carrying a `0x2` Shm extension whose ZBuf body is
/// `body`, verbatim: the acceptor's shared-memory offer, so an initiator-side
/// test can present one whose challenge and segment the initiator cannot use.
#[cfg(feature = "alloc")]
pub fn craft_initack_wire_with_shm(cookie: &[u8], body: &[u8]) -> Vec<u8> {
    let mut wire = craft_initack_wire(cookie);
    wire[0] |= FLAG_T_Z;
    wire.extend_from_slice(&zbuf_ext_chain(EXT_HDR_SHM_ZBUF, body));
    wire
}

/// [`craft_openack_wire`] carrying a `0x2` Shm extension whose ZBuf body is
/// `body`, verbatim: the acceptor's commitment to shared memory.
#[cfg(feature = "alloc")]
pub fn craft_openack_wire_with_shm(initial_sn: u64, body: &[u8]) -> Vec<u8> {
    let mut wire = craft_openack_wire(initial_sn);
    wire[0] |= FLAG_T_Z;
    wire.extend_from_slice(&zbuf_ext_chain(EXT_HDR_SHM_ZBUF, body));
    wire
}

/// `OpenSyn` echoing `cookie` (parent flags 0x00 so the cookie carrier is
/// present and the lease is in ms): lease VLE=0, initial_sn VLE=0,
/// cookie_len VLE, cookie bytes.
///
/// A lease of 0 ms is a peer whose lease has run out by the time anything is read
/// from it: a session that reads a clock which moves expires it at once. Callers
/// that drive the session with a frozen clock, as these fixtures' users do, never
/// see that; a peer that runs against a clock that moves states its lease with
/// [`craft_opensyn_wire_with_lease`].
#[cfg(feature = "alloc")]
pub fn craft_opensyn_wire(cookie: &[u8]) -> Vec<u8> {
    craft_opensyn_wire_with_lease(cookie, 0)
}

/// `OpenSyn` echoing `cookie` and stating the initiator's lease, `lease_ms`
/// milliseconds (parent flags 0x00: the cookie carrier is present and the lease
/// is in ms): lease VLE, initial_sn VLE=0, cookie_len VLE, cookie bytes.
#[cfg(feature = "alloc")]
pub fn craft_opensyn_wire_with_lease(cookie: &[u8], lease_ms: u32) -> Vec<u8> {
    assert!(
        cookie.len() < 0x80,
        "fixture: single-byte VLE cookie_len only"
    );
    let mut wire = vec![T_MID_OPEN];
    push_lease(&mut wire, lease_ms);
    wire.push(0x00); // initial_sn VLE = 0
    wire.push(cookie.len() as u8); // cookie_len VLE
    wire.extend_from_slice(cookie);
    wire
}

/// Write `lease_ms` as an Open's lease, a VLE.
#[cfg(feature = "alloc")]
fn push_lease(wire: &mut Vec<u8>, lease_ms: u32) {
    let mut lease = lease_ms;
    loop {
        let byte = (lease & 0x7f) as u8;
        lease >>= 7;
        if lease == 0 {
            wire.push(byte);
            break;
        }
        wire.push(byte | 0x80);
    }
}

/// R2858 — [`craft_initsyn_wire`] from a CLIENT (cbyte whatami wire `0x02`)
/// rather than a peer. A peer accepting a client is the pair whose region
/// the peer's announced bound CHANGES (auto `south:0:client`, `north` when
/// it calls us south), which a peer-peer pair cannot show: it is `north`
/// in every arm.
#[cfg(feature = "alloc")]
pub fn craft_initsyn_wire_as_client() -> Vec<u8> {
    let mut wire = craft_initsyn_wire();
    wire[2] = 0x32; // cbyte: whatami=Client wire(0x02), zid_len=4
    wire
}

/// R2858 — `open::ext::RemoteBound = zextz64!(0x7, false)` as a header byte
/// on the OPEN carrier: id `0x7`, Z64 (`0x20`), M clear. The same byte as
/// [`EXT_HDR_INIT_PATCH_ZINT`], which is the point of keeping both names:
/// the carrier, not the byte, says which extension it is.
pub const EXT_HDR_OPEN_REMOTE_BOUND_ZINT: u8 = 0x27;

/// R2858 — [`craft_opensyn_wire`] carrying a `0x7` REMOTE-BOUND whose value
/// is `value`, VLE-encoded so values past one byte (upstream truncates them)
/// can be presented.
#[cfg(feature = "alloc")]
pub fn craft_opensyn_wire_with_remote_bound(cookie: &[u8], value: u64) -> Vec<u8> {
    let mut wire = craft_opensyn_wire(cookie);
    wire[0] |= FLAG_T_Z;
    wire.push(EXT_HDR_OPEN_REMOTE_BOUND_ZINT);
    let mut v = value;
    loop {
        let byte = (v & 0x7f) as u8;
        v >>= 7;
        if v == 0 {
            wire.push(byte);
            break;
        }
        wire.push(byte | 0x80);
    }
    wire
}

/// `_Z_FLAG_T_OPEN_A` — OpenAck (the `A` discriminator on the OPEN MID).
pub const FLAG_T_OPEN_A: u8 = 0x20;

/// R311ke — `OpenAck` (parent flag `FLAG_T_OPEN_A`; no cookie — the
/// cookie rides the Syn only) announcing `initial_sn`: lease VLE=0,
/// initial_sn VLE. Seeds the initiator-side RX SN gate in tests exactly
/// as a real acceptor's OpenAck does.
///
/// A lease of 0 ms has run out by the time a session with a clock that moves reads it, as
/// [`craft_opensyn_wire`]'s has: a peer that runs against one states its lease with
/// [`craft_openack_wire_with_lease`].
#[cfg(feature = "alloc")]
pub fn craft_openack_wire(initial_sn: u64) -> Vec<u8> {
    craft_openack_wire_with_lease(initial_sn, 0)
}

/// [`craft_openack_wire`] stating the acceptor's lease, `lease_ms` milliseconds.
#[cfg(feature = "alloc")]
pub fn craft_openack_wire_with_lease(initial_sn: u64, lease_ms: u32) -> Vec<u8> {
    assert!(
        initial_sn < 0x80,
        "fixture: single-byte VLE initial_sn only"
    );
    let mut wire = vec![FLAG_T_OPEN_A | T_MID_OPEN];
    push_lease(&mut wire, lease_ms);
    wire.push(initial_sn as u8); // initial_sn VLE
    wire
}

/// Application `Frame` with the `R` (reliable) flag set per `reliable`, a
/// single-byte-VLE `sn`, and an empty payload (decodes to a `FramePayload`
/// with an empty NetworkMessage batch).
#[cfg(feature = "alloc")]
pub fn craft_frame_wire(sn: u64, reliable: bool) -> Vec<u8> {
    assert!(sn < 0x80, "fixture: single-byte VLE sn only");
    let header = if reliable {
        FLAG_T_FRAME_R | T_MID_FRAME
    } else {
        T_MID_FRAME
    };
    vec![header, sn as u8]
}

/// R2927 — [`craft_frame_wire`] carrying an `ext_qos` for the `Priority` wire
/// byte `priority`: the header's ext-chain `Z` flag, then the Frame's sole
/// extension, `[0x31][VLE(priority)]` (zenoh's `QoSType`, id 0x1, z64, never
/// chained on a Frame).
#[cfg(feature = "alloc")]
pub fn craft_frame_wire_with_priority(sn: u64, reliable: bool, priority: u8) -> Vec<u8> {
    assert!(sn < 0x80, "fixture: single-byte VLE sn only");
    assert!(priority < 8, "fixture: a Priority wire byte is 0..=7");
    let mut wire = craft_frame_wire(sn, reliable);
    wire[0] |= FLAG_T_Z;
    wire.extend_from_slice(&[0x31, priority]);
    wire
}

/// Transport `Fragment` (`T_MID_FRAGMENT`): header byte
/// `(R?|M?|T_MID_FRAGMENT)`, a single-byte-VLE `sn`, then the tail
/// `payload`. The body mirrors `T_MID_FRAME` (VLE sn + tail) — only the
/// MID and the R/M header bits differ; no Z (ext) bit, so the reassembly
/// body is `sn + payload`. A chain's non-final fragments set `more`; the
/// final fragment clears it. The concatenated payloads of a chain are the
/// reassembled message (re-parsed as a `Frame` payload by the drive loop).
#[cfg(feature = "alloc")]
pub fn craft_fragment_wire(reliable: bool, more: bool, sn: u64, payload: &[u8]) -> Vec<u8> {
    assert!(sn < 0x80, "fixture: single-byte VLE sn only");
    let mut flags = 0u8;
    if reliable {
        flags |= FLAG_T_FRAGMENT_R;
    }
    if more {
        flags |= FLAG_T_FRAGMENT_M;
    }
    let mut wire = vec![flags | T_MID_FRAGMENT, sn as u8];
    wire.extend_from_slice(payload);
    wire
}

/// R2927 — [`craft_fragment_wire`] carrying an `ext_qos` for the `Priority`
/// wire byte `priority`, as the Fragment's sole extension (`Z` on the header,
/// `[0x31][VLE(priority)]`, not chained), ahead of the payload.
#[cfg(feature = "alloc")]
pub fn craft_fragment_wire_with_priority(
    reliable: bool,
    more: bool,
    sn: u64,
    priority: u8,
    payload: &[u8],
) -> Vec<u8> {
    assert!(priority < 8, "fixture: a Priority wire byte is 0..=7");
    let mut wire = craft_fragment_wire(reliable, more, sn, &[]);
    wire[0] |= FLAG_T_Z;
    wire.extend_from_slice(&[0x31, priority]);
    wire.extend_from_slice(payload);
    wire
}
