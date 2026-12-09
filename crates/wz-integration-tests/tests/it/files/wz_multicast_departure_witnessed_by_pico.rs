// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! FOREIGN-INTEROP multicast DEPARTURE: a real zenoh-pico peer adjudicates a watching-zenoh member
//! LEAVING the group, not merely joining it, in both of the ways a member leaves: announced by its
//! Close, and inferred from its silence once its lease ran out.
//!
//! wz sends a multicast Close when it closes and drops a member it no longer hears; read by wz
//! alone, both are agreement and not interoperability. Here pico decodes wz's leaving off a live
//! UDP multicast socket and says, in its own words, that the peer is gone.
//!
//! ## The witness is upstream's own sentence
//!
//! `z_info` declares a transport-events listener and prints `>> [Transport Event] Closed:`
//! followed by `transport{zid=..., is_multicast=true, ...}`. The listener exists only in a pico
//! built with `Z_FEATURE_CONNECTIVITY` (`vendor/zenoh-pico/CMakeLists.txt` defaults it to 0);
//! `scripts/build-zenoh-pico-cli.sh` requests it and installs `z_info`. Without it `z_info` never
//! prints the line it prints once its listeners are declared, and the leg fails on that wait.
//!
//! ## The discriminator is the zid carried across the two events
//!
//! A `Closed:` alone would pass on a pico that logged a departure for any reason, including a
//! peer that was never wz. So the zid is read from the `Opened:` event pico raised when it
//! admitted wz, and the same string is required on the `Closed:` event, with
//! `is_multicast=true` on both. That binds the departure to the peer whose arrival pico
//! adjudicated, with no guess about how pico renders a zid.
//!
//! ## The two departures, and why neither can pass for the other
//!
//! - Announced: the wz member closes, and its Close is pico's Close arm. It advertises a lease
//!   three times the leg's wait, so pico's lease sweep cannot be what satisfies it.
//! - Inferred: the wz member is this test binary started again, killed with `SIGKILL`, so no
//!   Close is ever sent and only pico's sweep
//!   (`vendor/zenoh-pico/src/transport/multicast/lease.c`) can report it. It advertises a short
//!   lease, because reaching the sweep is its subject. Each leg has a port of its own: a member
//!   of the other's group would keep its peer alive, and the inferred leg's subject is silence.

use std::process::{Command, Stdio};
use std::thread::sleep;
use std::time::{Duration, Instant};
use wz_codegen_build::{enter_network, libtest_name, NetworkRun};

use wz_integration_tests::common::ChildGuard;
use zenoh::Wait;

use super::coop_group_to_pico::{group_locator, group_member, pico_member};
use super::coop_peer_to_pico::{PicoProgram, DECLARED};

/// Ports of the zenoh group no other multicast leg uses, one for each leg.
const PORT: u16 = 7461;
const LEASE_PORT: u16 = 7462;

/// How long pico is given to admit wz from its JOIN beacon, many beacons wide.
const ADMIT_BUDGET: Duration = Duration::from_secs(20);
/// How long pico is given to report the departure after wz's Close: generous for one datagram,
/// and well short of [`ANNOUNCED_LEASE_MS`], so the lease cannot satisfy the announced leg.
const DEPART_BUDGET: Duration = Duration::from_secs(10);
/// The lease the announced leg's member advertises, three times [`DEPART_BUDGET`].
const ANNOUNCED_LEASE_MS: u64 = 30_000;
/// The lease the inferred leg's member advertises: short, since its expiry is the subject.
const INFERRED_LEASE_MS: u64 = 2_000;
/// Several sweep periods past the inferred lease: pico's sweep is periodic, not instant.
const LEASE_BUDGET: Duration = Duration::from_secs(20);

/// The variable that makes this binary, started again by the inferred leg, the wz member on the
/// group it names.
const MEMBER_ENV: &str = "WZ_DEPARTURE_MEMBER_GROUP";

/// Pull the zid out of the FIRST `>> [Transport Event] <kind>:` block in a
/// z_info capture.
///
/// Returns the zid exactly as pico rendered it, which is deliberate: this test
/// never needs to know pico's formatting, only that the same peer identity
/// appears on both events.
fn transport_event_zid(captured: &str, kind: &str) -> Option<String> {
    for segment in captured.split(">> [Transport Event] ").skip(1) {
        if !segment.starts_with(kind) {
            continue;
        }
        let at = segment.find("zid=")? + "zid=".len();
        let rest = &segment[at..];
        let end = rest.find([',', '}'])?;
        let zid = rest[..end].trim();
        if !zid.is_empty() {
            return Some(zid.to_string());
        }
    }
    None
}

/// True when a `>> [Transport Event] <kind>:` block names `zid` AND says the
/// transport is multicast. The multicast assertion is not decoration: z_info
/// reports unicast transports through the same callback, so a test that only
/// matched the zid could be satisfied by a completely different link type.
fn has_multicast_event_for(captured: &str, kind: &str, zid: &str) -> bool {
    captured
        .split(">> [Transport Event] ")
        .skip(1)
        .filter(|segment| segment.starts_with(kind))
        .any(|segment| {
            let head = segment.split(">> [").next().unwrap_or(segment);
            head.contains(zid) && head.contains("is_multicast=true")
        })
}

