// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! Layer 3 wire-interop — reverse direction (Initiator inbound parser).
//!
//! Existing `layer3_init_body.rs` validates wz encode == zenoh-pico
//! encode (forward direction). R68a closes the loop: zenoh-pico
//! encodes an InitAck wire, wz's `parse_inbound` decodes it, and a
//! session that receives it answers with the cookie zenoh-pico
//! originally serialised.
//!
//! The cookie half runs against a zenoh session of the cooperative engine: the session dials the
//! test's loopback TCP end, the test answers its InitSyn with an InitAck zenoh-pico encoded, and the
//! OpenSyn the session sends next carries the InitAck's cookie verbatim.
//!
//! Wire path:
//! ```text
//!   pico _z_init_encode (body)
//!     ↓ prepend transport-header byte (MID_INIT | FLAG_S | FLAG_A)
//!   bytes ─→ wz parse_inbound ─→ InboundFrame::Init { body.cookie }
//!   bytes ─→ a cooperative session ─→ its OpenSyn { body.cookie }, the same bytes
//! ```
//!
//! `_z_init_encode` writes ONLY the body (version + cbyte + zid +
//! sn_res/batch_size + cookie); the transport-header byte is added by
//! the higher-layer `_z_t_msg_encode` dispatch — we mirror that here
//! by prepending the header byte ourselves so the wire matches what
//! a peer would observe end-to-end.

use std::io::{Read, Write};
use std::net::{Ipv4Addr, TcpListener, TcpStream};
use std::time::Duration;

use wz_codecs::wire_const::PROTOCOL_VERSION;
use wz_session_core::inbound::{parse_inbound, InboundFrame};
use wz_session_core::parse_error::InboundParseError;
use zenoh::{Config, Wait};
use zenoh_pico_sys::{
    _z_delete_context_t, _z_id_t, _z_init_encode, _z_slice_t, _z_t_msg_init_t, _z_wbuf_clear,
    _z_wbuf_make, _z_wbuf_to_zbuf, _z_zbuf_clear,
};

// Transport-message header bits (mirrors session_glue::wire_const,
// kept local so this test stays self-contained without exposing the
// `wire_const` module).
const T_MID_INIT: u8 = 0x01;
const FLAG_T_INIT_S: u8 = 0x40;
const FLAG_T_INIT_A: u8 = 0x20;

const WHATAMI_PEER: u8 = 0x02;

/// How long a read of the session's next message waits.
const WITHIN: Duration = Duration::from_secs(10);

fn make_cookie_slice(payload: &[u8]) -> _z_slice_t {
    if payload.is_empty() {
        _z_slice_t {
            len: 0,
            start: std::ptr::null(),
            _delete_context: _z_delete_context_t {
                deleter: None,
                context: std::ptr::null_mut(),
            },
        }
    } else {
        _z_slice_t {
            len: payload.len(),
            start: payload.as_ptr(),
            _delete_context: _z_delete_context_t {
                deleter: None,
                context: std::ptr::null_mut(),
            },
        }
    }
}

fn pack_zid(payload: &[u8]) -> [u8; 16] {
    assert!(payload.len() <= 16);
    let mut id = [0u8; 16];
    id[..payload.len()].copy_from_slice(payload);
    id
}

/// Encode a full InitAck transport-message frame using zenoh-pico:
/// header byte + body. Returns the same bytes a wz peer would
/// observe on the wire.
fn pico_encode_initack_frame(
    version: u8,
    whatami: u8,
    zid: &[u8],
    seq_num_res: u8,
    req_id_res: u8,
    batch_size: u16,
    cookie: &[u8],
) -> Vec<u8> {
    unsafe {
        let mut wbf = _z_wbuf_make(256, false);
        let msg = _z_t_msg_init_t {
            _zid: _z_id_t { id: pack_zid(zid) },
            _cookie: make_cookie_slice(cookie),
            _batch_size: batch_size,
            _whatami: whatami as u32,
            _req_id_res: req_id_res,
            _seq_num_res: seq_num_res,
            _version: version,
            _patch: 0,
        };
        let parent_flags = FLAG_T_INIT_S | FLAG_T_INIT_A;
        let ret = _z_init_encode(&mut wbf, parent_flags, &msg);
        assert_eq!(ret, 0, "_z_init_encode failed");
        let mut zbf = _z_wbuf_to_zbuf(&wbf);
        let body = std::slice::from_raw_parts(zbf._ios._buf, zbf._ios._w_pos).to_vec();
        _z_zbuf_clear(&mut zbf);
        _z_wbuf_clear(&mut wbf);

        let mut frame = Vec::with_capacity(1 + body.len());
        frame.push(parent_flags | T_MID_INIT);
        frame.extend_from_slice(&body);
        frame
    }
}

/// The next batch `stream` carries, read as a TCP link frames it: its length, two bytes
/// little-endian, before it.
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

/// Write `message` to `stream` as the one message of a batch, framed as `read_batch` reads one.
fn send_batch(stream: &mut TcpStream, message: &[u8]) {
    let len = u16::try_from(message.len()).expect("a batch's length fits its prefix");
    stream
        .write_all(&len.to_le_bytes())
        .expect("the prefix is written");
    stream.write_all(message).expect("the batch is written");
}

