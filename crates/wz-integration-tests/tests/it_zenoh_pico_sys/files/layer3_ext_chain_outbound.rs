// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! Layer 3 wire-interop — the Init a zenoh session of the cooperative engine sends, its
//! extension chain among it, against zenoh-pico's encoder in this process.
//!
//! A cooperative peer and the test meet over a loopback TCP link the test frames by hand: the test
//! writes an Init zenoh-pico encoded and reads what the session answers, or reads the Init a
//! session that dials the test sends. Each Init read off the wire is decoded by wz's inbound parser
//! for its fields and its chain, and encoded again by zenoh-pico (`_z_init_encode`,
//! `_z_msg_ext_encode`): the two encodings agree byte for byte, or the session's encoder and
//! zenoh-pico's disagree on the message, since a decode that misread a field would give zenoh-pico
//! another message to encode.
//!
//! Wire shape exercised:
//!   `[header_byte, ...init_body, ...ext_chain]`
//!
//! where `header_byte = T_MID_INIT | FLAG_T_INIT_S | FLAG_T_INIT_A | FLAG_T_Z` for an InitAck with
//! a chain, `FLAG_T_Z` dropped (zero) for one without, and `FLAG_T_INIT_A` dropped for an
//! InitSyn.

use std::io::{Read, Write};
use std::net::{Ipv4Addr, TcpListener, TcpStream};
use std::thread;
use std::time::Duration;

use wz_codecs::ext_entry::ExtEntryOwnedVariant;
use wz_codecs::wire_const::PROTOCOL_VERSION;
use wz_session_core::inbound::{parse_inbound, InboundFrame};
use zenoh::{Config, Session, Wait};
use zenoh_pico_sys::{
    _z_delete_context_t, _z_id_t, _z_init_encode, _z_msg_ext_encode, _z_msg_ext_make_unit,
    _z_msg_ext_make_zbuf, _z_msg_ext_make_zint, _z_slice_t, _z_t_msg_init_t, _z_wbuf_clear,
    _z_wbuf_make, _z_wbuf_to_zbuf, _z_zbuf_clear,
};

const T_MID_INIT: u8 = 0x01;
const FLAG_T_INIT_S: u8 = 0x40;
const FLAG_T_INIT_A: u8 = 0x20;
const FLAG_T_Z: u8 = 0x80;
const M_FLAG: u8 = 0x10;

/// The session's zid, as its configuration names it.
const COOP_ZID: &str = "a1b2c3d4";

/// The Init the test's end offers: a client's, with zenoh's own resolutions (`U32`) and a batch
/// of its own.
const PICO_ZID: [u8; 4] = [0xA0, 0xA1, 0xA2, 0xA3];
const WHATAMI_CLIENT_API: u8 = 0x04;
const RESOLUTION_U32: u8 = 2;
const PICO_BATCH_SIZE: u16 = 2048;

/// The patch extension (`_Z_MSG_EXT_ID_INIT_PATCH = 0x07`, a zint), at zenoh-pico's current
/// patch (`_Z_CURRENT_PATCH = 1`): its header on the wire is `0x27`.
const EXT_ID_PATCH: u8 = 0x07;
const CURRENT_PATCH: u64 = 1;
const PATCH_EXT_HEADER: u8 = 0x27;

/// How long a read of the session's answer waits.
const WITHIN: Duration = Duration::from_secs(10);

/// A zenoh session of the cooperative engine: a peer listening on a loopback TCP port the stack
/// picks, with a zid of four bytes none of which is zero, so zenoh-pico's encoder, which reads a
/// zid's length off its last byte that is not zero, writes it as long as the session did. Returns
/// the session and its port.
fn coop_listener() -> (Session, u16) {
    let config = format!(
        r#"{{ id: "{COOP_ZID}", mode: "peer",
              listen: {{ endpoints: ["tcp/127.0.0.1:0"] }},
              scouting: {{ multicast: {{ enabled: false }}, gossip: {{ enabled: false }} }} }}"#
    );
    let session = zenoh::open(Config::from_json5(&config).expect("a configuration zenoh reads"))
        .wait()
        .expect("the cooperative peer opens");
    let port = session
        .info()
        .locators()
        .wait()
        .iter()
        .find_map(|locator| locator.to_string().rsplit(':').next()?.parse().ok())
        .expect("the peer lists the port it listens on");
    (session, port)
}

