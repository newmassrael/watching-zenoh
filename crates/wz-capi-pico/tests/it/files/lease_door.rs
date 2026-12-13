// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
//
//! The lease a session advertises is what its configuration document states, read at open: the
//! `PICO_LEASE_MS` of the document's `zext/limits`, carried in the OpenSyn of each link it dials.
//! zenoh-pico fixes the same number when it is built (`vendor/zenoh-pico/cmake/feature_config.cmake`
//! @ `set(Z_TRANSPORT_LEASE 10000 CACHE STRING`) and writes that into its OpenSyn
//! (`vendor/zenoh-pico/src/transport/unicast/transport.c` @ `_z_zint_t lease = Z_TRANSPORT_LEASE;`),
//! so a program that must advertise another lease than its library's build states it here.
//!
//! The peer is a bare TCP listener that answers the session's InitSyn and reads the OpenSyn that
//! follows, so what is compared is the bytes on the wire and not a number the session reports
//! about itself. The OpenSyn's layout is zenoh's: a header byte `|Z|T|A| OPEN`, then the lease, in
//! seconds where `T` is set and in milliseconds where it is not, and the initial sequence number.

#![cfg(feature = "link-tcp")]
#![cfg(all(feature = "config-document", feature = "peer"))]

use std::ffi::CString;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::mpsc::{channel, Sender};
use std::time::Duration;

use wz_capi_pico::config_policy::zext_config_apply_document;
use wz_capi_pico::result::{Z_ERR_CONFIG_INVALID_VALUE, Z_ERR_CONFIG_LOCATOR_SCHEMA_UNKNOWN};
use wz_capi_pico::{
    z_config_default, z_config_loan_mut, z_config_move, z_open, z_owned_config_t,
    z_owned_session_t, z_session_drop, z_session_move, zp_config_insert, ZResult,
    Z_CONFIG_CONNECT_KEY, Z_OK,
};
use wz_session_core::caps::PICO_LEASE_MS;
use wz_session_core::limits::SessionLimits;

/// zenoh's INIT and OPEN message ids, the low five bits of a transport header.
const MID_INIT: u8 = 0x01;
const MID_OPEN: u8 = 0x02;
/// The header's `A` flag (an InitAck or an OpenAck), `S` flag (an Init's sizes follow) and, on
/// an Open, `T` flag (its lease is in seconds).
const FLAG_ACK: u8 = 0x20;
const FLAG_SIZE: u8 = 0x40;
const FLAG_LEASE_SECONDS: u8 = 0x40;
/// The protocol version every Init carries.
const VERSION: u8 = 0x09;
/// The listener's zid, four bytes.
const PEER_ZID: [u8; 4] = [0xB0, 0xB1, 0xB2, 0xB3];

fn read_frame(stream: &mut TcpStream) -> Vec<u8> {
    let mut len = [0u8; 2];
    stream.read_exact(&mut len).expect("the frame's length");
    let mut frame = vec![0u8; usize::from(u16::from_le_bytes(len))];
    stream.read_exact(&mut frame).expect("the frame");
    frame
}

fn write_frame(stream: &mut TcpStream, frame: &[u8]) {
    let len = u16::try_from(frame.len()).expect("a frame a stream carries");
    let mut wire = len.to_le_bytes().to_vec();
    wire.extend_from_slice(frame);
    stream.write_all(&wire).expect("the frame is written");
}

fn take_vle(frame: &[u8], at: &mut usize) -> u64 {
    let mut value = 0u64;
    for shift in (0..64).step_by(7) {
        let byte = frame[*at];
        *at += 1;
        value |= u64::from(byte & 0x7f) << shift;
        if byte & 0x80 == 0 {
            break;
        }
    }
    value
}

