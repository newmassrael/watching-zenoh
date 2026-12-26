// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The door a test goes through for the network it runs in (docs/design/test-fixtures.md,
//! "Network fixtures"). A test whose verdict depends on the network names one of the networks
//! declared in `scripts/lib/fixtures.toml`, and runs in a fresh network stack built as that
//! network by `scripts/lib/netns-topology.sh`, so its verdict is about wz and not about the
//! routing or the filtering of the host it happens to run on.
//!
//! The test enters the network itself, so a test run by name and the lane that runs it see the
//! same network: outside it, [`enter_network`] runs the same test binary on that one test inside
//! a new stack and returns [`NetworkRun::RanInChild`] once the child ran it and it passed; inside
//! it, it returns [`NetworkRun::Here`] and the body runs. A network that cannot be made fails the
//! test with the reason: it is never a skip.
//!
//! The stack is Linux's. On any other host there is none to make, and what a lane there asks is
//! how wz does on that host, its own network included: the body runs in the host's.

use std::io::{BufRead, BufReader, Read, Write};
use std::path::Path;
use std::process::{Command, ExitStatus, Stdio};

use crate::checkout_root;
use crate::fixture;

/// The program that builds the networks, relative to the checkout.
pub const NETWORK_PROGRAM: &str = "scripts/lib/netns-topology.sh";

/// The variable that names the network a process runs in, set by [`NETWORK_PROGRAM`].
pub const NET_FIXTURE_ENV: &str = "WZ_NET_FIXTURE";

/// The network a lane runs every test in: `lo` alone. A test whose door names another network
/// leaves it for a fresh stack of that network; a process in any other network is refused one.
pub const BASE_NETWORK: &str = "isolated";

/// The fixture that runs a program on a clock of its own (`crates/wz-test-clock`), and the variable
/// every process on one has.
const CLOCK: (&str, &str) = ("wz-test-clock", "WZ_TEST_CLOCK");

/// Where the body of a test that called [`enter_network`] runs.
#[must_use = "a test whose body ran in the network's child returns without running it again"]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NetworkRun {
    /// This process is in the network: run the body.
    Here,
    /// The body ran, and passed, in a child in the network: return.
    RanInChild,
}

/// Where a process that runs in `current`, on a host that `makes_stacks` of its own or makes none,
/// stands for a test that asks for `network`.
fn placement(
    network: &str,
    current: Option<&str>,
    makes_stacks: bool,
) -> Result<NetworkRun, String> {
    match current {
        Some(here) if here == network => Ok(NetworkRun::Here),
        None | Some("") if !makes_stacks => Ok(NetworkRun::Here),
        None | Some("") | Some(BASE_NETWORK) => Ok(NetworkRun::RanInChild),
        Some(here) => Err(format!(
            "this process runs in the {here} network and the test asks for {network}: a test \
             runs in one network"
        )),
    }
}

/// [`placement`] of a test that asks for a clock as well: the body runs in a process that is on one.
fn placement_on_a_clock(
    network: &str,
    current: Option<&str>,
    is_on_a_clock: bool,
) -> Result<NetworkRun, String> {
    // A host that makes no stack keeps no clock either, so the child says why there is none.
    match placement(network, current, true)? {
        NetworkRun::Here if !is_on_a_clock => Err(format!(
            "this process runs in the {network} network on the host's clock, and the test asks for \
             one of its own"
        )),
        placed => Ok(placed),
    }
}

/// Whether the child that ran `test` in a network ran it and it passed: it exited 0, libtest
/// reported exactly one test run and passed, and nothing in it skipped (a line that begins
/// `skip:`, the form this workspace's tests skip with).
fn judge_child(success: bool, stdout: &str, stderr: &str) -> Result<(), String> {
    let reason: Vec<&str> = stderr
        .lines()
        .filter(|line| line.starts_with("netns-topology:") || line.starts_with("wz-test-clock:"))
        .collect();
    if !success {
        return Err(if reason.is_empty() {
            "it did not pass; its output is above".to_owned()
        } else {
            reason.join("; ")
        });
    }
    if stdout
        .lines()
        .chain(stderr.lines())
        .any(|line| line.trim_start().starts_with("skip:"))
    {
        return Err("it skipped, so the witness never ran".to_owned());
    }
    if !stdout
        .lines()
        .any(|line| line.starts_with("test result: ok. 1 passed;"))
    {
        return Err("it ran no test: the name matched none of this binary's".to_owned());
    }
    Ok(())
}