/// Open a zenoh session of the cooperative engine, a peer that dials `port` on loopback, on a
/// thread of its own: a peer's open waits for the handshake of its connect endpoint, which the
/// test answers. The thread hands back the session, which the caller closes.
fn coop_dialler(port: u16) -> thread::JoinHandle<Session> {
    let config = format!(
        r#"{{ id: "{COOP_ZID}", mode: "peer",
              connect: {{ endpoints: ["tcp/127.0.0.1:{port}"] }},
              scouting: {{ multicast: {{ enabled: false }}, gossip: {{ enabled: false }} }} }}"#
    );
    let config = Config::from_json5(&config).expect("a configuration zenoh reads");
    thread::spawn(move || {
        zenoh::open(config)
            .wait()
            .expect("the cooperative peer opens")
    })
}

/// Write `message` to `stream` as the one message of a batch, framed as a TCP link frames each
/// batch: its length, two bytes little-endian, before it.
fn send_batch(stream: &mut TcpStream, message: &[u8]) {
    let len = u16::try_from(message.len()).expect("a batch's length fits its prefix");
    stream
        .write_all(&len.to_le_bytes())
        .expect("the prefix is written");
    stream.write_all(message).expect("the batch is written");
}

/// The next batch `stream` carries, read as a TCP link frames it.
fn read_batch(stream: &mut TcpStream) -> Vec<u8> {
    stream
        .set_read_timeout(Some(WITHIN))
        .expect("a read timeout is set");
    let mut len = [0u8; 2];
    stream.read_exact(&mut len).expect("a batch's length");
    let mut batch = vec![0u8; usize::from(u16::from_le_bytes(len))];
    stream.read_exact(&mut batch).expect("the batch");
    batch
}

fn pack_zid(payload: &[u8]) -> [u8; 16] {
    assert!(payload.len() <= 16);
    let mut id = [0u8; 16];
    id[..payload.len()].copy_from_slice(payload);
    id
}

fn make_slice(payload: &[u8]) -> _z_slice_t {
    _z_slice_t {
        len: payload.len(),
        start: if payload.is_empty() {
            std::ptr::null()
        } else {
            payload.as_ptr()
        },
        _delete_context: _z_delete_context_t {
            deleter: None,
            context: std::ptr::null_mut(),
        },
    }
}

/// What an Init says, in the terms zenoh-pico's encoder takes it in.
struct InitFields<'a> {
    whatami_api: u8,
    zid: &'a [u8],
    seq_num_res: u8,
    req_id_res: u8,
    batch_size: u16,
    cookie: &'a [u8],
}

/// zenoh-pico's encoding of an Init's body under the parent flags `flags` (`S`, `A`).
fn pico_init_body(flags: u8, fields: &InitFields<'_>) -> Vec<u8> {
    unsafe {
        let mut wbf = _z_wbuf_make(256, false);
        let msg = _z_t_msg_init_t {
            _zid: _z_id_t {
                id: pack_zid(fields.zid),
            },
            _cookie: make_slice(fields.cookie),
            _batch_size: fields.batch_size,
            _whatami: u32::from(fields.whatami_api),
            _req_id_res: fields.req_id_res,
            _seq_num_res: fields.seq_num_res,
            _version: PROTOCOL_VERSION,
            _patch: 0,
        };
        assert_eq!(_z_init_encode(&mut wbf, flags, &msg), 0);
        let mut zbf = _z_wbuf_to_zbuf(&wbf);
        let body = std::slice::from_raw_parts(zbf._ios._buf, zbf._ios._w_pos).to_vec();
        _z_zbuf_clear(&mut zbf);
        _z_wbuf_clear(&mut wbf);
        body
    }
}

