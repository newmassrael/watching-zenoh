// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! Test-only fixtures of the host that name no engine: the port pickers (`free_port`,
//! `refusing_port` and the claims behind them) and, behind `tls-fixtures`, the self-signed
//! certificates and rustls configs of the TLS tests.
//!
//! Their own crate so that a test build of the cooperative engine reaches them without a
//! dependency that names the tokio engine: nothing here builds on an async runtime, and the
//! crate's graph holds no tokio. `wz-runtime-tokio-test-support` re-exports all of it for the
//! tests that also take its session fixtures.

#[cfg(test)]
use wz_test_panics as _;

use std::sync::Mutex;

// The one wait of a test on the host for an event of the code under test.
pub mod stall;

// A stock zenohd read as up from the dial it makes once its listeners are bound.
pub mod dial_back;

// The time of a simulated world, which stands still until the test moves it.
pub mod still_clock;

// The seeds the simulated worlds of the tests run under.
pub mod seeds;

// What a harness that feeds a session bytes shares with the next.
pub mod fed_input;

// The tasks of a test, polled where it says or turned to their ends in the order of a seed.
pub mod turns;

// The bytes a frame leaves in a value moved out of it, told by what the stack held before.
pub mod stack;

// A multicast group of a test's own on the host's loopback.
pub mod loopback_group;

// The storage a program gives a door that lays an object in it.
pub mod program_storage;

// What the rounds of an operation allocate, over an allocator that counts.
pub mod heap_count;

// The kernel buffers of this process's own sockets, found by their port.
#[cfg(unix)]
pub mod socket_buffers;

// Where the kernel holds this process's own sockets: their device, their mark, their address.
#[cfg(target_os = "linux")]
pub mod socket_place;

// A port the kernel chose, which the test keeps while a listener of another's binds it.
#[cfg(any(target_os = "linux", target_os = "windows"))]
pub mod kept_port;

// Bytes with nothing readable after them.
pub mod page_end;

// A peer of a pre-shared key that speaks no TLS 1.3.
#[cfg(feature = "tls-fixtures")]
pub mod tls12_peer;

/// A command that runs one test of the running test binary, named by its whole path, as a process
/// of its own: the test runs whether it is ignored or not, alone, with what it prints shown. The
/// path is a literal at every call: it is how the records tell that a run of the caller is a run
/// of the child too (`scripts/lib/test_sets.py`, `CHILD_HELPER`), so a child run another way is
/// a test no leg runs.
pub fn child_test(path: &str) -> std::process::Command {
    let mut command = std::process::Command::new(
        std::env::current_exe().expect("the running test binary has a path"),
    );
    command
        .args([
            path,
            "--exact",
            "--include-ignored",
            "--nocapture",
            "--test-threads=1",
        ])
        .stdin(std::process::Stdio::null());
    command
}

/// What says to a test that its process is its own ([`ran_alone`]).
const ALONE: &str = "WZ_TEST_ALONE";

/// Whether the calling test has been run already, in a process no other test runs in: `child` is
/// the [`child_test`] that names the calling test itself, which is run to its end here, and there
/// is answered `false`, so that it goes on. What a process holds once (a place, a cache, a pool) is
/// then the test's own from its first call to its last: it asks once for what its calls left
/// there, with no other test's to wait out. Under an interpreter, which starts no process and runs
/// one test at a time, the answer is `false` at once.
///
/// # Panics
/// When the test fails in the process of its own, with what that process printed, and when
/// `child` names no test.
#[must_use = "a test run already returns at once"]
pub fn ran_alone(mut child: std::process::Command) -> bool {
    if cfg!(miri) || std::env::var_os(ALONE).is_some() {
        return false;
    }
    let ran = child
        .env(ALONE, "1")
        .output()
        .expect("the running test binary starts again");
    assert!(
        ran_its_test(&ran),
        "{child:?} answered {}\n{}{}",
        ran.status,
        String::from_utf8_lossy(&ran.stdout),
        String::from_utf8_lossy(&ran.stderr)
    );
    true
}

/// Whether `ran`, a [`child_test`] run to its end, ran one test and it passed. A path that names
/// none passes with nothing run.
fn ran_its_test(ran: &std::process::Output) -> bool {
    ran.status.success()
        && String::from_utf8_lossy(&ran.stdout).contains("test result: ok. 1 passed; 0 failed")
}

/// Ports this process has already handed out. See [`free_port`].
static HANDED_OUT_PORTS: Mutex<Vec<u16>> = Mutex::new(Vec::new());

/// Record `port` as handed out by this process, in ONE step with asking whether it
/// already was: `false` means this process gave the number to someone before.
///
/// This is what keeps two THREADS of a process from drawing the same number, on every
/// host. The cross-process claim (`claim_file_in`) is a `flock`, which exists on unix
/// only, and on unix it also keeps two threads apart because two descriptors of one file
/// conflict. Elsewhere the claim is absent, and a pick checked only against the kernel's
/// socket table cannot tell a number another thread has drawn and not yet bound from a
/// free one: both threads see it free, both go on to bind it, and where a listener sets
/// `SO_REUSEADDR` (every wz listener does, as upstream's does) Windows lets both
/// succeed. A dial then reaches the other round's listener. A hosted run counted that as
/// 1 of 1200 dials; eight rounds live at once drawing from about 8192 numbers meet about
/// once in that many, which is the whole of that count.
fn record_in_process(port: u16) -> bool {
    let mut seen = HANDED_OUT_PORTS.lock().expect("port ledger");
    if seen.contains(&port) {
        return false;
    }
    seen.push(port);
    true
}

/// How many candidates [`free_port`] will reject before giving up. A bound
/// rather than a loop, for the reason every other limit in this workspace has
/// one: the number of attempts must not be decided by the kernel.
const FREE_PORT_ATTEMPTS: usize = 64;

/// A loopback TCP port no caller IN THIS PROCESS has been given before.
///
/// R311y867 (unregistered debt 264). Sixteen test files each carried their own
/// copy of this, and every copy was the same three lines: bind `127.0.0.1:0`,
/// read the port, DROP THE LISTENER, hand the number to something that will
/// bind it later. That gap is a time-of-check-to-time-of-use race, and it is
/// not theoretical — it took Layer C1cc red on hosted run 32198505957, where
/// `a_put_on_a_session_with_no_peer_still_reaches_its_own_subscriber` got
/// `z_open` = -4 (`locality_roundtrip.rs:92`) with the other eight tests in the
/// same binary green.
///
/// WHY THE PROCESS IS THE RIGHT SCOPE FOR THE LEDGER. `cargo test` runs one
/// binary's `#[test]` fns on many threads and the binaries themselves one after
/// another, so two callers of THIS function can only collide as two THREADS.
/// Remembering what has been handed out closes that case.
///
/// WHY THE NUMBER IS NEVER THE KERNEL'S TO OFFER, which the ledger could not
/// close and the first version of this function left open. The caller is a test
/// that hands the number to a session it has not opened yet, and every session
/// opened as a peer binds a `tcp/[::]:0` listener of its own: a `bind(:0)` from
/// another test of the same binary. A number this function took from the kernel
/// and released is in the pool that `bind(:0)` draws from, and measured on a
/// 2-core host with 8 threads opening and closing peer sessions beside a
/// late-listener leg, the draw landed on the leg's number (3 times in 1050
/// legs; 22 of 960 whole-binary runs failed with 24 copies on the same cores).
/// The consequences were not one failure but four: the late listener could not
/// bind (`z_open` = -4), a client that must wait for a listener 400 ms late
/// dialled the other session's listener and opened after 105 ms, a peer's start
/// window ended early because its dial was answered, and a dial that must have
/// been refused succeeded. None of them is a wz fault and a ledger cannot see
/// any of them, because the other caller never asked this function for anything.
///
/// So the number comes from a range the kernel does not autoselect from
/// ([`autoselect_range`]): `bind(:0)` anywhere in this process, or in a child it
/// spawns, cannot be given it, whatever the load. A candidate is probed by an
/// explicit bind, which is also what refuses a number a running service holds.
///
/// WHAT IS NOT CLOSED, stated rather than implied: a process that binds this
/// very number EXPLICITLY between this call and the caller's bind — another
/// test binary if a runner ever parallelises them with a picker that also
/// chooses explicitly, or a service that starts on a fixed port — can still take
/// it. Candidates are drawn at random from a range of thousands, so two
/// pickers meet rarely, and nothing a function returning a `u16` can do closes
/// it: that needs the caller to hold the listener until it hands the socket
/// over, which the C ABI under test cannot accept.
///
/// CAPACITY, because the claim that keeps two processes apart has a price. A
/// number handed out is claimed (see `claim_across_processes`) for as long as the
/// process lives: this function cannot know when its caller has finished with
/// the number, so it never lets one go. The numbers come from one range of at
/// most 8192 (the span below the kernel's autoselect range), so the processes
/// that pick through this crate AT THE SAME TIME share 8192 numbers between
/// them, and a process that has been handed N of them leaves 8192 - N to the
/// rest. `cargo test` runs one binary at a time and a binary asks for a few dozen
/// at most, so the sequential case never comes near it. A runner that runs many
/// binaries at once, or one binary in many copies, is bounded by the sum of what
/// they ask for: when the range runs out the pick panics and says that the claim
/// registry refused the draws, which is a different message from a number that
/// something else holds.
///
/// AND NO SOCKET IS HELD for any moment while the number is chosen
/// ([`unbound_unautoselected`]): a probe that binds and closes at once leaves the
/// number bound in every child another thread forks while the probe is open, which
/// kept a program started for it from binding it (see `pick_in`).
pub fn free_port() -> u16 {
    // The ledger entry is made by the pick itself, atomically with the check.
    unbound_unautoselected()
}

