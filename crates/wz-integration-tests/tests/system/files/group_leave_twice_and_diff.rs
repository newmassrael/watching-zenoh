// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! Whether a member leaving a multicast group tells the group with a Close, read off the group
//! of each original and of wz in that original's place. A peer joins a group on loopback, is heard
//! there and closes; this test is the group's other member and reads every datagram. The pico
//! member is compiled once against the real zenoh-pico and once against `wz-capi-pico`, the
//! zenoh-c one once against the real zenoh-c and once against `wz-capi-c`.
//!
//! zenoh tells the group it leaves (`io/zenoh-transport/src/multicast/transport.rs` @
//! `pipeline.push_transport_message(msg, Priority::Background);`); zenoh-pico's close writes
//! nothing (`vendor/zenoh-pico/src/session/utils.c` @ `z_result_t _z_session_close(_z_session_t *zn) {`),
//! which leaves the group holding the member until its lease runs out. That is a defect wz does not
//! follow, on a group as on a link (`pico_close_told_twice_and_diff`): both of its libraries tell.
//!
//! No wait here is judged by a time. The member leaves once this test has heard it, and what it
//! said as it left is read to a datagram this test sends after the member's program has ended.
//!
//! ## The oracles are build products
//!
//! `libzenohpico.so` and the zenoh-c library are the `zenoh-pico` and `zenoh-c` test fixtures,
//! so the row belongs to Layer C1cc.

use std::io::ErrorKind;
use std::net::{Ipv4Addr, SocketAddrV4, UdpSocket};
use std::path::Path;

use wz_host_test_support::loopback_group::loopback_group;
use wz_host_test_support::stall::until;
use wz_integration_tests::two_libraries::{each_its_own, Answer, JudgedCell};
use wz_session_core::inbound::{parse_inbound_consuming, InboundFrame};

use super::four_libraries::{on_each, Running};

/// The group the members join.
const GROUP: Ipv4Addr = Ipv4Addr::new(224, 0, 0, 224);

/// What this test sends the group once a member's program has ended.
const AFTER_IT: &[u8] = b"after the member";

/// The pico member: a peer that joins the group at `argv[1]` and leaves it once its input ends.
const PICO_MEMBER: &str = r#"
#include <stdio.h>
#include <zenoh-pico.h>

int main(int argc, char **argv) {
    setvbuf(stdout, NULL, _IONBF, 0);
    if (argc < 2) return 2;
    z_owned_config_t config;
    z_config_default(&config);
    zp_config_insert(z_loan_mut(config), Z_CONFIG_MODE_KEY, "peer");
    zp_config_insert(z_loan_mut(config), Z_CONFIG_LISTEN_KEY, argv[1]);
    z_owned_session_t s;
    z_result_t opened = z_open(&s, z_move(config), NULL);
    printf("member open=%d\n", (int)opened);
    if (opened < 0) return 1;
    getchar();
    z_drop(z_move(s));
    printf("member closed\n");
    return 0;
}
"#;

/// The zenoh-c member: the pico one's twin in zenoh-c's interface.
const ZENOH_C_MEMBER: &str = r#"
#define _GNU_SOURCE
#include <stdio.h>
#include "zenoh.h"

int main(int argc, char **argv) {
    setvbuf(stdout, NULL, _IONBF, 0);
    if (argc < 2) return 2;
    z_owned_config_t config;
    z_config_default(&config);
    char endpoints[160];
    snprintf(endpoints, sizeof endpoints, "[\"%s\"]", argv[1]);
    zc_config_insert_json5(z_loan_mut(config), "mode", "\"peer\"");
    zc_config_insert_json5(z_loan_mut(config), "scouting/multicast/enabled", "false");
    zc_config_insert_json5(z_loan_mut(config), "listen/endpoints", endpoints);
    z_owned_session_t s;
    z_result_t opened = z_open(&s, z_move(config), NULL);
    printf("member open=%d\n", (int)opened);
    if (opened < 0) return 1;
    getchar();
    z_drop(z_move(s));
    printf("member closed\n");
    return 0;
}
"#;

/// The next datagram of `group`, or none yet.
fn heard(group: &UdpSocket) -> Option<Vec<u8>> {
    let mut datagram = vec![0u8; 65_535];
    match group.recv_from(&mut datagram) {
        Ok((len, _)) => {
            datagram.truncate(len);
            Some(datagram)
        }
        Err(why) if why.kind() == ErrorKind::WouldBlock => None,
        Err(why) => panic!("the group does not read: {why}"),
    }
}

/// Whether `datagram` carries a Close, among the messages of its batch.
fn carries_a_close(datagram: &[u8]) -> bool {
    let mut rest = datagram;
    while let Ok((message, taken)) = parse_inbound_consuming(rest) {
        if matches!(message, InboundFrame::Close { .. }) {
            return true;
        }
        rest = &rest[taken..];
        if taken == 0 || rest.is_empty() {
            break;
        }
    }
    false
}

/// Whether `member`, run in `group` until this test has heard it, tells the group that it leaves;
/// and what its program printed.
fn told(member: &Path, group: &UdpSocket) -> (bool, String) {
    let port = group.local_addr().expect("the group's port").port();
    let mut member = Running::of(member, &[format!("udp/{GROUP}:{port}#iface=lo")]);
    let first = until("the member's first datagram, or its end", || {
        // Asked before the group is read: what an ended program said is all there.
        let ended = member.has_ended();
        heard(group).map(Some).or(ended.then_some(None))
    });
    let mut said = vec![first.unwrap_or_else(|| member.fail("ended and said nothing"))];
    member.let_go();
    let printed = member.its_end();
    assert!(
        printed.contains("member closed"),
        "the member did not close:\n{printed}"
    );
    let last = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).expect("a socket");
    last.send_to(AFTER_IT, SocketAddrV4::new(GROUP, port))
        .expect("the host sends to the group");
    loop {
        let datagram = until("the datagram sent after the member", || heard(group));
        if datagram == AFTER_IT {
            break;
        }
        said.push(datagram);
    }
    (said.iter().any(|one| carries_a_close(one)), printed)
}

/// zenoh-c and both of wz's libraries tell the group a member leaves, and zenoh-pico says nothing.
/// Turned red by a group's stop that writes no Close (`GroupStep::begin`), and by either original
/// answering as the other.
// wz-proves: none -- grades a group's leave of both wz interfaces against both originals
#[test]
#[ignore = "cc-compiles a group member against both pico and both zenoh-c libraries and reads \
            the group it leaves; run by run-ci Layer C1cc"]
fn a_member_leaving_tells_its_group_on_wz_and_on_the_original_that_does() {
    let dir = tempfile::tempdir().expect("tempdir");
    let on = on_each(dir.path(), PICO_MEMBER, ZENOH_C_MEMBER);
    let group = loopback_group(GROUP);

    for member in [&on.zenoh_c, &on.wz_zenoh_c] {
        let (tells, printed) = told(member, &group);
        assert!(tells, "{}:\n{printed}", member.display());
    }
    let (pico, pico_printed) = told(&on.zenoh_pico, &group);
    let (wz_pico, wz_pico_printed) = told(&on.wz_pico, &group);
    eprintln!("--- zenoh-pico ---\n{pico_printed}\n--- wz pico ---\n{wz_pico_printed}");
    each_its_own(
        &[JudgedCell::named("z_close 0 scene-told-peer")],
        Answer {
            said: pico,
            own: false,
        },
        Answer {
            said: wz_pico,
            own: true,
        },
    );
}
