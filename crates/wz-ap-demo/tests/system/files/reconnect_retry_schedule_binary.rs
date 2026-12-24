// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! R2158 (open-debt item 230) — the re-dial schedule a CLIENT is configured
//! with is the one its `--reconnect` supervisor is handed.
//!
//! ## What item 230 was, and what it got wrong
//!
//! Measured at R311y849 and true until this round: `connect/retry` reached the
//! `--peer` and `--router-hat` arms and nothing else, so the client reconnect
//! supervisor took `ReconnectPolicy::default()` and had ZERO config input. The
//! item recorded that, and then recorded a VERDICT that does not follow — that
//! wiring the key here would be a divergence decision, because this supervisor's
//! parity target is pico's constant delay while `connect/retry` is zenoh's
//! exponential backoff.
//!
//! Both premises hold; the conclusion does not. Pico's constant is a POINT in
//! zenoh's parameter space, not a rival schedule — `RetryPolicy::constant(1000)`
//! is `{ period_init_ms: 1000, period_max_ms: 0, period_increase_factor: 1.0 }`,
//! the three fields of upstream's `ConnectionRetryConf`. So the surface is
//! zenoh's, the DEFAULT stays pico's, and nothing is traded. The refutation is
//! pinned as code in `runner::client_reconnect_schedule_tests`; what is pinned
//! HERE is the half no unit test can reach.
//!
//! ## Why a process test
//!
//! Three joints separate a config file from a re-dial, and only the last one is
//! new. That the file parses into a `RetryPolicy` is `zenoh_config`'s own unit
//! tests; that the policy becomes `--connect-retry <spec>` under the right
//! precondition is `args::stock_config_tests`; that
//! `Option<RetryPolicy> -> ReconnectPolicy` keeps pico's default is
//! `runner::client_reconnect_schedule_tests`. EVERY ONE OF THOSE PASSES with
//! `run_demo` still handing the supervisor `ReconnectPolicy::default()`, which
//! is exactly the state item 230 found and is open-debt item 479's class: a
//! seam proven on both sides and never joined. Only running the binary shows
//! the argv reaching the call.
//!
//! ## Why a REFUSED dial is the right shape
//!
//! `open_session_with_reconnect` dials once and returns `Err` if that fails —
//! the schedule governs re-dials after an ESTABLISHED link is lost, not the
//! first attempt. So this cannot count attempts the way
//! `wz_reads_a_stock_zenohd_config`'s LEG 5 counts them for `--peer`. What it
//! reads instead is the line the demo emits BEFORE it dials, naming the
//! resolved schedule and its SOURCE. That line is not a test affordance:
//! `parse_connect_retry`'s own doc names its absence as the failure mode —
//! "the node runs, dials, reconnects, and paces itself by a cadence the
//! operator did not ask for and no log line contradicts".
//!
//! The port is one the test holds refusing, deliberately: providing a listener
//! would need a second node and would prove nothing more, since the announce
//! precedes the dial either way, and a client whose first dial is refused ends
//! by itself, so the whole transcript is read after its end.
//!
//! ## The residue, stated rather than hidden
//!
//! The announce and the `reconnect_endpoint` call read ONE binding on adjacent
//! lines, so every natural way of removing the wiring moves both. A deliberate
//! edit that kept the announce and passed a different value to the supervisor
//! would pass this leg; short of a newtype only the supervisor could accept,
//! no instrument here rules that out, and a newtype for a demo's own concern
//! would be a library signature bent to a test.

use wz_runtime_tokio_test_support::refusing_port;

#[cfg(feature = "zenoh-config")]
use crate::program::Dir;
use crate::program::{run, Ran};

/// The three numbers every configured arm asks for. Deliberately unlike each
/// other and unlike BOTH defaults: with `init == max`, or a factor of 2 against
/// a power-of-two ceiling, a swapped pair still reads plausibly.
const SPEC: &str = "250,9000,1.5";

/// What the demo must announce for [`SPEC`].
const CONFIGURED: &str = "RECONNECT SCHEDULE init=250ms max=9000ms factor=1.5 source=connect/retry";

/// What it must announce when nothing configured one: pico's literal 1s re-arm,
/// flat forever. zenoh's default would read `init=1000ms max=4000ms factor=2`,
/// which SHARES its first wait with this — hence the whole line, not the init.
const PICO_DEFAULT: &str = "RECONNECT SCHEDULE init=1000ms max=0ms factor=1 source=pico-default";

