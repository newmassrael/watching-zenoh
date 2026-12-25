// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! Records the two captures `tests/it/files/recorded_stalled_chains.rs` judges, from a genuine
//! `zenohd` whose reader stops inside a fragment chain:
//!
//! ```text
//!   zenoh z_pub ──tcp──> zenohd ──tcp──> relay ──tcp──> wz
//!   (56 KiB, congestion    (splits to the   ^ stops reading     (subscriber)
//!    control drop)          negotiated MTU)   inside the chain
//! ```
//!
//! `cargo run -p wz-integration-tests --example record_stalled_chains`, on a host with the pinned
//! zenohd and its `z_pub` example; `captures/upstream/README.md` says when. What a run records
//! turns on the host's clock, the relay's hold against the router's own budget, so nothing here is
//! a verdict: a run whose wire is not the one its capture is named for writes nothing and says so.

use std::process::ExitCode;
use std::time::Duration;

use wz_codecs::wire_const::T_MID_FRAGMENT;
use wz_integration_tests::common::{
    assert_demo_binary_newer_than_sources, frag_payload, spawn_counting_relay,
    spawn_publishing_zenoh_zpub_dropping, spawn_zenohd_shallow_tx_queue_on_ephemeral_tcp,
    wz_ap_demo_binary, zenoh_core_example_binary, RelayFault,
};
use wz_integration_tests::fragment_ext::{fragment_ext_present, EXT_ID_FIRST, EXT_MID_MASK};
use wz_integration_tests::wire_tap::{synthesise_packets, Side};
use zenoh::{Config, Wait};

/// Upstream's budget for a droppable message of several fragments,
/// `max_wait_before_drop_fragments`, which the router keeps at its default: the holds below are
/// one on each side of it.
const UPSTREAM_BUDGET: Duration = Duration::from_micros(50_000);

/// Over the budget, and well under the silence a wz session ends at.
const OUTLASTING_HOLD: Duration = Duration::from_millis(400);

/// Under the budget.
const BRIEF_HOLD: Duration = Duration::from_millis(5);

const _: () = assert!(BRIEF_HOLD.as_micros() < UPSTREAM_BUDGET.as_micros());
const _: () = assert!(OUTLASTING_HOLD.as_micros() > UPSTREAM_BUDGET.as_micros());

/// What wz offers and the router takes, so the Put crosses as a chain.
const NEGOTIATED_MTU: usize = 2048;

/// One message longer than the bounded buffers between the router and the relay, so the router
/// runs out of room inside its first chain, and shorter than what a passive reader rejoins
/// (`PASSIVE_CHAIN_DEFAULT_BYTES`).
const PAYLOAD_LEN: usize = 56 * 1024;

/// How long a run waits for the wire it is named for before it gives up.
const STALL: Duration = Duration::from_secs(20);

/// The second an anonymised capture starts at (`scripts/lib/capture_anonymise.py`,
/// `REBASE_EPOCH`): the addresses here are loopback's and the payload the publisher's own, so with
/// this the capture is written as the anonymiser leaves it.
const CAPTURE_EPOCH: u32 = 1_767_225_600;

/// The endpoints written into the captures: the real ones are ephemeral.
const DIALER_PORT: u16 = 40000;
const ROUTER_PORT: u16 = 7447;

/// What one side wrote at once: a batch behind its two length bytes.
type Segment = (Side, Vec<u8>);

/// One capture: its name, the hold that makes it, and where its wire ends.
struct Arm {
    file: &'static str,
    hold: Duration,
    /// The segment the capture ends with, once the wire holds it.
    last: fn(&[Segment]) -> Option<usize>,
}

const ARMS: [Arm; 2] = [
    Arm {
        file: "zenoh-1-10-2-chain-abandoned.pcap",
        hold: OUTLASTING_HOLD,
        last: |wire| {
            let empty = wire.iter().position(empty_batch)?;
            let next = wire[empty..].iter().position(starts_a_chain)?;
            Some(empty + next)
        },
    },
    Arm {
        file: "zenoh-1-10-2-chain-waited-out.pcap",
        hold: BRIEF_HOLD,
        last: |wire| {
            let end = wire.iter().position(ends_a_chain)?;
            (!wire[..end].iter().any(empty_batch)).then_some(end)
        },
    },
];

