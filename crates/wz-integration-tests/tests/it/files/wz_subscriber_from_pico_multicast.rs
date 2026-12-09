// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! FOREIGN-INTEROP multicast JOIN + Push, pico -> wz: a zenoh-pico `z_pub -m peer` on a UDP
//! multicast group announces itself with its JOIN beacon and puts on the group, and a
//! watching-zenoh peer on the same group admits it from that JOIN and decodes the Push into a
//! byte-exact sample of its subscriber.
//!
//! The reverse of `wz_publisher_to_pico_multicast_zsub`: together each implementation admits
//! the other's JOIN and decodes the other's Push over a live multicast socket. Both members bind
//! the group's port on one host, which wz's group sockets share as pico's do (`SO_REUSEADDR` and
//! `SO_REUSEPORT`, `vendor/zenoh-pico/src/link/transport/udp/udp_multicast_posix.c`).
//!
//! ## JOIN admission is observed directly
//!
//! wz is the admitting side here, so its admission is read from wz itself: pico is the one
//! multicast transport the wz peer lists (`Session::info().transports()`), a member it admitted
//! only from a JOIN of its own batch and resolutions (`coop_group_to_pico`).
//!
//! ## Why a periodic publisher
//!
//! `z_pub` beacons and puts once a second for `-n` puts, and the wz member is on the group
//! before pico starts: a put that came before wz admitted pico is followed by others, so the leg
//! never races a single admission.

use std::sync::{Arc, Mutex};
use std::thread::sleep;
use std::time::{Duration, Instant};
use wz_codegen_build::{enter_network, libtest_name, NetworkRun};

use zenoh::config::WhatAmI;
use zenoh::Wait;

use super::coop_group_to_pico::{group_locator, group_member, pico_member};
use super::coop_peer_to_pico::DECLARED;

/// A port of the zenoh group no other multicast leg uses.
const PORT: u16 = 7458;
/// The literal key pico's `z_pub` puts on, which the wz subscriber declares.
const KEY: &str = "demo/mc/dialin";
/// pico's `z_pub` sends it as `[%4d] <value>` (`z_pub.c`), so the decoded payload is
/// byte-exact only if this tail survives intact.
const VALUE: &str = "WZ-MCAST-DIALIN";
/// The lease the wz member advertises, in milliseconds: zenoh's default.
const LEASE_MS: u64 = 10_000;
/// How long the wz subscriber is given to hear a put: several of pico's beacons and puts, so a
/// missed first beacon never fails the leg. A guard against a hang, never a verdict.
const STALL: Duration = Duration::from_secs(12);

/// A sample the wz subscriber heard.
#[derive(Clone)]
struct Delivery {
    key: String,
    payload: Vec<u8>,
}

// wz-proves: transport-multicast pico->wz
// wz-proves: session-multicast pico->wz partial
// wz-proves: codec-join pico->wz
// wz-proves: codec-frame pico->wz
// wz-proves: codec-push pico->wz
// wz-proves: pubsub-put pico->wz
// wz-proves: keyexpr-literal pico->wz
// wz-proves: transport-link-udp pico->wz
#[test]
#[ignore = "binary-dep multicast e2e (zenoh-pico CLI z_pub); Layer M runs via --ignored"]
fn wz_subscriber_admits_pico_multicast_push() {
    if enter_network(
        "multicast-loopback",
        &libtest_name!(wz_subscriber_admits_pico_multicast_push),
        &[wz_codegen_build::ZENOH_PICO_FIXTURE],
    ) == NetworkRun::RanInChild
    {
        return;
    }
    let locator = group_locator(PORT);
    let wz = group_member(&locator, LEASE_MS);
    let heard: Arc<Mutex<Vec<Delivery>>> = Arc::default();
    let _subscriber = {
        let heard = heard.clone();
        wz.declare_subscriber(KEY)
            .callback(move |sample| {
                heard.lock().unwrap().push(Delivery {
                    key: sample.key_expr().as_str().to_owned(),
                    payload: sample.payload().to_bytes().into_owned(),
                });
            })
            .wait()
            .expect("the wz member declares its subscriber")
    };
    let mut pico = pico_member(
        "z_pub",
        &locator,
        &["-k", KEY, "-v", VALUE, "-n", "30"],
        DECLARED,
    );

    let until = Instant::now() + STALL;
    let Delivery { key, payload } = loop {
        if let Some(first) = heard.lock().unwrap().first().cloned() {
            break first;
        }
        assert!(
            Instant::now() < until,
            "the wz subscriber decoded no pico multicast Push within {STALL:?} on {locator}: \
             the group was not joined, or pico's JOIN was not admitted.\n\
             --- captured z_pub ---\n{}",
            pico.captured()
        );
        sleep(Duration::from_millis(100));
    };
    assert_eq!(key, KEY, "the delivered key is the one pico put on");
    let payload = String::from_utf8(payload).expect("pico's payload is a C string");
    // Which of pico's puts arrives first after the admission is not fixed, so the index is read
    // from the payload and the whole template is asserted with it.
    let index = payload
        .strip_prefix('[')
        .and_then(|rest| rest.split_once(']'))
        .map(|(index, _)| index)
        .unwrap_or_else(|| panic!("the payload has no `[index]` prefix: {payload:?}"));
    assert_eq!(
        payload,
        format!("[{index}] {VALUE}"),
        "the decoded Push is not byte-exact for pico's `[%4d] <value>` template"
    );

    let members: Vec<WhatAmI> = wz
        .info()
        .transports()
        .wait()
        .filter(|transport| transport.is_multicast())
        .map(|transport| transport.whatami())
        .collect();
    assert_eq!(
        members,
        [WhatAmI::Peer],
        "wz admitted pico's JOIN: pico is the one multicast transport of the wz member"
    );
}
