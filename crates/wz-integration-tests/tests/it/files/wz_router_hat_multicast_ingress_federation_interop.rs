// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! P4 §5.21 router-multicast-faces — CROSS-IMPL validation of the wz router-hat's
//! LOOP-SAFE multicast-ingress -> mesh FEDERATION (I3c, the real-socket proof of
//! I3b's primary-gateway rule for a group that several routers share).
//!
//! I3b (committed R311y197) made a wz `--router-hat` federate a multicast-ingress
//! Push into the unicast linkstate mesh, loop-safe when TWO wz routers share one
//! UDP-multicast group AND are mesh-peered. It first did so by a per-keyexpr
//! Designated-Router (DR) election (seedless HRW over the on-group `whatami=Router`
//! members U self); item 751 replaced the hash with the rule the pin's inter-region
//! filter ends in (`routing_region::is_primary_gateway`): of the on-group routers
//! the LARGEST zid is primary, so exactly ONE on-group router bridges group <->
//! mesh, and none carries a Put that one of them sent. The demo still prints the
//! `(DR)` / `(not DR)` markers asserted below. That is UNIT-proven + IMPL-traced,
//! but the JOIN-whatami -> `router_member_zids` -> snapshot-diff relay ->
//! `set_mcast_group_members` membership chain is only exercised by unit tests that
//! INJECT members directly. I3c closes both: it stands the two-router-shared-group
//! topology up over real sockets and proves the rule converges cross-process +
//! stays loop-safe.
//!
//! Topology (four processes):
//!
//!   pico z_pub -m peer ─┐ UDP mcast 224.0.0.225:7452
//!                       ├─► R1 (--router-hat) ◄── TCP mesh ──► R2 (--router-hat)
//!                       └─►                          │
//!                          (both on the group)       │ TCP (peer mesh)
//!                                                     ▼
//!                                          P (--peer --subscribe, OFF the group,
//!                                             meshed to BOTH R1 and R2)
//!
//! R1 + R2 both `--router-hat`: each draws a DISTINCT random zid (R2883; it
//! was `0x7268 ++ ephemeral listen port` before), so on the shared group neither's RX
//! self-zid gate drops the other's JOIN and the primary-gateway rule has a real
//! 2-member candidate set. R2 `--connect`s R1, so they mesh-peer (both `WhatAmI::Router` ->
//! each in the other's `routers_net`). P is a `--peer` subscriber `--connect`ing
//! BOTH routers; it never joins the multicast group. The group is in each router's
//! south peer region, as its unicast peers are, so neither router relays the Put to
//! P directly (`wz_router_hat_multicast_region_zenohd_interop` pins that against
//! zenohd). P receives it ONLY through the OTHER router: the primary router carries
//! the Put north into the router mesh, and the router that receives it there relays it down
//! into its own peer region, where P is. That is not a router's local client
//! delivery (that reaches only `--key` CLIENT faces), so P firing proves
//! FEDERATION, not the I1/I2 local-delivery path. pico `z_pub -m peer` is a
//! FOREIGN injector.
//!
//! ## What this proves — and what it does NOT (honest scope)
//!
//! - PROVES (a) the JOIN -> member-relay -> primary-gateway chain converges over real
//!   sockets between two wz routers (the leg the I3b unit tests inject past), and
//!   (b) it is LOOP-SAFE: EXACTLY ONE of the two routers federates the group-ingress
//!   Put into the mesh (the deterministic single-bridge witness — assertion C), so
//!   the two-router-shared-group echo zenoh's `WhatAmI::Client` "Quick hack" leaves
//!   undefended cannot occur; and (c) the federated copy crosses the router mesh to
//!   the other router (delivery — assertion D).
//! - The loop-safety is a wz-vs-wz property (two wz ROUTERS, the larger zid primary).
//!   The pico is a `whatami=Peer` INJECTOR — it is filtered OUT of the candidate set
//!   (`router_member_zids` keeps only `whatami=Router`), so it does NOT take part in
//!   the choice. I3c proves the wz superset stays loop-safe AROUND a foreign group
//!   publisher, NOT "cross-impl primary-gateway choice."
//! - SUPERSET, not a mirror: zenoh has NO reference behavior here (it refuses a router
//!   on a router's group, `compute_multicast_region_of`, and its multicast peer is a
//!   leaf). I3c proves a wz structural superset works, built from the primitive of
//!   the pin's own inter-region filter; the mcast peer stays a faithful leaf.
//! - Assertion C is DETERMINISTIC (a 1-of-2 log partition), NOT a packet count —
//!   with an EMPTY candidate set a router is trivially primary, so "exactly one
//!   federates" is satisfiable only if the membership relay populated each router's
//!   set; it proves loop-safety AND the relay wiring in one, with no timing
//!   threshold ([[feedback_no_flaky_ever]]).
//!
//! ## No-flaky discipline
//!
//! Every barrier is crossed BEFORE pico publishes: both routers join the group +
//! bind TCP, the router mesh converges (routers-net = 2), BOTH routers relay the
//! OTHER as an on-group router member (the loop-safety barrier — kills the startup
//! double-primary transient where an empty candidate set makes both self-primary), and
//! both routers install P's peer-native subscription. pico then `z_pub -n 30`
//! (1/s, 30 s) so no single JOIN-admission window is raced. Same-host loopback
//! multicast (`set_multicast_loop_v4(true)` + SO_REUSEADDR/REUSEPORT) carries the
//! A<->B JOIN exchange; the membership barrier converts an asymmetric-loopback
//! environment into a clean fast failure instead of a silent hang.
//!
//! Shared-group caveat: the group+port (224.0.0.225:7452) is the demo default, also
//! used by I2/S4. A STRAY `whatami=Router` beacon on it (a leaked prior-run process)
//! would enter the candidate pool and could out-rank both R1 and R2 (a larger zid)
//! -> neither federates -> assertion C fails LOUD (never a flaky pass). run-ci runs the Layer-M interop
//! tests as separate sequential `cargo test` invocations, so an in-CI collision does
//! not occur.
//!
//! ## Environment dependence (`#[ignore]`, Layer M)
//!
//! Multicast routing is environment-dependent (a routeless container drops the IGMP
//! join), and I3c needs it BIDIRECTIONALLY between two same-host routers, so this is
//! opt-in like the sibling multicast interop lanes (Layer M, `WZ_RUN_LAYER_M=1`).
//! Requires wz-ap-demo built `--features router-multicast-faces` AND the zenoh-pico
//! CLI (`z_pub`). The fn name carries both `wz_router` and `multicast` so the default
//! Layer-E sweep's `--skip` excludes it.

