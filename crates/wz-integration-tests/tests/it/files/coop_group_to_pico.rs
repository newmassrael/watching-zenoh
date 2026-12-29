// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What the legs whose wz end is a member of a UDP multicast group beside a zenoh-pico peer
//! share: a peer of the zenoh API on the cooperative engine that listens on the group alone, and
//! a zenoh-pico example program run as a peer on the same group.
//!
//! Both upstreams admit a member from its JOIN only when its protocol version, its two
//! resolutions and its batch size are their own
//! (`vendor/zenoh-pico/src/transport/multicast/rx.c` @ `(msg->_batch_size != Z_BATCH_MULTICAST_SIZE)) {`).
//! The wz member states pico's multicast batch, since zenoh's default on a group (8,192) is not pico's
//! (2,048); the resolutions are zenoh's defaults, which are pico's.
//!
//! Multicast routing depends on the host, so these legs are `#[ignore]` and run in Layer M.
//! pico's multicast peer needs an explicit `#iface=`: both members name the interface the
//! kernel routes the group through, so they meet on one link.

use wz_integration_tests::common::{
    group_route_iface, PICO_BATCH_MULTICAST_SIZE, ZENOH_MULTICAST_GROUP,
};
use zenoh::{Config, Session, Wait};

use super::coop_peer_to_pico::{pico_program, PicoProgram};
use wz_integration_tests::common::Door;

/// How often the wz member beacons, in milliseconds: well under a leg's wait, where zenoh's
/// default (2,500) would be most of it.
const JOIN_INTERVAL_MS: u64 = 100;

/// The zenoh multicast group on `port`, on the interface the kernel routes the group through.
pub(super) fn group_locator(port: u16) -> String {
    let iface = group_route_iface(ZENOH_MULTICAST_GROUP);
    format!("udp/{ZENOH_MULTICAST_GROUP}:{port}#iface={iface}")
}

/// A peer that listens on the group `locator` alone, looks for nobody by scouting, and
/// advertises the lease `lease_ms` in its beacons.
pub(super) fn group_member(locator: &str, lease_ms: u64) -> Session {
    let config = Config::from_json5(&format!(
        r#"{{ mode: "peer",
              listen: {{ endpoints: ["{locator}"] }},
              transport: {{
                  link: {{ tx: {{ batch_size: {PICO_BATCH_MULTICAST_SIZE}, lease: {lease_ms} }} }},
                  multicast: {{ join_interval: {JOIN_INTERVAL_MS} }} }},
              scouting: {{ multicast: {{ enabled: false }} }} }}"#
    ))
    .expect("a configuration zenoh reads");
    zenoh::open(config)
        .wait()
        .expect("the wz member opens on the group")
}

/// The pico example `program` as a peer on the group `locator`, with its own options `more`,
/// once it printed `ready`.
pub(super) fn pico_member(
    program: &'static str,
    locator: &str,
    more: &[&str],
    ready: &str,
) -> PicoProgram {
    let mut args = vec!["-l", locator, "-m", "peer"];
    args.extend_from_slice(more);
    pico_program(program, &args, Door::ItsOwn, ready)
}
