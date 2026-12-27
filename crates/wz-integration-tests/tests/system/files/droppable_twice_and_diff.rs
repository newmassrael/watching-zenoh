// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! `droppable` -- whether a best-effort put whose congestion control blocks is dropped when its
//! link has no room, read off each original and off wz in that original's place. A client dials
//! this test and makes a burst of such puts, more than the kernel keeps of a link nobody reads;
//! this test reads nothing until the burst ended or its thread waits, then reads the link to the
//! put made after the burst and counts. Each wz arm is held to whether its original's burst came
//! whole, and to whether that put came behind it: a link that is ended while the burst waits loses
//! puts too, and is no drop. No count is written here: each original's run is the expected value.
//!
//! zenoh drops a best-effort message whatever its congestion control
//! (`commons/zenoh-protocol/src/network/mod.rs` @
//! `!self.is_reliable() || self.congestion_control() == CongestionControl::Drop`); zenoh-pico reads
//! the congestion control alone and a blocking put waits for its link
//! (`vendor/zenoh-pico/src/transport/common/tx.c` @
//! `ret = _z_transport_tx_mutex_lock(ztc, cong_ctrl == Z_CONGESTION_CONTROL_BLOCK);`).
//!
//! ## Why a client
//!
//! zenoh-pico's rule holds of its client alone. Its peer makes the socket of each link one that
//! does not block (`vendor/zenoh-pico/src/transport/manager.c` @
//! `ret = _z_socket_set_blocking(&socket, false);`) and reads no answer of a write to one
//! (`vendor/zenoh-pico/src/transport/common/tx.c` @
//! `_z_link_send_wbuf(ztc->_link, &ztc->_wbuf, &curr_peer->_socket);`), so there a put of either
//! congestion control is lost and answered as sent.
//!
//! ## Why no read here waits for ever
//!
//! The put after the burst is reliable and blocks, so a library either writes it or ends the
//! link, and one that refuses it ends the program, whose end is the link's.
//!
//! ## The oracles are build products
//!
//! `libzenohpico.so` and the zenoh-c library are the `zenoh-pico` and `zenoh-c` test fixtures,
//! so the row belongs to Layer C1cc.

use std::fs::read_to_string;
use std::io::{BufReader, Read};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::path::Path;

use wz_host_test_support::stall::until;
use wz_integration_tests::tcp_queues::{Held, TABLE};
use wz_session_core::inbound::{parse_inbound, InboundFrame};
use wz_session_core::network_message::{parse_frame_payload, NetworkMessage};

use super::four_libraries::{on_each, Running};
use super::one_dialled_peer::session_of;

/// The payload of one put.
const PAYLOAD: usize = 500;

/// The receive buffer of this test's end, which the kernel doubles.
const RECEIVES: usize = 4096;

/// The pico publisher: a client of `argv[1]` that makes `argv[2]` best-effort, blocking puts and
/// then one that is reliable.
const PICO_PUBLISHER: &str = r#"
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <zenoh-pico.h>

#if !defined(Z_FEATURE_UNSTABLE_API)
#error "a put's reliability is stated under Z_FEATURE_UNSTABLE_API"
#endif

static int put(const z_loaned_session_t *session, const char *key, z_reliability_t reliability) {
    static uint8_t payload[500];
    z_view_keyexpr_t ke;
    z_view_keyexpr_from_str(&ke, key);
    z_put_options_t opts;
    z_put_options_default(&opts);
    opts.reliability = reliability;
    opts.congestion_control = Z_CONGESTION_CONTROL_BLOCK;
    z_owned_bytes_t bytes;
    z_bytes_copy_from_buf(&bytes, payload, sizeof payload);
    return z_put(session, z_loan(ke), z_move(bytes), &opts);
}

int main(int argc, char **argv) {
    setvbuf(stdout, NULL, _IONBF, 0);
    if (argc < 3) return 2;
    int burst = atoi(argv[2]);
    z_owned_config_t config;
    z_config_default(&config);
    zp_config_insert(z_loan_mut(config), Z_CONFIG_MODE_KEY, "client");
    zp_config_insert(z_loan_mut(config), Z_CONFIG_CONNECT_KEY, argv[1]);
    z_owned_session_t s;
    if (z_open(&s, z_move(config), NULL) < 0) return 1;
    int failed = 0;
    for (int i = 0; i < burst; i++) {
        if (put(z_loan(s), "demo/drop", Z_RELIABILITY_BEST_EFFORT) < 0) failed++;
    }
    printf("published %d failed %d\n", burst, failed);
    if (put(z_loan(s), "demo/end", Z_RELIABILITY_RELIABLE) < 0) return 1;
    getchar();
    return 0;
}
"#;

