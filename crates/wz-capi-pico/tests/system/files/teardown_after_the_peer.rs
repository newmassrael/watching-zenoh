// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The teardown of a session whose peer is gone, or behind, on the sockets of this host. A host
//! refuses a connection to a port nobody listens on in its own way: Linux at once, Windows after
//! tries of its own, about two seconds of them. The session dials its lost endpoint again and again
//! meanwhile, so a last put, the close, the drop of a publisher and the drop of the session each
//! find such a dial under way, and none is held by it.
//!
//! That a dial under way holds no call is the engine's, read where the dial is never answered at
//! all (`tests/model_sessions.rs`, `a_session_whose_dial_is_never_answered_tears_down_without_the_clock`).
//! What is read here is this host's: its connect is begun and not waited for. The far end is a
//! stand-in the test holds, on a port the kernel chose and the test keeps until it goes.
//!
//! A peer that is behind has what the session put in its stack and not in its program, and still
//! speaks. A connection the session let go of answers it with a reset, at which Windows throws away
//! what the program had not read and Linux keeps it.

use std::ffi::{c_void, CStr, CString};
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::atomic::{AtomicUsize, Ordering};

use wz_capi_pico::zid::{
    z_closure_zid, z_closure_zid_move, z_id_t, z_info_peers_zid, z_info_routers_zid,
};
use wz_capi_pico::{
    z_bytes_copy_from_buf, z_bytes_copy_from_str, z_bytes_move, z_close, z_config_default,
    z_config_loan_mut, z_config_move, z_declare_publisher, z_open, z_owned_config_t,
    z_owned_publisher_t, z_owned_session_t, z_publisher_drop, z_publisher_loan, z_publisher_move,
    z_publisher_put, z_put, z_session_drop, z_session_loan, z_session_loan_mut, z_session_move,
    z_view_keyexpr_from_str, z_view_keyexpr_loan, z_view_keyexpr_t, zp_config_insert,
    Z_CONFIG_CONNECT_KEY, Z_OK,
};
use wz_host_test_support::stall::until;

/// The transport messages of a handshake: the low five bits of a header, and its flags.
const MID: u8 = 0x1F;
const INIT: u8 = 0x01;
const OPEN: u8 = 0x02;
pub(super) const CLOSE: u8 = 0x03;
const KEEP_ALIVE: u8 = 0x04;
const ACK: u8 = 0x20;
/// An INIT's flag: the resolutions and the batch size follow the zid.
const SIZES: u8 = 0x40;

/// The stand-in's INIT from the version on: a peer whose zid is four bytes.
const STAND_IN: [u8; 6] = [0x09, 0x31, 0xB0, 0xB1, 0xB2, 0xB3];

/// The lease the stand-in states, a day in milliseconds as a zint: no host is slow enough for the
/// session to give the link up before the stand-in ends it.
const LEASE: [u8; 4] = [0x80, 0xB8, 0x99, 0x29];

/// The next batch of the stream, without the two bytes of its length.
pub(super) fn batch(stream: &mut TcpStream) -> Vec<u8> {
    let mut len = [0; 2];
    stream.read_exact(&mut len).expect("a batch's length");
    let mut batch = vec![0; usize::from(u16::from_le_bytes(len))];
    stream.read_exact(&mut batch).expect("the batch");
    batch
}

/// Send `batch`, its length first.
pub(super) fn say(stream: &mut TcpStream, batch: &[u8]) {
    let len = u16::try_from(batch.len()).expect("a batch");
    let whole = [&len.to_le_bytes(), batch].concat();
    stream.write_all(&whole).expect("the batch is written");
}

