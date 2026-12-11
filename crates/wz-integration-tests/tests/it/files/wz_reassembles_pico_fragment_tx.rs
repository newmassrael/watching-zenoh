// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! FOREIGN-INTEROP unicast fragmentation, RECEIVER direction: a real zenoh-pico `z_put` emits a
//! `T_MID_FRAGMENT` chain over a live unicast TCP session and a watching-zenoh peer reassembles
//! it. Two cases:
//!
//! - [`wz_acceptor_reassembles_pico_fragmented_put`] (positive): a 200-byte Put fragments at the
//!   negotiated batch 64 and reassembles into one byte-exact Sample.
//! - [`wz_acceptor_accepts_pico_put_over_legacy_256_bound`]: a 257-byte Put (one past the
//!   256-byte bound `msg_put.scxml` states, `sce:max-size="256"`) reassembles AND re-parses into
//!   a delivered Sample on the alloc (AP) tier, where owned bytes are an unbounded `Vec<u8>`.
//!   The no-alloc rejection is not asserted here: it is a type guarantee, not a runtime
//!   behaviour (under no-alloc the bytes are a `heapless::Vec<u8, 256>`, so an over-256 payload
//!   is unrepresentable).
//!
//! ## Why batch_size = 64, and how fragmentation is proven
//!
//! zenoh-pico fragments an outbound message when it exceeds the NEGOTIATED unicast batch size
//! (the min of the two peers' advertised batch_size;
//! `vendor/zenoh-pico/src/transport/unicast/transport.c` @
//! `if (iam._body._init._batch_size <= param->_batch_size) {`). The wz peer states 64, pico's default
//! is 2048, so the negotiated batch is 64 and any Put over it leaves pico as a fragment chain.
//! wz's read is not bounded by the negotiated batch (an unfragmented frame would be received as
//! well), so the delivery alone does not prove pico fragmented: the link runs through a counting relay
//! (`spawn_counting_relay`), and each case holds what pico sent once the handshake agreed the
//! batch: every batch at most 64 bytes, and at least two of them FRAGMENT messages. pico writes its
//! OpenSyn, which echoes the peer's cookie, whole and over 64 bytes, as the handshake goes before the
//! batch is agreed, so that batch is not held. Both cases assert a byte-exact payload and exactly
//! one delivery.
//!
//! ## Harness shape
//!
//! The wz end is a peer of the zenoh API on the cooperative engine, listening on loopback, its
//! subscriber declared before pico's `z_put` is started; `z_put` (no write filter, unlike a
//! declared publisher) dials it through the tap as a client, puts once and closes. By TCP
//! ordering the peer reads the whole chain before the close, so once pico has exited the count
//! of deliveries is final.

use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use wz_codecs::wire_const::T_MID_FRAGMENT;
use wz_integration_tests::wire_tap::Side;
use zenoh::Wait;

use super::coop_peer_to_pico::{listening_peer_stating, pico_client_with, relay_in_front_of};

const KEYEXPR: &str = "demo/frag";
/// The batch the peer states, below pico's 2048, so it is the one the link negotiates.
const BATCH_SIZE: usize = 64;
/// The line `z_put.c` prints once its session opened, as it puts.
const PUTTING: &str = "Putting Data";
/// How long a wait for pico may run before the test names it stalled: a guard
/// against a hang, never a verdict.
const STALL: Duration = Duration::from_secs(10);

/// A shell-safe (alphanumeric) non-trivial payload of `len` bytes. `z_put -v`
/// takes a C string, so raw non-printable bytes (the sibling
/// `layer3_reassembly_tx` uses `(i*13) as u8`) are out. The 62-char alphabet
/// stepped by a coprime stride (7) has period 62, coprime to the 64-byte MTU,
/// so a chunk-boundary reorder/duplicate/drop in reassembly cannot survive
/// byte-equality the way a short repeated pattern could.
fn shell_safe_payload(len: usize) -> String {
    const ALPHABET: &[u8] = b"0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz";
    let bytes: Vec<u8> = (0..len)
        .map(|i| ALPHABET[(i * 7) % ALPHABET.len()])
        .collect();
    String::from_utf8(bytes).expect("alphanumeric is valid UTF-8")
}