/// The listener's InitAck to `syn`, the session's InitSyn: the sizes it states echoed where it
/// states them, and a cookie of eight bytes.
fn init_ack(syn: &[u8]) -> Vec<u8> {
    assert_eq!(syn[0] & 0x1f, MID_INIT, "the session's InitSyn: {syn:02x?}");
    assert_eq!(
        syn[0] & FLAG_ACK,
        0,
        "an InitSyn, not an InitAck: {syn:02x?}"
    );
    let zid_len = usize::from(syn[2] >> 4) + 1;
    let sizes = (syn[0] & FLAG_SIZE != 0).then(|| &syn[3 + zid_len..3 + zid_len + 3]);
    let mut header = MID_INIT | FLAG_ACK;
    if sizes.is_some() {
        header |= FLAG_SIZE;
    }
    // The zid's length less one in the high nibble, whatami peer in the low bits.
    let mut frame = vec![header, VERSION, 0x31];
    frame.extend_from_slice(&PEER_ZID);
    if let Some(sizes) = sizes {
        frame.extend_from_slice(sizes);
    }
    frame.push(8);
    frame.extend_from_slice(&[0x5a; 8]);
    frame
}

/// The lease in milliseconds the OpenSyn `frame` carries.
fn open_syn_lease_ms(frame: &[u8]) -> u64 {
    assert_eq!(
        frame[0] & 0x1f,
        MID_OPEN,
        "the session's OpenSyn: {frame:02x?}"
    );
    assert_eq!(
        frame[0] & FLAG_ACK,
        0,
        "an OpenSyn, not an OpenAck: {frame:02x?}"
    );
    let mut at = 1;
    let lease = take_vle(frame, &mut at);
    if frame[0] & FLAG_LEASE_SECONDS != 0 {
        lease * 1000
    } else {
        lease
    }
}

/// The document whose `zext/limits` states `lease` as the session's lease.
fn document(lease: usize) -> CString {
    CString::new(format!(
        r#"{{"zext": {{"limits": {{"PICO_LEASE_MS": {lease}}}}}}}"#
    ))
    .expect("a document with no NUL")
}

/// Whether the build lets a later stage state `lease` as the session's lease: a build that keeps
/// its defaults alone (`WZ_LIMIT_DOMAINS`) admits only its own value.
fn admits(lease: usize) -> bool {
    SessionLimits::defaults()
        .select_pico_lease_ms(lease)
        .is_ok()
}

/// The end of the thread that opens the session, however it ends: what its open answered, or
/// none for a thread that panicked before, told to the listening side, and then a connection to
/// the listener of its own, so an accept still waiting for the session's dial returns and reads
/// that the open ended rather than waiting on a dial that never comes.
struct OpenerEnd {
    told: Sender<Option<ZResult>>,
    port: u16,
    answer: Option<ZResult>,
}

impl Drop for OpenerEnd {
    fn drop(&mut self) {
        let _ = self.told.send(self.answer);
        // Refused once the listener is gone, after it read the handshake: nothing waits then.
        let _ = TcpStream::connect(("127.0.0.1", self.port));
    }
}

/// What the session whose config connects to `connect` (`{port}` the listener's port) and is
/// handed `stated`, a document, put on the wire: what the document door answered and the lease
/// its OpenSyn carries; or, for an open that ended before its handshake was read, what it
/// answered (none for one that panicked first).
fn handshake(
    connect: &str,
    stated: Option<&CString>,
) -> Result<(Option<ZResult>, u64), Option<ZResult>> {
    let listener = TcpListener::bind("127.0.0.1:0").expect("a listener");
    let port = listener.local_addr().expect("its port").port();
    let endpoint = CString::new(connect.replace("{port}", &port.to_string())).unwrap();
    let stated = stated.cloned();
    let (door_tx, door_rx) = channel();
    let (done_tx, done_rx) = channel();
    let opener = std::thread::spawn(move || unsafe {
        let mut end = OpenerEnd {
            told: done_tx,
            port,
            answer: None,
        };
        let mut config: z_owned_config_t = std::mem::zeroed();
        assert_eq!(z_config_default(&mut config), Z_OK);
        assert_eq!(
            zp_config_insert(
                z_config_loan_mut(&mut config),
                Z_CONFIG_CONNECT_KEY,
                endpoint.as_ptr()
            ),
            Z_OK
        );
        let door = stated
            .map(|text| zext_config_apply_document(z_config_loan_mut(&mut config), text.as_ptr()));
        let _ = door_tx.send(door);
        let mut session: z_owned_session_t = std::mem::zeroed();
        // The listener goes after the OpenSyn, so the open fails: what it sent is the subject.
        let answer = z_open(&mut session, z_config_move(&mut config), std::ptr::null());
        if answer == Z_OK {
            z_session_drop(z_session_move(&mut session));
        }
        end.answer = Some(answer);
    });

    // None when the opener panicked before the door answered.
    let door = door_rx.recv().unwrap_or(None);
    let (mut stream, _) = listener.accept().expect("an accept");
    // The session's dial and the opener's end each reach this accept, and the end is told before
    // its connection: an open that ended by now dialled nothing this side reads.
    if let Ok(answer) = done_rx.try_recv() {
        drop((stream, listener));
        let _ = opener.join();
        return Err(answer);
    }
    stream
        .set_read_timeout(Some(Duration::from_secs(10)))
        .expect("a read timeout");
    let syn = read_frame(&mut stream);
    write_frame(&mut stream, &init_ack(&syn));
    let lease = open_syn_lease_ms(&read_frame(&mut stream));
    drop(stream);
    drop(listener);
    done_rx
        .recv_timeout(Duration::from_secs(30))
        .expect("the open returns once its peer is gone");
    opener.join().expect("the opener thread");
    Ok((door, lease))
}

