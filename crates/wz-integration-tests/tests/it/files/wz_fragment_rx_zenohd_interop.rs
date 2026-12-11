// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! FOREIGN-INTEROP unicast fragmentation in the RECEIVE direction: a real `zenohd` splits a
//! routed `Put` into a `T_MID_FRAGMENT` chain sized to a tiny negotiated batch, and
//! watching-zenoh reassembles it into one byte-exact `Sample` delivered to a routed subscriber.
//!
//! The pico sender is `wz_reassembles_pico_fragment_tx.rs`. Both senders split at the negotiated
//! batch (pico sizes its tx buffer to `min(link_mtu, negotiated_batch)`,
//! `vendor/zenoh-pico/src/transport/unicast/transport.c:47`), so the difference is the
//! implementation and the topology: zenohd's is the full Rust pipeline
//! (`io/zenoh-transport/src/common/pipeline.rs:383-433`) splitting a message it routes onward,
//! for a link whose batch is smaller than the one the message came in on.
//!
//! ## Topology
//!
//! ```text
//!   pico z_pub ──tcp──> zenohd ──tcp──> [counting relay] ──tcp──> wz client
//!                          (splits to 64)    ^ reads zenohd -> wz     (reassembles, delivers)
//! ```
//!
//! The wz client states `transport/link/tx/batch_size: 64`, zenohd's acceptor min-negotiates to
//! it (`io/zenoh-transport/src/unicast/establishment/accept.rs:220-224`), and the client's
//! routed subscriber has zenohd forward pico's Put down a link it no longer fits in one batch of.
//!
//! ## Two halves, and why the pair is the proof
//!
//!   * the RELAY, outside wz, reads zenohd's direction: every batch within the negotiated 64, a
//!     chain of FRAGMENT batches, and one of them its terminator (the more flag clear). The tag
//!     is authored by zenohd, which owes wz nothing; in this direction the chain is the
//!     precondition of the behaviour under test rather than the behaviour itself.
//!   * the wz subscriber receives the whole value byte-exact. That is the completion witness: it
//!     cannot hold unless wz's reassembly finished and the rebuilt message parsed.
//!
//! Drop the first and a wz that received one oversize frame would pass what remains; drop the
//! second and a wz that mis-assembled the chain would pass, because a relay sees bytes, not
//! whether the receiver rebuilt a message from them.
//!
//! ## The pair
//!
//! Both legs run the same helper against the same stock zenohd with the same publisher,
//! differing in one field, the batch the wz client states:
//!
//!   1. the PROOF (64). zenohd must split the routed Put: its batches stay within 64, the relay
//!      counts a chain with a terminator, and the Sample arrives byte-exact.
//!   2. the TWIN (no batch stated). The same Put crosses in one batch longer than it, the relay
//!      counts no fragment, and the Sample still arrives. This is what makes the proof's
//!      delivery attributable to reassembly rather than to "wz can subscribe through zenohd at
//!      all", and what forbids reading the count as a constant.
//!
//! ## The payload, and the foreign example's shape
//!
//! pico's `z_pub` publishes `sprintf(buf, "[%4d] %s", idx, value)` into a `char buf[256]`
//! (`vendor/zenoh-pico/examples/unix/c11/z_pub.c:95-98`), so what arrives is a 7-byte counter
//! prefix and the value verbatim. A delivered payload must END WITH the whole 200-byte value (in
//! order: [`frag_payload`]'s coprime stride means a chunk reorder, duplicate or drop cannot
//! survive byte-equality), and its LENGTH must equal the prefix plus that value, which
//! `ends_with` alone would not catch if reassembly duplicated a leading chunk. With the prefix
//! and the NUL, 248 bytes of value is the most that still fits `buf[256]`.
//!
//! Opt-in (`#[ignore]`, run-ci Layer Z): zenohd and the pico z_pub CLI are external binaries.
//! The test names carry `zenohd` because Layer E's skip filter is a name substring
//! (`--skip zenohd`).

use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use zenoh::{Config, Wait};

use wz_codecs::wire_const::{FLAG_T_FRAGMENT_M, T_MID_FRAGMENT};
use wz_integration_tests::common::{
    frag_payload, spawn_counting_relay, spawn_publishing_zpub, spawn_zenohd_on_ephemeral_tcp,
    zenoh_pico_cli_binary, RelayFault,
};
use wz_integration_tests::wire_tap::Side;

