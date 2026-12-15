// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
//
//! A session of this ABI advertises the numbers of zenoh-pico's value build switches, and not
//! zenoh's: its InitSyn carries pico's `BATCH_UNICAST_SIZE`
//! (`vendor/zenoh-pico/src/protocol/definitions/transport.c` @
//! `msg._body._init._batch_size = Z_BATCH_UNICAST_SIZE;`), 2048, zenoh-pico's CMake default, where
//! zenoh's is 65535. The build's value is the bound a session may state up to, so a build that
//! states more still opens its sessions at 2048, and one that states less at its own.
//!
//! The peer is a bare TCP listener: it reads the first frame the session sends and closes, so
//! what is compared is the bytes on the wire and not a value the session reports about itself.
//! The InitSyn layout is zenoh's: a header byte `|Z|S|A| INIT`, the version, a byte whose high
//! nibble is the zid's length less one, the zid, and, when `S` is set, the resolutions and the
//! batch size as two little-endian bytes. pico sets `S` whenever its numbers differ from the
//! protocol defaults, and so must this.

#[cfg(feature = "link-tcp")]
use std::ffi::CString;
#[cfg(feature = "link-tcp")]
use std::io::Read;
#[cfg(feature = "link-tcp")]
use std::net::TcpListener;
#[cfg(feature = "link-tcp")]
use std::sync::mpsc::channel;
#[cfg(feature = "link-tcp")]
use std::time::Duration;

#[cfg(feature = "link-tcp")]
use wz_capi_pico::{
    z_config_default, z_config_loan_mut, z_config_move, z_open, z_owned_config_t,
    z_owned_session_t, z_session_drop, z_session_move, zp_config_insert, Z_CONFIG_CONNECT_KEY,
    Z_OK,
};
use wz_session_core::caps::PICO_UNICAST_BATCH_BYTES;

/// zenoh's INIT message id, the low five bits of the header.
#[cfg(feature = "link-tcp")]
const MID_INIT: u8 = 0x01;
/// The header's `A` flag: an InitAck, not an InitSyn.
#[cfg(feature = "link-tcp")]
const FLAG_ACK: u8 = 0x20;
/// The header's `S` flag: the resolutions and the batch size follow the zid.
#[cfg(feature = "link-tcp")]
const FLAG_SIZE: u8 = 0x40;
/// The batch size an InitSyn without `S` stands for: zenoh's protocol default.
#[cfg(feature = "link-tcp")]
const PROTOCOL_DEFAULT_BATCH: u16 = 65535;
/// The resolutions an InitSyn without `S` stands for: 32 bits for both, `0x02 | (0x02 << 2)`.
#[cfg(feature = "link-tcp")]
const PROTOCOL_DEFAULT_RESOLUTIONS: u8 = 0x0A;

/// What the first InitSyn on `stream` advertises: the frame after the stream link's two-byte
/// length. The batch size, and the byte of the two resolutions (`|x|x|x|x|RID|FSN|`, zenoh's
/// default `0x0A` when `S` is clear) that follows the zid.
#[cfg(feature = "link-tcp")]
fn advertised_numbers(stream: &mut std::net::TcpStream) -> (u16, u8) {
    let mut len = [0u8; 2];
    stream.read_exact(&mut len).expect("the frame's length");
    let mut frame = vec![0u8; u16::from_le_bytes(len) as usize];
    stream.read_exact(&mut frame).expect("the frame");
    let header = frame[0];
    assert_eq!(
        header & 0x1F,
        MID_INIT,
        "the session's first message is an INIT: {frame:02x?}"
    );
    assert_eq!(
        header & FLAG_ACK,
        0,
        "it is an InitSyn, not an InitAck: {frame:02x?}"
    );
    if header & FLAG_SIZE == 0 {
        return (PROTOCOL_DEFAULT_BATCH, PROTOCOL_DEFAULT_RESOLUTIONS);
    }
    let zid_len = ((frame[2] >> 4) as usize) + 1;
    let resolutions = frame[3 + zid_len];
    let at = 3 + zid_len + 1;
    (u16::from_le_bytes([frame[at], frame[at + 1]]), resolutions)
}

/// A build that states no number states pico's own default (`vendor/zenoh-pico/CMakeLists.txt` @
/// `set(BATCH_UNICAST_SIZE 2048`). Only a default build runs it: one that states another number
/// is the subject of the test below, not a failure of this one.
#[test]
fn a_build_that_states_no_number_states_picos_default() {
    let _program = crate::programs::admit();
    if option_env!("WZ_LIMIT_PICO_UNICAST_BATCH_BYTES").is_some() {
        return;
    }
    assert_eq!(PICO_UNICAST_BATCH_BYTES, 2048);
}

#[test]
#[cfg(feature = "link-tcp")]
fn the_init_syn_advertises_the_numbers_the_build_states() {
    let _program = crate::programs::admit();
    let listener = TcpListener::bind("127.0.0.1:0").expect("a listener");
    let port = listener.local_addr().expect("its port").port();

    let (done_tx, done_rx) = channel();
    let opener = std::thread::spawn(move || unsafe {
        let mut config: z_owned_config_t = std::mem::zeroed();
        assert_eq!(z_config_default(&mut config), Z_OK);
        let endpoint = CString::new(format!("tcp/127.0.0.1:{port}")).unwrap();
        assert_eq!(
            zp_config_insert(
                z_config_loan_mut(&mut config),
                Z_CONFIG_CONNECT_KEY,
                endpoint.as_ptr()
            ),
            Z_OK
        );
        let mut session: z_owned_session_t = std::mem::zeroed();
        // The peer closes after the InitSyn, so the open fails: what it sent is the subject.
        if z_open(&mut session, z_config_move(&mut config), std::ptr::null()) == Z_OK {
            z_session_drop(z_session_move(&mut session));
        }
        let _ = done_tx.send(());
    });

    let (mut stream, _) = listener.accept().expect("the session dials");
    stream
        .set_read_timeout(Some(Duration::from_secs(10)))
        .expect("a read timeout");
    let (batch, resolutions) = advertised_numbers(&mut stream);
    drop(stream);
    drop(listener);
    done_rx
        .recv_timeout(Duration::from_secs(30))
        .expect("the open returns once its peer is gone");
    opener.join().expect("the opener thread");

    assert_eq!(
        usize::from(batch),
        wz_session_core::limit_binding::opening_value(2048, PICO_UNICAST_BATCH_BYTES),
        "the InitSyn advertises pico's BATCH_UNICAST_SIZE under the build's bound"
    );
    // The sequence-number width is the build's `sn-resolution` policy: 32 bits unless it states
    // another, and the request-id width beside it is pico's fixed 32 bits whatever it states.
    let stated = wz_session_core::policy::SessionPolicy::from_build().sn_resolution();
    // The code is looked up by the width's id and not by `wire_code`, so the table that maps a
    // width to its code is held by the wire too and not by the function that wrote it.
    let expected = match stated.id() {
        "bits-8" => 0x00,
        "bits-16" => 0x01,
        "bits-32" => 0x02,
        "bits-64" => 0x03,
        other => panic!("a width the declaration does not state: {other}"),
    };
    // Named in the output, so a run of this test shows the width its build was made with.
    eprintln!("sn-resolution under test: {}", stated.id());
    assert_eq!(
        resolutions & 0x03,
        expected,
        "the InitSyn advertises the sequence-number width the build states ({})",
        stated.id()
    );
    assert_eq!(
        resolutions >> 2 & 0x03,
        0x02,
        "the request-id width is pico's fixed 32 bits"
    );
}
