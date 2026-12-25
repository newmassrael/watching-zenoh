// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! An ordered GET/PUT script over ONE session.
//!
//! A host that reads a piece of live state for each request and one that reads it for each
//! connection answer a one-shot client identically, because each of that client's requests arrives
//! on a connection of its own. This binary dials a host, holds one session, and runs the steps its
//! command line gives, in their order, so the two hosts answer it differently:
//!
//! ```text
//! wz-e2e-admin-probe --connect <ADDR> --get <SELECTOR> \
//!     --put <KEY>=<VALUE> --get <SELECTOR>
//! ```
//!
//! ## What it reports
//!
//! Each GET logs `STEP <i> GET '<sel>' FINAL replies=<n>`. A permitted admin GET is answered with
//! one or more replies and a denied one with its Final alone, so the count is what a fixture reads;
//! what the count means is the fixture's to say, not this binary's.
//!
//! A step ends on its get's Final and never on a timer, and the next step begins only then. A get
//! its host never ended is told so by the session's own timeout reply, and the script stops there
//! with `SCRIPT ABORTED` and a failure exit: a step that did not run is never read as one that was
//! answered by nothing. After the last step the session stays up until the host ends it.

#[cfg(test)]
use wz_test_panics as _;

use std::io;
use std::process::ExitCode;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Arc;

use wz_e2e_harness::wz_capi_port::{GetOf, GetOrder, ReplyCallback, WireKey};
use wz_e2e_harness::wz_session_core::publish_options::PublishOptions;
use wz_e2e_harness::wz_session_core::query_options::QueryOptions;
use wz_e2e_harness::wz_session_core::reply_sink::{ReplyKind, ReplyRef};
use wz_e2e_harness::{run, Endpoint, Engine};

const BINARY: &str = "wz-e2e-admin-probe";

/// How long a get stands before the session ends it itself: what stops a host that never answers
/// from parking the script with no line saying why.
const GET_TIMEOUT_MS: u32 = 10_000;

fn main() -> ExitCode {
    let Some(args) = CliArgs::parse(std::env::args().skip(1)) else {
        eprintln!(
            "usage: {BINARY} --connect <ADDR> [--get <SELECTOR>] [--put <KEY>=<VALUE>] ...\n\
             \n\
             --get and --put may repeat; their ARGV ORDER is the execution order,\n\
             and every step runs on the ONE session this process opens."
        );
        return ExitCode::FAILURE;
    };
    let CliArgs { connect, steps } = args;

    let mut script = Script::of(steps);
    run(
        BINARY,
        Endpoint::Connect(connect),
        |_| Ok(()),
        move |engine| script.turn(engine),
    )
}

/// The steps left, and the get the script is waiting out.
struct Script {
    steps: std::vec::IntoIter<Step>,
    /// How many steps have begun, which numbers the step in hand.
    begun: usize,
    waiting: Option<(String, Arc<Get>)>,
    complete: bool,
}

/// What a get's callback tells the script.
#[derive(Default)]
struct Get {
    replies: AtomicUsize,
    timed_out: AtomicBool,
    over: AtomicBool,
}

/// Marks its get over: the engine lets go of the callback that holds it once the get has ended.
struct UntilOver(Arc<Get>);

impl Drop for UntilOver {
    fn drop(&mut self) {
        self.0.over.store(true, Ordering::SeqCst);
    }
}

impl Script {
    fn of(steps: Vec<Step>) -> Self {
        Self {
            steps: steps.into_iter(),
            begun: 0,
            waiting: None,
            complete: false,
        }
    }

    /// Run the steps that can run now: up to the next get whose Final has not come.
    fn turn(&mut self, engine: &Engine) -> io::Result<()> {
        loop {
            let n = self.begun;
            if let Some((selector, get)) = &self.waiting {
                if !get.over.load(Ordering::SeqCst) {
                    return Ok(());
                }
                if get.timed_out.load(Ordering::SeqCst) {
                    return Err(aborted(
                        n,
                        &format!("GET '{selector}' saw no Final within {GET_TIMEOUT_MS}ms"),
                    ));
                }
                log::info!(
                    "{BINARY}: STEP {n} GET '{selector}' FINAL replies={}",
                    get.replies.load(Ordering::SeqCst)
                );
                self.waiting = None;
            }
            let Some(step) = self.steps.next() else {
                if !self.complete {
                    self.complete = true;
                    log::info!("{BINARY}: SCRIPT COMPLETE steps={n}");
                }
                return Ok(());
            };
            self.begun += 1;
            let n = self.begun;
            match step {
                Step::Get(selector) => {
                    let get = ask(engine, n, &selector)?;
                    self.waiting = Some((selector, get));
                }
                Step::Put { key, value } => {
                    engine
                        .publish_on_wire_all(
                            &key,
                            &WireKey::literal(),
                            value.as_bytes(),
                            &PublishOptions::put(),
                        )
                        .map_err(|e| aborted(n, &format!("PUT '{key}' failed: {e:?}")))?;
                    log::info!("{BINARY}: STEP {n} PUT '{key}'='{value}' emitted");
                }
            }
        }
    }
}