/// What pico publishes on; matched by [`SUB_KEYEXPR`], the filter wz declares.
const PUBLISH_KEYEXPR: &str = "demo/frag-rx";
const SUB_KEYEXPR: &str = "demo/**";
/// The tiny stated batch. zenohd min-negotiates to it, so the routed Put must fragment on its
/// way to wz.
const TINY_BATCH: usize = 64;
/// More than one tiny batch, and with [`PICO_ZPUB_PREFIX_LEN`] inside the foreign example's
/// 256-byte buffer.
const PAYLOAD_LEN: usize = 200;
/// `"[%4d] "`, the counter pico's `z_pub` example prepends to every value
/// (`vendor/zenoh-pico/examples/unix/c11/z_pub.c:98`): 7 bytes while the index is under 10000,
/// which the publisher's `-n 30` holds.
const PICO_ZPUB_PREFIX_LEN: usize = 7;
/// The low five bits of a transport header: its message id.
const TRANSPORT_MID: u8 = 0x1f;
/// How long the route may take to deliver before the leg names it stalled: a guard against a
/// hang, never a verdict.
const STALL: Duration = Duration::from_secs(15);

/// What one arm of the pair observed.
struct ArmOutcome {
    /// The length of each batch zenohd wrote toward wz past the handshake, the batches the
    /// negotiated size binds.
    zenohd_batches: Vec<usize>,
    /// Of all it wrote, the batches that open with a FRAGMENT message.
    fragments_on_wire: usize,
    /// Of those, the ones whose fragment closes its chain (the more flag clear).
    chain_finals: usize,
    deliveries: usize,
    /// Every delivered Sample came under the published key, ended with the whole value and
    /// carried exactly the prefix and the value.
    byte_exact: bool,
    delivery: Result<(), String>,
}

/// One arm of the pair: stock zenohd, a wz client that states `batch_size` (or none), dials
/// zenohd through the counting relay and declares a routed subscriber, and a pico `z_pub`
/// publishing the oversize value into the router.
fn subscribe_through_zenohd_with_batch(batch_size: Option<usize>) -> ArmOutcome {
    let value = frag_payload(PAYLOAD_LEN);
    let z_pub = zenoh_pico_cli_binary("z_pub");

    let (mut zenohd, zenohd_port) = spawn_zenohd_on_ephemeral_tcp(|| {
        tempfile::tempfile().expect("tempfile for readiness probe stderr")
    });
    let relay = spawn_counting_relay(zenohd_port, T_MID_FRAGMENT, RelayFault::None);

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

    let deliveries = Arc::new(AtomicUsize::new(0));
    let byte_exact = Arc::new(AtomicBool::new(true));
    let subscriber = {
        let deliveries = Arc::clone(&deliveries);
        let byte_exact = Arc::clone(&byte_exact);
        let expected = value.clone().into_bytes();
        wz.declare_subscriber(SUB_KEYEXPR)
            .callback(move |sample| {
                let payload = sample.payload().to_bytes();
                let whole_value_in_order = payload.ends_with(&expected[..]);
                let nothing_extra = payload.len() == PICO_ZPUB_PREFIX_LEN + expected.len();
                // The prefix is read too, or damage confined to the first chunk would pass the
                // tail equality and the length together.
                let prefix_intact = payload.first() == Some(&b'[')
                    && payload.get(PICO_ZPUB_PREFIX_LEN - 1) == Some(&b' ');
                // The wildcard has to resolve to the key pico published on; a Sample routed
                // under another key is not this leg's evidence.
                let keyexpr_ok = sample.key_expr().as_str() == PUBLISH_KEYEXPR;
                if !(whole_value_in_order && nothing_extra && prefix_intact && keyexpr_ok) {
                    byte_exact.store(false, Ordering::SeqCst);
                }
                deliveries.fetch_add(1, Ordering::SeqCst);
            })
            .wait()
            .expect("the wz client declares its routed subscriber")
    };

    // pico starts only after the subscriber is declared, so zenohd holds the route first. It
    // publishes once a second for `-n 30` iterations, every value byte-identical, so one landing
    // after the route settles suffices.
    let endpoint = format!("tcp/127.0.0.1:{zenohd_port}");
    let mut z_pub_child =
        spawn_publishing_zpub(&z_pub, PUBLISH_KEYEXPR, &value, &endpoint, "zenohd", || {
            tempfile::tempfile().expect("tempfile for z_pub stdout")
        });
    let deadline = Instant::now() + STALL;
    let delivery = loop {
        if deliveries.load(Ordering::SeqCst) >= 1 {
            break Ok(());
        }
        if Instant::now() >= deadline {
            break Err(format!(
                "wz's routed subscriber received nothing within {STALL:?} \
                 ({} fragment batch(es) seen on the wire)",
                relay.acceptor_to_dialer_count()
            ));
        }
        std::thread::sleep(Duration::from_millis(100));
    };

    let _ = z_pub_child.child_mut().kill();
    let _ = z_pub_child.child_mut().wait();
    drop(subscriber);
    let _ = wz.close().wait();
    let _ = zenohd.child_mut().kill();
    let _ = zenohd.child_mut().wait();

    let chain_finals = relay
        .recording()
        .iter()
        .filter(|(side, segment)| {
            // Past the two-byte length, the batch's first transport header.
            *side == Side::FromListener
                && segment.get(2).is_some_and(|header| {
                    header & TRANSPORT_MID == T_MID_FRAGMENT && header & FLAG_T_FRAGMENT_M == 0
                })
        })
        .count();
    ArmOutcome {
        zenohd_batches: relay.session_batch_lengths(Side::FromListener),
        fragments_on_wire: relay.acceptor_to_dialer_count(),
        chain_finals,
        deliveries: deliveries.load(Ordering::SeqCst),
        byte_exact: byte_exact.load(Ordering::SeqCst),
        delivery,
    }
}

