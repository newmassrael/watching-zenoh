// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! How fast a live tap reads what an interface carries, and how much of it the kernel dropped:
//!
//! ```text
//! cargo bench -p wz-packet-socket --features tap --bench live_tap_rate -- lo 20000
//! ```
//!
//! reads that many packets of the interface, which another program sends, and prints the packets a
//! second from the first of them on, the kernel's drops and the buffer it granted. It judges
//! nothing: the figure is the host's. Needs `CAP_NET_RAW`.

#[cfg(target_os = "linux")]
fn main() {
    use std::time::Instant;

    use wz_capture::Dissection;
    use wz_packet_socket::live_capture::{pump, LiveTap};

    // `cargo bench` adds `--bench` to what it was given.
    let mut asked = std::env::args()
        .skip(1)
        .filter(|arg| !arg.starts_with("--"));
    let (Some(interface), Some(packets)) = (asked.next(), asked.next()) else {
        println!("usage: live_tap_rate <interface> <packets>");
        return;
    };
    let packets: usize = packets.parse().expect("a count of packets");
    let mut tap = LiveTap::open(&interface).expect("CAP_NET_RAW and the interface");
    let mut into = Dissection::new();
    let mut read = 0;
    while read == 0 {
        read = pump(&mut tap, &mut into, 1).expect("the first packet");
    }
    let started = Instant::now();
    while read < packets {
        read += pump(&mut tap, &mut into, packets - read).expect("the packets");
    }
    let elapsed = started.elapsed();
    let stats = tap.take_stats().expect("the counters");
    let granted = tap.recv_buffer_bytes().expect("its buffer");
    println!(
        "live tap: read {read} of {interface} in {elapsed:?}, {:.0} pkt/s; kernel received {} \
         dropped {} (rcvbuf granted {granted} of {} asked)",
        read as f64 / elapsed.as_secs_f64(),
        stats.received,
        stats.dropped,
        LiveTap::DEFAULT_RECV_BUFFER
    );
}

#[cfg(not(target_os = "linux"))]
fn main() {}