/// The ledger half of the older, socket-holding [`free_port`], with the source of
/// candidates passed in so a test can feed it a candidate that was handed out
/// before. A candidate that is in the ledger is rejected with its listener held, and
/// the next one is taken. Kept for the tests that pin that shape.
#[cfg(test)]
fn hand_out(mut candidate: impl FnMut() -> (std::net::TcpListener, u16)) -> u16 {
    let mut rejected = Vec::new();
    for _ in 0..FREE_PORT_ATTEMPTS {
        let (listener, port) = candidate();
        let mut seen = HANDED_OUT_PORTS.lock().expect("port ledger");
        if seen.contains(&port) {
            // HELD, not dropped: releasing it here would let the very next
            // attempt draw the same number again.
            rejected.push(listener);
            continue;
        }
        seen.push(port);
        return port;
    }
    panic!(
        "free_port: {FREE_PORT_ATTEMPTS} consecutive candidates had already been \
         handed out in this process. Either a test is leaking ports faster than \
         the range can supply them, or the ledger is never cleared and this \
         binary has run for a very long time"
    );
}

/// The files that hold this process's claims, kept open for the process's life.
#[cfg(unix)]
static CLAIMS: Mutex<Vec<std::fs::File>> = Mutex::new(Vec::new());

/// Claim `port` against every OTHER process that picks through this crate,
/// for as long as this process lives. `false` means a live process holds it.
///
/// Two processes that each draw from the same few thousand numbers meet more
/// often than a reader expects: 24 copies of one test binary, each holding about
/// a dozen numbers, met 8 times in 960 runs on the first version of this picker
/// (a late listener that could not bind, a peer whose dial was answered by the
/// other copy's listener). A probe bind cannot see it, because the number is
/// handed out BEFORE its owner binds. So each handed-out number is also an
/// exclusive `flock` on a file named by the number, and a picker skips a number
/// whose file is locked.
///
/// `flock` and not a marker file: the kernel drops the lock when the descriptor
/// closes, including on `SIGKILL`, so a killed test cannot strand a number for
/// every later run. The files themselves are left behind and are harmless: an
/// unlocked file claims nothing. A host where the directory cannot be made, or
/// whose file system locks no file, has no registry, and the pick proceeds without
/// one. Where the directory stands, a file that cannot be opened is no such host: a
/// number handed out unclaimed would hide why, so the pick stops and says it
/// ([`stop`]). Non-unix hosts have no registry either, and no leg in this tree can
/// run a Windows implementation to test one.
///
/// This form claims and KEEPS the answer, which is what the tests of the claim
/// need. The picker itself goes through [`draw_in`], which claims BEFORE it binds.
#[cfg(all(unix, test))]
fn claim_across_processes(port: u16) -> bool {
    claim_in(&claims_dir(), port)
}

/// [`claim_across_processes`] against the registry in `dir`. The directory is a
/// parameter so that a test of the claim itself can use one no picker touches:
/// a test that kills a holder and expects to claim its number is, in the shared
/// directory, a race against every other process that is drawing numbers.
#[cfg(all(unix, test))]
fn claim_in(dir: &std::path::Path, port: u16) -> bool {
    match claim_file_in(dir, port) {
        Claim::Held(file) => {
            CLAIMS.lock().expect("claim registry").push(file);
            true
        }
        Claim::Unrecorded => true,
        Claim::Taken => false,
    }
}

/// What asking the registry about a number came to.
#[cfg_attr(not(unix), allow(dead_code))]
enum Claim {
    /// The number is ours: the `flock` on its file, held for as long as the file is.
    Held(std::fs::File),
    /// There is no registry to ask (the directory cannot be made, its file system
    /// locks no file, the host has none), and the pick goes on without one.
    Unrecorded,
    /// A live holder has it.
    Taken,
}

/// End a pick that cannot tell whether a number is free, with what it could not do and the
/// system's own reason. The usual one is a process that has no descriptor left, which the numbers
/// it was given take one each of.
fn stop(what: &str, why: &std::io::Error) -> ! {
    #[cfg(unix)]
    let held = CLAIMS.lock().map_or(0, |held| held.len());
    #[cfg(not(unix))]
    let held = 0;
    panic!(
        "picking a port: {what}: {why}. This process holds {held} claimed number(s), each an open \
         file until it exits: a run that opens many times asks for one number and uses it again, \
         or is given more files (`ulimit -n`)"
    )
}

/// Whether `why` is that the process, or the host, has no descriptor left: it then says nothing of
/// the number that was asked about.
fn no_descriptor(why: &std::io::Error) -> bool {
    #[cfg(unix)]
    let out = matches!(why.raw_os_error(), Some(libc::EMFILE | libc::ENFILE));
    #[cfg(not(unix))]
    let out = {
        let _ = why;
        false
    };
    out
}

/// Ask the registry in `dir` for `port` WITHOUT keeping the answer anywhere but in
/// the returned [`Claim`], so a caller that then fails to bind drops the file and
/// the number is free again.
#[cfg(unix)]
fn claim_file_in(dir: &std::path::Path, port: u16) -> Claim {
    use std::os::unix::io::AsRawFd;

    if std::fs::create_dir_all(dir).is_err() {
        return Claim::Unrecorded;
    }
    let path = dir.join(port.to_string());
    let opened = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(&path);
    let file = match opened {
        Ok(file) => file,
        Err(why) => stop(
            &format!("the claim of {port} does not open at {}", path.display()),
            &why,
        ),
    };
    // SAFETY: `file` owns a valid open descriptor for the whole call, and
    // `LOCK_EX | LOCK_NB` has no memory effects.
    let rc = unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) };
    if rc == 0 {
        return Claim::Held(file);
    }
    if std::io::Error::last_os_error().kind() == std::io::ErrorKind::WouldBlock {
        Claim::Taken
    } else {
        Claim::Unrecorded
    }
}

/// No registry on a host that is not unix: see the unix form.
#[cfg(not(unix))]
fn claim_file_in(_dir: &std::path::Path, _port: u16) -> Claim {
    Claim::Unrecorded
}

/// What one draw of a number came to.
enum Draw {
    /// Another claim holds the number and nothing was bound.
    Taken,
    /// Nobody claims it, but something is bound to it.
    Unbindable,
    /// The number is bound here and claimed.
    Bound(std::net::TcpListener),
}

/// Draw `port`: CLAIM IT FIRST, and bind only a number that is ours.
///
/// THE ORDER MATTERS. A number is handed out BEFORE its owner binds: a foreign
/// program is started with it, and binds a moment later. Binding a candidate first and
/// consulting the registry after (what this did) means every draw that lands on a number
/// somebody else has claimed and not yet bound takes that number for as long as the probe
/// lives, in the middle of the other process's window. zenoh-pico does not retry a failed
/// bind. A claimed number is therefore never bound by a draw, in any process that picks
/// through this crate and in this one.
///
/// This is the form for a caller that WANTS the socket (a refusing port holds one on
/// purpose). A caller that is about to hand the number to a program uses
/// [`unbound_unautoselected`], which holds no socket at all: see [`pick_in`] for why
/// even a probe that is closed at once is not harmless.
fn draw_in(dir: &std::path::Path, port: u16) -> Draw {
    let claim = claim_file_in(dir, port);
    if matches!(claim, Claim::Taken) {
        return Draw::Taken;
    }
    match std::net::TcpListener::bind(("127.0.0.1", port)) {
        Ok(listener) => {
            #[cfg(unix)]
            if let Claim::Held(file) = claim {
                CLAIMS.lock().expect("claim registry").push(file);
            }
            Draw::Bound(listener)
        }
        // `claim` is dropped here, and with it the `flock`: a number that cannot
        // be bound is not ours.
        Err(why) if no_descriptor(&why) => stop("no socket to bind a number with", &why),
        Err(_) => Draw::Unbindable,
    }
}

/// What one look at a number came to, for a pick that holds NO socket.
enum Pick {
    /// Another claim holds the number.
    Taken,
    /// Something is bound or connected on it.
    InUse,
    /// Nobody holds it, and it is claimed here.
    Free,
}

/// Whether anything at all uses `port` as its local port, over TCP or UDP: a number is
/// handed to links of both kinds, and a UDP or QUIC endpoint binds it as UDP. On Linux this
/// is the kernel's own socket tables, read without creating a socket; elsewhere it is a bind
/// of each kind that is dropped at once, which is the best a host without such a table can do.
fn port_in_use(port: u16) -> bool {
    #[cfg(target_os = "linux")]
    {
        let wanted = format!(":{port:04X}");
        let mut read_any = false;
        for table in [
            "/proc/net/tcp",
            "/proc/net/tcp6",
            "/proc/net/udp",
            "/proc/net/udp6",
        ] {
            let text = match std::fs::read_to_string(table) {
                Ok(text) => text,
                Err(why) if no_descriptor(&why) => {
                    stop(&format!("the sockets of {table} are not read"), &why)
                }
                Err(_) => continue,
            };
            read_any = true;
            let used = text.lines().skip(1).any(|line| {
                line.split_whitespace()
                    .nth(1)
                    .is_some_and(|local| local.ends_with(&wanted))
            });
            if used {
                return true;
            }
        }
        if read_any {
            return false;
        }
    }
    let refused = |why: std::io::Error| {
        if no_descriptor(&why) {
            stop("no socket to try a number with", &why);
        }
        true
    };
    std::net::TcpListener::bind(("127.0.0.1", port)).map_or_else(refused, |_| false)
        || std::net::UdpSocket::bind(("127.0.0.1", port)).map_or_else(refused, |_| false)
}

