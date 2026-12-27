// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The keeper of the clock: it runs the program, moves the clock while every thread of it waits,
//! and ends with the program's own status.

use std::collections::HashSet;
use std::ffi::{CString, OsString};
use std::fs::File;
use std::io::{self, Write};
use std::os::fd::{AsRawFd, FromRawFd};
use std::os::unix::process::{CommandExt, ExitStatusExt};
use std::process::{Command, ExitStatus};
use std::time::{Duration, Instant};

use crate::memory::Memory;
use crate::stillness::{one_of_each_process, Moving, Watch};
use crate::task::{is_let_go_of, Image};

/// What every process on the clock loads.
const SHIM: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/shim.so"));

/// The name the kernel gives the loaded library in a process's map.
const SHIM_NAME: &str = "wz-test-clock-shim";

/// How often the keeper says why the clock stands still: words for whoever reads the log.
const SAID_EVERY: Duration = Duration::from_secs(10);

/// The variable that says where the clock's memory is.
const MEMORY: &str = "WZ_TEST_CLOCK";

/// How long the keeper lets the program run before it looks again. They bound how fast a run goes
/// and nothing a program sees.
const FIRST_LOOK: Duration = Duration::from_micros(20);
const LAST_LOOK: Duration = Duration::from_millis(1);

/// Why the program was not run to its end.
#[derive(Debug)]
pub struct Unkept(pub String);

impl From<io::Error> for Unkept {
    fn from(error: io::Error) -> Self {
        Unkept(error.to_string())
    }
}

/// The answer of a call that is negative where it failed.
fn done(answer: libc::c_int) -> io::Result<libc::c_int> {
    if answer < 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(answer)
}

/// A file in memory, which a process reaches as long as this one lives.
fn file_in_memory(name: &str) -> io::Result<(File, String)> {
    let name = CString::new(name)?;
    // SAFETY: the name is a string that ends, and the answer a descriptor of this process alone.
    let fd = done(unsafe { libc::memfd_create(name.as_ptr(), libc::MFD_CLOEXEC) })?;
    // SAFETY: as above.
    let file = unsafe { File::from_raw_fd(fd) };
    let path = format!("/proc/{}/fd/{}", std::process::id(), file.as_raw_fd());
    Ok((file, path))
}

/// Has this process, and every one it starts, run on the processor it is on alone.
fn keep_to_one_processor() -> io::Result<usize> {
    // SAFETY: no argument.
    let processor = done(unsafe { libc::sched_getcpu() })? as usize;
    // SAFETY: a set of processors is an array of bits, for which zero is a value.
    let mut one: libc::cpu_set_t = unsafe { std::mem::zeroed() };
    // SAFETY: the set is this function's, and a processor the kernel names is one of it.
    unsafe { libc::CPU_SET(processor, &mut one) };
    // SAFETY: the set is read, and is as long as said.
    done(unsafe { libc::sched_setaffinity(0, size_of::<libc::cpu_set_t>(), &one) })?;
    Ok(processor)
}

fn host_time(clock: libc::clockid_t) -> io::Result<i64> {
    let mut at = libc::timespec {
        tv_sec: 0,
        tv_nsec: 0,
    };
    // SAFETY: the time is written to this function's own place.
    done(unsafe { libc::clock_gettime(clock, &mut at) })?;
    Ok(at.tv_sec * 1_000_000_000 + at.tv_nsec)
}

struct Keeper {
    memory: &'static Memory,
    watch: Watch,
    signal: libc::c_int,
    /// The programs found to load the clock's library, by a thread, when it began and its program.
    on_the_clock: HashSet<(i32, u64, Image)>,
}

/// What a look at the program found.
enum Found {
    /// A wait whose time came was ended.
    Moved,
    Moving(Moving),
    /// Every thread waits, and none for a time.
    WaitsForNoTime,
}

impl Keeper {
    /// Ends the wait whose time is next, where every thread waits.
    fn look(&mut self) -> Result<Found, Unkept> {
        if let Some(call) = self.memory.refusal() {
            return Err(Unkept(format!(
                "the program calls {call}, which this clock does not keep"
            )));
        }
        let threads = match self.watch.still()? {
            Ok(threads) => threads,
            Err(moving) => return Ok(Found::Moving(moving)),
        };
        for thread in one_of_each_process(&threads) {
            let program = (thread.tid, thread.began, thread.image);
            if self.on_the_clock.contains(&program) {
                continue;
            }
            let Some(is_on_the_clock) = thread.task().loads(SHIM_NAME)? else {
                return Ok(Found::Moving(Moving::Threads));
            };
            if !is_on_the_clock {
                let Some(of) = thread.task().program()? else {
                    return Ok(Found::Moving(Moving::Threads));
                };
                return Err(Unkept(format!(
                    "{} is not on the clock: it does not load the C library, or was started \
                     without the environment of the process that started it",
                    of.display()
                )));
            }
            self.on_the_clock.insert(program);
        }
        self.memory
            .forget_all_but(|tid| threads.iter().any(|thread| thread.tid == tid));
        let Some(tid) = self.memory.move_to_next() else {
            return Ok(Found::WaitsForNoTime);
        };
        let of = threads.iter().find(|thread| thread.tid == tid);
        let process = of.expect("the places of the others are free").process;
        // SAFETY: a signal to one thread of a process this one started.
        let told = unsafe { libc::syscall(libc::SYS_tgkill, process, tid, self.signal) };
        match done(told as libc::c_int) {
            // One that is gone waits no more.
            Err(error) if !is_let_go_of(&error) => Err(error.into()),
            _ => Ok(Found::Moved),
        }
    }