use std::net::Ipv4Addr;
use std::process::{Command, Stdio};
use std::time::Duration;
use wz_codegen_build::{enter_network, libtest_name, NetworkRun};

use wz_integration_tests::common::{
    graceful_terminate, group_route_iface, read_captured, spawn_on_ephemeral_port,
    wait_for_substring, wait_for_tcp_accept, wz_ap_demo_binary_with, zenoh_pico_cli_binary,
    ChildGuard,
};

/// The `wz-ap-demo` features this file's node needs, the form of its test fixture it asks for.
const DEMO_FEATURES: &[&str] = &["router-multicast-faces", "locator-iface"];

const GROUP: Ipv4Addr = Ipv4Addr::new(224, 0, 0, 225);
const PORT: u16 = 7452;
const KEY: &str = "demo/mcast/i3c";
const VALUE: &str = "WZ-MCAST-I3C-FEDERATION";

/// Spawn a `--router-hat` node on an ephemeral port; waits for its listen marker.
fn spawn_router_hat(label: &str, args: &[&str]) -> (ChildGuard, std::fs::File, u16) {
    let stderr = tempfile::tempfile().expect("tempfile for router stderr");
    spawn_on_ephemeral_port(
        &wz_ap_demo_binary_with(DEMO_FEATURES),
        args,
        "router-hat: listening on 127.0.0.1:",
        label,
        stderr,
    )
}

/// Spawn a `--peer` subscriber node on an ephemeral port; waits for its listen
/// marker. A `--peer` presents `WhatAmI::Peer` and lands in each router's
/// `linkstatepeers_net`.
fn spawn_peer(label: &str, args: &[&str]) -> (ChildGuard, std::fs::File, u16) {
    let stderr = tempfile::tempfile().expect("tempfile for peer stderr");
    spawn_on_ephemeral_port(
        &wz_ap_demo_binary_with(DEMO_FEATURES),
        args,
        "peer: listening on 127.0.0.1:",
        label,
        stderr,
    )
}