/// Look at `port` for a pick that must leave NO SOCKET behind: claim it, then ask the
/// kernel's table whether anything uses it.
///
/// WHY NOT BIND IT AND CLOSE IT, which is what a pick did for years. A socket that exists
/// is a file descriptor, and a descriptor is inherited by every `fork` another thread of
/// the process makes while it is open: the child holds a copy of the LISTENING socket
/// until its `exec` closes it, and the number stays bound for as long as that takes. A test
/// binary runs dozens of tests on threads, each starting programs, so the window between a
/// pick's bind and its close is crossed by somebody else's `fork` often enough to matter, and
/// on a machine short of CPUs the forked child waits milliseconds for its `exec`. The program
/// the number was picked for then binds it inside that wait and fails. Measured on the
/// zenoh-pico drop-in legs: the real library's `bind() failed for address 127.0.0.1: Address
/// already in use` with no socket on the number when anyone looked, the failed bind 1.3 to
/// 1.7 ms after the pick's own bind where a good one follows by about 5. A pick that creates
/// no socket has nothing to inherit.
fn pick_in(dir: &std::path::Path, port: u16) -> Pick {
    let claim = claim_file_in(dir, port);
    if matches!(claim, Claim::Taken) {
        return Pick::Taken;
    }
    if port_in_use(port) {
        // `claim` is dropped here, and with it the `flock`: a number in use is not ours.
        return Pick::InUse;
    }
    #[cfg(unix)]
    if let Claim::Held(file) = claim {
        CLAIMS.lock().expect("claim registry").push(file);
    }
    Pick::Free
}

/// A number the kernel does not autoselect, claimed by this process and used by nothing,
/// WITHOUT a socket held on it for any moment: see `pick_in`. The reservation of a number
/// for a program that is started a moment later, and the number a test hands to a session of
/// its own, are this.
pub fn unbound_unautoselected() -> u16 {
    let (first, last) = pick_range();
    let span = u64::from(last - first) + 1;
    let claims = claims_dir();
    let (mut in_use, mut claimed) = (0usize, 0usize);
    for _ in 0..FREE_PORT_ATTEMPTS {
        let port = first + (random_draw() % span) as u16;
        match pick_in(&claims, port) {
            // Free by the kernel's table and the claim registry: also not a number this
            // process gave out, which no table can show for one that is not bound yet.
            Pick::Free if record_in_process(port) => return port,
            Pick::Free | Pick::Taken => claimed += 1,
            Pick::InUse => in_use += 1,
        }
    }
    panic!(
        "unbound_unautoselected: {FREE_PORT_ATTEMPTS} draws from {first}..={last} found no \
         number. {in_use} were in use (something else on this host uses the number) and \
         {claimed} were refused by the claim registry (a live process picking through this \
         crate holds the number: claims last until the process exits, so the {span} numbers \
         of this range are shared by every such process at once)"
    );
}

/// The registry every picker of this user shares.
fn claims_dir() -> std::path::PathBuf {
    #[cfg(unix)]
    {
        // SAFETY: `getuid` has no arguments and no memory effects.
        let uid = unsafe { libc::getuid() };
        std::env::temp_dir().join(format!("wz-free-port-claims-{uid}"))
    }
    #[cfg(not(unix))]
    {
        std::env::temp_dir().join("wz-free-port-claims")
    }
}

/// The smallest span of ports the picker will draw from. A narrower range makes
/// two pickers meet often, which is the thing the range exists to avoid.
const MIN_PICK_SPAN: u32 = 1024;

/// How far below the autoselect range the picker's own range reaches.
const PICK_SPAN: u32 = 8192;

/// The first number a non-privileged process may bind explicitly.
const FIRST_UNPRIVILEGED_PORT: u32 = 1024;

/// The closed range `(first, last)` the kernel draws a `bind(:0)` number and an
/// outgoing connection's source number from on this host.
///
/// Linux states it in `/proc/sys/net/ipv4/ip_local_port_range`, 32768 to 60999
/// unless an administrator moved it; the BSD stack under macOS and Windows use
/// the IANA range, 49152 to 65535. The Linux file is read because a container or
/// a CI image does move it, and a hard-coded number would then be a claim about
/// a different host. An unreadable file is the Linux default: the range can only
/// be wrong that way on a host whose administrator moved it AND hid the file.
pub fn autoselect_range() -> (u16, u16) {
    #[cfg(target_os = "linux")]
    {
        let stated = std::fs::read_to_string("/proc/sys/net/ipv4/ip_local_port_range")
            .ok()
            .and_then(|text| {
                let mut numbers = text.split_whitespace().map(str::parse::<u16>);
                match (numbers.next(), numbers.next()) {
                    (Some(Ok(first)), Some(Ok(last))) if first <= last => Some((first, last)),
                    _ => None,
                }
            });
        stated.unwrap_or((32768, 60999))
    }
    #[cfg(not(target_os = "linux"))]
    {
        (49152, 65535)
    }
}

/// The closed range `(first, last)` the picker draws from: the ports just below
/// [`autoselect_range`], or, when that leaves too little room, the ports above it.
///
/// Below first, because nothing assigns a number there on its own and it keeps
/// clear of the top of the range where a high port is more likely to be one a
/// service chose. Panics when neither side has [`MIN_PICK_SPAN`] numbers, which
/// is a host whose autoselect range covers nearly all of the unprivileged ports:
/// there is then no number a test can be handed that the kernel will not also
/// offer to someone else, and saying so beats a pick that quietly can be stolen.
fn pick_range() -> (u16, u16) {
    let (first, last) = autoselect_range();
    // A host shared with other test runs can give a run a range of its own:
    // `WZ_TEST_PORT_RANGE=20000-21999`. Pickers that bind a candidate before they
    // claim it (every build of this crate before the claim moved ahead of the bind)
    // take, for the moment of a probe, a number a run of this crate has claimed
    // and not yet bound, and a range nobody else draws from is the one way to tell
    // that cause from a cause inside the run. It must lie outside the kernel's
    // autoselect range, for the reason the default does.
    if let Some((low, high)) = std::env::var("WZ_TEST_PORT_RANGE").ok().and_then(|text| {
        let (low, high) = text.split_once('-')?;
        Some((
            low.trim().parse::<u16>().ok()?,
            high.trim().parse::<u16>().ok()?,
        ))
    }) {
        assert!(
            u32::from(low) >= FIRST_UNPRIVILEGED_PORT
                && low <= high
                && (high < first || low > last),
            "WZ_TEST_PORT_RANGE={low}-{high} must be unprivileged, ordered, and outside the \
             kernel's autoselect range {first}..={last}"
        );
        return (low, high);
    }
    let below_end = u32::from(first).saturating_sub(1);
    let below_start = below_end
        .saturating_sub(PICK_SPAN - 1)
        .max(FIRST_UNPRIVILEGED_PORT);
    if below_end >= below_start && below_end - below_start + 1 >= MIN_PICK_SPAN {
        return (below_start as u16, below_end as u16);
    }
    let above_start = u32::from(last) + 1;
    let above_end = (above_start + PICK_SPAN - 1).min(u32::from(u16::MAX));
    if above_end >= above_start && above_end - above_start + 1 >= MIN_PICK_SPAN {
        return (above_start as u16, above_end as u16);
    }
    panic!(
        "the kernel's autoselect range {first}..={last} leaves no {MIN_PICK_SPAN}-port span \
         of unprivileged ports outside it, so no number can be handed to a test that a \
         bind(:0) elsewhere in the process could not also be given"
    );
}

/// A uniformly drawn value, from the standard library's per-instance random keys.
fn random_draw() -> u64 {
    use std::hash::{BuildHasher, Hasher};
    let mut hasher = std::collections::hash_map::RandomState::new().build_hasher();
    hasher.write_u32(std::process::id());
    hasher.finish()
}

/// Bind `127.0.0.1` on a port the kernel does not autoselect, and return the
/// listener with its number. The caller holds the listener for as long as the
/// number must stay its own: [`free_port`] drops it at once, a reservation that
/// wraps a child process holds it until the child has bound.
///
/// Reads no address back from the socket and takes none from the kernel: the
/// number is the one this function asked for, and a bind that fails (a number
/// something already holds, or a live process has claimed) is drawn again, at
/// most `FREE_PORT_ATTEMPTS` times (a private constant, so a code span).
///
/// Capacity: every number returned stays claimed until the process exits, and
/// the range is shared by every process that picks through this crate at the
/// same time; see [`free_port`].
pub fn bind_unautoselected() -> (std::net::TcpListener, u16) {
    let (first, last) = pick_range();
    let span = u64::from(last - first) + 1;
    let (mut unbindable, mut claimed) = (0usize, 0usize);
    let claims = claims_dir();
    for _ in 0..FREE_PORT_ATTEMPTS {
        let port = first + (random_draw() % span) as u16;
        match draw_in(&claims, port) {
            Draw::Bound(listener) => return (listener, port),
            Draw::Taken => claimed += 1,
            Draw::Unbindable => unbindable += 1,
        }
    }
    panic!(
        "bind_unautoselected: {FREE_PORT_ATTEMPTS} draws from {first}..={last} found no \
         number. {unbindable} could not be bound (something else on this host holds the \
         number) and {claimed} were refused by the claim registry (a live process picking \
         through this crate holds the number: claims last until the process exits, so \
         the {span} numbers of this range are shared by every such process at once)"
    );
}

