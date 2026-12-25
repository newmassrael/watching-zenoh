// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What the tests of this executable share: the demo run to its end, a run that stays up and owes
//! the test an event, an address the demo cannot have, and a directory for the documents it reads.
//!
//! A run is read once it has ended. One that would stay up is given an address another listener
//! holds, or a dial that is refused and a connect phase that gives up on it ([`giving_up_on`]), so
//! it ends whether or not the code under test does what it should ([`Demo::run`]). What no run says
//! by its end is asked of one that stays up, by what it does to a link this process holds
//! ([`Running::owes`]). No test needs a time by which either must have come.

use std::ffi::OsStr;
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::path::PathBuf;
use std::process::{Child, Command};
use std::sync::atomic::{AtomicU32, Ordering};

use wz_runtime_tokio_test_support::stall;

const DEMO: &str = env!("CARGO_BIN_EXE_wz-ap-demo");

/// A run of the demo that ended.
pub(crate) struct Ran {
    /// Its exit status; none where a signal ended it.
    pub(crate) code: Option<i32>,
    pub(crate) stdout: String,
    /// Everything it logged and refused.
    pub(crate) stderr: String,
}

/// The exit status of a run whose startup phase gave up as it was told to: an operator's supervisor
/// tells it from a fault (1) and from a refused command line (2).
#[cfg(any(
    feature = "routing-peer",
    all(feature = "router-hat-router", feature = "time-hlc")
))]
pub(crate) const GAVE_UP: Option<i32> = Some(3);

/// The variable that states the bound of a node's clock.
const CLOCK_BOUND: &str = "UHLC_MAX_DELTA_MS";

/// The variable that names another prefix for the event a run on Windows is told to stop by.
const STOP_EVENT_PREFIX: &str = "WZ_STOP_EVENT_PREFIX";

/// The demo with its arguments, to be run. Its log is at `info`, and its clock's bound and the name
/// of its stop event are its own, whatever the shell that runs the tests states.
pub(crate) struct Demo(Command);

impl Demo {
    pub(crate) fn new<A: AsRef<OsStr>>(args: &[A]) -> Demo {
        let mut command = Command::new(DEMO);
        command.args(args);
        Demo::of(command)
    }

    /// The demo with `args`, its first thread on a stack of `kib` KiB.
    #[cfg(all(unix, feature = "routing-peer"))]
    pub(crate) fn on_a_stack_of(kib: &str, args: &[&str]) -> Demo {
        Demo::of(on_a_stack_of(kib, DEMO, args))
    }

    fn of(mut command: Command) -> Demo {
        command
            .env("RUST_LOG", "info")
            .env_remove(CLOCK_BOUND)
            .env_remove(STOP_EVENT_PREFIX);
        Demo(command)
    }

    /// The same run, with the bound of its node's clock stated as `bound`.
    #[cfg(feature = "time-hlc")]
    pub(crate) fn under_a_clock_bound(mut self, bound: &str) -> Demo {
        self.0.env(CLOCK_BOUND, bound);
        self
    }

    /// Run it to its end.
    pub(crate) fn run(mut self) -> Ran {
        let out = self.0.output().expect("the demo binary runs");
        Ran {
            code: out.status.code(),
            stdout: String::from_utf8_lossy(&out.stdout).into_owned(),
            stderr: String::from_utf8_lossy(&out.stderr).into_owned(),
        }
    }

    /// Start it. What it writes goes to files, which no reader has to keep from filling.
    pub(crate) fn start(mut self) -> Running {
        let written = Dir::new();
        let to = |name: &str| std::fs::File::create(written.path(name)).expect("a file to write");
        let child = self
            .0
            .stdin(std::process::Stdio::null())
            .stdout(to(STDOUT))
            .stderr(to(STDERR))
            .spawn()
            .expect("the demo binary runs");
        Running {
            child,
            written,
            #[cfg(windows)]
            told: None,
        }
    }
}