/// The stand-in's side of the handshake of the one session that dials `at`: its stream, up.
pub(super) fn answered(at: &TcpListener) -> TcpStream {
    let (mut stream, _) = at.accept().expect("the session dials");
    let syn = batch(&mut stream);
    assert_eq!(syn[0] & (MID | ACK), INIT, "an InitSyn: {syn:02x?}");
    let mut ack = vec![INIT | ACK | (syn[0] & SIZES)];
    ack.extend(STAND_IN);
    if syn[0] & SIZES != 0 {
        // The sizes the session states, taken as they are: they stand past its zid, whose length
        // less one is the high nibble of the byte before it.
        let past = 4 + usize::from(syn[2] >> 4);
        ack.extend(&syn[past..past + 3]);
    }
    ack.extend([1, 0x5A]);
    say(&mut stream, &ack);
    let open = batch(&mut stream);
    assert_eq!(open[0] & (MID | ACK), OPEN, "an OpenSyn: {open:02x?}");
    let ack = [&[OPEN | ACK][..], &LEASE, &[0]].concat();
    say(&mut stream, &ack);
    stream
}

unsafe extern "C" fn count(_id: *const z_id_t, context: *mut c_void) {
    (*context.cast_const().cast::<AtomicUsize>()).fetch_add(1, Ordering::SeqCst);
}

/// How many nodes `session` holds a link to.
unsafe fn linked(session: &z_owned_session_t) -> usize {
    let listed = AtomicUsize::new(0);
    for list in [z_info_peers_zid, z_info_routers_zid] {
        let mut closure = std::mem::zeroed();
        let context = core::ptr::from_ref(&listed).cast_mut().cast();
        assert_eq!(
            z_closure_zid(&mut closure, Some(count), None, context),
            Z_OK
        );
        let _ = list(z_session_loan(session), z_closure_zid_move(&mut closure));
    }
    listed.load(Ordering::SeqCst)
}

/// Whether the last batch that waits unread at `stream` is a Close: the session wrote its last.
fn close_waits(stream: &TcpStream) -> bool {
    let mut waits = vec![0; 1 << 16];
    let len = stream.peek(&mut waits).expect("what waits");
    let (mut at, mut last) = (0, None);
    while at + 2 < len {
        last = Some(waits[at + 2] & MID);
        at += 2 + usize::from(u16::from_le_bytes([waits[at], waits[at + 1]]));
    }
    at == len && last == Some(CLOSE)
}

/// A session that dials `endpoint` as a client.
pub(super) unsafe fn opened(endpoint: &CStr) -> z_owned_session_t {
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
    let mut session: z_owned_session_t = std::mem::zeroed();
    assert_eq!(
        z_open(&mut session, z_config_move(&mut config), std::ptr::null()),
        Z_OK,
        "the session opens on {endpoint:?}"
    );
    session
}

