// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
//
//! A session that listens and dials a node which dials it at the same moment, where the node keeps
//! the first link it holds up and cuts a second one: it answers the session's InitSyn, completes
//! its own dial to the session while the session's dial waits in its handshake, and then closes
//! the session's dial with no OpenAck, as a node of that kind does once it holds a link up.
//!
//! The node here is a bare TCP peer that plays those steps in that order, so the order is the
//! test's and not a race: the session's dial has read the node's zid from the InitAck when the
//! node's own link comes up at the session. The session's zid is the lower one, so a session that
//! judged the two links by the zids while its own was still in its handshake would end the link
//! the node holds up, and with the node then cutting its dial the pair would hold none, the
//! session dialling the node again for as long as its open retries.
//!
//! What is held: the link the node dialled stays up (the session sends it no Close and does not
//! end its stream), the session's open returns, and the session does not dial the node again while
//! that link holds it, under either `crossing-links` policy: under `keep-each`, zenoh-pico's and a
//! pico build's default, no link is judged by its node, but the dial role dials for a session with
//! the node, which stands, as zenoh-pico's peer dials no node again while it holds a link to it.

#![cfg(feature = "link-tcp")]
#![cfg(all(feature = "peer", feature = "multi-thread", feature = "unstable-api"))]

use std::ffi::{CStr, CString};
use std::io::{ErrorKind, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::mpsc::{channel, RecvTimeoutError};
use std::time::{Duration, Instant};

use wz_capi_pico::{
    z_close, z_config_default, z_config_loan_mut, z_config_move, z_open, z_owned_config_t,
    z_owned_session_t, z_session_drop, z_session_loan_mut, z_session_move, zp_config_insert,
    ZResult, Z_CONFIG_CONNECT_KEY, Z_CONFIG_CONNECT_TIMEOUT_KEY, Z_CONFIG_LISTEN_KEY,
    Z_CONFIG_SESSION_ZID_KEY, Z_OK,
};
use wz_host_test_support::free_port;
use wz_session_core::policy::{CrossingLinks, Original, SessionPolicy};

use super::advertised_pico_numbers::OpenerEnd;

/// zenoh's INIT and OPEN message ids, and CLOSE's, the low five bits of a transport header.
const MID_INIT: u8 = 0x01;
const MID_OPEN: u8 = 0x02;
const MID_CLOSE: u8 = 0x03;
/// The header's `A` flag (an InitAck or an OpenAck) and `S` flag (an Init's sizes follow).
const FLAG_ACK: u8 = 0x20;
const FLAG_SIZE: u8 = 0x40;
/// The protocol version every Init carries.
const VERSION: u8 = 0x09;
/// The node's zid, four bytes, a higher number than the session's.
const NODE_ZID: [u8; 4] = [0xB0, 0xB1, 0xB2, 0xB3];
/// The session's zid as its config names it: its first byte 1 and the rest 0.
const SESSION_ZID: &std::ffi::CStr = c"01000000-0000-0000-0000-000000000000";
/// How long the open retries its dial, as the program this stands for states it.
const CONNECT_TIMEOUT_MS: &std::ffi::CStr = c"10000";

fn read_frame(stream: &mut TcpStream) -> std::io::Result<Vec<u8>> {
    let mut len = [0u8; 2];
    stream.read_exact(&mut len)?;
    let mut frame = vec![0u8; usize::from(u16::from_le_bytes(len))];
    stream.read_exact(&mut frame)?;
    Ok(frame)
}

fn write_frame(stream: &mut TcpStream, frame: &[u8]) {
    let len = u16::try_from(frame.len()).expect("a frame a stream carries");
    let mut wire = len.to_le_bytes().to_vec();
    wire.extend_from_slice(frame);
    stream.write_all(&wire).expect("the frame is written");
}

fn put_vle(out: &mut Vec<u8>, mut value: u64) {
    while value >= 0x80 {
        out.push((value as u8 & 0x7f) | 0x80);
        value >>= 7;
    }
    out.push(value as u8);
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

/// An Init of the node's: `ack` an InitAck carrying `cookie`, an InitSyn otherwise, with the
/// sizes `sizes` names (the resolutions byte and the batch size) where it names them.
fn node_init(ack: bool, sizes: Option<(u8, u16)>, cookie: &[u8]) -> Vec<u8> {
    let mut header = MID_INIT;
    if ack {
        header |= FLAG_ACK;
    }
    if sizes.is_some() {
        header |= FLAG_SIZE;
    }
    // The zid's length less one in the high nibble, whatami peer in the low bits.
    let mut frame = vec![header, VERSION, 0x31];
    frame.extend_from_slice(&NODE_ZID);
    if let Some((resolutions, batch)) = sizes {
        frame.push(resolutions);
        frame.extend_from_slice(&batch.to_le_bytes());
    }
    if ack {
        put_vle(&mut frame, cookie.len() as u64);
        frame.extend_from_slice(cookie);
    }
    frame
}

/// The sizes an InitSyn states (its resolutions byte and batch size), `None` without `S`, and
/// the cookie an InitAck carries.
fn read_init(frame: &[u8]) -> (Option<(u8, u16)>, Vec<u8>) {
    assert_eq!(frame[0] & 0x1f, MID_INIT, "an Init: {frame:02x?}");
    let zid_len = usize::from(frame[2] >> 4) + 1;
    let mut at = 3 + zid_len;
    let sizes = (frame[0] & FLAG_SIZE != 0).then(|| {
        let sizes = (
            frame[at],
            u16::from_le_bytes([frame[at + 1], frame[at + 2]]),
        );
        at += 3;
        sizes
    });
    let cookie = if frame[0] & FLAG_ACK != 0 {
        let len = take_vle(frame, &mut at) as usize;
        frame[at..at + len].to_vec()
    } else {
        Vec::new()
    };
    (sizes, cookie)
}

/// The node's OpenSyn echoing `cookie`: its lease in milliseconds, its initial sequence number.
fn node_open_syn(cookie: &[u8]) -> Vec<u8> {
    let mut frame = vec![MID_OPEN];
    put_vle(&mut frame, 10_000);
    put_vle(&mut frame, 0);
    put_vle(&mut frame, cookie.len() as u64);
    frame.extend_from_slice(cookie);
    frame
}

/// Whether the session ends the link of `stream` within `within`: a Close it sends, or the end
/// of the stream. Anything else it sends is read past.
fn ended_within(stream: &mut TcpStream, within: Duration) -> bool {
    let until = Instant::now() + within;
    loop {
        let left = until.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return false;
        }
        stream.set_read_timeout(Some(left)).expect("a read timeout");
        match read_frame(stream) {
            Ok(frame) if frame.first().is_some_and(|h| h & 0x1f == MID_CLOSE) => return true,
            Ok(_) => {}
            Err(e) if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) => {
                return false
            }
            Err(_) => return true,
        }
    }
}