    /// The status of `program` once it ended. Every other process that ended is let go of.
    fn end_of(&self, program: i32) -> io::Result<Option<ExitStatus>> {
        loop {
            let mut status = 0;
            // SAFETY: the status is written to this function's own place.
            match done(unsafe { libc::waitpid(-1, &mut status, libc::WNOHANG) }) {
                Ok(0) => return Ok(None),
                Ok(ended) if ended == program => return Ok(Some(ExitStatus::from_raw(status))),
                Ok(_) => {}
                Err(error) => return Err(error),
            }
        }
    }

    /// Ends what is left of the program: on a clock nobody moves it would wait for ever.
    fn end_all(&self) {
        while let Ok(processes) = self.watch.processes() {
            if processes.is_empty() {
                return;
            }
            for process in processes {
                // SAFETY: a signal to a process this one or one of its own started. One that has
                // ended is this process's to let go of, below, so its number is nobody else's.
                unsafe { libc::kill(process, libc::SIGKILL) };
            }
            // SAFETY: no status is asked for.
            unsafe { libc::waitpid(-1, std::ptr::null_mut(), 0) };
        }
    }
}

/// Runs `program` with `arguments` on a clock of its own, to its end.
pub fn run(program: OsString, arguments: Vec<OsString>) -> Result<ExitStatus, Unkept> {
    let (mut shim, shim_path) = file_in_memory(SHIM_NAME)?;
    shim.write_all(SHIM)?;
    let (memory_file, memory_path) = file_in_memory("wz-test-clock-memory")?;
    let now = host_time(libc::CLOCK_MONOTONIC)?;
    let wall = host_time(libc::CLOCK_REALTIME)? - now;
    let mut keeper = Keeper {
        memory: Memory::over(&memory_file, now, wall)?,
        watch: Watch::on(keep_to_one_processor()?)?,
        // As the shim has it.
        signal: libc::SIGRTMAX() - 3,
        on_the_clock: HashSet::new(),
    };
    // SAFETY: a process whose parent ended is this one's child from here on. No pointer is given.
    done(unsafe { libc::prctl(libc::PR_SET_CHILD_SUBREAPER, 1) })?;

    let mut command = Command::new(&program);
    let mut loaded = OsString::from(shim_path);
    if let Some(others) = std::env::var_os("LD_PRELOAD") {
        loaded.push(":");
        loaded.push(others);
    }
    command
        .args(arguments)
        .env("LD_PRELOAD", loaded)
        .env(MEMORY, memory_path);
    // SAFETY: one system call between the fork and the program, which allocates nothing. The
    // program ends with its keeper, whose clock it would wait on for ever.
    unsafe {
        command.pre_exec(|| done(libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGKILL)).map(|_| ()));
    }
    let child = command
        .spawn()
        .map_err(|error| Unkept(format!("{}: {error}", program.display())))?;
    let child = child.id() as i32;

    let mut look = FIRST_LOOK;
    let mut stood_since = Instant::now();
    let ended = loop {
        match keeper.end_of(child) {
            Ok(Some(status)) => break Ok(status),
            Ok(None) => {}
            Err(error) => break Err(error.into()),
        }
        let found = match keeper.look() {
            Ok(found) => found,
            Err(unkept) => break Err(unkept),
        };
        let why = match found {
            Found::Moved => {
                look = FIRST_LOOK;
                stood_since = Instant::now();
                std::thread::sleep(look);
                continue;
            }
            Found::Moving(moving) => moving.to_string(),
            Found::WaitsForNoTime => "every thread waits, and none for a time".to_owned(),
        };
        if stood_since.elapsed() >= SAID_EVERY {
            // The form a test's own wait has, whose last word is read where a run is ended.
            eprintln!("WAITING: wz-test-clock: the clock stands, {why}");
            stood_since = Instant::now();
        }
        look = LAST_LOOK.min(look * 2);
        std::thread::sleep(look);
    };
    keeper.end_all();
    ended
}