/// How a line begins that a test writes while the event it waits for has not come
/// (`wz_host_test_support::stall::until`).
const WAITING: &[u8] = b"WAITING: ";

/// All that `from`, a child's standard error, says to its end. Its waits are written to `to` as
/// they come: a test whose event never comes is ended from outside, and nothing it wrote is read
/// after that.
fn relay_waits(from: impl Read, mut to: impl Write) -> String {
    let mut from = BufReader::new(from);
    let mut said = String::new();
    let mut line = Vec::new();
    while from.read_until(b'\n', &mut line).is_ok_and(|read| read > 0) {
        if line.starts_with(WAITING) {
            // A log that is gone is no reason to end the test.
            let _ = to.write_all(&line);
        }
        said.push_str(&String::from_utf8_lossy(&line));
        line.clear();
    }
    said
}

/// Run `command` to its end: its status, and all it wrote to its standard output and to its
/// standard error, whose waits are on this process's as they come. It has no deadline: what a test
/// waits for is the test's to say, and a child that hangs is ended with its caller.
pub fn output_relaying_waits(
    command: &mut Command,
) -> std::io::Result<(ExitStatus, String, String)> {
    let mut child = command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()?;
    let errors = child.stderr.take().expect("the child's stderr is piped");
    let relay = std::thread::spawn(move || relay_waits(errors, std::io::stderr()));
    let out = child.wait_with_output()?;
    let stderr = relay.join().expect("the reader of the child's stderr");
    Ok((
        out.status,
        String::from_utf8_lossy(&out.stdout).into_owned(),
        stderr,
    ))
}

/// The command that runs `test` of the test binary `exe` in a fresh `network` stack, by `clock` where
/// one is given: the program that runs it on a clock of its own.
fn child_command(
    checkout: &Path,
    network: &str,
    clock: Option<&Path>,
    exe: &Path,
    test: &str,
) -> Command {
    let mut command = Command::new("bash");
    command
        .arg(checkout.join(NETWORK_PROGRAM))
        .args(["--fixture-exec", network, "--"])
        .args(clock)
        .arg(exe)
        .args([
            "--exact",
            test,
            "--include-ignored",
            "--nocapture",
            "--test-threads=1",
        ])
        .current_dir(checkout);
    command
}

/// Run the calling test in `network`. `test` is the test's name as libtest knows it (spell it
/// with [`crate::libtest_name!`]; a bare function name matches nothing in a merged executable).
/// `fixtures` are the test fixtures from a store the test reads ([`crate::ensure_fixture`]): they
/// are made before the stack is, because a stack of its own has no route out, so a recipe that
/// fetches could not run in it; inside, the test finds them made, and a store fixture missing
/// there fails the test with this list named. A fixture cargo builds from this tree (store
/// `cargo`) is not listed: inside, its build runs offline from the tree and the local registry.
///
/// Inside the network this returns [`NetworkRun::Here`], as it does on a host that is not Linux,
/// whose one network is the host's. Outside it, it runs the test in a child
/// in a fresh stack and returns [`NetworkRun::RanInChild`] when the child ran it and it passed,
/// and panics with the reason otherwise: no stack can be made here, the network would not build,
/// the test failed, skipped or ran nothing. The test returns on `RanInChild`:
///
/// ```ignore
/// if wz_codegen_build::enter_network("multicast-loopback", &wz_codegen_build::libtest_name!(this_test), &["zenohd"])
///     == wz_codegen_build::NetworkRun::RanInChild
/// {
///     return;
/// }
/// ```
pub fn enter_network(network: &str, test: &str, fixtures: &[&str]) -> NetworkRun {
    let current = std::env::var(NET_FIXTURE_ENV).ok();
    match placement(network, current.as_deref(), cfg!(target_os = "linux")) {
        Ok(NetworkRun::Here) => return NetworkRun::Here,
        Ok(NetworkRun::RanInChild) => {}
        Err(why) => panic!("{why}"),
    }
    for fixture in fixtures {
        crate::ensure_fixture(fixture);
    }
    run_in_child(
        child_command(&checkout_root(), network, None, &this_binary(), test),
        network,
        test,
    )
}