/// A loopback TCP address that REFUSES connections for as long as the
/// returned socket is held.
///
/// R2778 (open-debt item 806) — the number is this end's port of a
/// connection the guard holds open, the listener it was made to gone. Nothing
/// listens on it, so a SYN from any other end matches no socket and the kernel
/// answers it with a reset (`ECONNREFUSED`); and the connection holds the
/// number, so no `bind(:0)` on the host is handed it and a plain bind of it
/// fails, so a dial that is meant to fail cannot be answered by anyone.
///
/// ⚠ WHY NOT BIND AND RELEASE, which is what five tests in this tree did and
/// what one of them was red for. A released number belongs to nobody, and the
/// kernel hands it to the next `bind(:0)` it sees — the listener of the node
/// under test included. Hosted run `35579977073` shows the cost exactly: a
/// node told to exit when its one peer was unreachable was given, as that
/// peer, the number its own `tcp/127.0.0.1:0` listener then received, so it
/// connected to ITSELF, reported its connect phase satisfied and never
/// exited. The helper that picked the number said in its own doc that a
/// stolen number could only make the dial succeed "and no arm here reads
/// that"; the exit arms read exactly that.
///
/// And why not a held std listener: `TcpListener::bind` always `listen()`s,
/// so a held listener ACCEPTS the connect into its backlog — the dial
/// succeeds and the failure arm under test never runs.
///
/// The guard is the value the caller keeps: the address is read OFF it, so
/// the natural use — `let dead = refusing_port();` then `dead.addr()` where
/// it is needed — holds the socket for the whole scope. Dropping it returns
/// the number to the pool and reopens the window this closes.
///
/// The one shared form of a shape two files had already written correctly
/// for themselves (`wz-integration-tests`' `closed_port`, whose own
/// discriminating test moved here with it, and a `refused_locator` of the
/// tokio engine's tests) and five had written the other way.
///
/// R2781 (open-debt item 810) — the socket also sets `SO_REUSEPORT`, which
/// is what lets [`RefusingPort::listen`] put a LISTENER on the same number
/// while this socket keeps holding it. A plain bind still fails (std's
/// `TcpListener::bind` does not set the option, and the kernel admits a
/// second socket to a port only when both did), so the reservation above is
/// unchanged; and a `bind(:0)` never picks a port another socket holds, with
/// or without the option, so nothing else on the host can be handed it (XNU
/// looks a port up with the connected sockets counted for every implicit
/// bind, `bsd/netinet/in_pcb.c` @ `Override wild = 1 for implicit bind`).
/// On macOS a bind of the number that sets `SO_REUSEADDR` (std's
/// `TcpListener::bind` does) is let in beside a connected socket, so the
/// reservation there is against `bind(:0)` and a plain bind.
///
/// R2782 — UNIX ONLY, that option and the `listen` it enables. `SO_REUSEPORT`
/// is a unix socket option and socket2 has no setter for it elsewhere; hosted
/// run 35620636972's Windows portability leg failed to COMPILE this crate on
/// exactly that call. Windows has a different sharing model (`SO_REUSEADDR`
/// there lets a second socket take a port another holds, and
/// `SO_EXCLUSIVEADDRUSE` forbids it), and no leg in this tree can run a
/// Windows implementation, so none is written: on a non-unix host this is the
/// held connection alone, and `listen` does not exist, which is a compile error
/// rather than an untested guess.
///
/// Why a held connection and not a socket bound and never listening: Linux
/// answers a SYN to such a socket with a reset, but XNU drops a SYN that finds a
/// socket in the CLOSED state without one, as 4.4BSD did
/// (`bsd/netinet/tcp_input.c` @ `if (tp->t_state == TCPS_CLOSED) {`), so on
/// macOS a connect to it waited out the kernel's connect timeout (75 s, measured
/// on the hosted macOS leg of run 37915005371). A connection's port is refused
/// alike on both.
pub fn refusing_port() -> RefusingPort {
    let peer = std::net::TcpListener::bind("127.0.0.1:0").expect("a listener to connect to");
    let socket = socket2::Socket::new(socket2::Domain::IPV4, socket2::Type::STREAM, None)
        .expect("a TCP socket");
    #[cfg(unix)]
    socket
        .set_reuse_port(true)
        .expect("SO_REUSEPORT, so a listener can share the held number");
    socket
        .connect(&peer.local_addr().expect("the listener's address").into())
        .expect("a connection to hold");
    let (far, _) = peer.accept().expect("the far end of the held connection");
    let addr = socket
        .local_addr()
        .expect("the held end's address is readable")
        .as_socket()
        .expect("an IPv4 socket address");
    RefusingPort {
        _socket: socket,
        _far: far,
        addr,
    }
}

/// A held, refusing loopback port — see [`refusing_port`].
#[must_use = "the port refuses only while this is held; dropping it frees the number"]
pub struct RefusingPort {
    /// Held, never read: its whole job is to keep the number bound.
    _socket: socket2::Socket,
    /// The other end of the held connection, held so the connection stays open.
    _far: std::net::TcpStream,
    addr: std::net::SocketAddr,
}

impl RefusingPort {
    /// The address that refuses, for as long as `self` lives.
    pub fn addr(&self) -> std::net::SocketAddr {
        self.addr
    }

    /// A LISTENER on this same number, for as long as it is held; dropping it
    /// returns the number to refusing, and it is never free in between.
    ///
    /// R2781 (open-debt item 810) — for a test whose peer must go AWAY and,
    /// in some tests, come back on the same address. The shape this replaces
    /// dropped a listener to make the address dead and bound a new one to
    /// bring it back; the drop freed the number, so another test's `bind(:0)`
    /// could take it -- answering the dial that was meant to be refused, or
    /// making the rebind fail. Here the number stays with `self` throughout.
    ///
    /// The listener is NON-BLOCKING, ready for tokio's `from_std`, because
    /// every caller in this tree drives it from a tokio test.
    ///
    /// Unix only, for the reason [`refusing_port`] gives.
    #[cfg(unix)]
    pub fn listen(&self) -> std::net::TcpListener {
        let socket = socket2::Socket::new(socket2::Domain::IPV4, socket2::Type::STREAM, None)
            .expect("a TCP socket");
        socket
            .set_reuse_port(true)
            .expect("SO_REUSEPORT, to share the number the guard holds");
        socket
            .bind(&self.addr.into())
            .expect("bind the held number beside its guard");
        socket.listen(128).expect("listen on the held number");
        socket
            .set_nonblocking(true)
            .expect("non-blocking, for tokio's from_std");
        socket.into()
    }
}

/// R311of — the loopback TLS config pair: one self-signed `localhost` cert the
/// server presents and the client trusts (added to a fresh root store). The
/// `tls_reconnect` module of wz-runtime-tokio's `session_reconnect_e2e` dials under it. Both
/// configs pin the `ring` crypto provider explicitly so the test does not
/// depend on a process-default provider being installed. Returns pure rustls
/// types and touches no wz type, so it carries no wz-runtime-tokio feature;
/// the `tls-fixtures` gate keeps rustls/rcgen out of the other 6 consumers of
/// this crate. The caller builds its own `ServerName` for the dial side.
#[cfg(feature = "tls-fixtures")]
pub fn loopback_tls_configs() -> (
    std::sync::Arc<rustls::ServerConfig>,
    std::sync::Arc<rustls::ClientConfig>,
) {
    use rustls::crypto::ring;
    use rustls::pki_types::{CertificateDer, PrivateKeyDer, PrivatePkcs8KeyDer};
    use rustls::{ClientConfig, RootCertStore, ServerConfig};
    use std::sync::Arc;

    let issued = rcgen::generate_simple_self_signed(vec!["localhost".to_string()])
        .expect("generate self-signed localhost cert");
    let cert_der: CertificateDer<'static> = issued.cert.der().clone();
    let key_der: PrivateKeyDer<'static> =
        PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(issued.key_pair.serialize_der()));

    let provider = Arc::new(ring::default_provider());

    let server_config = ServerConfig::builder_with_provider(provider.clone())
        .with_safe_default_protocol_versions()
        .expect("server default protocol versions")
        .with_no_client_auth()
        .with_single_cert(vec![cert_der.clone()], key_der)
        .expect("server single cert");

    let mut roots = RootCertStore::empty();
    roots.add(cert_der).expect("trust the self-signed cert");
    let client_config = ClientConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .expect("client default protocol versions")
        .with_root_certificates(roots)
        .with_no_client_auth();

    (Arc::new(server_config), Arc::new(client_config))
}

/// R311y365 — a fresh self-signed `localhost` cert + private key as PEM strings
/// `(cert_pem, key_pem)` — the file-material twin of [`loopback_tls_configs`]
/// for a caller that must hand cert/key to an EXTERNAL process by PATH (a
/// zenohd `--config` TLS listener cannot take a rustls `ServerConfig`, only PEM
/// files). Same rcgen `localhost` self-signed leaf; for a self-signed cert the
/// leaf IS its own root, so the SAME `cert_pem` doubles as the client's
/// `root_ca_pem` (`wz_runtime_tokio::session_open::TlsDialConfig::from_ca_pem`).
/// The caller writes the two PEMs to files and cleans them up.
#[cfg(feature = "tls-fixtures")]
pub fn localhost_cert_key_pem() -> (String, String) {
    let issued = rcgen::generate_simple_self_signed(vec!["localhost".to_string()])
        .expect("generate self-signed localhost cert");
    (issued.cert.pem(), issued.key_pair.serialize_pem())
}

/// A fresh self-signed certificate and its private key, PEM `(cert_pem, key_pem)`, whose only
/// names are `names`: for a dial whose roots vouch for the certificate and whose name check must
/// still refuse it, the name dialled being none of these.
#[cfg(feature = "tls-fixtures")]
pub fn named_cert_key_pem(names: &[&str]) -> (String, String) {
    let names: Vec<String> = names.iter().map(|name| (*name).to_string()).collect();
    let issued = rcgen::generate_simple_self_signed(names).expect("generate a self-signed cert");
    (issued.cert.pem(), issued.key_pair.serialize_pem())
}

/// A self-signed certificate and its private key, PEM `(cert_pem, key_pem)`, whose subject is the
/// one common name `common_name` and whose names are `localhost` and the address `127.0.0.1`: for
/// a witness of the name a link reads off the certificate its peer presented, which a fixture
/// whose subject is its issuer's default would name only by that default.
#[cfg(feature = "tls-fixtures")]
pub fn common_named_cert_key_pem(common_name: &str) -> (String, String) {
    let key = rcgen::KeyPair::generate().expect("generate a key pair");
    let mut params =
        rcgen::CertificateParams::new(vec!["localhost".to_string(), "127.0.0.1".to_string()])
            .expect("certificate parameters");
    params.distinguished_name = rcgen::DistinguishedName::new();
    params
        .distinguished_name
        .push(rcgen::DnType::CommonName, common_name);
    let issued = params.self_signed(&key).expect("self-sign the certificate");
    (issued.pem(), key.serialize_pem())
}