/// The script's end at step `n`, for the reason `why`.
fn aborted(n: usize, why: &str) -> io::Error {
    io::Error::other(format!("SCRIPT ABORTED at step {n}: {why}"))
}

/// Ask `selector` as step `n`: its key is what stands before the first `?`, and what follows is
/// the query's parameters.
fn ask(engine: &Engine, n: usize, selector: &str) -> io::Result<Arc<Get>> {
    let (keyexpr, parameters) = selector.split_once('?').unwrap_or((selector, ""));
    let mut options = QueryOptions::get().with_timeout_ms(GET_TIMEOUT_MS);
    if !parameters.is_empty() {
        options = options.with_parameters(parameters.as_bytes().to_vec());
    }
    let get = Arc::new(Get::default());
    let held = UntilOver(Arc::clone(&get));
    let legs = engine
        .issue_get(
            &GetOrder::plain(keyexpr, &WireKey::literal(), GetOf::Query(options.ask())),
            None,
            ReplyCallback::shared(move |reply| hear(n, &held.0, reply)),
        )
        .map_err(|e| aborted(n, &format!("GET '{selector}' failed to issue: {e:?}")))?;
    if legs == 0 {
        return Err(aborted(n, &format!("GET '{selector}' was sent to no peer")));
    }
    log::info!("{BINARY}: STEP {n} GET '{selector}' issued");
    Ok(get)
}

/// Count and log one reply of step `n`, or note that the get ran out: the reply a session makes up
/// for a get at its deadline is the one that names no key.
fn hear(n: usize, get: &Get, reply: &ReplyRef<'_>) {
    if reply.kind == ReplyKind::Err && reply.keyexpr.is_empty() {
        get.timed_out.store(true, Ordering::SeqCst);
        return;
    }
    let seen = get.replies.fetch_add(1, Ordering::SeqCst) + 1;
    log::info!(
        "{BINARY}: STEP {n} GET reply #{seen} keyexpr='{}'",
        reply.keyexpr
    );
    // One log line for each line of a text body, so a fixture reads what the host said and not
    // only how often; a body that is no text is logged by its length.
    let body = reply.payload.to_vec();
    match std::str::from_utf8(&body) {
        Ok(text) => {
            for line in text.lines() {
                log::info!("{BINARY}: STEP {n} BODY #{seen} {line}");
            }
        }
        Err(_) => log::info!(
            "{BINARY}: STEP {n} BODY #{seen} <binary, {} bytes>",
            body.len()
        ),
    }
}

/// One scripted operation. Ordered by argv position, not by kind.
enum Step {
    Get(String),
    Put { key: String, value: String },
}

/// `--connect <ADDR>` plus the ordered step list. `--connect` is mandatory and
/// may appear once; the step flags may repeat.
struct CliArgs {
    connect: String,
    steps: Vec<Step>,
}

impl CliArgs {
    fn parse(mut args: impl Iterator<Item = String>) -> Option<Self> {
        let mut connect = None;
        let mut steps = Vec::new();
        while let Some(flag) = args.next() {
            match flag.as_str() {
                "--connect" => {
                    if connect.is_some() {
                        return None;
                    }
                    connect = Some(args.next()?);
                }
                "--get" => steps.push(Step::Get(args.next()?)),
                "--put" => {
                    // `KEY=VALUE`, split on the FIRST `=`: a zenoh keyexpr
                    // cannot contain one, and a value may.
                    let spec = args.next()?;
                    let (key, value) = spec.split_once('=')?;
                    steps.push(Step::Put {
                        key: key.to_string(),
                        value: value.to_string(),
                    });
                }
                _ => return None,
            }
        }
        // A script with no steps would open a session, log nothing a fixture
        // can read, and exit 0 — the population-of-zero green this tree
        // refuses everywhere else.
        if steps.is_empty() {
            return None;
        }
        Some(Self {
            connect: connect?,
            steps,
        })
    }
}