/// [`enter_network`] for a test whose verdict depends on when something comes: the child runs on a
/// clock of its own, with every process the test starts (`docs/deterministic-tests.md`, section 13).
/// Time stands still there while any of them runs, so no deadline of the test or of a program under
/// it is missed for the host's load, and none is waited for. The child is handed `fixtures` and
/// builds none itself.
///
/// The clock is Linux's alone: on another host the test fails with that reason, and is one to
/// compile for Linux.
pub fn enter_network_on_a_clock(network: &str, test: &str, fixtures: &[&str]) -> NetworkRun {
    let (clock, on_a_clock) = CLOCK;
    let current = std::env::var(NET_FIXTURE_ENV).ok();
    let is_on_a_clock = std::env::var_os(on_a_clock).is_some();
    match placement_on_a_clock(network, current.as_deref(), is_on_a_clock) {
        Ok(NetworkRun::Here) => return NetworkRun::Here,
        Ok(NetworkRun::RanInChild) => {}
        Err(why) => panic!("{why}"),
    }
    let clock = crate::ensure_fixture(clock);
    let mut command = child_command(
        &checkout_root(),
        network,
        Some(&clock),
        &this_binary(),
        test,
    );
    fixture::hand_on(&mut command, fixtures);
    run_in_child(command, network, test)
}

fn this_binary() -> std::path::PathBuf {
    std::env::current_exe().expect("the path of this test binary")
}