/// `program` with `args`, its first thread on a stack of `kib` KiB: the limit is the shell's to set,
/// and `$1` is the limit and the rest the command, so nothing is spliced into the script.
#[cfg(all(unix, feature = "routing-peer"))]
pub(crate) fn on_a_stack_of(kib: &str, program: &str, args: &[&str]) -> Command {
    let mut command = Command::new("sh");
    command
        .args(["-c", r#"ulimit -s "$1" && shift && exec "$@""#, "sh"])
        .args([kib, program])
        .args(args);
    command
}

/// Run the demo with `args` to its end.
pub(crate) fn run<A: AsRef<OsStr>>(args: &[A]) -> Ran {
    Demo::new(args).run()
}

const STDOUT: &str = "stdout";
const STDERR: &str = "stderr";

/// A run of the demo that is up until it ends by itself, is told to, or this is dropped.
pub(crate) struct Running {
    child: Child,
    written: Dir,
    /// The event it was told to stop by, held until it has ended.
    #[cfg(windows)]
    told: Option<StopEvent>,
}

impl Running {
    /// What `look` finds, once the run has done what it owes the test. A run that ended without it
    /// fails the test, with what it wrote.
    #[track_caller]
    pub(crate) fn owes<T>(&mut self, what: &str, mut look: impl FnMut() -> Option<T>) -> T {
        let Running { child, written, .. } = self;
        stall::until(what, || {
            // Asked before the look, so what the run did before it ended is found.
            let ended = child.try_wait().expect("the run says whether it ended");
            let came = look();
            if let (None, Some(status)) = (&came, ended) {
                panic!(
                    "the run ended, {status}, and owed {what}\n{}",
                    read(written, STDERR)
                );
            }
            came
        })
    }

    /// Tell the run to stop, as a supervisor does.
    #[cfg(unix)]
    pub(crate) fn tell_to_stop(&mut self) {
        let told = Command::new("kill")
            .args(["-TERM", &self.child.id().to_string()])
            .status()
            .expect("kill runs");
        assert!(told.success(), "the run is there to be told");
    }

    /// Tell the run to stop, as a parent of a program with no console does.
    #[cfg(windows)]
    pub(crate) fn tell_to_stop(&mut self) {
        let event = StopEvent::of(self.child.id());
        event.signal();
        self.told = Some(event);
    }

    /// The run once it has ended.
    pub(crate) fn ended(mut self) -> Ran {
        let status = self.child.wait().expect("the run ends");
        let stderr = read(&self.written, STDERR);
        #[cfg(windows)]
        if let Some(event) = &self.told {
            assert!(event.was_read(), "the request still stands\n{stderr}");
        }
        Ran {
            code: status.code(),
            stdout: read(&self.written, STDOUT),
            stderr,
        }
    }
}

/// The event a run on Windows is told to stop by, as the parent that starts it makes it
/// (`src/stop_event.rs` states the contract): named after the run's process, reset by hand, and
/// made not signalled. The run opens the one that is there by that name, so a request made before
/// the run listens is not lost while this is held.
#[cfg(windows)]
struct StopEvent(windows_sys::Win32::Foundation::HANDLE);

#[cfg(windows)]
impl StopEvent {
    fn of(pid: u32) -> StopEvent {
        use windows_sys::Win32::System::Threading::CreateEventW;

        let name: Vec<u16> = format!("Local\\wz-stop-{pid}\0").encode_utf16().collect();
        // SAFETY: the name ends with a NUL and outlives the call; a null descriptor is the default.
        let event = unsafe { CreateEventW(std::ptr::null(), 1, 0, name.as_ptr()) };
        assert!(!event.is_null(), "the parent makes the event of {pid}");
        StopEvent(event)
    }

    fn signal(&self) {
        // SAFETY: the handle is this value's own, open until it is dropped.
        let set = unsafe { windows_sys::Win32::System::Threading::SetEvent(self.0) };
        assert_ne!(set, 0, "the request is made");
    }

    /// Whether the run took the request: it resets the event before it acts on it.
    fn was_read(&self) -> bool {
        use windows_sys::Win32::Foundation::WAIT_TIMEOUT;
        use windows_sys::Win32::System::Threading::WaitForSingleObject;

        // SAFETY: as in `signal`. A wait of no length asks for the event's state.
        unsafe { WaitForSingleObject(self.0, 0) == WAIT_TIMEOUT }
    }
}

#[cfg(windows)]
impl Drop for StopEvent {
    fn drop(&mut self) {
        // SAFETY: as in `signal`, and nothing uses the handle after this.
        unsafe { windows_sys::Win32::Foundation::CloseHandle(self.0) };
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// What a run wrote to the file `name` of `written`.
fn read(written: &Dir, name: &str) -> String {
    let bytes = std::fs::read(written.path(name)).expect("what the run wrote is there");
    String::from_utf8_lossy(&bytes).into_owned()
}

/// The arguments under which a node that listens ends by itself once it is up: a dial `dead`
/// refuses, and a connect phase that gives up on it ([`GAVE_UP`]).
#[cfg(any(
    feature = "routing-peer",
    all(feature = "router-hat-router", feature = "time-hlc")
))]
pub(crate) fn giving_up_on(dead: &wz_runtime_tokio_test_support::RefusingPort) -> Vec<String> {
    let target = format!("tcp/{}", dead.addr());
    ["--connect", &target, "--connect-timeout", "1"]
        .into_iter()
        .chain(["--connect-exit-on-failure", "true"])
        .map(String::from)
        .collect()
}

/// A loopback address a listener of this process holds: a program that would listen there is
/// refused by the host for as long as this is held, and one that dials it is met by the test.
#[must_use = "the address is taken only while this is held"]
pub(crate) struct Taken(TcpListener);

impl Taken {
    pub(crate) fn new() -> Taken {
        let listener = TcpListener::bind("127.0.0.1:0").expect("a loopback port to hold");
        listener
            .set_nonblocking(true)
            .expect("a look for a dial can come back without one");
        Taken(listener)
    }

    /// The next link a program dialled here, none while none waits.
    pub(crate) fn dialled(&self) -> Option<TcpStream> {
        self.0.accept().ok().map(|(link, _)| link)
    }

    fn at(&self) -> SocketAddr {
        self.0.local_addr().expect("the held address is readable")
    }

    pub(crate) fn locator(&self) -> String {
        format!("tcp/{}", self.at())
    }

    /// The host's own words for a listen here, as the demo's error carries them.
    #[cfg(feature = "routing-peer")]
    pub(crate) fn refusal(&self) -> String {
        TcpListener::bind(self.at())
            .expect_err("the address is held")
            .to_string()
    }
}

/// A directory of one test's own, removed with it.
pub(crate) struct Dir(PathBuf);

impl Dir {
    pub(crate) fn new() -> Dir {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let nth = NEXT.fetch_add(1, Ordering::Relaxed);
        let path =
            std::env::temp_dir().join(format!("wz-ap-demo-system-{}-{nth}", std::process::id()));
        std::fs::create_dir_all(&path).expect("a directory of this test's own");
        Dir(path)
    }

    /// Where the file `name` of the directory is, or would be.
    pub(crate) fn path(&self, name: &str) -> String {
        self.0.join(name).display().to_string()
    }

    /// The path of the file `name`, written with `text`.
    pub(crate) fn write(&self, name: &str, text: &str) -> String {
        let path = self.path(name);
        std::fs::write(&path, text).expect("the document is written");
        path
    }
}

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}