/// zenoh-pico's encoding of an extension chain, each entry made by its own maker and marked
/// mandatory as `entries` says.
fn pico_ext_chain(entries: &[PicoExt<'_>]) -> Vec<u8> {
    unsafe {
        let mut wbf = _z_wbuf_make(256, false);
        for (at, entry) in entries.iter().enumerate() {
            let mut ext = match entry.body {
                PicoExtBody::Unit => _z_msg_ext_make_unit(entry.id),
                PicoExtBody::Zint(value) => {
                    _z_msg_ext_make_zint(entry.id, usize::try_from(value).expect("a zint fits"))
                }
                PicoExtBody::Zbuf(bytes) => _z_msg_ext_make_zbuf(entry.id, make_slice(bytes)),
            };
            if entry.mandatory {
                ext._header |= M_FLAG;
            }
            let has_next = at + 1 < entries.len();
            assert_eq!(_z_msg_ext_encode(&mut wbf, &ext, has_next), 0);
        }
        let mut zbf = _z_wbuf_to_zbuf(&wbf);
        let chain = std::slice::from_raw_parts(zbf._ios._buf, zbf._ios._w_pos).to_vec();
        _z_zbuf_clear(&mut zbf);
        _z_wbuf_clear(&mut wbf);
        chain
    }
}

/// One extension as zenoh-pico's makers take it.
struct PicoExt<'a> {
    id: u8,
    mandatory: bool,
    body: PicoExtBody<'a>,
}

enum PicoExtBody<'a> {
    Unit,
    Zint(u64),
    Zbuf(&'a [u8]),
}

/// A whole Init message as zenoh-pico encodes it: the header byte, the body, and the chain when
/// there is one, which sets `Z`.
fn pico_init(flags: u8, fields: &InitFields<'_>, chain: &[PicoExt<'_>]) -> Vec<u8> {
    let z = if chain.is_empty() { 0 } else { FLAG_T_Z };
    let mut wire = vec![flags | z | T_MID_INIT];
    wire.extend_from_slice(&pico_init_body(flags, fields));
    wire.extend_from_slice(&pico_ext_chain(chain));
    wire
}

/// The InitSyn the test's end sends, with `chain`.
fn pico_init_syn(chain: &[PicoExt<'_>]) -> Vec<u8> {
    pico_init(
        FLAG_T_INIT_S,
        &InitFields {
            whatami_api: WHATAMI_CLIENT_API,
            zid: &PICO_ZID,
            seq_num_res: RESOLUTION_U32,
            req_id_res: RESOLUTION_U32,
            batch_size: PICO_BATCH_SIZE,
            cookie: &[],
        },
        chain,
    )
}

/// The patch extension zenoh-pico offers.
fn patch_offer() -> PicoExt<'static> {
    PicoExt {
        id: EXT_ID_PATCH,
        mandatory: false,
        body: PicoExtBody::Zint(CURRENT_PATCH),
    }
}

/// What a cooperative peer answers `init_syn` with: the InitAck it writes to the link.
fn init_ack_to(init_syn: &[u8]) -> Vec<u8> {
    let (session, port) = coop_listener();
    let mut stream =
        TcpStream::connect((Ipv4Addr::LOCALHOST, port)).expect("the test's end dials the peer");
    send_batch(&mut stream, init_syn);
    let ack = read_batch(&mut stream);
    drop(stream);
    session.close().wait().expect("the peer closes");
    ack
}