/// The zid pico's `Opened:` event names once pico admitted the wz member on `locator`, the
/// event being on a multicast transport. `member_alive` says whether the member still runs.
fn admitted(
    pico: &mut PicoProgram,
    locator: &str,
    mut member_alive: impl FnMut() -> bool,
) -> String {
    let until = Instant::now() + ADMIT_BUDGET;
    loop {
        let captured = pico.captured();
        if let Some(zid) = transport_event_zid(&captured, "Opened") {
            assert!(
                has_multicast_event_for(&captured, "Opened", &zid),
                "pico raised an Opened event for zid {zid} but not on a MULTICAST transport, \
                 and this leg's subject is the group.\n--- captured z_info ---\n{captured}"
            );
            return zid;
        }
        assert!(
            member_alive(),
            "the wz member on {locator} exited before pico admitted it"
        );
        assert!(
            !pico.ended(Duration::ZERO),
            "z_info exited before admitting wz on {locator}.\n--- captured z_info ---\n{captured}"
        );
        assert!(
            Instant::now() < until,
            "pico raised no Transport Event for wz's JOIN on {locator} within {ADMIT_BUDGET:?}, so \
             there is no admitted peer whose departure could be witnessed.\n\
             --- captured z_info ---\n{captured}"
        );
        sleep(Duration::from_millis(100));
    }
}

/// What pico printed once it reported the departure of `zid` on a multicast transport, within
/// `budget`; `how` says how the member left.
fn departed(pico: &mut PicoProgram, zid: &str, budget: Duration, how: &str) -> String {
    let until = Instant::now() + budget;
    loop {
        let captured = pico.captured();
        if has_multicast_event_for(&captured, "Closed", zid) {
            return captured;
        }
        assert!(
            !pico.ended(Duration::ZERO),
            "z_info exited before reporting wz's departure.\n--- captured z_info ---\n{captured}"
        );
        assert!(
            Instant::now() < until,
            "pico reported no Closed Transport Event for zid {zid} within {budget:?} after {how}.\n\
             --- captured z_info ---\n{captured}"
        );
        sleep(Duration::from_millis(100));
    }
}

// The claims are not marked `partial`: a foreign peer adjudicating the departure is the full
// claim the other proof lines naming `session-multicast` lack.
// wz-proves: session-multicast wz->pico
// wz-proves: transport-multicast wz->pico
// wz-proves: codec-join wz->pico
// wz-proves: codec-close wz->pico
// wz-proves: transport-link-udp wz->pico
#[test]
#[ignore = "binary-dep multicast e2e (zenoh-pico CLI z_info); Layer M runs via --ignored"]
fn pico_witnesses_a_wz_multicast_departure() {
    if enter_network(
        "multicast-loopback",
        &libtest_name!(pico_witnesses_a_wz_multicast_departure),
        &[wz_codegen_build::ZENOH_PICO_FIXTURE],
    ) == NetworkRun::RanInChild
    {
        return;
    }
    let locator = group_locator(PORT);
    let mut pico = pico_member("z_info", &locator, &[], DECLARED);
    let wz = group_member(&locator, ANNOUNCED_LEASE_MS);
    let zid = admitted(&mut pico, &locator, || true);

    wz.close().wait().expect("the wz member closes");
    let captured = departed(
        &mut pico,
        &zid,
        DEPART_BUDGET,
        "the wz member closed, which sends its Close on the group",
    );
    assert!(
        captured.contains(">> [Transport Event] Closed:"),
        "missing the departure witness line.\n--- captured ---\n{captured}"
    );
}

// wz-proves: session-multicast wz->pico
// wz-proves: transport-multicast wz->pico
// wz-proves: codec-join wz->pico
#[test]
#[ignore = "binary-dep multicast e2e (zenoh-pico CLI z_info); Layer M runs via --ignored"]
fn pico_infers_a_wz_multicast_departure_from_silence() {
    if enter_network(
        "multicast-loopback",
        &libtest_name!(pico_infers_a_wz_multicast_departure_from_silence),
        &[wz_codegen_build::ZENOH_PICO_FIXTURE],
    ) == NetworkRun::RanInChild
    {
        return;
    }
    if let Ok(locator) = std::env::var(MEMBER_ENV) {
        member_until_killed(&locator);
    }
    let locator = group_locator(LEASE_PORT);
    let mut pico = pico_member("z_info", &locator, &[], DECLARED);
    let entry =
        wz_integration_tests::libtest_name!(pico_infers_a_wz_multicast_departure_from_silence);
    let mut member = ChildGuard::wrap(
        "wz group member (this test binary, started again)",
        Command::new(std::env::current_exe().expect("the test binary's path"))
            // Named exactly, so the child runs this leg alone.
            .args(["--exact", entry.as_str(), "--ignored", "--nocapture"])
            .env(MEMBER_ENV, &locator)
            .stdout(Stdio::null())
            .stderr(Stdio::inherit())
            .spawn()
            .expect("start the wz member"),
    );
    let zid = admitted(&mut pico, &locator, || {
        !matches!(member.child_mut().try_wait(), Ok(Some(_)))
    });

    // The departure is silence: SIGKILL ends the member's process with nothing sent.
    let _ = member.child_mut().kill();
    let _ = member.child_mut().wait();
    let captured = departed(
        &mut pico,
        &zid,
        LEASE_BUDGET,
        &format!("the wz member went silent, having advertised a {INFERRED_LEASE_MS} ms lease"),
    );
    assert!(
        captured.contains(">> [Transport Event] Closed:"),
        "missing the expiry witness line.\n--- captured ---\n{captured}"
    );
}

/// The inferred leg's member, in the binary it started again: on the group until it is killed.
fn member_until_killed(locator: &str) -> ! {
    let _member = group_member(locator, INFERRED_LEASE_MS);
    loop {
        sleep(Duration::from_secs(60));
    }
}
