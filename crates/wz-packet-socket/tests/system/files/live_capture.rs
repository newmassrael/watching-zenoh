// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The tap over the kernel's own packet socket: whether one opens, that a packet of the interface
//! comes through it with the kernel's instant, and that a tap which fell behind says what the kernel
//! dropped. The last two need `CAP_NET_RAW` and are asked for by name (Layer C1bs):
//!
//! ```text
//! cargo test -p wz-packet-socket --features tap --test wz_packet_socket_system --no-run
//! sudo <the built binary> files::live_capture:: --ignored
//! ```

use std::io;
use std::net::UdpSocket;
use std::sync::{Mutex, MutexGuard, PoisonError};

use wz_capture::Dissection;
use wz_host_test_support::stall;
use wz_packet_socket::live_capture::{pump, LiveTap, PacketSource};

/// The loopback interface, which every tap on it hears whole: held by a test for as long as its own
/// tap is open, so that the packets of one are never what fills the tap of another.
static LOOPBACK: Mutex<()> = Mutex::new(());

fn loopback() -> MutexGuard<'static, ()> {
    LOOPBACK.lock().unwrap_or_else(PoisonError::into_inner)
}

/// A sending socket connected to one the test holds, whose port the kernel chose, and that one.
fn connected() -> (UdpSocket, UdpSocket) {
    let sink = UdpSocket::bind("127.0.0.1:0").expect("a socket to send to");
    let sender = UdpSocket::bind("127.0.0.1:0").expect("a sending socket");
    sender
        .connect(sink.local_addr().expect("its address"))
        .expect("its peer named");
    (sender, sink)
}

/// Opening a tap without `CAP_NET_RAW` fails as a PERMISSION problem.
///
/// Runs everywhere: unprivileged it asserts the errno, privileged it
/// asserts the open succeeds on loopback. Either way the call is exercised,
/// which is what keeps this from being a module nothing ever constructs.
#[test]
fn opening_a_tap_either_works_or_says_it_needs_privilege() {
    match LiveTap::open("lo") {
        Ok(_) => {}
        Err(e) => assert!(
            matches!(
                e.kind(),
                io::ErrorKind::PermissionDenied | io::ErrorKind::NotFound
            ),
            "expected a privilege or interface error, got {e:?}"
        ),
    }
}

/// A packet sent over the interface comes through the tap, whole and with an instant the kernel gave
/// it: a packet without one is refused by the read. Turned red by a tap that asks no timestamp, or
/// that loses the packet's bytes.
#[test]
#[ignore = "needs CAP_NET_RAW; Layer C1bs runs it"]
fn a_real_tap_reads_a_packet_with_a_kernel_timestamp() {
    // The read ends: the probe is sent once the tap is open, and the kernel copies a packet to every
    // tap of the loopback interface before the send returns.
    let _alone = loopback();
    let mut tap = LiveTap::open("lo").expect("CAP_NET_RAW and a loopback interface");
    let (sender, _sink) = connected();
    let probe = b"wz-live-capture-probe";
    sender.send(probe).expect("sent");
    let instant = stall::until("the packet the test sent", || {
        let packet = tap.next_packet().expect("recvmsg")?;
        packet.bytes.ends_with(probe).then_some(packet.ts_millis)
    });
    assert!(instant > 0, "the kernel's instant");
}

/// A tap that is not read while more is sent than its buffer holds says that the kernel dropped
/// some, and hands over every packet the kernel kept: a silent drop is a hole in the capture that
/// reads as the network's. The CONTROL is the same tap before the flood, which dropped none. Turned
/// red by counters read in the wrong order, or by a count of the packets dropped that leaves out
/// what the buffer still holds.
#[test]
#[ignore = "needs CAP_NET_RAW; Layer C1bs runs it"]
fn a_tap_that_fell_behind_says_what_the_kernel_dropped() {
    // Each read ends: it asks for a packet the kernel's own count says is in the tap's buffer.
    let _alone = loopback();
    let mut tap = LiveTap::open("lo").expect("CAP_NET_RAW and a loopback interface");
    let (sender, _sink) = connected();
    let datagram = [0x5a_u8; 1024];
    sender.send(&datagram).expect("sent");
    let kept_up = tap.take_stats().expect("the counters");
    assert!(kept_up.received > 0, "CONTROL: the tap heard the packet");
    assert!(!kept_up.lossy(), "CONTROL: a tap with room dropped none");

    // The kernel charges a buffer with no less than each packet's own bytes.
    let more_than_it_holds = tap.recv_buffer_bytes().expect("its buffer") / datagram.len() + 1;
    for _ in 0..more_than_it_holds {
        sender.send(&datagram).expect("sent");
    }
    let stats = tap.take_stats().expect("the counters");
    assert!(stats.lossy(), "{stats:?}");
    assert!(stats.received > stats.dropped, "{stats:?}");
    let kept = usize::try_from(stats.received - stats.dropped).expect("a count of packets");
    let read = pump(&mut tap, &mut Dissection::new(), kept).expect("the packets kept");
    assert_eq!(read, kept, "{stats:?}");
}