/// The InitSyn a cooperative peer sends when it dials.
fn init_syn_of_a_dialler() -> Vec<u8> {
    let listener =
        TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).expect("the test's end listens on loopback");
    let port = listener.local_addr().expect("its port").port();
    let opening = coop_dialler(port);
    let (mut stream, _) = listener.accept().expect("the peer dials the test's end");
    let syn = read_batch(&mut stream);
    // The link ends with the InitSyn unanswered, which ends the peer's open.
    drop(stream);
    let session = opening.join().expect("the peer's open returns");
    session.close().wait().expect("the peer closes");
    syn
}

/// An Init read off the wire: decoded by wz's inbound parser, and that decode encoded again by
/// zenoh-pico. Returns the decode's extension headers and zenoh-pico's encoding.
struct Reencoded {
    is_ack: bool,
    /// Each extension's header byte as the decode read it (`id | enc << 5 | M`, `Z` left out)
    /// and its zint value where it has one.
    exts: Vec<(u8, Option<u64>)>,
    pico: Vec<u8>,
}

fn reencoded_by_pico(wire: &[u8]) -> Reencoded {
    let InboundFrame::Init {
        is_ack,
        has_ext,
        body,
        extensions,
    } = parse_inbound(wire).expect("wz parses the session's Init")
    else {
        panic!("the session's first message is an Init")
    };
    assert_eq!(
        has_ext,
        !extensions.is_empty(),
        "Z says whether a chain follows"
    );
    // S is re-encoded as the session wrote it, set only for sizes past the defaults; with S clear
    // zenoh-pico's encoder writes no size, so the sizes it is handed are not read.
    let (seq_num_res, req_id_res, batch_size) = body.s.map_or((0, 0, 0), |s| {
        (s.sn_res & 0x03, (s.sn_res >> 2) & 0x03, s.batch_size)
    });
    let flags =
        if body.s.is_some() { FLAG_T_INIT_S } else { 0 } | if is_ack { FLAG_T_INIT_A } else { 0 };
    let cookie = body
        .cookie
        .as_option()
        .map(|c| c.as_bytes().into_inner().as_slice())
        .unwrap_or_default();
    let fields = InitFields {
        whatami_api: 1 << (body.cbyte & 0x03),
        zid: body.zid.as_slice(),
        seq_num_res,
        req_id_res,
        batch_size,
        cookie,
    };
    let chain: Vec<PicoExt<'_>> = extensions
        .iter()
        .map(|entry| PicoExt {
            id: entry.ext_id(),
            mandatory: entry.m(),
            body: match &entry.body {
                ExtEntryOwnedVariant::CodecZenohExtUnit(_) => PicoExtBody::Unit,
                ExtEntryOwnedVariant::CodecZenohExtZint(zint) => PicoExtBody::Zint(zint.value),
                ExtEntryOwnedVariant::CodecZenohExtZbuf(zbuf) => {
                    PicoExtBody::Zbuf(zbuf.value.as_slice())
                }
                ExtEntryOwnedVariant::Default { .. } => {
                    panic!("an extension of an encoding zenoh does not define")
                }
            },
        })
        .collect();
    let exts = extensions
        .iter()
        .map(|entry| {
            let value = match &entry.body {
                ExtEntryOwnedVariant::CodecZenohExtZint(zint) => Some(zint.value),
                _ => None,
            };
            let header = entry.ext_id() | (entry.enc() << 5) | if entry.m() { M_FLAG } else { 0 };
            (header, value)
        })
        .collect();
    Reencoded {
        is_ack,
        exts,
        pico: pico_init(flags, &fields, &chain),
    }
}

// wz-proves: codec-init-body codec-parity partial
#[test]
fn encode_init_with_ext_chain_byte_equiv_to_pico() {
    let ack = init_ack_to(&pico_init_syn(&[patch_offer()]));
    let again = reencoded_by_pico(&ack);
    assert!(again.is_ack, "the answer is an InitAck");
    assert_ne!(
        ack[0] & FLAG_T_Z,
        0,
        "the InitAck to a patch offer carries a chain"
    );
    assert!(
        again
            .exts
            .contains(&(PATCH_EXT_HEADER, Some(CURRENT_PATCH))),
        "the chain answers the patch offered: {:02x?}",
        again.exts
    );
    assert_eq!(
        ack, again.pico,
        "the cooperative session's InitAck with its chain must byte-match zenoh-pico's encoding"
    );
}