// wz-proves: codec-init-body pico->wz partial
#[test]
fn parse_inbound_decodes_pico_initack_frame() {
    let cookie = vec![0xDE, 0xAD, 0xBE, 0xEF, 0xCA, 0xFE, 0xBA, 0xBE];
    let wire = pico_encode_initack_frame(
        PROTOCOL_VERSION,
        WHATAMI_PEER,
        &[0x01, 0x02, 0x03, 0x04],
        /*seq_num_res=*/ 2,
        /*req_id_res=*/ 1,
        /*batch_size=*/ 0xCAFE,
        &cookie,
    );

    let frame = parse_inbound(&wire).expect("parse_inbound on pico-encoded InitAck");
    match frame {
        InboundFrame::Init {
            is_ack,
            has_ext,
            body,
            extensions,
        } => {
            assert!(is_ack, "InitAck discriminator must be flagged");
            assert!(!has_ext, "no ext chain expected in R68a baseline");
            assert!(
                extensions.is_empty(),
                "no-Z-flag frame must yield empty extensions"
            );
            assert_eq!(body.version, PROTOCOL_VERSION);
            assert_eq!(body.zid.as_slice(), [0x01, 0x02, 0x03, 0x04].as_slice());
            assert_eq!(body.s.map(|s| s.sn_res), Some(0x06)); // (seq=2 & 0x03) | ((req=1 & 0x03) << 2)
            assert_eq!(body.s.map(|s| s.batch_size), Some(0xCAFE));
            assert_eq!(
                body.cookie
                    .as_option()
                    .map(|c| c.as_bytes().into_inner().as_slice()),
                Some(cookie.as_slice())
            );
        }
        other => panic!(
            "expected Init variant, got {:?}",
            std::mem::discriminant(&other)
        ),
    }
}

// wz-proves: codec-init-body pico->wz partial
#[test]
fn handle_inbound_populates_cookie_slot_from_initack() {
    let cookie = vec![0x11, 0x22, 0x33, 0x44, 0x55, 0x66, 0x77, 0x88];
    let listener =
        TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).expect("the test's end listens on loopback");
    let port = listener.local_addr().expect("its port").port();
    // A peer's open waits for the handshake of its connect endpoint, which the test answers, so
    // the open runs on a thread of its own.
    let config = format!(
        r#"{{ mode: "peer",
              connect: {{ endpoints: ["tcp/127.0.0.1:{port}"] }},
              scouting: {{ multicast: {{ enabled: false }}, gossip: {{ enabled: false }} }} }}"#
    );
    let config = Config::from_json5(&config).expect("a configuration zenoh reads");
    let opening = std::thread::spawn(move || {
        zenoh::open(config)
            .wait()
            .expect("the cooperative peer opens")
    });
    let (mut stream, _) = listener.accept().expect("the peer dials the test's end");

    let syn = read_batch(&mut stream);
    assert!(
        matches!(
            parse_inbound(&syn),
            Ok(InboundFrame::Init { is_ack: false, .. })
        ),
        "the peer opens with an InitSyn"
    );
    // The resolutions the peer offers are zenoh's own (`U32`), which the answer keeps.
    let ack = pico_encode_initack_frame(
        PROTOCOL_VERSION,
        WHATAMI_PEER,
        &[0xA0, 0xA1, 0xA2, 0xA3],
        2,
        2,
        0x1000,
        &cookie,
    );
    send_batch(&mut stream, &ack);

    let open = read_batch(&mut stream);
    match parse_inbound(&open).expect("wz parses the peer's next message") {
        InboundFrame::Open { is_ack, body, .. } => {
            assert!(!is_ack, "the peer answers the InitAck with an OpenSyn");
            assert_eq!(
                body.cookie
                    .as_option()
                    .map(|c| c.as_bytes().into_inner().as_slice()),
                Some(cookie.as_slice()),
                "the session must carry the InitAck cookie verbatim"
            );
        }
        other => panic!(
            "expected the OpenSyn, got {:?}",
            std::mem::discriminant(&other)
        ),
    }
    // The link ends with the OpenSyn unanswered, which ends the peer's open.
    drop(stream);
    let session = opening.join().expect("the peer's open returns");
    session.close().wait().expect("the peer closes");
}

// wz-proves: none -- empty-wire error path; no foreign code invoked
#[test]
fn parse_inbound_rejects_empty_wire() {
    match parse_inbound(&[]) {
        Err(InboundParseError::Empty) => {}
        Err(other) => panic!("expected Empty, got {other:?}"),
        Ok(_) => panic!("expected Empty error, got Ok frame"),
    }
}

// wz-proves: none -- hand-written wire; no foreign code invoked
#[test]
fn parse_inbound_surfaces_unknown_mid() {
    // MID=0x1F is outside the {INIT, OPEN, CLOSE} triad — the parser
    // surfaces it as Unknown rather than constructing a body.
    let wire = [0x1Fu8];
    let frame = parse_inbound(&wire).expect("unknown MID is not an error");
    match frame {
        InboundFrame::Unknown { mid } => assert_eq!(mid, 0x1F),
        _ => panic!("expected Unknown variant"),
    }
}
