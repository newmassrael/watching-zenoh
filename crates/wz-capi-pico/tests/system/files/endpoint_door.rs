// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The number the host refuses a dial by, asked of the session through its door
//! (`zext_session_get_endpoint`). What the door says of each endpoint is held in the simulated world
//! (`files::endpoint_door` of `it`); the number is the kernel's own, so it is read off its sockets. So is
//! what the kernel makes of a socket listened on that ends with an error, and of the port bound anew
//! beside the links it took.

#[cfg(feature = "listen-in-background")]
use wz_capi_pico::link_cause::ZEXT_LINK_CAUSE_NO_SOCKET;
use wz_capi_pico::link_cause::ZEXT_LINK_CAUSE_REFUSED;
use wz_capi_pico::session_endpoint::{zext_endpoint_facts_t, zext_session_get_endpoint};
use wz_capi_pico::{
    Z_CONFIG_CONNECT_EXIT_ON_FAILURE_KEY, Z_CONFIG_CONNECT_KEY, Z_CONFIG_LISTEN_KEY,
    Z_CONFIG_MODE_KEY, Z_OK,
};
use wz_host_test_support::kept_port::KeptPort;
use wz_host_test_support::stall::until;
#[cfg(feature = "listen-in-background")]
use wz_session_core::link_restriction::LinkSlot;

use crate::links::program_time::ProgramTime;
use crate::links::session::{config, value, Opened};

/// What came of the endpoint of `session` whose links `slot` numbers.
fn told_of(session: &Opened, slot: u8) -> zext_endpoint_facts_t {
    // SAFETY: plain words, for which zero is a value.
    let mut out: zext_endpoint_facts_t = unsafe { std::mem::zeroed() };
    out.struct_size = size_of::<zext_endpoint_facts_t>();
    // SAFETY: a session of this test's and a local struct.
    let code = unsafe { zext_session_get_endpoint(session.loan(), slot, &mut out) };
    assert_eq!(code, Z_OK);
    out
}

/// The descriptor of this process that listens on TCP port `port`, where one does.
#[cfg(feature = "listen-in-background")]
fn listening_on(port: u16) -> Option<libc::c_int> {
    use std::mem::{size_of, zeroed};

    (3..1024).find(|&fd| {
        let mut listens: libc::c_int = 0;
        let mut width = size_of::<libc::c_int>() as libc::socklen_t;
        // SAFETY: a number that names no socket is refused, and the option is a local word.
        let asked = unsafe {
            libc::getsockopt(
                fd,
                libc::SOL_SOCKET,
                libc::SO_ACCEPTCONN,
                (&raw mut listens).cast(),
                &mut width,
            )
        };
        if asked != 0 || listens == 0 {
            return false;
        }
        // SAFETY: plain words, for which zero is a value.
        let mut at: libc::sockaddr_in = unsafe { zeroed() };
        let mut width = size_of::<libc::sockaddr_in>() as libc::socklen_t;
        // SAFETY: a socket, and a local place of the width stated.
        let named = unsafe { libc::getsockname(fd, (&raw mut at).cast(), &mut width) };
        named == 0 && i32::from(at.sin_family) == libc::AF_INET && u16::from_be(at.sin_port) == port
    })
}

/// A port whose socket ends with an error is listened on again, bound beside the link it took, and a
/// new node comes in on it: the session told nothing of a port it may lose. The kernel ends the socket
/// here (`shutdown`), whose accept then fails with no cause that passes. The link taken before stands,
/// dialled once. CONTROL: the port is down until the time of the session moves on. Turned red by a
/// broken port let go of (`LinkSupervisor::accept_at`), a wait the end of the socket does not end, or a
/// port not bound again while a link taken on it stands.
#[cfg(feature = "listen-in-background")]
#[test]
fn a_port_whose_socket_breaks_is_bound_again_beside_its_link_and_takes_a_new_node() {
    let _program = crate::programs::admit();
    let time = ProgramTime::new();
    let port = KeptPort::take();
    let at = || value(&format!("tcp/127.0.0.1:{}", port.port()));
    let listener = Opened::of(
        config(
            &time,
            &[
                (Z_CONFIG_MODE_KEY, value("peer")),
                (Z_CONFIG_LISTEN_KEY, at()),
            ],
        ),
        "a peer whose port listens",
    );
    let dials = |what: &str| {
        Opened::of(
            config(
                &time,
                &[
                    (Z_CONFIG_MODE_KEY, value("client")),
                    (Z_CONFIG_CONNECT_KEY, at()),
                ],
            ),
            what,
        )
    };
    let its_port = LinkSlot::listener(0).expect("a port of the build's").get();
    let old = dials("the node that came before the break");
    assert!(told_of(&listener, its_port).up, "CONTROL: the port listens");

    let socket = listening_on(port.port()).expect("the port's socket");
    // SAFETY: a socket of this process, which its session still owns and closes.
    assert_eq!(unsafe { libc::shutdown(socket, libc::SHUT_RDWR) }, 0);
    let broke = until("the session to find its port broken", || {
        Some(told_of(&listener, its_port)).filter(|told| !told.up)
    });
    assert_eq!((broke.kind, broke.failed), (ZEXT_LINK_CAUSE_NO_SOCKET, 1));
    until("the port to be listened on again", || {
        time.advance_ms(10);
        told_of(&listener, its_port).up
    });
    let new = dials("the node that came after the break");
    for (node, link) in [("the old node", &old), ("the new node", &new)] {
        let told = told_of(link, 0);
        assert_eq!((told.up, told.tries), (true, 1), "{node}'s one dial stands");
    }
}

/// A dial of a port no socket listens on is told as refused with the kernel's number. Turned red by
/// a dial whose error number is let go of where the host's stream reads it
/// (`StreamSocket::open_refused`).
#[test]
fn a_refused_connect_is_told_with_the_kernels_number() {
    let _program = crate::programs::admit();
    let time = ProgramTime::new();
    // Bound and never listened on, so the kernel answers its dials with a reset.
    let refuses = KeptPort::take();
    let listens = KeptPort::take();
    let at = |port: &KeptPort| value(&format!("tcp/127.0.0.1:{}", port.port()));
    let session = Opened::of(
        config(
            &time,
            &[
                (Z_CONFIG_MODE_KEY, value("peer")),
                (Z_CONFIG_LISTEN_KEY, at(&listens)),
                (Z_CONFIG_CONNECT_KEY, at(&refuses)),
                (Z_CONFIG_CONNECT_EXIT_ON_FAILURE_KEY, value("false")),
            ],
        ),
        "a peer whose port listens",
    );
    let told = until("the refused dial", || {
        time.advance_ms(10);
        // The one endpoint it dials is in row 0.
        Some(told_of(&session, 0)).filter(|told| told.failed > 0)
    });
    assert_eq!(
        (told.kind, told.native, told.up),
        (ZEXT_LINK_CAUSE_REFUSED, libc::ECONNREFUSED, false)
    );
}