// wz-proves: codec-init-body codec-parity partial
#[test]
fn encode_init_with_explicit_empty_chain_omits_z_flag_and_trailing_bytes() {
    // An InitSyn that offers no patch leaves the patch at zenoh-pico's `_Z_NO_PATCH`
    // (`if (iam._patch > tmsg._patch) iam._patch = tmsg._patch`), which no extension announces.
    // The InitAck this session writes then clears Z, as zenoh's codec does
    // (`commons/zenoh-codec/src/transport/init.rs` @ `if n_exts != 0 {`). zenoh-pico's own
    // acceptor does not: it sets Z when it makes the InitAck
    // (`vendor/zenoh-pico/src/protocol/definitions/transport.c` @ `_Z_SET_FLAG(msg._header, _Z_FLAG_T_Z);`)
    // and lowers the patch after, so its header keeps Z with no extension behind it. What is
    // compared here is the bytes zenoh-pico's ENCODER writes for this InitAck's own header and
    // body, not the bytes its acceptor would have sent.
    let ack = init_ack_to(&pico_init_syn(&[]));
    let again = reencoded_by_pico(&ack);
    assert!(again.is_ack, "the answer is an InitAck");
    assert_eq!(
        again.exts,
        [],
        "the InitAck to an Init that offered nothing carries no extension"
    );
    assert_eq!(ack[0] & FLAG_T_Z, 0, "Z flag must be clear");
    assert_eq!(
        ack, again.pico,
        "a chainless InitAck must omit Z and every trailing byte, as zenoh-pico's encoder does"
    );
}

// wz-proves: none -- zenoh-pico encodes the offer only; asserts the session's own Init bits
#[test]
fn ext_chain_role_isolation() {
    // What the session offers when it dials does not bleed into what it answers when dialled.
    let syn = init_syn_of_a_dialler();
    assert_eq!(
        syn[0] & FLAG_T_INIT_A,
        0,
        "a dialler's first message is an InitSyn"
    );
    assert_ne!(
        syn[0] & FLAG_T_Z,
        0,
        "the InitSyn carries the session's chain"
    );
    let ack = init_ack_to(&pico_init_syn(&[]));
    assert_eq!(
        ack[0] & FLAG_T_Z,
        0,
        "InitAck unaffected by the chain the session's InitSyn carries"
    );
}

/// A cooperative session announces zenoh-pico's current patch on the Init it opens a link with,
/// and on the InitAck it answers an offer of the patch with: the extension's header `0x27`
/// (`_Z_MSG_EXT_ID_INIT_PATCH = 0x07 | _Z_MSG_EXT_ENC_ZINT = 0x20`) and `VLE(1) = 0x01`.
/// Without it zenoh-pico's accept side caps `iam._patch` to `_Z_NO_PATCH = 0`.
// wz-proves: none -- zenoh-pico encodes the offer only; asserts the session's bytes vs a literal
#[test]
fn default_session_actions_seed_init_chains_with_patch_extension() {
    let syn = init_syn_of_a_dialler();
    let ack = init_ack_to(&pico_init_syn(&[patch_offer()]));
    for (role, wire) in [("InitSyn", &syn), ("InitAck", &ack)] {
        assert_ne!(wire[0] & FLAG_T_Z, 0, "the {role} sets Z");
        assert!(
            reencoded_by_pico(wire)
                .exts
                .contains(&(PATCH_EXT_HEADER, Some(CURRENT_PATCH))),
            "the {role} carries the patch extension"
        );
        assert!(
            wire.windows(2).any(|pair| pair == [PATCH_EXT_HEADER, 0x01]),
            "the {role} writes the patch extension as zenoh-pico does: {wire:02x?}"
        );
    }
}
