// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What the legs whose wz end is a peer of a zenoh-pico client share: a wz peer on the zenoh API
//! over the cooperative engine, listening on a loopback TCP port, and a zenoh-pico example program
//! dialled into it as a client, whose lines say what pico decoded. The programs are started by
//! [`pico_program`], which the legs on a multicast group share (`coop_group_to_pico`).
//!
//! The wz end sends only once what it sends to matches pico's entity ([`publisher_matching`],
//! [`querier_matching`]): a message sent before the peer has read pico's declaration reaches no
//! face, so the readiness pico prints is not enough on its own. Where pico asks and wz answers,
//! the wz end declares what answers before pico is started.

use std::fs::File;
use std::process::{Command, Stdio};
use std::thread::sleep;
use std::time::{Duration, Instant};

use wz_host_test_support::free_port;
use wz_integration_tests::common::{
    read_captured, spawn_counting_relay, zenoh_pico_cli_binary, ChildGuard, CountingRelay,
    RelayFault,
};
use zenoh::pubsub::Publisher;
use zenoh::query::Querier;
use zenoh::{Config, Session, Wait};

/// The line pico's example programs that keep running (`z_sub_attachment.c`, `z_queryable.c`,
/// `z_sub.c`, `z_pub.c`, `z_info.c`) print once what they declare is declared (the line each
/// prints before the call is not).
pub(super) const DECLARED: &str = "Press CTRL-C to quit...";

/// The line `z_get.c` prints once its session opened, before it sends its one query.
pub(super) const QUERYING: &str = "Sending Query";

/// How many times a pico program is started before the leg is named failed: its one-shot open
/// can miss on a loaded host, which is a retry and not a verdict.
const OPEN_ATTEMPTS: usize = 6;

/// How long one pico program is given to open and say it is ready.
const READY_WAIT: Duration = Duration::from_secs(8);

/// A zenoh-pico example program, and what it printed.
pub(super) struct PicoProgram {
    program: &'static str,
    child: ChildGuard,
    stdout: File,
}

impl PicoProgram {
    /// Everything the program printed so far.
    pub(super) fn captured(&mut self) -> String {
        read_captured(&mut self.stdout)
    }

    /// What the program printed once `done` holds of it, or, after `stall`, why the leg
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
                    "stalled waiting for pico {} {what}.\n\
                     --- captured stdout ---\n{captured}",
                    self.program
                ));
            }
            sleep(Duration::from_millis(10));
        }
    }
}

impl PicoProgram {
    /// Whether the program exited within `stall`: a one-shot program that ends once it has sent
    /// what it was asked to.
    pub(super) fn ended(&mut self, stall: Duration) -> bool {
        let until = Instant::now() + stall;
        loop {
            if let Ok(Some(_)) = self.child.child_mut().try_wait() {
                return true;
            }
            if Instant::now() >= until {
                return false;
            }
            sleep(Duration::from_millis(10));
        }
    }
}

impl Drop for PicoProgram {
    fn drop(&mut self) {
        let _ = self.child.child_mut().kill();
        let _ = self.child.child_mut().wait();
    }
}

/// A peer of the zenoh API on the cooperative engine that listens on a free port of loopback and
/// looks for nobody, and the endpoint a client dials it at.
pub(super) fn listening_peer() -> (Session, String) {
    listening_peer_stating("")
}

/// [`listening_peer`] whose configuration also states the members `more` (JSON5 members of the
/// document's top level, each followed by a comma).
pub(super) fn listening_peer_stating(more: &str) -> (Session, String) {
    // A leg run with RUST_LOG set traces the peer as zenoh's tests do; unset, errors alone.
    zenoh::init_log_from_env_or("error");
    let port = free_port();
    let endpoint = format!("tcp/127.0.0.1:{port}");
    let config = Config::from_json5(&format!(
        r#"{{ mode: "peer",
              listen: {{ endpoints: ["{endpoint}"] }},
              {more}
              scouting: {{ multicast: {{ enabled: false }} }} }}"#
    ))
    .expect("a configuration zenoh reads");
    let peer = zenoh::open(config).wait().expect("the wz peer opens");
    (peer, endpoint)
}