/// The batch of a segment the router wrote, past its two length bytes.
fn router_batch((side, segment): &Segment) -> Option<&[u8]> {
    (*side == Side::FromListener).then(|| &segment[2..])
}

fn empty_batch(segment: &Segment) -> bool {
    router_batch(segment).is_some_and(<[u8]>::is_empty)
}

fn starts_a_chain(segment: &Segment) -> bool {
    router_batch(segment)
        .is_some_and(|batch| fragment_ext_present(batch, T_MID_FRAGMENT, EXT_ID_FIRST))
}

/// A Fragment without the `M` bit, `more` fragments to come.
fn ends_a_chain(segment: &Segment) -> bool {
    const MORE: u8 = 0x40;
    router_batch(segment)
        .and_then(<[u8]>::first)
        .is_some_and(|header| header & EXT_MID_MASK == T_MID_FRAGMENT && header & MORE == 0)
}

/// Drives one arm and returns its wire up to where the capture ends, or what the wire was instead.
fn record(arm: &Arm) -> Result<Vec<Segment>, String> {
    let value = frag_payload(PAYLOAD_LEN);
    // The router's readiness is asked by this binary.
    assert_demo_binary_newer_than_sources(&wz_ap_demo_binary());
    let probe_stderr = || tempfile::tempfile().expect("a file for the readiness probe's stderr");
    let (_zenohd, zenohd_port) = spawn_zenohd_shallow_tx_queue_on_ephemeral_tcp(probe_stderr);
    let relay = spawn_counting_relay(
        zenohd_port,
        T_MID_FRAGMENT,
        RelayFault::StallAcceptorToDialerInsideAChain { hold: arm.hold },
    );
    let config = Config::from_json5(&format!(
        r#"{{ mode: "client",
              connect: {{ endpoints: ["tcp/127.0.0.1:{}"] }},
              transport: {{ link: {{ tx: {{ batch_size: {NEGOTIATED_MTU} }} }} }},
              scouting: {{ multicast: {{ enabled: false }} }} }}"#,
        relay.port()
    ))
    .expect("a configuration zenoh reads");
    let wz = zenoh::open(config)
        .wait()
        .map_err(|e| format!("the wz client did not open through the relay: {e}"))?;
    let _subscriber = wz
        .declare_subscriber("demo/**")
        .callback(|_| {})
        .wait()
        .map_err(|e| format!("the wz client did not subscribe: {e}"))?;
    // After the subscription, so the route stands; z_pub puts again each second.
    let _publisher = spawn_publishing_zenoh_zpub_dropping(
        &zenoh_core_example_binary("z_pub"),
        "demo/chain-drop",
        &value,
        &format!("tcp/127.0.0.1:{zenohd_port}"),
        || tempfile::tempfile().expect("a file for z_pub's stdout"),
    );

    let started = std::time::Instant::now();
    loop {
        let mut wire = relay.recording();
        if let Some(last) = (arm.last)(&wire) {
            wire.truncate(last + 1);
            return match relay.stalls() {
                1 => Ok(wire),
                held => Err(format!("the relay held {held} times, not once")),
            };
        }
        if started.elapsed() > STALL {
            return Err(format!(
                "the router wrote {} empty batch(es) and started {} chain(s): not the wire a hold \
                 of {:?} is recorded for",
                wire.iter().filter(|s| empty_batch(s)).count(),
                wire.iter().filter(|s| starts_a_chain(s)).count(),
                arm.hold,
            ));
        }
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn pcap(wire: &[Segment]) -> Vec<u8> {
    let packets = synthesise_packets(wire, DIALER_PORT, ROUTER_PORT);
    let rows: Vec<(u32, u32, &[u8])> = packets
        .iter()
        .map(|(_, at, frame)| (CAPTURE_EPOCH, *at, frame.as_slice()))
        .collect();
    wz_capture::pcap::write(wz_capture::link::LINKTYPE_ETHERNET, &rows)
}

fn main() -> ExitCode {
    let mut code = ExitCode::SUCCESS;
    for arm in &ARMS {
        let path = wz_codegen_build::data_dir("captures/upstream").join(arm.file);
        match record(arm) {
            Ok(wire) => {
                std::fs::write(&path, pcap(&wire)).expect("the capture is written");
                println!("{}: {} packets", path.display(), wire.len());
            }
            Err(why) => {
                eprintln!("{}: not written, {why}", path.display());
                code = ExitCode::FAILURE;
            }
        }
    }
    code
}
