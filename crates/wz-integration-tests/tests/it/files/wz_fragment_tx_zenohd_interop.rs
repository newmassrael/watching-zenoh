// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! FOREIGN-INTEROP unicast fragmentation against the canonical router: a wz client dials a real
//! `zenohd` stating a tiny batch, its oversize `Put` leaves as a `T_MID_FRAGMENT` chain, zenohd
//! reassembles it, and a zenoh-pico `z_sub` on the far side of that router prints the payload
//! byte-exact.
//!
//! pico and zenohd are not interchangeable reassemblers: pico's defrag is a fixed
//! `Z_FRAG_MAX_SIZE` buffer (`vendor/zenoh-pico/src/transport/unicast/rx.c:208`), zenohd's is the
//! full Rust transport. The pico leg is `wz_fragment_tx_to_pico_zsub.rs`; this is the zenohd one.
//!
//! ## Why a counting relay
//!
//! The receiver is foreign, so its delivery alone cannot say wz fragmented: a reassembler takes an
//! unfragmented frame as well. The wz client therefore dials an in-test relay
//! ([`wz_integration_tests::common::spawn_counting_relay`]) that forwards both directions verbatim
//! and reads wz's own direction: the length of every batch, and the batches whose first transport
//! message is a FRAGMENT. The proof has two halves a single defect cannot fake: the relay says wz
//! put a multi-batch chain on the wire, each batch within the size the link negotiated, and
//! zenohd, which owes wz nothing, reassembled it into a Sample a third implementation printed.
//!
//! ## The pair
//!
//! Both legs run the same helper against the same stock zenohd with the same payload, differing
//! in one field, the batch the wz client states (`transport/link/tx/batch_size`):
//!
//!   1. the PROOF (64). zenohd's acceptor takes `min(own, init_syn.batch_size)`
//!      (`io/zenoh-transport/src/unicast/establishment/accept.rs:220-224`), so the link negotiates
//!      64 and the 200-byte Put cannot leave whole. Every wz batch is at most 64 bytes, the relay
//!      counts at least two fragments, and pico prints the whole value.
//!   2. the TWIN (no batch stated). The link negotiates far above the payload, the same Put
//!      leaves in one batch longer than the payload, the relay counts no fragment, and the payload
//!      still arrives. This is what makes the proof's delivery attributable to the chain, and
//!      what forbids reading the relay's count as a constant.
//!
//! Opt-in (`#[ignore]`, run-ci Layer Z): zenohd and the pico z_sub CLI are external binaries.
//! The test names carry `zenohd` because Layer E's skip filter is a name substring
//! (`--skip zenohd`).

use std::time::{Duration, Instant};

use zenoh::{Config, Wait};

use wz_codecs::wire_const::T_MID_FRAGMENT;
use wz_integration_tests::common::{
    frag_payload, read_captured, spawn_counting_relay, spawn_subscribed_zsub,
    spawn_zenohd_on_ephemeral_tcp, zenoh_pico_cli_binary, RelayFault,
};
use wz_integration_tests::fragment_ext::{ext_marked_batches_from, EXT_ID_DROP, EXT_ID_FIRST};
use wz_integration_tests::wire_tap::Side;

const PUBLISH_KEYEXPR: &str = "demo/frag-zenohd";
const SUB_KEYEXPR: &str = "demo/**";
/// The tiny stated batch. zenohd min-negotiates to it, so a 200-byte Put must fragment.
const TINY_BATCH: usize = 64;
/// More than one tiny batch of payload.
const PAYLOAD_LEN: usize = 200;
/// How long the route through zenohd may take to carry a Put to pico before the leg names it
/// stalled: a guard against a hang, never a verdict.
const STALL: Duration = Duration::from_secs(12);