/// What one pico `z_put` against the wz peer delivered, and what pico sent on the wire.
struct InteropOutcome {
    /// The length of each batch pico wrote past the handshake.
    lengths: Vec<usize>,
    /// How many of them open with a FRAGMENT message.
    fragments: usize,
    deliveries: usize,
    byte_exact: bool,
}

// wz-proves: transport-fragmentation pico->wz
// wz-proves: pubsub-put pico->wz
#[test]
#[ignore = "binary-dep e2e (zenoh-pico CLI z_put); Layer E runs via --ignored"]
fn wz_acceptor_reassembles_pico_fragmented_put() {
    let payload = shell_safe_payload(200);
    let o = run_pico_put_against_wz_peer(&payload);

    assert_pico_fragmented(&o, 200);
    assert!(
        o.byte_exact,
        "the reassembled payload matches byte-for-byte"
    );
    assert_eq!(o.deliveries, 1, "exactly one reassembled delivery");
}

// wz-proves: transport-fragmentation pico->wz
// wz-proves: pubsub-put pico->wz
#[test]
#[ignore = "binary-dep e2e (zenoh-pico CLI z_put); Layer E runs via --ignored"]
fn wz_acceptor_accepts_pico_put_over_legacy_256_bound() {
    // 257 = one past the 256-byte bound the schema states for a no-alloc build's owned bytes.
    let payload = shell_safe_payload(257);
    let o = run_pico_put_against_wz_peer(&payload);

    assert_pico_fragmented(&o, 257);
    assert!(
        o.byte_exact,
        "the 257B payload (over the legacy 256B bound) is delivered byte-exact"
    );
    assert_eq!(
        o.deliveries, 1,
        "exactly one delivery: the over-legacy-bound payload reaches the subscriber on AP"
    );
}

/// pico sent no batch over the negotiated size, and its Put of `len` bytes as a chain of at
/// least two FRAGMENT messages.
fn assert_pico_fragmented(sent: &InteropOutcome, len: usize) {
    assert!(
        sent.lengths.iter().all(|&length| length <= BATCH_SIZE),
        "pico wrote a batch over the negotiated {BATCH_SIZE} B: {:?}",
        sent.lengths
    );
    assert!(
        sent.fragments >= 2,
        "pico's {len}B Put must arrive as a multi-chunk FRAGMENT chain at batch {BATCH_SIZE} \
         (saw {} fragment batches)",
        sent.fragments
    );
}

/// One pico `z_put(payload)` through a wire tap against a wz peer that states
/// `batch_size = 64`, and what it delivered and sent.
fn run_pico_put_against_wz_peer(payload: &str) -> InteropOutcome {
    let (peer, endpoint) = listening_peer_stating(&format!(
        "transport: {{ link: {{ tx: {{ batch_size: {BATCH_SIZE} }} }} }},"
    ));
    let (relay, through) = relay_in_front_of(&endpoint, T_MID_FRAGMENT);
    let deliveries = Arc::new(AtomicUsize::new(0));
    let byte_exact = Arc::new(AtomicBool::new(true));
    let _subscriber = {
        let deliveries = deliveries.clone();
        let byte_exact = byte_exact.clone();
        let expect = payload.as_bytes().to_vec();
        peer.declare_subscriber(KEYEXPR)
            .callback(move |sample| {
                if sample.key_expr().as_str() != KEYEXPR
                    || sample.payload().to_bytes().as_ref() != &expect[..]
                {
                    byte_exact.store(false, Ordering::SeqCst);
                }
                deliveries.fetch_add(1, Ordering::SeqCst);
            })
            .wait()
            .expect("the wz peer declares its subscriber")
    };
    let mut pico = pico_client_with("z_put", KEYEXPR, &through, &["-v", payload], PUTTING);
    let until = Instant::now() + STALL;
    while deliveries.load(Ordering::SeqCst) == 0 {
        assert!(
            Instant::now() < until,
            "pico's z_put reached no wz subscriber within {STALL:?}"
        );
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(
        pico.ended(STALL),
        "pico z_put did not exit after its one Put"
    );
    InteropOutcome {
        lengths: relay.session_batch_lengths(Side::FromDialer),
        fragments: relay.dialer_to_acceptor_count(),
        deliveries: deliveries.load(Ordering::SeqCst),
        byte_exact: byte_exact.load(Ordering::SeqCst),
    }
}