/// How many connections `listener` takes within `within`.
fn dialled_within(listener: &TcpListener, within: Duration) -> usize {
    listener
        .set_nonblocking(true)
        .expect("a listener that waits for nothing");
    let until = Instant::now() + within;
    let mut taken = 0;
    while Instant::now() < until {
        match listener.accept() {
            Ok(_) => taken += 1,
            Err(e) if e.kind() == ErrorKind::WouldBlock => {
                std::thread::sleep(Duration::from_millis(20));
            }
            Err(e) => panic!("the node's port: {e}"),
        }
    }
    taken
}

/// What the node saw the session do over the scenario of the module docs.
struct Seen {
    kept_before_the_cut: bool,
    /// What the open answered, none for one that panicked first.
    opened: Result<Option<ZResult>, RecvTimeoutError>,
    kept_after_the_cut: bool,
    redials: usize,
}

/// The scenario of the module docs, the session's `crossing-links` stated as `crossing` where a
/// value is named and the build's where none is.
fn play(crossing: Option<&'static CStr>) -> Seen {
    let node_port = TcpListener::bind("127.0.0.1:0").expect("the node's port");
    let node_at = node_port.local_addr().expect("its address").port();
    let session_at = free_port();

    let (opened_tx, opened_rx) = channel();
    let (close_tx, close_rx) = channel::<()>();
    let session = std::thread::spawn(move || unsafe {
        let mut end = OpenerEnd {
            told: opened_tx,
            port: node_at,
            answer: None,
        };
        let mut config: z_owned_config_t = std::mem::zeroed();
        assert_eq!(z_config_default(&mut config), Z_OK);
        let listen = CString::new(format!("tcp/127.0.0.1:{session_at}")).unwrap();
        let connect = CString::new(format!("tcp/127.0.0.1:{node_at}")).unwrap();
        for (key, value) in [
            (Z_CONFIG_SESSION_ZID_KEY, SESSION_ZID.as_ptr()),
            (Z_CONFIG_LISTEN_KEY, listen.as_ptr()),
            (Z_CONFIG_CONNECT_KEY, connect.as_ptr()),
            (Z_CONFIG_CONNECT_TIMEOUT_KEY, CONNECT_TIMEOUT_MS.as_ptr()),
        ] {
            assert_eq!(
                zp_config_insert(z_config_loan_mut(&mut config), key, value),
                Z_OK
            );
        }
        if let Some(crossing) = crossing {
            state_crossing_links(&mut config, crossing);
        }
        let mut session: z_owned_session_t = std::mem::zeroed();
        let rc = z_open(&mut session, z_config_move(&mut config), std::ptr::null());
        end.answer = Some(rc);
        drop(end);
        if rc == Z_OK {
            let _ = close_rx.recv_timeout(Duration::from_secs(60));
            z_close(z_session_loan_mut(&mut session), std::ptr::null());
            z_session_drop(z_session_move(&mut session));
        }
    });

    // The session's dial: the node answers its InitSyn and takes its OpenSyn, and answers that
    // with nothing yet.
    let (mut session_dial, _) = node_port.accept().expect("the session dials the node");
    // The end is told before its connection, so an open that ended by now dialled no node.
    if let Ok(answer) = opened_rx.try_recv() {
        panic!("the open ended ({answer:?}) before it dialled the node");
    }
    session_dial
        .set_read_timeout(Some(Duration::from_secs(10)))
        .expect("a read timeout");
    let (sizes, _) = read_init(&read_frame(&mut session_dial).expect("the session's InitSyn"));
    write_frame(&mut session_dial, &node_init(true, sizes, &[0x5a; 8]));
    let next = read_frame(&mut session_dial).expect("what follows the InitAck");
    assert_eq!(
        next[0] & 0x1f,
        MID_OPEN,
        "the session's OpenSyn: {next:02x?}"
    );

    // The node's own dial, completed while the session's waits for its OpenAck.
    let mut node_dial = TcpStream::connect(("127.0.0.1", session_at)).expect("the node dials");
    node_dial
        .set_read_timeout(Some(Duration::from_secs(10)))
        .expect("a read timeout");
    write_frame(&mut node_dial, &node_init(false, Some((0x0a, 2048)), &[]));
    let (_, cookie) = read_init(&read_frame(&mut node_dial).expect("the session's InitAck"));
    write_frame(&mut node_dial, &node_open_syn(&cookie));
    let ack = read_frame(&mut node_dial).expect("the session's OpenAck");
    assert_eq!(
        ack[0] & 0x1f,
        MID_OPEN,
        "the node's dial is answered with an OpenAck: {ack:02x?}"
    );
    assert_ne!(ack[0] & FLAG_ACK, 0, "an OpenAck: {ack:02x?}");
    let kept_before_the_cut = !ended_within(&mut node_dial, Duration::from_millis(500));

    // The node holds a link up to the session now, and cuts the session's dial.
    drop(session_dial);
    let opened = opened_rx.recv_timeout(Duration::from_secs(15));
    let kept_after_the_cut = !ended_within(&mut node_dial, Duration::from_millis(1500));
    let redials = dialled_within(&node_port, Duration::from_millis(1500));

    let _ = close_tx.send(());
    drop(node_dial);
    session.join().expect("the session's thread");

    Seen {
        kept_before_the_cut,
        opened,
        kept_after_the_cut,
        redials,
    }
}

