// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What a datagram link loses, and who loses it. A UDP link takes each frame whole and at once
//! and nothing on the way tells its sender of a frame its receiver's socket had no room for: the
//! receiver's stack drops it and counts it on that socket. The reliable channel numbers its
//! frames and retransmits none: upstream's receiver takes any number ahead of the last as the
//! next (`io/zenoh-transport/src/common/seq_num.rs` @ `if (gap != 0) && ((gap & !(self.mask >> 1)) == 0) {`)
//! and has no recovery (@ `once reliability is implemented`), and zenoh-pico's ensures only
//! that numbers rise (`vendor/zenoh-pico/src/transport/unicast/rx.c` @
//! `monotonic SNs are ensured`). The receiver reads the drop as numbers missing and admits what
//! follows them. Upstream states the link unreliable for it
//! (`io/zenoh-links/zenoh-link-udp/src/lib.rs` @ `const IS_RELIABLE: bool = false;`), as the
//! link kind does here.

use std::time::{Duration, Instant};

use wz_capi_port::{FilteredPut, FilteredWrite};
use wz_session_core::publish_options::PublishOptions;

use super::DoorPut;
use super::{open, way_on_host, CatchAll, Router};

/// The datagrams the host's stack dropped on the loopback socket bound to `port`, for want of
/// room in its receive buffer: the last column of its row of `/proc/net/udp`.
fn socket_drops(port: u16) -> u64 {
    let local = format!("0100007F:{port:04X}");
    let table = std::fs::read_to_string("/proc/net/udp").expect("the host states its sockets");
    table
        .lines()
        .skip(1)
        .find_map(|row| {
            let mut columns = row.split_whitespace();
            (columns.nth(1) == Some(local.as_str()))
                .then(|| columns.last().and_then(|drops| drops.parse().ok()))
                .flatten()
        })
        .expect("the router's socket has a row")
}

/// How many puts overflow a receive buffer of the size a socket is given unasked, as the router's
/// is, whatever each costs it: a datagram takes more of the buffer than its bytes, so one in 256
/// bytes of it is a bound. Read off a socket of the test's own, since a network namespace that is
/// not the host's first shows none of the host's `/proc/sys/net/core`.
fn overflowing_puts() -> usize {
    use std::os::fd::AsRawFd;
    let socket = std::net::UdpSocket::bind("127.0.0.1:0").expect("a loopback socket");
    let mut buffer: libc::c_int = 0;
    let mut len =
        libc::socklen_t::try_from(core::mem::size_of::<libc::c_int>()).expect("an int's size");
    // SAFETY: the descriptor is the open socket's, and `buffer` and `len` are an int and its size,
    // which the call writes within.
    let read = unsafe {
        libc::getsockopt(
            socket.as_raw_fd(),
            libc::SOL_SOCKET,
            libc::SO_RCVBUF,
            (&mut buffer as *mut libc::c_int).cast(),
            &mut len,
        )
    };
    assert_eq!(read, 0, "{}", std::io::Error::last_os_error());
    usize::try_from(buffer).expect("a byte count") / 256 + 1_000
}

/// Puts the router reads none of while it is held fill its socket's receive buffer, and what the
/// buffer has no room for is lost there: each put is answered sent, the router hears every one
/// its socket kept, and what it did not hear is what the host's stack counts dropped on that
/// socket, the same count as the numbers missing on the reliable channel between the last put
/// before and the first after. The router's session admits the frames past the missing numbers,
/// as upstream's does, and keeps the link: a put after the loss reaches it. The CONTROL is the
/// stack's count rising: the buffer did overflow. Turned red by a put lost in the session (heard
/// and dropped falling short of sent), by a frame the session sent twice or under a number of
/// its own (the missing numbers and the drops differing), or by a gap that ends the link.
#[test]
fn a_datagram_links_loss_is_what_its_receivers_socket_dropped() {
    let router = Router::start(CatchAll::None);
    let engine = open(&router);
    let params = PublishOptions::put()
        .plain_put_params()
        .expect("a plain put");
    let (_hold, filter) = way_on_host(&engine, &router, "demo/x", params);
    let put = || {
        assert_eq!(
            engine.put_as_door(
                filter,
                b"v",
                FilteredWrite::Bare(
                    crate::tests::facts_of(wz_session_core::publish_options::QosLevels::of_plain(
                        &params
                    )),
                    wz_session_core::publish_options::WriteOwn::NONE
                )
            ),
            FilteredPut::Sent(Ok(0)),
            "a put is answered sent"
        );
    };
    let heard = || router.seen(|s| s.push_sns.len());
    let dropped_before = socket_drops(router.port);
    let dropped = || socket_drops(router.port) - dropped_before;
    // Heard and dropped, between them, reach `want`: the socket holds none of them unread.
    let settled = |want: usize, what: &str| {
        let deadline = Instant::now() + Duration::from_secs(10);
        while heard() as u64 + dropped() < want as u64 {
            assert!(
                Instant::now() < deadline,
                "timed out waiting for {what}: {} heard and {} dropped of {want} sent",
                heard(),
                dropped()
            );
            std::thread::sleep(Duration::from_millis(1));
        }
    };
    put();
    settled(1, "the first put");
    assert_eq!(dropped(), 0, "a socket with room drops nothing");
    let puts = overflowing_puts();
    {
        // The router records what it hears under this lock, so it reads nothing more of its
        // socket until the lock is let go.
        let _held = router.seen.lock().unwrap();
        for _ in 0..puts {
            put();
        }
    }
    settled(1 + puts, "the burst to be read or dropped");
    let lost = dropped();
    assert!(
        lost > 0,
        "CONTROL: the burst overflowed the router's socket"
    );
    assert_eq!(
        heard() as u64 + lost,
        1 + puts as u64,
        "every put is heard or dropped by the socket, none more"
    );
    put();
    settled(2 + puts, "the put after the loss");
    assert_eq!(dropped(), lost, "a socket read to its end has room again");
    let (first, after, numbered) = router.seen(|s| {
        let sns = &s.push_sns;
        (sns[0], sns[sns.len() - 1], sns.len() as u64)
    });
    assert_eq!(
        after - first + 1 - numbered,
        lost,
        "the numbers missing on the reliable channel are the datagrams the socket dropped"
    );
}