/// The lease the OpenSyn of a session carries whose config is handed `stated`, a document, with
/// what the document door answered it.
fn advertised(stated: Option<&CString>) -> (Option<ZResult>, u64) {
    handshake("tcp/127.0.0.1:{port}", stated)
        .unwrap_or_else(|answer| panic!("the open ended ({answer:?}) before it dialled"))
}

/// An open that ends without dialling is read as ended, with what it answered, and not waited
/// for: the accept that would wait for its dial returns on the opener's end. Turned red by an
/// opener whose end does not reach the listener, which leaves the accept waiting for good.
#[test]
fn an_open_that_dials_nothing_is_read_as_ended_and_not_waited_for() {
    let _program = crate::programs::admit();
    // CONTROL: the same handshake over a locator the session dials is read whole.
    assert!(handshake("tcp/127.0.0.1:{port}", None).is_ok());
    let answer = handshake("nolink/127.0.0.1:{port}", None)
        .expect_err("a locator of no link the build has is dialled by none");
    assert_eq!(
        answer,
        Some(Z_ERR_CONFIG_LOCATOR_SCHEMA_UNKNOWN),
        "the open refused it before it dialled"
    );
}

#[test]
fn the_open_syn_carries_the_lease_the_document_states() {
    let _program = crate::programs::admit();
    // CONTROL: a config handed no document advertises the build's lease.
    let (door, lease) = advertised(None);
    assert_eq!(door, None);
    assert_eq!(
        lease, PICO_LEASE_MS as u64,
        "a session whose config states no lease advertises the build's"
    );
    // A whole number of seconds and one that is not, which an Open writes in milliseconds.
    for stated in [30_000usize, 2_500] {
        let (door, lease) = advertised(Some(&document(stated)));
        if admits(stated) {
            assert_eq!(
                door,
                Some(Z_OK),
                "the document door takes a lease of {stated}"
            );
            assert_eq!(
                lease, stated as u64,
                "the OpenSyn carries the lease the document states"
            );
        } else {
            assert_eq!(
                door,
                Some(Z_ERR_CONFIG_INVALID_VALUE),
                "a build that keeps its own lease refuses {stated}"
            );
            assert_eq!(lease, PICO_LEASE_MS as u64);
        }
    }
}

#[test]
fn a_lease_outside_the_limits_range_is_refused_and_the_builds_advertised() {
    let _program = crate::programs::admit();
    // The limit's range starts at one millisecond: a lease of none is no lease.
    let (door, lease) = advertised(Some(&document(0)));
    assert_eq!(
        door,
        Some(Z_ERR_CONFIG_INVALID_VALUE),
        "the document door refuses a lease of 0"
    );
    assert_eq!(
        lease, PICO_LEASE_MS as u64,
        "a config whose document was refused advertises the build's lease"
    );
}