/// A self-signed certificate and its private key, PEM `(cert_pem, key_pem)`, that stops being
/// valid at `not_after` (to the second; X.509 carries no finer time). Its names are `localhost`
/// and the address `127.0.0.1`, so a numeric loopback dial verifies against it whether the dialer
/// checks the host name it was given or the address: zenoh checks the address, wz the name
/// `localhost`. For a witness of what a link does when its peer's certificate expires.
#[cfg(feature = "tls-fixtures")]
pub fn loopback_cert_key_pem_expiring_at(not_after: std::time::SystemTime) -> (String, String) {
    let since_epoch = not_after
        .duration_since(std::time::UNIX_EPOCH)
        .expect("an expiry after the Unix epoch");
    let key = rcgen::KeyPair::generate().expect("generate a key pair");
    let mut params =
        rcgen::CertificateParams::new(vec!["localhost".to_string(), "127.0.0.1".to_string()])
            .expect("certificate parameters");
    // `rcgen` names its time type through this helper alone, so no time crate is needed here.
    params.not_after = rcgen::date_time_ymd(1970, 1, 1) + since_epoch;
    let issued = params.self_signed(&key).expect("self-sign the certificate");
    (issued.pem(), key.serialize_pem())
}

/// An identity as decision D1 of `docs/session-lifecycle-intent.md` reads one: a P-256 key, a
/// certificate self-signed over it (SAN `localhost`), and the DER `SubjectPublicKeyInfo` of the
/// key, from which `wz_session_core::credential_identity::zid_from_spki_der` derives the zid the
/// key names. What a router's operator makes for a router whose zid a peer can bind to its key.
#[cfg(feature = "tls-fixtures")]
pub struct KeyNamedIdentity {
    /// The certificate, PEM.
    pub cert_pem: String,
    /// The private key, PEM (PKCS#8).
    pub key_pem: String,
    /// The key's `SubjectPublicKeyInfo`, DER.
    pub spki_der: Vec<u8>,
}

/// A fresh [`KeyNamedIdentity`].
#[cfg(feature = "tls-fixtures")]
pub fn key_named_identity() -> KeyNamedIdentity {
    let key =
        rcgen::KeyPair::generate_for(&rcgen::PKCS_ECDSA_P256_SHA256).expect("generate a P-256 key");
    let cert = rcgen::CertificateParams::new(vec!["localhost".to_string()])
        .expect("certificate parameters")
        .self_signed(&key)
        .expect("self-sign the certificate");
    KeyNamedIdentity {
        cert_pem: cert.pem(),
        key_pem: key.serialize_pem(),
        spki_der: key.public_key_der(),
    }
}

/// R311og — the loopback mutual-TLS (mTLS) PEM material, returned as PEM
/// strings so a test feeds them through the PRODUCTION
/// `wz_runtime_tokio::tls_config::{server_config_from_pem, client_config_from_pem}`
/// loaders — exercising the real cert-PEM path AND mutual auth in one shot. A
/// single self-signed CA issues both a server leaf (SAN `localhost`, EKU
/// serverAuth) and a client leaf (EKU clientAuth); that one CA is the trust
/// anchor for BOTH directions (the client trusts it to verify the server leaf,
/// the server's client-cert verifier trusts it to verify the client leaf). This
/// is a richer cert topology than the self-signed-leaf [`loopback_tls_configs`]
/// because mTLS needs a CA the verifier can chain the peer's leaf to.
///
/// Behind `tls-fixtures` (pulls rcgen) like [`loopback_tls_configs`]; returns
/// only owned `String`s — no rustls or wz type — so it leaks no feature into
/// the non-TLS consumers of this crate (the R311fr default-features=false
/// contract is untouched). The caller loads the PEMs via the production module.
#[cfg(feature = "tls-fixtures")]
pub struct MtlsPems {
    /// The CA cert (PEM) — trust anchor for both leaves, in both directions.
    pub ca_pem: String,
    /// Server leaf cert (PEM), SAN `localhost`, signed by the CA.
    pub server_cert_pem: String,
    /// Server leaf private key (PEM).
    pub server_key_pem: String,
    /// Client leaf cert (PEM), signed by the CA, EKU clientAuth.
    pub client_cert_pem: String,
    /// Client leaf private key (PEM).
    pub client_key_pem: String,
}

/// Generate a fresh [`MtlsPems`] bundle (one CA, one server leaf, one client
/// leaf) for a mutual-TLS loopback e2e. See the type docs for the trust model.
#[cfg(feature = "tls-fixtures")]
pub fn loopback_mtls_pems() -> MtlsPems {
    use rcgen::{BasicConstraints, CertificateParams, ExtendedKeyUsagePurpose, IsCa, KeyPair};

    // ── Self-signed CA that issues both leaves. `is_ca` marks it a CA so
    //    webpki accepts it as a trust anchor a leaf can chain to.
    let ca_key = KeyPair::generate().expect("ca keypair");
    let mut ca_params = CertificateParams::new(Vec::<String>::new()).expect("ca params");
    ca_params.is_ca = IsCa::Ca(BasicConstraints::Unconstrained);
    let ca_cert = ca_params.self_signed(&ca_key).expect("ca self-signed");

    // ── Server leaf: SAN `localhost` (the dial server-name), serverAuth EKU.
    let server_key = KeyPair::generate().expect("server keypair");
    let mut server_params =
        CertificateParams::new(vec!["localhost".to_string()]).expect("server params");
    server_params.extended_key_usages = vec![ExtendedKeyUsagePurpose::ServerAuth];
    let server_cert = server_params
        .signed_by(&server_key, &ca_cert, &ca_key)
        .expect("server cert signed by ca");

    // ── Client leaf: clientAuth EKU. No SAN match is needed for client auth —
    //    the server's verifier checks the chain to the CA, not a name.
    let client_key = KeyPair::generate().expect("client keypair");
    let mut client_params =
        CertificateParams::new(vec!["wz-client".to_string()]).expect("client params");
    client_params.extended_key_usages = vec![ExtendedKeyUsagePurpose::ClientAuth];
    let client_cert = client_params
        .signed_by(&client_key, &ca_cert, &ca_key)
        .expect("client cert signed by ca");

    MtlsPems {
        ca_pem: ca_cert.pem(),
        server_cert_pem: server_cert.pem(),
        server_key_pem: server_key.serialize_pem(),
        client_cert_pem: client_cert.pem(),
        client_key_pem: client_key.serialize_pem(),
    }
}

#[cfg(test)]
mod port_tests {
    use super::{autoselect_range, free_port, hand_out, record_in_process, unbound_unautoselected};
    #[cfg(unix)]
    use super::{claim_across_processes, claim_in};
    // Its two tests need `RefusingPort::listen`'s host, so on any other the import would be unused.
    #[cfg(unix)]
    use super::refusing_port;
    use std::collections::BTreeSet;

    /// Held by a test that drops a listener and expects the number to refuse, for
    /// the whole test, and by every test that starts a child process, around the
    /// start only.
    ///
    /// Why: `fork` gives the child a copy of every descriptor the process has
    /// open, and `exec` closes them again; between the two, a listener that
    /// another thread has just dropped is still open in the child, so the
    /// number still ANSWERS. `Command::spawn` returns after the `exec`, so the
    /// window is the call. Measured on a 22-core host with the tests of this
    /// module running together: the refusing-port test failed in 87 of 100 runs
    /// beside the test that starts a holder process and 58 of 100 beside the
    /// probe process, and in none beside the tests that start no process.
    static SPAWN_GATE: std::sync::Mutex<()> = std::sync::Mutex::new(());