/// The zenoh-c publisher: the pico one's twin in zenoh-c's interface.
const ZENOH_C_PUBLISHER: &str = r#"
#define _GNU_SOURCE
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include "zenoh.h"

#if !defined(Z_FEATURE_UNSTABLE_API)
#error "a put's reliability is stated under Z_FEATURE_UNSTABLE_API"
#endif

static int put(const z_loaned_session_t *session, const char *key, z_reliability_t reliability) {
    static uint8_t payload[500];
    z_view_keyexpr_t ke;
    z_view_keyexpr_from_str(&ke, key);
    z_put_options_t opts;
    z_put_options_default(&opts);
    opts.reliability = reliability;
    opts.congestion_control = Z_CONGESTION_CONTROL_BLOCK;
    z_owned_bytes_t bytes;
    z_bytes_copy_from_buf(&bytes, payload, sizeof payload);
    return z_put(session, z_loan(ke), z_move(bytes), &opts);
}

int main(int argc, char **argv) {
    setvbuf(stdout, NULL, _IONBF, 0);
    if (argc < 3) return 2;
    int burst = atoi(argv[2]);
    z_owned_config_t config;
    z_config_default(&config);
    char endpoints[160];
    snprintf(endpoints, sizeof endpoints, "[\"%s\"]", argv[1]);
    zc_config_insert_json5(z_loan_mut(config), "mode", "\"client\"");
    zc_config_insert_json5(z_loan_mut(config), "scouting/multicast/enabled", "false");
    zc_config_insert_json5(z_loan_mut(config), "connect/endpoints", endpoints);
    z_owned_session_t s;
    if (z_open(&s, z_move(config), NULL) < 0) return 1;
    int failed = 0;
    for (int i = 0; i < burst; i++) {
        if (put(z_loan(s), "demo/drop", Z_RELIABILITY_BEST_EFFORT) < 0) failed++;
    }
    printf("published %d failed %d\n", burst, failed);
    if (put(z_loan(s), "demo/end", Z_RELIABILITY_RELIABLE) < 0) return 1;
    getchar();
    return 0;
}
"#;

/// How many puts the burst holds: four times the octets the kernel keeps of one link to send, so a
/// burst that is kept whole waits for this test's reads.
fn burst() -> usize {
    let limits = read_to_string("/proc/sys/net/ipv4/tcp_wmem").expect("the kernel's limits");
    let most = limits.split_whitespace().nth(2).expect("a third limit");
    4 * most.parse::<usize>().expect("a number of octets") / PAYLOAD
}

/// Whether the thread of `pid` that runs its `main`, which makes the puts, sleeps while octets it
/// wrote from `from` are not taken at `to`.
fn waits_for_room(pid: u32, from: SocketAddr, to: SocketAddr) -> bool {
    let table = read_to_string(TABLE).expect("the table of the sockets");
    let held = Held::of(&table, from, to);
    let stat = read_to_string(format!("/proc/{pid}/task/{pid}/stat")).expect("the main thread");
    // The state follows the program's name, which stands in parentheses and may hold any octet.
    let (_, state) = stat.rsplit_once(") ").expect("a name in parentheses");
    held.unacknowledged > Some(0) && held.unread > Some(0) && state.starts_with('S')
}

/// What this test read of one publisher's link.
struct Came {
    /// The burst's puts, up to the put that follows them or the link's end.
    burst: usize,
    /// Whether the put that follows them came, so the link outlived the burst.
    followed: bool,
}