/// Run `command`, which runs `test` in `network`, and panic unless the test passed there.
fn run_in_child(mut command: Command, network: &str, test: &str) -> NetworkRun {
    let (status, stdout, stderr) =
        output_relaying_waits(&mut command).unwrap_or_else(|e| panic!("run {command:?}: {e}"));
    print!("{stdout}");
    eprint!("{stderr}");
    if let Err(why) = judge_child(status.success(), &stdout, &stderr) {
        panic!("{test} in the {network} network ({NETWORK_PROGRAM}, {status}): {why}");
    }
    NetworkRun::RanInChild
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Turned red by a wait held back to the child's end, by a line that is no wait relayed, or by
    /// one left out of what is judged.
    #[test]
    fn a_childs_waits_are_relayed_and_all_it_said_is_kept() {
        let said = "skip: a\nWAITING: the answer, 10 s so far\nthread x panicked\nWAITING: cut";
        let mut relayed = Vec::new();
        assert_eq!(relay_waits(said.as_bytes(), &mut relayed), said);
        assert_eq!(
            String::from_utf8(relayed).unwrap(),
            "WAITING: the answer, 10 s so far\nWAITING: cut"
        );
    }

    const PASSED: &str = "running 1 test\ntest x ... ok\n\ntest result: ok. 1 passed; 0 failed;\n";

    #[test]
    fn a_process_outside_any_network_runs_the_test_in_a_child() {
        assert_eq!(
            placement("multicast-loopback", None, true),
            Ok(NetworkRun::RanInChild)
        );
        assert_eq!(
            placement("multicast-loopback", Some(""), true),
            Ok(NetworkRun::RanInChild)
        );
    }

    /// A host with no stack of its own to make runs the body in the host's network. Turned red by
    /// asking it for a stack, which fails every such test there.
    #[test]
    fn a_host_that_makes_no_stack_runs_the_body_in_its_own_network() {
        for outside in [None, Some("")] {
            assert_eq!(
                placement("multicast-loopback", outside, false),
                Ok(NetworkRun::Here)
            );
        }
        assert!(placement("multicast-loopback", Some("raw-ethernet"), false).is_err());
    }

    #[test]
    fn a_process_in_the_network_runs_the_body() {
        assert_eq!(
            placement("multicast-loopback", Some("multicast-loopback"), true),
            Ok(NetworkRun::Here)
        );
    }

    #[test]
    fn a_process_in_the_base_network_runs_another_network_in_a_child_and_its_own_here() {
        assert_eq!(
            placement("multicast-loopback", Some(BASE_NETWORK), true),
            Ok(NetworkRun::RanInChild)
        );
        assert_eq!(
            placement(BASE_NETWORK, Some(BASE_NETWORK), true),
            Ok(NetworkRun::Here)
        );
    }

    #[test]
    fn a_process_in_another_network_is_refused() {
        let why = placement("multicast-loopback", Some("raw-ethernet"), true).unwrap_err();
        assert!(why.contains("runs in the raw-ethernet network"), "{why}");
    }

    #[test]
    fn a_child_that_ran_the_test_and_passed_is_a_pass() {
        assert_eq!(judge_child(true, PASSED, ""), Ok(()));
    }

    #[test]
    fn a_child_that_failed_gives_the_networks_reason() {
        let why = judge_child(
            false,
            "",
            "netns-topology: no network stack for the multicast-loopback network here\n",
        )
        .unwrap_err();
        assert!(why.contains("no network stack"), "{why}");
        let why = judge_child(false, "", "").unwrap_err();
        assert!(why.contains("did not pass"), "{why}");
    }

    #[test]
    fn a_child_that_skipped_is_not_a_pass() {
        let why = judge_child(true, &format!("skip: no oracle\n{PASSED}"), "").unwrap_err();
        assert!(why.contains("skipped"), "{why}");
    }

    #[test]
    fn a_child_that_ran_no_test_is_not_a_pass() {
        let why = judge_child(true, "test result: ok. 0 passed; 0 failed;\n", "").unwrap_err();
        assert!(why.contains("ran no test"), "{why}");
    }

    fn arguments_of(command: &Command) -> Vec<String> {
        let arguments = command.get_args();
        arguments
            .map(|a| a.to_string_lossy().into_owned())
            .collect()
    }

    /// Turned red by a body run on the host's clock, where a process is in the network already.
    #[test]
    fn a_test_that_asks_for_a_clock_runs_its_body_on_one_alone() {
        let placed = |current, is_on_a_clock| {
            placement_on_a_clock("multicast-loopback", current, is_on_a_clock)
        };
        assert_eq!(placed(None, false), Ok(NetworkRun::RanInChild));
        assert_eq!(placed(Some(BASE_NETWORK), true), Ok(NetworkRun::RanInChild));
        assert_eq!(
            placed(Some("multicast-loopback"), true),
            Ok(NetworkRun::Here)
        );
        let why = placed(Some("multicast-loopback"), false).unwrap_err();
        assert!(why.contains("on the host's clock"), "{why}");
        let why = placed(Some("raw-ethernet"), true).unwrap_err();
        assert!(why.contains("runs in the raw-ethernet network"), "{why}");
    }

    /// Turned red by a clock put before the program that makes the network, whose tools would be
    /// on it, or its reason left out.
    #[test]
    fn the_clock_runs_the_test_inside_the_network() {
        let command = child_command(
            Path::new("/c"),
            "multicast-loopback",
            Some(Path::new("/clock")),
            Path::new("/t/it-0123"),
            "files::m::t",
        );
        let arguments = arguments_of(&command);
        assert_eq!(
            arguments[2..6],
            ["multicast-loopback", "--", "/clock", "/t/it-0123"]
        );
        let why = judge_child(false, "", "wz-test-clock: it calls alarm\n").unwrap_err();
        assert_eq!(why, "wz-test-clock: it calls alarm");
    }

    #[test]
    fn the_child_runs_the_one_test_in_the_named_network() {
        let command = child_command(
            Path::new("/c"),
            "multicast-loopback",
            None,
            Path::new("/t/it-0123"),
            "files::m::t",
        );
        assert_eq!(
            arguments_of(&command),
            [
                "/c/scripts/lib/netns-topology.sh",
                "--fixture-exec",
                "multicast-loopback",
                "--",
                "/t/it-0123",
                "--exact",
                "files::m::t",
                "--include-ignored",
                "--nocapture",
                "--test-threads=1",
            ]
        );
    }
}
