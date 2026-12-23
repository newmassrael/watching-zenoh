// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! R311y702 ([REDACTED-REQ]) — the LIVE sink: a real session, and real Pushes on it.
//!
//! # What R311y700 left and why it was left
//!
//! That round built the plan, the schedule, the mutations and the extraction,
//! and stopped at a `Sink` trait with only a recording implementation. The
//! reason it stopped there is good and still holds: a decision that can only be
//! observed by putting packets on a wire is a decision nobody tests, so the
//! decisions became values first. What it left behind is the half a requirement
//! that says "re-inject into a new session" is actually about — this one.
//!
//! # Why it DIALS rather than listens
//!
//! Every `wz-e2e-*` binary in this workspace is an ACCEPTOR: it binds and waits
//! for a peer. That is the right shape for a fixture whose peer is a test
//! harness, and the wrong one for a replay tool: an operator replaying captured
//! traffic points it AT a running deployment, and asking that deployment to
//! connect out to the replay tool inverts who has to be reconfigured. So this
//! dials, and the peer it dials is any zenoh peer that accepts the link.
//!
//! # Why it opens as a peer on the zenoh API
//!
//! The session is the zenoh API's on the cooperative engine, opened from a
//! configuration this module writes, so the tool runs no runtime of its own:
//! [`crate::play`] is synchronous, the delay belongs to the sink, and each
//! put returns once the session has taken it. It announces itself as a peer
//! because a replay is a data source that a router treats as an ordinary peer,
//! which is what the captured publisher was. A peer's open waits for the
//! declarations of the node it dials, so a subscriber that node holds is known
//! before the first sample is put.

use zenoh::qos::CongestionControl;
use zenoh::{Config, Session, Wait};

use wz_session_core::endpoint::ShownEndpoint;
use wz_session_core::locator::parse_any_locator;

use crate::{play, Plan, Sink};

/// The id this tool announces. Fixed rather than random for the reason every
/// mutation in this crate is seeded: a replay a reader cannot repeat is a
/// report nobody can act on, and the id is what a capture of the replay
/// identifies the sender by.
const REPLAY_ZID: &str = "777a7270";

/// A sink that publishes onto an open session.
struct LiveSink<'a> {
    session: &'a Session,
    /// Named in the error a failed emission returns, so a reader learns WHICH
    /// sample the peer refused rather than only that one was refused.
    emitted: usize,
}

impl Sink for LiveSink<'_> {
    fn emit(&mut self, delay_millis: u64, keyexpr: &str, payload: &[u8]) -> Result<(), String> {
        if delay_millis > 0 {
            std::thread::sleep(std::time::Duration::from_millis(delay_millis));
        }
        // Block, not drop: a replay reports how many samples reached the wire,
        // and one the session dropped on a full queue would be counted as sent.
        self.session
            .put(keyexpr.to_owned(), payload.to_vec())
            .congestion_control(CongestionControl::Block)
            .wait()
            .map_err(|e| format!("emission {} to `{keyexpr}` was refused: {e}", self.emitted))?;
        log::info!(
            "wz-replay: emitted {} `{keyexpr}` {} byte(s)",
            self.emitted,
            payload.len()
        );
        self.emitted += 1;
        Ok(())
    }
}

/// Why a live replay could not run.
#[derive(Debug)]
pub enum LiveError {
    /// The `--connect` value is not a locator this build can dial.
    Locator(String),
    /// The configuration of the session refused a key this module wrote.
    Config(String),
    /// The peer did not complete a session handshake.
    Open(String),
    /// A sample was refused. Carries the index, so the reader knows where the
    /// replay stopped rather than only how many got through.
    Emission(usize, String),
}

impl core::fmt::Display for LiveError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::Locator(why) => write!(f, "--connect: {why}"),
            Self::Config(why) => write!(f, "the session's configuration: {why}"),
            Self::Open(why) => write!(f, "the peer did not open a session: {why}"),
            Self::Emission(at, why) => {
                write!(f, "stopped at emission {at}: {why}")
            }
        }
    }
}

/// Dial `connect`, open a session, and play `plan` into it.
///
/// Returns how many emissions reached the session. The count is what the
/// caller prints; a short one beside a longer plan is the signal that the peer
/// refused something, and [`LiveError::Emission`] says where.
pub fn run(connect: &str, plan: Plan) -> Result<usize, LiveError> {
    parse_any_locator(connect).map_err(|e| {
        LiveError::Locator(format!(
            "`{}` is not a locator: {e:?}",
            ShownEndpoint(connect)
        ))
    })?;
    let session = zenoh::open(replay_config(connect)?)
        .wait()
        .map_err(|e| LiveError::Open(e.to_string()))?;
    log::info!(
        "wz-replay: session open; replaying {} emission(s)",
        plan.emissions.len()
    );
    let mut sink = LiveSink {
        session: &session,
        emitted: 0,
    };
    let played = play(&plan, &mut sink).map_err(|(at, why)| LiveError::Emission(at, why));
    // The close sends what the session still holds before it ends the link, so
    // a count returned here is a count the peer was sent.
    let closed = session.close().wait();
    let sent = played?;
    closed.map_err(|e| LiveError::Open(format!("the session did not close: {e}")))?;
    Ok(sent)
}

/// The configuration of the replay's session: a peer with the fixed id that
/// dials `connect` once and listens on nothing, scouts nothing, and fails its
/// open when that endpoint does not answer, so an unreachable destination is a
/// refusal the caller can retry and report rather than a session that puts
/// into no link.
fn replay_config(connect: &str) -> Result<Config, LiveError> {
    let mut config = Config::default();
    for (key, value) in [
        ("mode", String::from("\"peer\"")),
        ("id", format!("\"{REPLAY_ZID}\"")),
        ("connect/endpoints", format!("[\"{connect}\"]")),
        ("connect/timeout_ms", String::from("0")),
        ("connect/exit_on_failure", String::from("true")),
        ("listen/endpoints", String::from("[]")),
        ("scouting/multicast/enabled", String::from("false")),
    ] {
        config
            .insert_json5(key, &value)
            .map_err(|e| LiveError::Config(format!("{key}: {e}")))?;
    }
    Ok(config)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The configuration is a peer's that dials the one endpoint once, listens
    /// on nothing and scouts nothing, under the fixed id. Turned red by a key
    /// left at zenoh's peer default (a listener on every interface, a dial
    /// retried without end, multicast scouting).
    #[test]
    fn the_replay_session_dials_its_destination_once_and_listens_on_nothing() {
        let config = replay_config("tcp/127.0.0.1:7447").expect("the keys are zenoh's");
        let read = |key: &str| config.get_json(key).expect(key).replace(' ', "");
        assert_eq!(read("mode"), "\"peer\"");
        assert_eq!(read("connect/endpoints"), "[\"tcp/127.0.0.1:7447\"]");
        assert_eq!(read("connect/timeout_ms"), "0");
        assert_eq!(read("connect/exit_on_failure"), "true");
        assert_eq!(read("listen/endpoints"), "[]");
        assert_eq!(read("scouting/multicast/enabled"), "false");
    }

    /// A destination that is not a locator is refused before any session is
    /// opened, by the value the operator typed.
    #[test]
    fn a_destination_that_is_not_a_locator_is_refused_by_its_text() {
        match run("not a locator", Plan::default()) {
            Err(LiveError::Locator(why)) => assert!(why.contains("not a locator"), "{why}"),
            other => panic!("expected a locator refusal, got {other:?}"),
        }
    }
}
