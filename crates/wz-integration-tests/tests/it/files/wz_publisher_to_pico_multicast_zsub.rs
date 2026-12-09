// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! FOREIGN-INTEROP multicast JOIN + Push, wz -> pico: a watching-zenoh peer on a UDP multicast
//! group announces itself with its JOIN beacon and puts on the group, and a zenoh-pico
//! `z_sub -m peer` on the same group admits it from that JOIN and decodes the Push into its
//! subscriber's received line, byte-exact.
//!
//! The reverse direction, a pico publisher heard by a wz subscriber, is
//! `wz_subscriber_from_pico_multicast`.
//!
//! ## JOIN admission is proven by the delivery
//!
//! zenoh-pico drops a `T_MID_FRAME` from a member it has not first admitted from a JOIN whose
//! version, resolutions and batch size are its own
//! (`vendor/zenoh-pico/src/transport/multicast/rx.c` @ `(msg->_batch_size != Z_BATCH_MULTICAST_SIZE)) {`),
//! so pico's received line is itself the proof that pico parsed and admitted wz's JOIN
//! (`coop_group_to_pico` states the batch it needs).
//!
//! ## Why the put is made again
//!
//! A put pico reads before it has admitted wz's beacon is dropped with no retransmit, so the
//! same put is made every tenth of a second until pico prints it, rather than racing the
//! admission.

use std::thread::sleep;
use std::time::{Duration, Instant};
use wz_codegen_build::{enter_network, libtest_name, NetworkRun};

use zenoh::Wait;

use super::coop_group_to_pico::{group_locator, group_member, pico_member};
use super::coop_peer_to_pico::DECLARED;

/// A port of the zenoh group no other multicast leg uses, so the legs of Layer M never share a
/// group.
const PORT: u16 = 7457;
const PUBLISH_KEY: &str = "demo/mc/interop";
/// pico subscribes a wildcard, so its local matcher takes the literal key the wz put carries.
const SUB_KEY: &str = "demo/mc/**";
/// A shell-safe payload that appears in pico's received line only if the Push was decoded
/// byte-exact.
const PAYLOAD: &str = "WZ-MCAST-JOIN-INTEROP";
/// The lease the wz member advertises, in milliseconds: zenoh's default.
const LEASE_MS: u64 = 10_000;
/// How long pico is given to admit wz and print its put: a guard against a hang, never a
/// verdict.
const STALL: Duration = Duration::from_secs(12);

// wz-proves: transport-multicast wz->pico
// wz-proves: session-multicast wz->pico partial
// wz-proves: codec-join wz->pico
// wz-proves: codec-frame wz->pico
// wz-proves: codec-push wz->pico
// wz-proves: pubsub-put wz->pico
// wz-proves: keyexpr-literal wz->pico
// wz-proves: transport-link-udp wz->pico
#[test]
#[ignore = "binary-dep multicast e2e (zenoh-pico CLI z_sub); Layer M runs via --ignored"]
fn wz_publisher_reaches_pico_multicast_zsub() {
    if enter_network(
        "multicast-loopback",
        &libtest_name!(wz_publisher_reaches_pico_multicast_zsub),
        &[wz_codegen_build::ZENOH_PICO_FIXTURE],
    ) == NetworkRun::RanInChild
    {
        return;
    }
    let locator = group_locator(PORT);
    let mut pico = pico_member("z_sub", &locator, &["-k", SUB_KEY], DECLARED);
    let wz = group_member(&locator, LEASE_MS);

    let until = Instant::now() + STALL;
    let captured = loop {
        wz.put(PUBLISH_KEY, PAYLOAD)
            .wait()
            .expect("the wz member puts on the group");
        sleep(Duration::from_millis(100));
        let captured = pico.captured();
        if captured.contains(PAYLOAD) {
            break captured;
        }
        assert!(
            Instant::now() < until,
            "z_sub did not receive wz's multicast Push (payload '{PAYLOAD}') within {STALL:?} on \
             {locator}: wz's JOIN was not admitted by pico, or the Frame did not decode.\n\
             --- captured z_sub ---\n{captured}"
        );
    };

    // Each part asserted on its own, so a regression names the one that is wrong.
    assert!(
        captured.contains(">> [Subscriber] Received"),
        "z_sub printed the payload but not its received line.\n--- captured ---\n{captured}"
    );
    assert!(
        captured.contains(PUBLISH_KEY),
        "z_sub received the Push but not on the key '{PUBLISH_KEY}'.\n--- captured ---\n{captured}"
    );
    wz.close().wait().expect("the wz member closes");
}
