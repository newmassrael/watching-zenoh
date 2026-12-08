// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What the legs whose wz end publishes to a zenoh-pico subscriber share: a wz peer on the zenoh
//! API over the cooperative engine, listening on a loopback TCP port, and a zenoh-pico
//! `z_sub_attachment` client dialled into it, whose lines say what pico decoded of each sample.
//!
//! The peer publishes only once its publisher matches pico's subscriber
//! ([`publisher_matching`]): a put made before the peer has read pico's declaration reaches no
//! face, so the readiness pico prints is not enough on its own.

use std::fs::File;
use std::process::{Command, Stdio};
use std::thread::sleep;
use std::time::{Duration, Instant};

use wz_host_test_support::free_port;
use wz_integration_tests::common::{read_captured, zenoh_pico_cli_binary, ChildGuard};
use zenoh::pubsub::Publisher;
use zenoh::{Config, Session, Wait};

/// The line `z_sub_attachment.c` prints once `z_declare_subscriber` has returned, so the
/// subscriber is installed in pico (the line it prints before the call, "Declaring Subscriber
/// on", is not).
const SUBSCRIBED: &str = "Press CTRL-C to quit...";

/// How many times a pico client is started before the leg is named failed: its one-shot open
/// can miss on a loaded host, which is a retry and not a verdict.
const OPEN_ATTEMPTS: usize = 6;

/// How long one pico client is given to dial, open and declare its subscriber.
const SUBSCRIBE_WAIT: Duration = Duration::from_secs(8);

/// A zenoh-pico `z_sub_attachment` client and what it printed.
pub(super) struct PicoSubscriber {
    child: ChildGuard,
    stdout: File,
}

impl PicoSubscriber {
    /// Everything the client printed so far.
    pub(super) fn captured(&mut self) -> String {
        read_captured(&mut self.stdout)
    }

    /// What the client printed once `done` holds of it, or, after `stall`, why the leg
    /// stalled, naming `what` it waited for and the lines it had.
    pub(super) fn printed(
        &mut self,
        stall: Duration,
        what: &str,
        done: impl Fn(&str) -> bool,
    ) -> Result<String, String> {
        let until = Instant::now() + stall;
        loop {
            let captured = self.captured();
            if done(&captured) {
                return Ok(captured);
            }
            if Instant::now() >= until {
                return Err(format!(
                    "stalled waiting for pico z_sub_attachment {what}.\n\
                     --- captured stdout ---\n{captured}"
                ));
            }
            sleep(Duration::from_millis(10));
        }
    }
}

impl Drop for PicoSubscriber {
    fn drop(&mut self) {
        let _ = self.child.child_mut().kill();
        let _ = self.child.child_mut().wait();
    }
}

/// A peer of the zenoh API on the cooperative engine that listens on `port` of loopback and
/// looks for nobody.
fn listening_peer(port: u16) -> Session {
    let config = Config::from_json5(&format!(
        r#"{{ mode: "peer",
              listen: {{ endpoints: ["tcp/127.0.0.1:{port}"] }},
              scouting: {{ multicast: {{ enabled: false }} }} }}"#
    ))
    .expect("a configuration zenoh reads");
    zenoh::open(config).wait().expect("the wz peer opens")
}

/// A wz peer listening on loopback and a pico `z_sub_attachment` client subscribed on
/// `sub_key` through it, started again until one subscribes.
pub(super) fn peer_and_pico_subscriber(sub_key: &str) -> (Session, PicoSubscriber) {
    let z_sub = zenoh_pico_cli_binary("z_sub_attachment");
    let port = free_port();
    let peer = listening_peer(port);
    let endpoint = format!("tcp/127.0.0.1:{port}");
    for attempt in 1..=OPEN_ATTEMPTS {
        let stdout = tempfile::tempfile().expect("tempfile for z_sub stdout");
        let writer = stdout.try_clone().expect("dup z_sub stdout handle");
        let mut subscriber = PicoSubscriber {
            child: ChildGuard::wrap(
                "z_sub_attachment client (zenoh-pico)",
                Command::new("stdbuf")
                    .args(["-oL", "-eL"])
                    .arg(&z_sub)
                    .args(["-k", sub_key, "-e", &endpoint, "-m", "client"])
                    .stdout(Stdio::from(writer))
                    .stderr(Stdio::inherit())
                    .spawn()
                    .expect("spawn z_sub_attachment via stdbuf"),
            ),
            stdout,
        };
        match subscriber.printed(SUBSCRIBE_WAIT, "to declare its subscriber", |captured| {
            captured.contains(SUBSCRIBED)
        }) {
            Ok(_) => return (peer, subscriber),
            Err(why) => eprintln!("attempt {attempt}/{OPEN_ATTEMPTS}: {why}"),
        }
    }
    panic!("no pico z_sub_attachment client subscribed through the wz peer in {OPEN_ATTEMPTS} attempts");
}

/// Wait until `publisher` matches a subscriber, pico's being the only one, or panic after
/// `stall`.
pub(super) fn publisher_matching(publisher: &Publisher<'_>, stall: Duration) {
    let until = Instant::now() + stall;
    while !publisher
        .matching_status()
        .wait()
        .expect("the matching status of a declared publisher")
        .matching()
    {
        assert!(
            Instant::now() < until,
            "the wz publisher on {} never matched pico's subscriber",
            publisher.key_expr()
        );
        sleep(Duration::from_millis(10));
    }
}