/// What one arm of the pair observed.
struct ArmOutcome {
    /// The length of each batch the wz client wrote toward zenohd past the handshake, the
    /// batches the negotiated size binds.
    wz_batches: Vec<usize>,
    /// Of those, the ones that open with a FRAGMENT message.
    fragments_on_wire: usize,
    /// Fragment batches on that direction carrying the chain-start marker (`0x2 First`).
    first_marked: usize,
    /// Fragment batches on that direction carrying the chain-abandon marker (`0x3 Drop`).
    drop_marked: usize,
    delivery: Result<(), String>,
}

/// One arm of the pair: stock zenohd, a pico `z_sub` client of it, and a wz client that states
/// `batch_size` (or none) and dials zenohd through the counting relay, putting the payload until
/// pico prints it.
fn publish_through_zenohd_with_batch(batch_size: Option<usize>) -> ArmOutcome {
    let payload = frag_payload(PAYLOAD_LEN);
    let z_sub = zenoh_pico_cli_binary("z_sub");

    let (mut zenohd, zenohd_port) = spawn_zenohd_on_ephemeral_tcp(|| {
        tempfile::tempfile().expect("tempfile for readiness probe stderr")
    });
    let relay = spawn_counting_relay(zenohd_port, T_MID_FRAGMENT, RelayFault::None);

    // pico subscribes to zenohd directly: it is the far-side witness, and routing it through the
    // relay would count nothing and only add a failure mode.
    let (mut z_sub_child, mut z_sub_stdout_reader) = spawn_subscribed_zsub(
        &z_sub,
        SUB_KEYEXPR,
        &format!("tcp/127.0.0.1:{zenohd_port}"),
        "zenohd",
        || tempfile::tempfile().expect("tempfile for z_sub stdout"),
    );

    let stated = batch_size
        .map(|batch| format!("transport: {{ link: {{ tx: {{ batch_size: {batch} }} }} }},"))
        .unwrap_or_default();
    let config = Config::from_json5(&format!(
        r#"{{ mode: "client",
              connect: {{ endpoints: ["tcp/127.0.0.1:{}"] }},
              {stated}
              scouting: {{ multicast: {{ enabled: false }} }} }}"#,
        relay.port()
    ))
    .expect("a configuration zenoh reads");
    let wz = zenoh::open(config)
        .wait()
        .expect("the wz client opens against zenohd through the relay");
    let publisher = wz
        .declare_publisher(PUBLISH_KEYEXPR)
        .wait()
        .expect("the wz client declares its publisher");

    // pico's subscriber is declared (spawn_subscribed_zsub waits for it), but its route still
    // has to reach the wz client through zenohd, so the Put is repeated on a cadence. Every Put
    // is byte-identical, so one landing after the route installs suffices.
    let received_witness = ">> [Subscriber] Received";
    let deadline = Instant::now() + STALL;
    let delivery = loop {
        publisher
            .put(payload.as_str())
            .wait()
            .expect("the oversize put is sent");
        std::thread::sleep(Duration::from_millis(150));
        let captured = read_captured(&mut z_sub_stdout_reader);
        if captured.contains(received_witness) && captured.contains(&payload) {
            break Ok(());
        }
        if Instant::now() >= deadline {
            break Err(format!(
                "pico z_sub did not print the {PAYLOAD_LEN}B Put within {STALL:?} \
                 ({} fragment batch(es) seen on the wire).\n\
                 --- captured z_sub stdout ---\n{captured}",
                relay.dialer_to_acceptor_count()
            ));
        }
    };

    drop(publisher);
    let _ = wz.close().wait();
    let _ = z_sub_child.child_mut().kill();
    let _ = z_sub_child.child_mut().wait();
    let _ = zenohd.child_mut().kill();
    let _ = zenohd.child_mut().wait();

    let recording = relay.recording();
    ArmOutcome {
        wz_batches: relay.session_batch_lengths(Side::FromDialer),
        fragments_on_wire: relay.dialer_to_acceptor_count(),
        first_marked: ext_marked_batches_from(
            &recording,
            Side::FromDialer,
            T_MID_FRAGMENT,
            EXT_ID_FIRST,
        ),
        drop_marked: ext_marked_batches_from(
            &recording,
            Side::FromDialer,
            T_MID_FRAGMENT,
            EXT_ID_DROP,
        ),
        delivery,
    }
}

