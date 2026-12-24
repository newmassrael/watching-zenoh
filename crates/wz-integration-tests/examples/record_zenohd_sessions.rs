// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! Records the three captures `tests/it/files/recorded_zenohd_sessions.rs` reads: one session
//! each between wz, which dials, and a genuine `zenohd`, taken by a relay between the two.
//!
//! `cargo run -p wz-integration-tests --example record_zenohd_sessions`, on a host with the pinned
//! zenohd; `captures/upstream/README.md` says when. Each capture ends at the router's first
//! KeepAlive, which it writes once a whole keep-alive interval went by with nothing to say
//! (`io/zenoh-transport/src/unicast/universal/link.rs` @ `keep_alive_tracker.reset();`), so the
//! capture holds all the router had to say and not all that fitted a wait.

use std::process::ExitCode;
use std::time::{Duration, Instant};

use wz_integration_tests::common::{spawn_zenohd_dialer_on_ephemeral_tcp, zenohd_binary};
use wz_integration_tests::wire_tap::{
    recorded_capture, tap_proxy, Side, RECORDED_DIALER_PORT, RECORDED_LISTENER_PORT,
};
use wz_session_core::dissect::dissect_batch;
use wz_session_core::inbound::InboundFrame;
use zenoh::pubsub::Publisher;
use zenoh::{Config, Session, Wait};

/// How long a run waits for the wire it is named for before it gives up.
const STALL: Duration = Duration::from_secs(30);

/// How many Puts an arm that publishes makes.
const PUTS: usize = 3;

/// What one side wrote at once.
type Segment = (Side, Vec<u8>);

/// What the recorded wz does with its session.
enum Does {
    /// Puts to a key nobody subscribed to.
    Publish,
    /// Subscribes, and nothing is published.
    Subscribe,
    /// Subscribes, and a second wz, whose bytes the relay never sees, publishes to the router
    /// what it subscribed to.
    IsRoutedTo,
}

const ARMS: [(&str, Does); 3] = [
    ("zenoh-1-10-2-session-publishing.pcap", Does::Publish),
    ("zenoh-1-10-2-session-subscribing.pcap", Does::Subscribe),
    ("zenoh-1-10-2-session-routed.pcap", Does::IsRoutedTo),
];

/// The messages `side` wrote, in order, a Frame followed by the records in it.
fn said(wire: &[Segment], side: Side) -> Vec<String> {
    let port = match side {
        Side::FromDialer => RECORDED_DIALER_PORT,
        Side::FromListener => RECORDED_LISTENER_PORT,
    };
    let dissection = wz_capture::Dissection::from_pcap(&recorded_capture(wire))
        .expect("a recorded wire dissects");
    let mut said = Vec::new();
    for flow in dissection.flows() {
        let from_low = flow.flow.low.port == u32::from(port);
        for frame in flow.frames().iter() {
            if (frame.direction == wz_capture::Direction::A) != from_low {
                continue;
            }
            let Ok(message) = &frame.frame else {
                continue;
            };
            said.push(message.kind_name().to_string());
            if let InboundFrame::Frame { payload, .. } = message {
                let batch = dissect_batch(payload, 0);
                said.extend(batch.records.iter().map(|record| record.name.to_string()));
            }
        }
    }
    said
}

/// A wz client of the router behind `port`.
fn dial(port: u16) -> Result<Session, String> {
    let config = Config::from_json5(&format!(
        r#"{{ mode: "client",
              connect: {{ endpoints: ["tcp/127.0.0.1:{port}"] }},
              scouting: {{ multicast: {{ enabled: false }} }} }}"#
    ))
    .expect("a configuration zenoh reads");
    zenoh::open(config)
        .wait()
        .map_err(|e| format!("a wz client did not open: {e}"))
}

/// Drives one arm and returns its wire up to the router's first KeepAlive, or what it was instead.
fn record(does: &Does) -> Result<Vec<Segment>, String> {
    let (_zenohd, zenohd_port) = spawn_zenohd_dialer_on_ephemeral_tcp(
        &zenohd_binary(),
        "zenohd (the recorded router)",
        None,
        &[],
        None,
    );
    let (relay_port, recording) = tap_proxy(zenohd_port);
    let wz = dial(relay_port)?;
    let _subscriber = match does {
        Does::Publish => {
            for _ in 0..PUTS {
                wz.put("demo/tapped", "hello-through-the-tap")
                    .wait()
                    .map_err(|e| format!("the wz client did not publish: {e}"))?;
            }
            None
        }
        Does::Subscribe | Does::IsRoutedTo => Some(
            wz.declare_subscriber("demo/**")
                .callback(|_| {})
                .wait()
                .map_err(|e| format!("the wz client did not subscribe: {e}"))?,
        ),
    };
    // Past the relay, so nothing it writes is in the capture.
    let other = match does {
        Does::IsRoutedTo => Some(dial(zenohd_port)?),
        Does::Publish | Does::Subscribe => None,
    };
    let mut unrouted = other
        .as_ref()
        .map(|other| other.declare_publisher("demo/routed").wait())
        .transpose()
        .map_err(|e| format!("the other wz client declared no publisher: {e}"))?;

    let started = Instant::now();
    loop {
        let wire = recording.lock().expect("recording lock").clone();
        // The router says a subscriber matches once the route stands, never before.
        let route_stands = |publisher: &mut Publisher<'_>| {
            publisher
                .matching_status()
                .wait()
                .is_ok_and(|status| status.matching())
        };
        if let Some(publisher) = unrouted.take_if(route_stands) {
            for _ in 0..PUTS {
                publisher
                    .put("routed-by-a-real-zenohd")
                    .wait()
                    .map_err(|e| format!("the other wz client did not publish: {e}"))?;
            }
        }
        let router = |end: usize| said(&wire[..end], Side::FromListener);
        let quiet = (1..=wire.len())
            .find(|&end| router(end).last().is_some_and(|last| last == "KeepAlive"));
        if let Some(end) = quiet {
            let router = router(end);
            if matches!(does, Does::IsRoutedTo) != router.iter().any(|m| m == "Push") {
                return Err(format!("the router fell silent after {router:?}"));
            }
            return Ok(wire[..end].to_vec());
        }
        if started.elapsed() > STALL {
            return Err(format!(
                "the router never fell silent: {:?}",
                router(wire.len())
            ));
        }
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn main() -> ExitCode {
    let mut code = ExitCode::SUCCESS;
    for (file, does) in &ARMS {
        let path = wz_codegen_build::data_dir("captures/upstream").join(file);
        match record(does) {
            Ok(wire) => {
                std::fs::write(&path, recorded_capture(&wire)).expect("the capture is written");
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