/// A [`spawn_counting_relay`] in front of the peer listening at `endpoint`, counting the batches
/// that open with `counted_mid`, and the endpoint a client dials to reach the peer through it.
pub(super) fn relay_in_front_of(endpoint: &str, counted_mid: u8) -> (CountingRelay, String) {
    let port = endpoint
        .rsplit_once(':')
        .and_then(|(_, port)| port.parse().ok())
        .expect("the peer listens at a tcp/<address>:<port> endpoint");
    let relay = spawn_counting_relay(port, counted_mid, RelayFault::None);
    let through = format!("tcp/127.0.0.1:{}", relay.port());
    (relay, through)
}

/// The pico example `program` on `key`, dialled into `endpoint` as a client, started again
/// until it prints `ready`.
pub(super) fn pico_client(
    program: &'static str,
    key: &str,
    endpoint: &str,
    ready: &str,
) -> PicoProgram {
    pico_client_with(program, key, endpoint, &[], ready)
}

/// [`pico_client`] with the program's own options `more` after the common ones.
pub(super) fn pico_client_with(
    program: &'static str,
    key: &str,
    endpoint: &str,
    more: &[&str],
    ready: &str,
) -> PicoProgram {
    let mut args = vec!["-k", key, "-e", endpoint, "-m", "client"];
    args.extend_from_slice(more);
    pico_program(program, &args, ready)
}

/// The pico example `program` run with `args`, started again until it prints `ready`.
pub(super) fn pico_program(program: &'static str, args: &[&str], ready: &str) -> PicoProgram {
    let binary = zenoh_pico_cli_binary(program);
    for attempt in 1..=OPEN_ATTEMPTS {
        let stdout = tempfile::tempfile().expect("tempfile for the pico program's stdout");
        let writer = stdout
            .try_clone()
            .expect("dup the pico program's stdout handle");
        let held = stdout
            .try_clone()
            .expect("dup the pico program's stdout for its guard");
        let mut started = PicoProgram {
            program,
            child: ChildGuard::wrap(
                program,
                Command::new("stdbuf")
                    .args(["-oL", "-eL"])
                    .arg(&binary)
                    .args(args)
                    .stdout(Stdio::from(writer))
                    .stderr(Stdio::inherit())
                    .spawn()
                    .expect("spawn the pico program via stdbuf"),
            )
            .holding(held),
            stdout,
        };
        match started.printed(READY_WAIT, "to say it is ready", |captured| {
            captured.contains(ready)
        }) {
            Ok(_) => return started,
            Err(why) => eprintln!("attempt {attempt}/{OPEN_ATTEMPTS}: {why}"),
        }
    }
    panic!("no pico {program} was ready in {OPEN_ATTEMPTS} attempts");
}

/// A wz peer listening on loopback and a pico `z_sub_attachment` client subscribed on
/// `sub_key` through it.
pub(super) fn peer_and_pico_subscriber(sub_key: &str) -> (Session, PicoProgram) {
    let (peer, endpoint) = listening_peer();
    let subscriber = pico_client("z_sub_attachment", sub_key, &endpoint, DECLARED);
    (peer, subscriber)
}

/// Wait until `what` holds, or panic naming `entity` after `stall`.
fn matched(stall: Duration, entity: &str, what: impl Fn() -> bool) {
    let until = Instant::now() + stall;
    while !what() {
        assert!(
            Instant::now() < until,
            "{entity} never matched pico's entity"
        );
        sleep(Duration::from_millis(10));
    }
}

/// Wait until `publisher` matches a subscriber, pico's being the only one, or panic after
/// `stall`.
pub(super) fn publisher_matching(publisher: &Publisher<'_>, stall: Duration) {
    matched(
        stall,
        &format!("the wz publisher on {}", publisher.key_expr()),
        || {
            publisher
                .matching_status()
                .wait()
                .expect("the matching status of a declared publisher")
                .matching()
        },
    );
}

/// Wait until `querier` matches a queryable, pico's being the only one, or panic after
/// `stall`.
pub(super) fn querier_matching(querier: &Querier<'_>, stall: Duration) {
    matched(
        stall,
        &format!("the wz querier on {}", querier.key_expr()),
        || {
            querier
                .matching_status()
                .wait()
                .expect("the matching status of a declared querier")
                .matching()
        },
    );
}
