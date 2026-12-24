// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! Whether the kernel grants a raw packet socket, asked beside the kernel itself.

use std::io;

use wz_packet_socket::raweth_socket::AfPacketSocket;
use wz_session_core::raweth_link::DEFAULT_INTERFACE;

#[test]
fn the_socket_agrees_with_the_kernel_about_privilege() {
    // Ask the kernel the same question wz's `open` asks, by hand and with
    // nothing else in the way. Whatever it answers, wz must answer too:
    // this is the assertion that has content on an UNPRIVILEGED host, and
    // it becomes the full open path on a privileged one.
    //
    // SAFETY: three ints in, a fd or -1 out; the fd is closed below.
    let probe = unsafe {
        libc::socket(
            libc::AF_PACKET,
            libc::SOCK_RAW,
            (libc::ETH_P_ALL as u16).to_be() as libc::c_int,
        )
    };
    let kernel_allows = probe >= 0;
    if kernel_allows {
        // SAFETY: `probe` is an open descriptor this scope owns.
        unsafe { libc::close(probe) };
    }

    match (kernel_allows, AfPacketSocket::open(DEFAULT_INTERFACE)) {
        (true, Ok(_)) => {}
        (false, Err(e)) => assert_eq!(
            e.kind(),
            io::ErrorKind::PermissionDenied,
            "the kernel refused AF_PACKET, but wz reported {e:?} rather than a permission error"
        ),
        (true, Err(e)) => {
            panic!("the kernel grants AF_PACKET but wz's open failed on {DEFAULT_INTERFACE}: {e}")
        }
        (false, Ok(_)) => {
            panic!("wz opened an AF_PACKET socket the kernel refuses to a bare `socket()` call")
        }
    }
}