    /// What a child test process printed after `marker`, wherever on the line the
    /// marker stands.
    ///
    /// Not at the start of the line: the child inherits `RUST_TEST_THREADS`, and
    /// with one test thread libtest writes `test <name> ... ` BEFORE it runs the
    /// test, so the test's own first line follows that text. A reader that asked
    /// for the marker at the start missed it in every run on a host given one
    /// test thread: the probe test failed, and the holder test waited for a line
    /// that had already come while its holder waited to be killed.
    fn after_marker<'a>(line: &'a str, marker: &str) -> Option<&'a str> {
        line.split_once(marker).map(|(_, rest)| rest)
    }

    #[test]
    fn a_marker_is_found_after_the_harness_text_of_one_test_thread() {
        let name = "port_tests::a_number_held_by_another_process_is_not_handed_out";
        let line = format!("test {name} ... CLAIMED 40000");
        assert_eq!(after_marker(&line, "CLAIMED "), Some("40000"));
        assert_eq!(after_marker("CLAIMED 40000", "CLAIMED "), Some("40000"));
        assert_eq!(after_marker("running 1 test", "CLAIMED "), None);
    }

    /// R2778 — the discriminator for `refusing_port`, moved here with the
    /// helper from `wz-integration-tests`, where it guarded that crate's local
    /// copy (R311y383): the socket RESERVES the port (a concurrent bind to it
    /// fails) AND keeps it CLOSED (a connect is refused), for as long as it is
    /// held.
    ///
    /// Both halves, because each catches a different wrong helper. A helper
    /// that binds and releases reds the first — the number is free to rebind,
    /// which is item 806's defect. A helper that holds a LISTENING socket reds
    /// the second — the connect is accepted into the backlog.
    ///
    /// Every connect bounded, so a stack that drops the SYN reds the test in its time and does
    /// not wait out the kernel's schedule: a guard bound and never listening reds the refusal
    /// half on macOS (see [`refusing_port`]). The bind is a plain one, which every host refuses
    /// beside the held connection; macOS lets one that sets `SO_REUSEADDR` in.
    #[cfg(unix)]
    #[test]
    fn a_refusing_port_is_reserved_and_refuses_connect() {
        use std::net::TcpStream;
        let dead = refusing_port();
        assert!(
            plain_bind(dead.addr()).is_err(),
            "the held socket must reserve the port against a concurrent bind"
        );
        assert!(
            TcpStream::connect_timeout(&dead.addr(), std::time::Duration::from_secs(10)).is_err(),
            "a port nobody listens on must refuse connects (ECONNREFUSED)"
        );
    }

    /// A TCP socket bound to `addr` with no option set: the bind every host refuses while
    /// another socket holds the number.
    #[cfg(unix)]
    fn plain_bind(addr: std::net::SocketAddr) -> std::io::Result<socket2::Socket> {
        let socket = socket2::Socket::new(socket2::Domain::IPV4, socket2::Type::STREAM, None)?;
        socket.bind(&addr.into())?;
        Ok(socket)
    }

    /// R2781 — the discriminator for `RefusingPort::listen`: the held number
    /// ANSWERS while a listener is held on it, REFUSES again once that
    /// listener is dropped, answers again on a second listen, and a plain
    /// bind fails in every one of those phases.
    ///
    /// Each phase catches a different wrong helper. A `listen` that bound a
    /// fresh port answers somewhere else, and the first connect is refused. A
    /// guard without the shared option cannot be joined at all, and `listen`
    /// panics. A guard that let go of the number while a listener held it
    /// would leave nothing refusing after the drop.
    ///
    /// Unix only, as `listen` is; the binds are plain ones, for the reason of the test above.
    #[cfg(unix)]
    #[test]
    fn a_refusing_port_listens_and_refuses_again_on_the_same_number() {
        use std::net::TcpStream;
        // No other test of this module may start a process while a listener
        // here is dropped: see `SPAWN_GATE`.
        let _gate = SPAWN_GATE.lock().unwrap_or_else(|held| held.into_inner());
        let port = refusing_port();
        let connect_within =
            |addr| TcpStream::connect_timeout(&addr, std::time::Duration::from_secs(10));
        for phase in ["first", "second"] {
            let listener = port.listen();
            assert_eq!(
                listener.local_addr().expect("the listener's address"),
                port.addr(),
                "the {phase} listener is on the held number"
            );
            assert!(
                connect_within(port.addr()).is_ok(),
                "the held number must answer while the {phase} listener is held"
            );
            assert!(
                plain_bind(port.addr()).is_err(),
                "a plain bind must still fail while the {phase} listener is held"
            );
            drop(listener);
            assert!(
                connect_within(port.addr()).is_err(),
                "the number must refuse again once the {phase} listener is dropped"
            );
            assert!(
                plain_bind(port.addr()).is_err(),
                "and stay reserved after the {phase} listener is dropped"
            );
        }
    }

    /// A number another LIVE process was handed is not handed out here, and is
    /// again once that process is gone.
    ///
    /// The test runs itself twice. With `WZ_PORT_CLAIM_HOLDER` set (to a
    /// directory) it is the holder: it claims a number in that registry, prints
    /// it and holds it until its stdin closes. Without it, it starts that holder,
    /// reads the number, and asks for a claim on the same number: that must be
    /// refused while the holder lives and granted after the holder is killed (the
    /// kernel drops an `flock` with its process, so a killed test strands
    /// nothing).
    ///
    /// The registry is a directory of this test's own. In the shared one, "the
    /// number is claimable again" is a race against every other process drawing
    /// numbers, and 24 copies of this binary on two cores lost it in 16 runs of
    /// 960: another copy drew the number in the moments between the kill and the
    /// claim.
    #[cfg(unix)]
    #[test]
    fn a_number_held_by_another_process_is_not_handed_out() {
        use std::io::{BufRead, Read, Write};
        use std::process::{Command, Stdio};

        const HELD: u16 = 40_000;
        if let Some(dir) = std::env::var_os("WZ_PORT_CLAIM_HOLDER") {
            assert!(
                claim_in(std::path::Path::new(&dir), HELD),
                "the holder claims"
            );
            std::println!("CLAIMED {HELD}");
            let _ = std::io::stdout().flush();
            let mut sink = Vec::new();
            let _ = std::io::stdin().read_to_end(&mut sink);
            return;
        }
        let dir = std::env::temp_dir().join(format!("wz-claim-test-{}", std::process::id()));
        // The gate covers the start only: see `SPAWN_GATE`.
        let gate = SPAWN_GATE.lock().unwrap_or_else(|held| held.into_inner());
        let mut holder = Command::new(std::env::current_exe().expect("this test binary"))
            .args([
                "--exact",
                "port_tests::a_number_held_by_another_process_is_not_handed_out",
                "--nocapture",
            ])
            .env("WZ_PORT_CLAIM_HOLDER", &dir)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .expect("start the holder");
        drop(gate);
        // Kept alive to the end of the test: dropping the read end early would make
        // the holder's own harness lines fail with a broken pipe.
        let mut lines = std::io::BufReader::new(holder.stdout.take().expect("holder stdout"))
            .lines()
            .map_while(Result::ok);
        let held: u16 = lines
            .find_map(|line| after_marker(&line, "CLAIMED ")?.parse().ok())
            .expect("the holder prints the number it holds");
        assert!(
            !claim_in(&dir, held),
            "{held} is held by a live process and must not be claimable here"
        );
        holder.kill().expect("kill the holder");
        holder.wait().expect("reap the holder");
        assert!(
            claim_in(&dir, held),
            "{held} must be claimable again once its holder is gone"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A number somebody else has claimed is NEVER bound by a draw. The claim is
    /// asked for first, so a number that is both claimed and bound elsewhere
    /// comes back `Taken`; asked second (the order this used to have) the same
    /// number comes back `Unbindable`, and the bind that found it out has held it
    /// for the moment it took, which is the moment the other process's child
    /// needed it.
    #[cfg(unix)]
    #[test]
    fn a_claimed_number_is_never_bound_by_a_draw() {
        use super::{draw_in, unbound_unautoselected, Draw};
        let dir = std::env::temp_dir().join(format!("wz-draw-test-{}", std::process::id()));
        // Bound by something else AND claimed: the draw must stop at the claim.
        let other = std::net::TcpListener::bind("127.0.0.1:0").expect("a bound number");
        let held = other.local_addr().expect("local_addr").port();
        assert!(
            claim_in(&dir, held),
            "the number is claimed before the draw"
        );
        match draw_in(&dir, held) {
            Draw::Taken => {}
            Draw::Unbindable => panic!(
                "{held} is claimed, yet the draw tried to bind it before looking at the claim"
            ),
            Draw::Bound(_) => panic!("{held} is claimed and bound elsewhere"),
        }
        // A number nobody holds is bound AND claimed by the draw.
        drop(other);
        let free = unbound_unautoselected();
        match draw_in(&dir, free) {
            Draw::Bound(listener) => {
                assert_eq!(listener.local_addr().expect("local_addr").port(), free);
            }
            Draw::Taken => panic!("{free} was nobody's and is reported claimed"),
            Draw::Unbindable => panic!("{free} was nobody's and could not be bound"),
        }
        assert!(
            !claim_in(&dir, free),
            "{free} is bound by the draw and must stay claimed by this process"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A pick holds NO socket, so there is nothing for a `fork` in another thread
    /// to copy: the number it returns is claimed by this process, absent from the
    /// kernel's table, and bindable the next moment.
    #[cfg(target_os = "linux")]
    #[test]
    fn an_unbound_pick_leaves_no_socket_and_the_number_is_claimed() {
        let port = super::unbound_unautoselected();
        assert!(
            !super::port_in_use(port),
            "{port} was picked, so nothing may use it yet"
        );
        assert!(
            !claim_across_processes(port),
            "{port} was picked and must stay claimed by this process"
        );
        drop(std::net::TcpListener::bind(("127.0.0.1", port)).expect("the picked number binds"));
    }

    /// A number something uses is not picked, and the claim taken to look at it is
    /// let go, so the number is not lost to every later pick.
    #[cfg(target_os = "linux")]
    #[test]
    fn an_unbound_pick_refuses_a_number_in_use_and_lets_its_claim_go() {
        use super::{pick_in, Pick};
        let dir = std::env::temp_dir().join(format!("wz-pick-test-{}", std::process::id()));
        let holder = std::net::TcpListener::bind("127.0.0.1:0").expect("a number in use");
        let used = holder.local_addr().expect("local_addr").port();
        assert!(
            matches!(pick_in(&dir, used), Pick::InUse),
            "{used} is bound by a listener and must not be picked"
        );
        // A leak would hold the number for good; a child another test of this binary spawns
        // while the look's file is open shares that file's lock from its fork to its exec, and
        // holds it for that moment only (measured: the claim refused once in a workspace run, and
        // never with the test run by itself). So the claim is asked again over a short window.
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(2);
        let mut claimed = claim_in(&dir, used);
        while !claimed && std::time::Instant::now() < deadline {
            std::thread::sleep(std::time::Duration::from_millis(10));
            claimed = claim_in(&dir, used);
        }
        assert!(
            claimed,
            "{used} was refused as in use, so the look at it must not leave it claimed"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A process with no descriptor left is told so, with the system's number, by the look at the
    /// sockets where the claim took the last one, and by the claim where none was left for it.
    /// Turned red by a look that reads such a refusal as a number in use, or by a claim that hands
    /// its number out unrecorded.
    ///
    /// It runs in a process of its own, whose bound on files it lowers, over a registry of its own.
    #[cfg(target_os = "linux")]
    #[test]
    fn a_process_with_no_descriptor_left_is_told_why_it_gets_no_number() {
        const REGISTRY: &str = "WZ_PORT_FILES_SPENT";
        if std::env::var_os(REGISTRY).is_some() {
            let mut files = libc::rlimit {
                rlim_cur: 0,
                rlim_max: 0,
            };
            // SAFETY: both calls take a struct of this frame.
            unsafe {
                assert_eq!(libc::getrlimit(libc::RLIMIT_NOFILE, &mut files), 0);
                files.rlim_cur = files.rlim_max.min(48);
                assert_eq!(libc::setrlimit(libc::RLIMIT_NOFILE, &files), 0);
            }
            // The step a pick makes of each number it draws. Nothing binds one of these.
            let ((first, _), claims) = (super::pick_range(), super::claims_dir());
            let handed = std::panic::catch_unwind(|| {
                for port in (first..).take(64) {
                    super::pick_in(&claims, port);
                }
            });
            let last = std::fs::File::open("/dev/null").expect("the refused claim let its file go");
            let unclaimed = std::panic::catch_unwind(super::free_port);
            drop(last);
            std::println!("SPENT {} {}", handed.is_err(), unclaimed.is_err());
            return;
        }
        let dir = std::env::temp_dir().join(format!("wz-files-spent-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("a directory of this test's own");
        let gate = SPAWN_GATE.lock().unwrap_or_else(|held| held.into_inner());
        let child = super::child_test(
            "port_tests::a_process_with_no_descriptor_left_is_told_why_it_gets_no_number",
        )
        .env(REGISTRY, "1")
        .env("TMPDIR", &dir)
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .expect("start the process of few files");
        drop(gate);
        let ran = child.wait_with_output().expect("run it to its end");
        let _ = std::fs::remove_dir_all(&dir);
        let out = String::from_utf8_lossy(&ran.stdout);
        let said = String::from_utf8_lossy(&ran.stderr);
        assert!(out.contains("SPENT true true"), "{out}{said}");
        for (what, told) in [
            ("the sockets", "are not read"),
            ("the claim", "does not open"),
        ] {
            let line = said.lines().find(|line| line.contains(told));
            let line = line.unwrap_or_else(|| panic!("{what}: {said}"));
            assert!(line.contains("os error 24"), "{line}");
        }
    }

    /// A registry whose directory cannot be made is none, and the pick goes on; one that stands and
    /// whose file does not open ends the pick with the system's reason. Turned red by either taken
    /// for the other.
    #[cfg(unix)]
    #[test]
    fn a_claim_that_does_not_open_is_told_apart_from_no_registry() {
        use super::{claim_file_in, Claim};
        const ASKED: u16 = 40_002;
        let dir = std::env::temp_dir().join(format!("wz-claim-shut-{}", std::process::id()));
        std::fs::create_dir_all(dir.join(ASKED.to_string())).expect("a directory in its place");
        let shut = std::panic::catch_unwind(|| {
            claim_file_in(&dir, ASKED);
        });
        let told = shut.expect_err("the claim is not taken for no registry");
        let told = told.downcast_ref::<String>().expect("a formatted reason");
        assert!(told.contains("the claim of 40002"), "{told}");
        assert!(told.contains("os error 21"), "{told}");
        let file = dir.join("file");
        std::fs::write(&file, b"").expect("a file");
        assert!(matches!(
            claim_file_in(&file.join("registry"), ASKED),
            Claim::Unrecorded
        ));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A number a UDP socket holds is in use: a pick for a UDP or QUIC endpoint must not get it.
    #[cfg(target_os = "linux")]
    #[test]
    fn a_number_a_udp_socket_holds_is_in_use() {
        let holder = std::net::UdpSocket::bind("127.0.0.1:0").expect("a UDP number in use");
        let used = holder.local_addr().expect("local_addr").port();
        assert!(
            super::port_in_use(used),
            "{used} is bound by a UDP socket and must read as in use"
        );
    }

    /// A number another picker has claimed is not picked, whatever the table says.
    #[cfg(unix)]
    #[test]
    fn an_unbound_pick_refuses_a_claimed_number() {
        use super::{pick_in, Pick};
        let dir = std::env::temp_dir().join(format!("wz-pick-claim-test-{}", std::process::id()));
        const CLAIMED: u16 = 40_001;
        assert!(claim_in(&dir, CLAIMED), "the number is claimed first");
        assert!(
            matches!(pick_in(&dir, CLAIMED), Pick::Taken),
            "a claimed number must not be picked"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// `free_port` claims what it hands out: the number it returns is refused to
    /// a second claim, which is what keeps another process from being handed it.
    /// This process holds the claim, so no other process can disturb the answer.
    #[cfg(unix)]
    #[test]
    fn free_port_claims_the_number_it_hands_out() {
        let port = free_port();
        assert!(
            !claim_across_processes(port),
            "{port} was handed out and must stay claimed by this process"
        );
    }

    /// The structural half of the claim below, with no draw in it: no number
    /// `free_port` hands out lies in the range the kernel autoselects from, and
    /// the range that is read is a real one.
    #[test]
    fn a_handed_out_port_lies_outside_the_autoselect_range() {
        let (first, last) = autoselect_range();
        assert!(
            first <= last,
            "the autoselect range {first}..={last} is empty"
        );
        // 32 numbers, not more: every number handed out is claimed until this
        // process exits (see `free_port`), and copies of this binary running at
        // once share one range. Thirty-two is what the claim needs: a pick that
        // drew from the kernel's pool lands inside the range on its FIRST draw,
        // and one that overlapped the range by half misses all 32 with odds of
        // one in four billion.
        for _ in 0..32 {
            let port = free_port();
            assert!(
                port < first || port > last,
                "free_port handed out {port}, inside the autoselect range {first}..={last}"
            );
            assert!(port >= 1024, "{port} is a privileged port");
        }
    }

    /// A port `free_port` has handed out and its owner has not bound yet is
    /// never what a `bind(:0)` anywhere in the process returns.
    ///
    /// The race this closes, as measured on a 2-core host: a wz session opened
    /// as a peer binds `tcp/[::]:0` of its own, and the kernel chose that number
    /// from the same pool `free_port` had just released a number into, so a test
    /// that was about to dial or bind its handed-out port met another test's
    /// session instead (the open returned after 105 ms where a listener 400 ms
    /// late was expected). The ledger of [`free_port`] cannot see that caller;
    /// only a number the kernel never offers to `bind(:0)` is safe from it.
    ///
    /// The probe is the kernel's own: many threads bind `:0` on the two address
    /// families a session uses and the numbers they are given are compared with
    /// the handed-out set. It is a draw, so the claim it carries is bounded: with
    /// the old shape the draw hits within a fraction of a second on every host
    /// measured, and a number outside the autoselect range cannot be hit at all.
    ///
    /// It runs in a CHILD process of this test binary (`WZ_AUTOSELECT_PROBE`),
    /// so that eight threads binding and releasing listeners without pause do
    /// not compete with its siblings for the cores. That process is also what
    /// fails the refusing-port test beside it, and not through its binds: it
    /// is started with `fork`, and a listener dropped in the window before
    /// the `exec` is still open in the child. The start is therefore made
    /// under `SPAWN_GATE`.
    #[test]
    fn a_handed_out_port_is_never_an_autoselect_result() {
        use std::process::{Command, Stdio};

        if std::env::var_os("WZ_AUTOSELECT_PROBE").is_some() {
            let (binds, hits, handed) = hammer_autoselect();
            std::println!("PROBE binds={binds} hits={hits} handed={handed}");
            return;
        }
        // The gate covers the start only: see `SPAWN_GATE`.
        let gate = SPAWN_GATE.lock().unwrap_or_else(|held| held.into_inner());
        let child = Command::new(std::env::current_exe().expect("this test binary"))
            .args([
                "--exact",
                "port_tests::a_handed_out_port_is_never_an_autoselect_result",
                "--nocapture",
            ])
            .env("WZ_AUTOSELECT_PROBE", "1")
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .expect("start the probe process");
        drop(gate);
        let output = child.wait_with_output().expect("run the probe process");
        let text = String::from_utf8_lossy(&output.stdout);
        let result = text
            .lines()
            .find_map(|line| after_marker(line, "PROBE "))
            .unwrap_or_else(|| panic!("the probe process printed no result: {text}"));
        let line = format!("PROBE {result}");
        std::println!("{line}");
        assert!(
            line.contains(" hits=0 "),
            "a bind(:0) was given a port free_port had handed out and nobody had bound yet: {line}"
        );
    }

    /// Bind `:0` on both address families from eight threads, for up to four
    /// seconds or until the first hit, against 64 numbers `free_port` handed out
    /// and nobody has bound. Returns `(binds, hits, handed)`.
    fn hammer_autoselect() -> (u64, u64, usize) {
        use std::collections::HashSet;
        use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
        use std::sync::Arc;
        use std::time::{Duration, Instant};

        let handed: Arc<HashSet<u16>> = Arc::new((0..64).map(|_| free_port()).collect());
        let stop = Arc::new(AtomicBool::new(false));
        let hits = Arc::new(AtomicU64::new(0));
        let binds = Arc::new(AtomicU64::new(0));
        let threads: Vec<_> = (0..8)
            .map(|n| {
                let (handed, stop, hits, binds) =
                    (handed.clone(), stop.clone(), hits.clone(), binds.clone());
                std::thread::spawn(move || {
                    let wildcard = if n % 2 == 0 { "[::]:0" } else { "127.0.0.1:0" };
                    while !stop.load(Ordering::SeqCst) {
                        let Ok(l) = std::net::TcpListener::bind(wildcard) else {
                            continue;
                        };
                        binds.fetch_add(1, Ordering::SeqCst);
                        if let Ok(a) = l.local_addr() {
                            if handed.contains(&a.port()) {
                                hits.fetch_add(1, Ordering::SeqCst);
                            }
                        }
                    }
                })
            })
            .collect();
        let started = Instant::now();
        while started.elapsed() < Duration::from_secs(4) && hits.load(Ordering::SeqCst) == 0 {
            std::thread::sleep(Duration::from_millis(50));
        }
        stop.store(true, Ordering::SeqCst);
        for t in threads {
            t.join().expect("autoselect thread");
        }
        (
            binds.load(Ordering::SeqCst),
            hits.load(Ordering::SeqCst),
            handed.len(),
        )
    }

    /// The old three-line helper: bind, read, drop. Reproduced here so the
    /// control below is a COMPARISON rather than an assertion about the new one
    /// alone.
    ///
    /// R311y889 — `Option` and not `unwrap`. This runs 256 times inside a test
    /// that deliberately asserts NOTHING about the kernel, so a bind that fails
    /// under load must not be the one thing in it that can still panic. A draw
    /// that did not happen is not a draw.
    fn old_shape() -> Option<u16> {
        Some(
            std::net::TcpListener::bind("127.0.0.1:0")
                .ok()?
                .local_addr()
                .ok()?
                .port(),
        )
    }

    /// Repeats and distinct ports across 256 attempted draws, plus how many of
    /// those draws actually bound.
    fn old_shape_repeats() -> (usize, usize, usize) {
        let mut seen = BTreeSet::new();
        let (mut repeats, mut drawn) = (0usize, 0usize);
        for _ in 0..256 {
            let Some(port) = old_shape() else { continue };
            drawn += 1;
            if !seen.insert(port) {
                repeats += 1;
            }
        }
        (repeats, seen.len(), drawn)
    }

    /// R311y867 — the property the sixteen hand-copied helpers did not have.
    ///
    /// R311y889 — SPLIT FROM ITS CONTROL, because the control was hiding it.
    ///
    /// The two were one test, control first, and on 2026-08-20 the hosted
    /// runner drew 256 DISTINCT ports through the old shape — a fact about that
    /// kernel — so the control asserted, the run went red, and the property
    /// below never executed at all. A failing step hides the ones after it,
    /// which this workspace has measured before; the arrangement meant the
    /// claim that matters was untested on exactly the host where the build runs.
    ///
    /// This arm asserts nothing about the kernel and runs everywhere.
    #[test]
    fn free_port_never_repeats() {
        let mut fresh = BTreeSet::new();
        // 32 numbers: each stays claimed until the process exits (see
        // `free_port`), and the witness for the ledger itself is
        // `a_candidate_handed_out_before_is_rejected`, which claims nothing.
        for _ in 0..32 {
            assert!(
                fresh.insert(free_port()),
                "free_port handed out a port twice in one process"
            );
        }
    }

    /// The ledger of `free_port`, with the repeat supplied instead of waited for.
    ///
    /// Three candidates: a number, the same number again, and a third. The
    /// first call takes the first. The second call must reject the repeat and
    /// take the third. A draw from a range of thousands would repeat once in
    /// many thousand tries, so waiting for one costs a claim per try; feeding
    /// the repeat costs none, and a ledger without its `contains` check hands
    /// the repeat out and fails here at once.
    #[test]
    fn a_candidate_handed_out_before_is_rejected() {
        let bound = || {
            let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("a probe bind");
            let port = listener.local_addr().expect("probe address").port();
            (listener, port)
        };
        let (one, first) = bound();
        let (two, _) = bound();
        let (three, third) = bound();
        // The repeat is the first number again, held by the second listener: the
        // function never reads the listener's own address.
        let mut script = vec![(one, first), (two, first), (three, third)].into_iter();
        let handed_first = hand_out(|| script.next().expect("a scripted candidate"));
        let handed_next = hand_out(|| script.next().expect("a scripted candidate"));
        assert_eq!(handed_first, first);
        assert_eq!(
            handed_next, third,
            "the repeat of {first} was handed out instead of being rejected"
        );
    }

    /// A number the pick hands out is in the ledger when it returns, and the ledger
    /// answers a second record of it with `false`.
    ///
    /// The cross-process claim is a `flock` and exists on unix only; on a host without
    /// it the ledger is what keeps two threads of the process from drawing one number
    /// before either has bound it. The pick used to hand a number out WITHOUT recording
    /// it (only `free_port` recorded, after the fact, and nothing consulted the ledger),
    /// so a unix host's `flock` hid the gap and Windows showed it: a dial accepted by
    /// another round's listener, 1 of 1200 on a hosted run. This reads the ledger directly,
    /// so it is red wherever the claim is, which no outcome of a bind could be.
    #[test]
    fn a_pick_records_its_number_and_a_second_record_is_refused() {
        let port = unbound_unautoselected();
        assert!(
            !record_in_process(port),
            "{port} was handed out by the pick and was not in the ledger: another thread \
             could be given it before this one binds"
        );
        // The ledger itself: a number is recorded once.
        assert!(record_in_process(1), "a number not handed out was refused");
        assert!(!record_in_process(1), "a number recorded twice");
    }

    /// Threads picking at once are never given one number, wherever the claim file is.
    #[test]
    fn threads_picking_at_once_are_given_distinct_numbers() {
        let pickers: Vec<_> = (0..8)
            .map(|_| {
                std::thread::spawn(|| {
                    (0..50)
                        .map(|_| unbound_unautoselected())
                        .collect::<Vec<u16>>()
                })
            })
            .collect();
        let all: Vec<u16> = pickers
            .into_iter()
            .flat_map(|picker| picker.join().expect("a picker thread"))
            .collect();
        let mut distinct = all.clone();
        distinct.sort_unstable();
        distinct.dedup();
        assert_eq!(
            distinct.len(),
            all.len(),
            "{} numbers were handed out to threads and {} of them were repeats",
            all.len(),
            all.len() - distinct.len()
        );
    }

    /// R311y889 — THE CONTROL, as a statement about the HOST rather than a
    /// verdict on the code.
    ///
    /// # Why this is not an assertion any more, and not a silent pass either
    ///
    /// Whether a kernel re-hands a just-released ephemeral port is a property
    /// of the kernel and its current port pressure. On a host that does, this
    /// number is what makes `free_port_never_repeats` a claim about a real
    /// race; on a host that does not, the race cannot be provoked and there is
    /// nothing here to fail — asserting turns "this runner behaves differently"
    /// into a broken build, which is what happened.
    ///
    /// So it PRINTS, and it asserts nothing.
    ///
    /// # Why there is no arming flag here, which is not the usual answer
    ///
    /// R311y889 gave this an env handle, on the model of the `WZ_..._REQUIRE`
    /// flags Layer Qz uses: green-with-a-reason where a precondition is
    /// genuinely absent, red where a lane has guaranteed it. R2254 (open-debt
    /// item 599) measured that no lane script and no workflow ever set it, and
    /// found that none COULD:
    ///
    ///   * the precondition is a kernel behaviour, not a file and not a
    ///     program, so it is outside the closed set of oracle kinds
    ///     `armed_oracle_census.py` can probe on a machine;
    ///   * and a lane that established it first would be arming on the result
    ///     of the very draw this test then judges, which can never disagree
    ///     with itself. Arming is vacuous BY CONSTRUCTION here, not merely
    ///     unwired.
    ///
    /// A handle no job can turn on is a verdict nobody can reach, so the
    /// branch is gone rather than left as a promise. What the anti-masking
    /// stance actually needs is served by `free_port_never_repeats`, which
    /// stands on its own; this test's job is to say how sharp the race is on
    /// the host reading it.
    #[test]
    fn the_old_shape_repeats_where_the_kernel_lets_it() {
        let (repeats, distinct, drawn) = old_shape_repeats();
        // Printed, not only judged: the number is how sharp the race is on this
        // host, and a reader comparing two runs wants it. `drawn` is printed
        // beside it because a low repeat count over few draws says nothing.
        std::println!(
            "old bind-read-drop shape: {repeats} repeat(s) in {drawn} draw(s) \
             ({distinct} distinct)"
        );
        if repeats == 0 {
            std::println!(
                "  this host does not reuse a released ephemeral port, so the \
                 race is unprovokable here. That is a fact about the kernel, \
                 and `free_port_never_repeats` stands on its own"
            );
        }
    }
}

#[cfg(test)]
mod child_tests {
    use super::{child_test, ran_alone, ran_its_test, ALONE};

    /// A test goes on only in a process that runs it and no other, and the caller's is told that it
    /// ran and passed there. Turned red by a test told to go on where it was called.
    #[test]
    fn a_test_run_alone_goes_on_in_a_process_of_its_own() {
        let ran = ran_alone(child_test(
            "child_tests::a_test_run_alone_goes_on_in_a_process_of_its_own",
        ));
        let is_of_its_own = std::env::var_os(ALONE).is_some();
        assert_ne!(ran, is_of_its_own);
    }

    /// A path that names no test is no run of one, though the process that found none says all is
    /// well. Turned red by a judgement of the exit code alone.
    #[test]
    fn a_child_that_ran_no_test_is_no_run() {
        let ran = child_test("child_tests::no_test_of_this_name")
            .output()
            .expect("the running test binary starts again");
        assert!(ran.status.success(), "CONTROL: none failed");
        assert!(!ran_its_test(&ran));
    }

    /// The child is this binary, asked for the one test named and no other, ignored or not, on one
    /// thread. Turned red by a word the helper drops or changes: `--ignored` in place of
    /// `--include-ignored` would run nothing of a child that is not ignored.
    #[test]
    fn a_child_test_is_this_binary_asked_for_the_one_test_it_names() {
        let command = child_test("a::b");
        assert_eq!(
            command.get_program(),
            std::env::current_exe()
                .expect("the test binary has a path")
                .as_os_str()
        );
        let args: Vec<_> = command.get_args().collect();
        assert_eq!(
            args,
            [
                "a::b",
                "--exact",
                "--include-ignored",
                "--nocapture",
                "--test-threads=1"
            ]
        );
    }
}