// wz-proves: transport-fragmentation wz->zenohd
// wz-proves: pubsub-put wz->zenohd
#[test]
#[ignore = "binary-dep e2e (zenohd router + zenoh-pico z_sub); set WZ_ZENOHD_BIN, run via Layer Z / --ignored"]
fn wz_tx_fragmented_put_is_reassembled_by_zenohd_and_reaches_pico_zsub() {
    let arm = publish_through_zenohd_with_batch(Some(TINY_BATCH));

    // The split is forced: zenohd min-negotiated to the stated 64, which wz then kept to on every
    // batch. A negotiation that landed above it would show here as a longer batch rather than
    // pass as one unfragmented frame.
    assert!(
        arm.wz_batches.iter().all(|&length| length <= TINY_BATCH),
        "the wz client wrote a batch over the negotiated {TINY_BATCH} B: {:?}",
        arm.wz_batches
    );
    // wz really fragmented, read off the wire; the twin reads 0 through the same counter.
    assert!(
        arm.fragments_on_wire >= 2,
        "expected wz to emit a multi-chunk T_MID_FRAGMENT chain at batch {TINY_BATCH}; the relay \
         counted {}",
        arm.fragments_on_wire
    );
    // Cross-impl reassembly: zenohd rebuilt the chain and routed it, and pico printed the whole
    // value, so a truncating reassembly bound fails here.
    if let Err(msg) = arm.delivery {
        panic!("wz->zenohd TX-fragmentation interop FAILED.\n{msg}");
    }
    // A chain with nothing to cut it short announces no abandon. The walk reaches wz's chain
    // start over the same bytes, so the zero is a reading and not a probe that cannot see.
    assert!(
        arm.first_marked >= 1,
        "the 0x2/0x3 walk must reach wz's own chain start before its zero on 0x3 means anything \
         (saw {} first-marked batch(es))",
        arm.first_marked
    );
    assert_eq!(
        arm.drop_marked, 0,
        "a chain that was never cut must not announce an abandon"
    );
}

// wz-proves: none -- the CALIBRATION twin of the leg above. It differs in ONE field (the stated
// batch) and witnesses that the same publish over a large batch emits NO fragments while still
// delivering, which is what makes the sibling's fragment count a discriminator rather than a
// constant. A delivery that correctly does not fragment proves no atom's cross-impl behaviour.
#[test]
#[ignore = "binary-dep e2e (zenohd router + zenoh-pico z_sub); set WZ_ZENOHD_BIN, run via Layer Z / --ignored"]
fn the_same_publish_at_the_default_batch_emits_no_fragments_through_zenohd() {
    let arm = publish_through_zenohd_with_batch(None);

    // The Put left whole: some batch wz wrote is longer than the payload, so the link negotiated
    // above it and fragmentation was impossible by construction. Not an equality on a pinned
    // size: zenoh derives its TCP link MTU from the socket's MSS
    // (`zenoh-link-tcp/src/unicast.rs:83-96`), which differs between hosts.
    assert!(
        arm.wz_batches.iter().any(|&length| length > PAYLOAD_LEN),
        "the default-batch arm must carry the {PAYLOAD_LEN}B Put in one batch; wz wrote {:?}",
        arm.wz_batches
    );
    assert_eq!(
        arm.fragments_on_wire, 0,
        "no fragment may cross the wire for a {PAYLOAD_LEN}B Put at the default batch"
    );
    // And the session is not merely unfragmented but working, so the sibling's delivery has a
    // baseline that is not "wz can publish at all".
    if let Err(msg) = arm.delivery {
        panic!(
            "the unfragmented control failed to route, so the proof leg has no baseline.\n{msg}"
        );
    }
}