/// I3c — two wz router-hats sharing one multicast group + mesh-peered carry a
/// foreign pico's group-injected Put into the router mesh, loop-free: EXACTLY ONE
/// router (the primary gateway) bridges the group into the mesh.
// wz-proves: router-multicast-faces pico->wz
// wz-proves: transport-multicast pico->wz
// wz-proves: session-multicast pico->wz partial
// wz-proves: codec-join pico->wz
// wz-proves: codec-frame pico->wz
// wz-proves: codec-push pico->wz
// wz-proves: pubsub-put pico->wz
// wz-proves: keyexpr-literal pico->wz
// wz-proves: transport-link-udp pico->wz
#[test]
#[ignore = "binary-dep multicast e2e (wz-ap-demo --features router-multicast-faces + zenoh-pico z_pub); Layer M runs via --ignored"]
fn wz_router_hat_multicast_ingress_federates_loop_safe_from_pico_zpub() {
    if enter_network(
        "multicast-loopback",
        &libtest_name!(wz_router_hat_multicast_ingress_federates_loop_safe_from_pico_zpub),
        &[wz_codegen_build::ZENOH_PICO_FIXTURE],
    ) == NetworkRun::RanInChild
    {
        return;
    }
    let z_pub = zenoh_pico_cli_binary("z_pub");
    let iface = group_route_iface(GROUP);
    let locator = format!("udp/{GROUP}:{PORT}#iface={iface}");
    // R2859 — the router's ONE group face (R2850) logs `multicast group ..
    // joined`; the `ingress` word left with the separate ingress face.
    let ingress_marker = format!("multicast group {GROUP}:{PORT} joined");
    let converged_2 = "router-hat: routers-net converged (2 node(s))";
    let members_converged = "router-hat: on-group router members converged";

    // ── R1: joins the group + binds TCP. Binds FIRST so R2 can dial it. ──
    let (mut r1_guard, mut r1_reader, p_r1) =
        spawn_router_hat("router-hat-1", &["--router-hat", "127.0.0.1:0"]);
    let addr_r1 = format!("127.0.0.1:{p_r1}");
    if let Err(c) = wait_for_substring(&mut r1_reader, &ingress_marker, Duration::from_secs(5)) {
        let _ = r1_guard.child_mut().kill();
        let _ = r1_guard.child_mut().wait();
        panic!(
            "router-hat-1 never logged the multicast ingress join witness \
             ({ingress_marker:?}) within 5s — the demo was likely built WITHOUT \
             `--features router-multicast-faces`\n--- router-hat-1 stderr ---\n{c}"
        );
    }

    // ── R2: joins the group + dials R1 (mesh peering). ──
    let (mut r2_guard, mut r2_reader, p_r2) = spawn_router_hat(
        "router-hat-2",
        &["--router-hat", "127.0.0.1:0", "--connect", &addr_r1],
    );
    let addr_r2 = format!("127.0.0.1:{p_r2}");
    if let Err(c) = wait_for_substring(&mut r2_reader, &ingress_marker, Duration::from_secs(5)) {
        let _ = r1_guard.child_mut().kill();
        let _ = r1_guard.child_mut().wait();
        let _ = r2_guard.child_mut().kill();
        let _ = r2_guard.child_mut().wait();
        panic!("router-hat-2 never joined the multicast group within 5s\n--- stderr ---\n{c}");
    }

    // Accept loops warm (P will be the first TCP client of each).
    if !wait_for_tcp_accept(p_r1, Duration::from_secs(5))
        || !wait_for_tcp_accept(p_r2, Duration::from_secs(5))
    {
        for g in [&mut r1_guard, &mut r2_guard] {
            let _ = g.child_mut().kill();
            let _ = g.child_mut().wait();
        }
        panic!("a router-hat accept loop never accepted a TCP connect within 5s");
    }

    // Barrier: the router MESH converged (each classified the other into
    // `routers_net`) — the federation floor.
    for (label, reader) in [
        ("router-hat-1", &mut r1_reader),
        ("router-hat-2", &mut r2_reader),
    ] {
        if let Err(c) = wait_for_substring(reader, converged_2, Duration::from_secs(15)) {
            let _ = r1_guard.child_mut().kill();
            let _ = r1_guard.child_mut().wait();
            let _ = r2_guard.child_mut().kill();
            let _ = r2_guard.child_mut().wait();
            panic!("{label} never converged its router tier to 2 within 15s\n--- stderr ---\n{c}");
        }
    }

    // Barrier (the LOOP-SAFETY barrier): BOTH routers relayed the OTHER as an
    // on-group ROUTER member, so each has a non-empty DR candidate set before any
    // Put — no window where an empty set makes both self-elect DR. This is also the
    // e2e witness of the JOIN->router_member_zids->relay->set chain the unit tests
    // inject past.
    for (label, reader) in [
        ("router-hat-1", &mut r1_reader),
        ("router-hat-2", &mut r2_reader),
    ] {
        if let Err(c) = wait_for_substring(reader, members_converged, Duration::from_secs(15)) {
            let _ = r1_guard.child_mut().kill();
            let _ = r1_guard.child_mut().wait();
            let _ = r2_guard.child_mut().kill();
            let _ = r2_guard.child_mut().wait();
            panic!(
                "{label} never converged its on-group router members within 15s — the \
                 A<->B group JOIN exchange did not complete (asymmetric loopback \
                 multicast?), so the primary-gateway rule has no candidate set\n--- stderr ---\n{c}"
            );
        }
    }

    // ── P: an off-group `--peer` subscriber, meshed to BOTH routers. It makes the
    //    routers' peer region hold a peer linked to both, which is the topology the
    //    inter-region filter has gateways to decide in. It is not the delivery witness. ──
    let (mut p_guard, mut p_reader, _p_p) = spawn_peer(
        "peer-sub",
        &[
            "--peer",
            "127.0.0.1:0",
            "--connect",
            &format!("{addr_r1},{addr_r2}"),
            "--subscribe",
            KEY,
        ],
    );

    // Barrier: BOTH routers installed P's peer-native subscription (so whichever is
    // DR forwards the federated Put toward P).
    for (label, reader) in [
        ("router-hat-1", &mut r1_reader),
        ("router-hat-2", &mut r2_reader),
    ] {
        if let Err(c) = wait_for_substring(
            reader,
            "router-hat: learned a mesh sub",
            Duration::from_secs(15),
        ) {
            let p_cap = read_captured(&mut p_reader);
            for g in [&mut r1_guard, &mut r2_guard, &mut p_guard] {
                let _ = g.child_mut().kill();
                let _ = g.child_mut().wait();
            }
            panic!(
                "{label} never learned P's peer subscription within 15s\n--- router \
                 stderr ---\n{c}\n--- peer-sub stderr ---\n{p_cap}"
            );
        }
    }

    // ── pico z_pub (FOREIGN whatami=Peer injector): a LITERAL Put on KEY over the
    //    group, once a second for 30 s (spans many JOIN intervals). ──
    let z_pub_capture = tempfile::tempfile().expect("tempfile for z_pub capture");
    let z_pub_out = z_pub_capture.try_clone().expect("dup z_pub stdout");
    let z_pub_err = z_pub_capture.try_clone().expect("dup z_pub stderr");
    let mut z_pub_reader = z_pub_capture;
    let mut z_pub_child = ChildGuard::wrap(
        "z_pub multicast peer (zenoh-pico)",
        Command::new("stdbuf")
            .args(["-oL", "-eL"])
            .arg(&z_pub)
            .args([
                "-k", KEY, "-v", VALUE, "-l", &locator, "-m", "peer", "-n", "30",
            ])
            .stdout(Stdio::from(z_pub_out))
            .stderr(Stdio::from(z_pub_err))
            .spawn()
            .expect("spawn z_pub via stdbuf"),
    );

    // Success gate: a router carried the group Put north (the DR's witness). pico
    // publishes ~1/s; the 25 s budget is generous margin. Both routers' captures
    // are polled, since which of them is the DR is the zids' to decide (the larger).
    let dr_marker = "router-hat: federated a mcast-ingress push into the mesh (DR)";
    let gate_deadline = std::time::Instant::now() + Duration::from_secs(25);
    let received = loop {
        if read_captured(&mut r1_reader).contains(dr_marker)
            || read_captured(&mut r2_reader).contains(dr_marker)
        {
            break Ok(());
        }
        if std::time::Instant::now() >= gate_deadline {
            break Err(());
        }
        std::thread::sleep(Duration::from_millis(50));
    };
    // Let the carried copy cross the router mesh before the routers are stopped.
    std::thread::sleep(Duration::from_secs(3));

    // Teardown: kill the injector + subscriber, then graceful_terminate the routers
    // so they flush their LATCHED shutdown witnesses (peak member count + the
    // federated/suppressed 1-of-2 partition).
    let _ = z_pub_child.child_mut().kill();
    let _ = z_pub_child.child_mut().wait();
    let _ = p_guard.child_mut().kill();
    let _ = p_guard.child_mut().wait();
    graceful_terminate(r1_guard.child_mut(), Duration::from_secs(5));
    graceful_terminate(r2_guard.child_mut(), Duration::from_secs(5));

    let r1_cap = read_captured(&mut r1_reader);
    let r2_cap = read_captured(&mut r2_reader);
    let p_cap = read_captured(&mut p_reader);
    let z_pub_cap = read_captured(&mut z_pub_reader);
    eprintln!("--- router-hat-1 stderr ---\n{r1_cap}");
    eprintln!("--- router-hat-2 stderr ---\n{r2_cap}");
    eprintln!("--- peer-sub stderr ---\n{p_cap}");
    eprintln!("--- pico z_pub stdout ---\n{z_pub_cap}");

    // Assertion D — delivery: a router carried the group Put north. The Put's only
    // route to the OTHER router is the router mesh (nobody else publishes), so the
    // router that did not federate counting a received mesh push is the carried copy
    // arriving. P, in the routers' peer region with the group, is not relayed it (see
    // the header), so it is not the witness any more.
    received.unwrap_or_else(|()| {
        panic!(
            "no router carried the pico group Put into the mesh within 25s\n--- peer-sub \
             stderr ---\n{p_cap}\n--- router-hat-1 ---\n{r1_cap}\n--- router-hat-2 ---\n\
             {r2_cap}\n--- pico ---\n{z_pub_cap}"
        )
    });
    let (dr_cap, other_cap) = if r1_cap.contains(dr_marker) {
        (&r1_cap, &r2_cap)
    } else {
        (&r2_cap, &r1_cap)
    };
    assert!(
        other_cap.contains("router-hat: received mesh data"),
        "the router that did not federate never received the DR's carried copy over the \
         router mesh\n--- DR ---\n{dr_cap}\n--- other ---\n{other_cap}"
    );

    // Assertion A — the two-router mesh federated (loop-safety only matters given a
    // shared group AND a mesh between the routers).
    for (label, cap) in [("router-hat-1", &r1_cap), ("router-hat-2", &r2_cap)] {
        assert!(
            cap.contains("peak routers-net 2 node(s)"),
            "{label} did not peak at 2 router-tier nodes — the routers did not \
             federate\n--- {label} stderr ---\n{cap}"
        );
    }

    // Assertion B — the JOIN -> member-relay -> primary-gateway chain ran e2e on both
    // routers (the unit-uncovered leg). Presence, NOT an exact count: a router may
    // list the peer's zid twice (its egress + ingress group sockets are distinct
    // src-addrs), so the peak can be 1 or 2 — either witnesses the relay ran.
    for (label, cap) in [("router-hat-1", &r1_cap), ("router-hat-2", &r2_cap)] {
        assert!(
            cap.contains("peak on-group router members"),
            "{label} never logged an on-group router member — the membership relay \
             chain did not run\n--- {label} stderr ---\n{cap}"
        );
    }

    // Assertion C — the deterministic LOOP-SAFETY proof: EXACTLY ONE router federated
    // the mcast-ingress into the mesh (the primary) and the OTHER suppressed it
    // (non-DR). Because a router with an empty candidate set is trivially primary, this
    // partition is satisfiable ONLY if the membership relay fed each router the
    // other's zid — so it proves single-bridge loop-safety AND the relay wiring, with
    // no packet counting.
    let dr = "router-hat: federated a mcast-ingress push into the mesh (DR)";
    let non_dr = "router-hat: suppressed a mcast-ingress federation (not DR)";
    let r1_fed = r1_cap.contains(dr);
    let r2_fed = r2_cap.contains(dr);
    let r1_sup = r1_cap.contains(non_dr);
    let r2_sup = r2_cap.contains(non_dr);
    assert!(
        (r1_fed && r2_sup && !r1_sup && !r2_fed) || (r2_fed && r1_sup && !r2_sup && !r1_fed),
        "loop-safety violated: exactly ONE router must federate the mcast-ingress (the \
         DR) and the other suppress it. Got r1_federated={r1_fed} r1_suppressed={r1_sup} \
         r2_federated={r2_fed} r2_suppressed={r2_sup} — both federating = the \
         two-router echo-loop; neither = a pool-pollution / delivery failure.\n--- \
         router-hat-1 stderr ---\n{r1_cap}\n--- router-hat-2 stderr ---\n{r2_cap}"
    );
}