/// What arrives on `link` up to the put that follows the burst, or to its end.
fn arrived(link: TcpStream) -> Came {
    let mut link = BufReader::new(link);
    let mut count = 0;
    loop {
        let mut len = [0; 2];
        if link.read_exact(&mut len).is_err() {
            return Came {
                burst: count,
                followed: false,
            };
        }
        let mut message = vec![0; usize::from(u16::from_le_bytes(len))];
        if link.read_exact(&mut message).is_err() {
            return Came {
                burst: count,
                followed: false,
            };
        }
        let Ok(InboundFrame::Frame { payload, .. }) = parse_inbound(&message) else {
            continue;
        };
        let puts = parse_frame_payload(&payload)
            .expect("the records of a Frame")
            .into_iter()
            .filter(|record| matches!(record, NetworkMessage::Push(_)))
            .count();
        if payload.windows(8).any(|octets| octets == b"demo/end") {
            return Came {
                burst: count + puts - 1,
                followed: true,
            };
        }
        count += puts;
    }
}

/// Whether the whole burst of `publisher` reaches this test, which reads nothing until the burst
/// has ended or, where `or_waits`, its thread waits for room; and what is said of it: the count and
/// what the program printed. The put made after the burst comes behind it from every publisher.
fn whole(publisher: &Path, burst: usize, or_waits: bool) -> (bool, String) {
    let listener = TcpListener::bind("127.0.0.1:0").expect("a listener of the kernel's port");
    // Before the dial: a connection takes its window from the listener's buffer.
    socket2::SockRef::from(&listener)
        .set_recv_buffer_size(RECEIVES)
        .expect("a small receive buffer");
    let address = listener.local_addr().expect("the port the kernel chose");
    let mut publisher = Running::of(publisher, &[format!("tcp/{address}"), burst.to_string()]);
    let link = session_of(publisher.child(), &listener)
        .unwrap_or_else(|status| publisher.fail(&format!("ended ({status}) and never dialled")));
    let from = link.peer_addr().expect("the program's end");
    let pid = publisher.child().id();
    until("the burst's end, or its wait for room", || {
        publisher.printed().contains("published ")
            || publisher.has_ended()
            || or_waits && waits_for_room(pid, from, address)
    });
    let came = arrived(link);
    publisher.let_go();
    let printed = publisher.its_end();
    assert!(
        printed.contains("published "),
        "the publisher ended within its burst:\n{printed}"
    );
    let said = format!("{} of {burst} came:\n{printed}", came.burst);
    assert!(
        came.followed,
        "the link ended before the put behind the burst, so what is missing was not dropped: {said}"
    );
    (came.burst == burst, said)
}

/// Each wz arm drops a best-effort put that blocks as its original does: under the pico interface
/// the burst waits for room and comes whole, under zenoh-c's the puts that find no room are
/// dropped, and under both the link outlives the burst. Turned red by a session whose `droppable`
/// policy is read otherwise than its value says (`Droppable::drops`): a best-effort put that waits
/// where its original drops it ends the link once its wait is over.
// wz-proves: none -- grades a stalled burst's delivery of both wz interfaces against both originals
#[test]
#[ignore = "cc-compiles a publisher against both pico and both zenoh-c libraries and reads nothing \
            of its burst until the link is full; run by run-ci Layer C1cc"]
fn a_best_effort_put_that_blocks_is_dropped_as_its_original_drops_it_on_wz_and_on_the_original() {
    let dir = tempfile::tempdir().expect("tempdir");
    let on = on_each(dir.path(), PICO_PUBLISHER, ZENOH_C_PUBLISHER);
    let burst = burst();

    let (pico, pico_said) = whole(&on.zenoh_pico, burst, true);
    let (zenoh_c, zenoh_c_said) = whole(&on.zenoh_c, burst, false);
    assert_ne!(
        pico, zenoh_c,
        "the two originals delivered the burst alike, so this row tells nothing apart:\n\
         --- zenoh-pico ---\n{pico_said}\n--- zenoh-c ---\n{zenoh_c_said}"
    );
    let (wz_pico, said) = whole(&on.wz_pico, burst, true);
    assert_eq!(
        wz_pico, pico,
        "--- wz's pico library ---\n{said}\n--- zenoh-pico ---\n{pico_said}"
    );
    let (wz_zenoh_c, said) = whole(&on.wz_zenoh_c, burst, false);
    assert_eq!(
        wz_zenoh_c, zenoh_c,
        "--- wz's zenoh-c library ---\n{said}\n--- zenoh-c ---\n{zenoh_c_said}"
    );
}