// wz-proves: transport-fragmentation zenohd->wz
// wz-proves: pubsub-sample zenohd->wz
// wz-proves: declare-subscriber wz->zenohd
#[test]
#[ignore = "binary-dep e2e (zenohd router + zenoh-pico z_pub); set WZ_ZENOHD_BIN, run via Layer Z / --ignored"]
fn zenohd_fragmented_route_to_wz_is_reassembled_into_a_byte_exact_sample() {
    let arm = subscribe_through_zenohd_with_batch(Some(TINY_BATCH));

    // The arm really is the small-batch one, read off zenohd's own writes: it kept to the 64 it
    // negotiated with the wz client on every batch.
    assert!(
        arm.zenohd_batches
            .iter()
            .all(|&length| length <= TINY_BATCH),
        "zenohd wrote a batch over the negotiated {TINY_BATCH} B: {:?}",
        arm.zenohd_batches
    );

    // zenohd really fragmented, observed outside wz; the twin reads 0 through the same counter.
    //
    // The bound is 4, not 2. A 207-byte Push at batch 64 carries roughly 42 bytes of payload per
    // chunk once the length, the fragment header and the SN are paid, so the chain is 5 and 4
    // leaves margin for a header-size change. A bound of 2 would also be met by two oversize
    // declarations zenohd happened to send on this link, which is not the chain this leg claims.
    assert!(
        arm.fragments_on_wire >= 4,
        "expected zenohd to route the Put as a multi-chunk T_MID_FRAGMENT chain at batch \
         {TINY_BATCH}; the relay counted {}",
        arm.fragments_on_wire
    );
    // And the chain zenohd sent terminated, so a delivery cannot come from one that trailed off.
    assert!(
        arm.chain_finals >= 1,
        "zenohd must send a complete chain, a fragment with the more flag clear; {} fragment \
         batch(es) with no terminator means the chain trailed off",
        arm.fragments_on_wire
    );

    // Cross-impl reassembly: the rebuilt message parsed into a Sample carrying the whole value,
    // so a truncating or reordering reassembly fails here.
    if let Err(msg) = arm.delivery {
        panic!("zenohd->wz RX-fragmentation interop FAILED.\n{msg}");
    }
    assert!(
        arm.deliveries >= 1,
        "the routed subscriber fired at least once"
    );
    assert!(
        arm.byte_exact,
        "every delivered Sample must end with the whole {PAYLOAD_LEN}B value and carry exactly \
         {PICO_ZPUB_PREFIX_LEN} prefix bytes before it"
    );
}

// wz-proves: none -- the CALIBRATION twin of the leg above. It differs in ONE field (the stated
// batch) and witnesses that the SAME routed Put over a large batch crosses with NO fragments
// while still being delivered, which is what makes the sibling's fragment count a discriminator
// rather than a constant. A delivery that correctly does not fragment proves no atom's
// cross-impl behaviour.
#[test]
#[ignore = "binary-dep e2e (zenohd router + zenoh-pico z_pub); set WZ_ZENOHD_BIN, run via Layer Z / --ignored"]
fn the_same_route_at_the_default_batch_arrives_unfragmented_from_zenohd() {
    let arm = subscribe_through_zenohd_with_batch(None);

    // The Put crossed whole: some batch zenohd wrote is longer than the published payload. Not an
    // equality on a pinned size: zenoh derives its TCP link MTU from the socket's MSS
    // (`zenoh-link-tcp/src/unicast.rs:83-96`), which differs between hosts.
    assert!(
        arm.zenohd_batches
            .iter()
            .any(|&length| length > PICO_ZPUB_PREFIX_LEN + PAYLOAD_LEN),
        "the default-batch arm must carry the routed Put in one batch; zenohd wrote {:?}",
        arm.zenohd_batches
    );
    assert_eq!(
        arm.fragments_on_wire, 0,
        "no fragment may cross the wire for a {PAYLOAD_LEN}B routed value at the default batch"
    );

    // And the route is not merely unfragmented but working, so the sibling's delivery has a
    // baseline that is not "wz can subscribe at all".
    if let Err(msg) = arm.delivery {
        panic!(
            "the unfragmented control failed to route, so the proof leg has no baseline.\n{msg}"
        );
    }
    assert!(
        arm.byte_exact,
        "the unfragmented control must deliver the same bytes the proof leg expects"
    );
}