/// States `crossing` as the session's `crossing-links` in `config`.
#[cfg(feature = "config-policy")]
fn state_crossing_links(config: &mut z_owned_config_t, crossing: &CStr) {
    // SAFETY: a live config of the caller's and two NUL-terminated strings.
    let stated = unsafe {
        wz_capi_pico::config_policy::zext_config_set_policy(
            z_config_loan_mut(config),
            c"crossing-links".as_ptr(),
            crossing.as_ptr(),
        )
    };
    assert_eq!(
        stated, Z_OK,
        "a host build selects either value of crossing-links"
    );
}

/// A build without the policy doors states no policy; its tests name none.
#[cfg(not(feature = "config-policy"))]
fn state_crossing_links(_: &mut z_owned_config_t, crossing: &CStr) {
    panic!("crossing-links {crossing:?} is stated through the policy doors");
}

/// What the session held under `crossing`: the link the node dialled kept before and after the
/// node cut the session's dial, the open returned, and the dial role standing by for the node
/// that link holds, dialling it no more, under either policy.
fn hold(seen: &Seen, crossing: CrossingLinks) {
    assert!(
        seen.kept_before_the_cut,
        "the session ended the link the node dialled while its own dial was in its handshake"
    );
    assert_eq!(
        seen.opened,
        Ok(Some(Z_OK)),
        "the open returns once its dial is cut at a node a link up holds"
    );
    assert!(
        seen.kept_after_the_cut,
        "the session ended the link the node dialled after its own dial was cut"
    );
    assert_eq!(
        seen.redials, 0,
        "under {crossing:?} the session dials no node a link up holds, however long its open \
         retries"
    );
}

/// The scenario under the `crossing-links` a session of this ABI opens at where its config states
/// none: zenoh-pico's own, as this ABI stands in for zenoh-pico, or the build's where it states one.
#[test]
fn a_link_up_from_a_node_that_keeps_its_first_is_kept_under_the_opening_crossing_links() {
    let _program = crate::programs::admit();
    hold(
        &play(None),
        SessionPolicy::of_original(Original::ZenohPico).crossing_links(),
    );
}

/// The scenario under `tie-by-zid`, stated by the program.
#[cfg(feature = "config-policy")]
#[test]
fn a_link_up_from_a_node_that_keeps_its_first_is_kept_and_its_dial_not_redialled() {
    let _program = crate::programs::admit();
    hold(&play(Some(c"tie-by-zid")), CrossingLinks::TieByZid);
}

/// The scenario under `keep-each`, stated by the program.
#[cfg(feature = "config-policy")]
#[test]
fn a_dial_a_node_cut_beside_its_link_up_is_not_made_again_under_keep_each() {
    let _program = crate::programs::admit();
    hold(&play(Some(c"keep-each")), CrossingLinks::KeepEach);
}