/// Assert the demo announced exactly `want`, quoting the transcript otherwise. The run ends by
/// itself: the first dial is refused, and a client opens once.
fn assert_announced(case: &str, args: &[String], want: &str) {
    let Ran { stderr, .. } = run(args);
    let line = stderr
        .lines()
        .find(|line| line.contains("RECONNECT SCHEDULE"))
        .unwrap_or_else(|| {
            panic!(
                "{case}: the node announced no schedule at all.\nargv = {args:?}\n\
                 --- transcript ---\n{stderr}"
            )
        });
    assert!(
        line.ends_with(want),
        "{case}: the supervisor was handed a schedule nobody asked for.\n\
         argv     = {args:?}\n\
         expected = {want}\n\
         announced= {line}\n--- transcript ---\n{stderr}"
    );
}

/// The demo refuses an invocation that asks for no application behaviour at
/// all ("at least one of --key / --publish / ..."), and it refuses it BEFORE the
/// session role runs — so every arm here carries a subscriber keyexpr. A
/// subscriber rather than a publisher because it needs no `--value` partner:
/// the fewer words in the argv, the fewer ways an arm can fail for a reason
/// that is not the schedule.
fn argv(items: &[&str]) -> Vec<String> {
    items
        .iter()
        .map(|s| String::from(*s))
        .chain(["--key".to_string(), "demo/**".to_string()])
        .collect()
}

/// ① from the command line — `--connect-retry` reaches the supervisor.
///
/// The argv half runs in EVERY build, which is why it is here rather than only
/// behind `zenoh-config`: `pre-push` runs the changed crate's tests at default
/// features, so the wiring this round added is watched before the push and not
/// only by a hosted lane.
#[test]
fn a_typed_schedule_reaches_the_reconnect_supervisor() {
    let dead = refusing_port();
    let target = format!("tcp/{}", dead.addr());
    assert_announced(
        "typed --connect-retry",
        &argv(&["--connect", &target, "--reconnect", "--connect-retry", SPEC]),
        CONFIGURED,
    );
}

/// ② from the command line — no flag leaves pico's constant in place.
///
/// The control for the case above, and the one a "unify the two defaults" round
/// would break first.
#[test]
fn an_untyped_schedule_leaves_the_supervisor_on_picos_constant() {
    let dead = refusing_port();
    let target = format!("tcp/{}", dead.addr());
    assert_announced(
        "no --connect-retry",
        &argv(&["--connect", &target, "--reconnect"]),
        PICO_DEFAULT,
    );
}

/// ① from a FILE — the invocation item 230 is actually about.
///
/// `wz-ap-demo --config their.json5 --reconnect`: the document supplies the
/// role, the dial and the schedule; the operator types only the lifecycle. That
/// is the whole chain — JSON5 leaf, expansion, parser, supervisor — in one
/// process, and every joint in it was provable separately while the last one
/// was missing.
#[cfg(feature = "zenoh-config")]
#[test]
fn a_config_file_schedule_reaches_the_reconnect_supervisor() {
    let dir = Dir::new();
    let dead = refusing_port();
    let path = dir.write(
        "z.json5",
        &format!(
            r#"{{ mode: "client",
                  connect: {{ endpoints: ["tcp/{}"],
                             retry: {{ period_init_ms: 250, period_max_ms: 9000,
                                      period_increase_factor: 1.5 }} }} }}"#,
            dead.addr()
        ),
    );
    assert_announced(
        "--config with connect/retry",
        &argv(&["--config", &path, "--reconnect"]),
        CONFIGURED,
    );
}

/// ② from a FILE — the SAME document with the block deleted.
///
/// Two runs of one binary differing in one block. If the announce does not move
/// between this arm and the one above, the file reached nothing whatever the
/// config report says — the discipline
/// `the_retry_schedule_a_stock_zenohd_config_carries_is_the_one_the_node_runs`
/// established for the `--peer` arm, asked of the client one.
#[cfg(feature = "zenoh-config")]
#[test]
fn a_config_file_without_the_block_leaves_picos_constant() {
    let dir = Dir::new();
    let dead = refusing_port();
    let path = dir.write(
        "z.json5",
        &format!(
            r#"{{ mode: "client",
                  connect: {{ endpoints: ["tcp/{}"] }} }}"#,
            dead.addr()
        ),
    );
    assert_announced(
        "--config without connect/retry",
        &argv(&["--config", &path, "--reconnect"]),
        PICO_DEFAULT,
    );
}