/// A program that puts and closes at once loses nothing to a peer that is behind and speaks: the
/// stand-in reads nothing until the session's Close waits in its stack, sends KeepAlives then, one
/// upon another, and reads late, a KeepAlive before each piece. Every KeepAlive is taken, as the
/// close holds the socket while its peer speaks, and every put is read, and the end of the stream.
/// Turned red on every host, by the KeepAlives refused, by a close that lets go of the socket once
/// the peer's stack has every byte; on Windows the puts are lost with them.
#[test]
fn a_peer_that_is_behind_and_speaks_reads_every_put_before_the_close() {
    let _program = crate::programs::admit();
    const PUTS: usize = 40;
    const BYTE: u8 = 0x5A;
    const VALUE: [u8; 1000] = [BYTE; 1000];
    const KEEP_ALIVES: usize = 2000;
    let at = TcpListener::bind(("127.0.0.1", 0)).expect("a port of the loopback");
    let endpoint = format!("tcp/{}", at.local_addr().expect("the port's address"));
    let endpoint = CString::new(endpoint).expect("no NUL");
    let stand_in = std::thread::spawn(move || {
        let mut stream = answered(&at);
        until("the session's Close to wait unread", || {
            close_waits(&stream)
        });
        stream.set_nodelay(true).expect("each KeepAlive goes alone");
        let mut refused = 0;
        let mut speak = |stream: &mut TcpStream| {
            refused += usize::from(stream.write_all(&[1, 0, KEEP_ALIVE]).is_err());
        };
        for _ in 0..KEEP_ALIVES {
            speak(&mut stream);
        }
        let (mut read, mut piece) = (Vec::<u8>::new(), [0; VALUE.len()]);
        let end = loop {
            speak(&mut stream);
            match stream.read(&mut piece) {
                Ok(0) => break Ok(()),
                Ok(len) => read.extend(&piece[..len]),
                Err(error) => break Err(error),
            }
        };
        (read, end, refused)
    });
    // SAFETY: each handle is made here and let go of once.
    unsafe {
        let mut session = opened(&endpoint);
        let mut view: z_view_keyexpr_t = std::mem::zeroed();
        assert_eq!(
            z_view_keyexpr_from_str(&mut view, c"teardown/behind".as_ptr()),
            Z_OK
        );
        for _ in 0..PUTS {
            let mut payload = std::mem::zeroed();
            assert_eq!(
                z_bytes_copy_from_buf(&mut payload, VALUE.as_ptr(), VALUE.len()),
                Z_OK
            );
            assert_eq!(
                z_put(
                    z_session_loan(&session),
                    z_view_keyexpr_loan(&view),
                    z_bytes_move(&mut payload),
                    std::ptr::null(),
                ),
                Z_OK
            );
        }
        assert_eq!(
            z_close(z_session_loan_mut(&mut session), std::ptr::null()),
            Z_OK
        );
        z_session_drop(z_session_move(&mut session));
    }
    let (read, end, refused) = stand_in.join().expect("the stand-in");
    let of_values = read.iter().filter(|&&byte| byte == BYTE).count();
    assert_eq!(
        (of_values / VALUE.len(), refused),
        (PUTS, 0),
        "the puts read, and the KeepAlives refused; the stream ended by {end:?}"
    );
    end.expect("the stream read to its end, nothing reset");
}

/// A client whose stand-in ended the link and let its port go puts, closes and lets go of its
/// publisher and itself, each call returning. Turned red, by never ending, by a connect of this
/// host waited for with the session held.
#[test]
fn a_session_whose_peer_is_gone_is_torn_down_on_this_hosts_sockets() {
    let _program = crate::programs::admit();
    let at = TcpListener::bind(("127.0.0.1", 0)).expect("a port of the loopback");
    let endpoint = format!("tcp/{}", at.local_addr().expect("the port's address"));
    let endpoint = CString::new(endpoint).expect("no NUL");
    let stand_in = std::thread::spawn(move || (answered(&at), at));
    // SAFETY: each handle is made here and let go of once.
    unsafe {
        let mut session = opened(&endpoint);
        let up = stand_in.join().expect("the stand-in answers");
        until("the session to list the stand-in", || linked(&session) == 1);
        let key: &CStr = c"teardown/stop";
        let mut view: z_view_keyexpr_t = std::mem::zeroed();
        assert_eq!(z_view_keyexpr_from_str(&mut view, key.as_ptr()), Z_OK);
        let mut publisher: z_owned_publisher_t = std::mem::zeroed();
        assert_eq!(
            z_declare_publisher(
                z_session_loan(&session),
                &mut publisher,
                z_view_keyexpr_loan(&view),
                std::ptr::null(),
            ),
            Z_OK
        );

        // The stand-in's stream and its port with it: the dials from here on are this host's to
        // refuse.
        drop(up);
        until("the session to lose the stand-in", || linked(&session) == 0);
        let mut payload = std::mem::zeroed();
        assert_eq!(z_bytes_copy_from_str(&mut payload, c"stop".as_ptr()), Z_OK);
        // What a put to nobody answers is no question of a teardown's.
        let _ = z_publisher_put(
            z_publisher_loan(&publisher),
            z_bytes_move(&mut payload),
            std::ptr::null(),
        );
        z_close(z_session_loan_mut(&mut session), std::ptr::null());
        z_publisher_drop(z_publisher_move(&mut publisher));
        z_session_drop(z_session_move(&mut session));
    }
}
