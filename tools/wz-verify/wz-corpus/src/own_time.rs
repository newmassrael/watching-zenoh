// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The time a run took of its own: the time that passed less what the machine kept it waiting
//! for a core or a disk. A limit held to this clock says what a run does. Held to the wall
//! clock it says how busy the machine is: one run of one tree ends within it on a quiet machine
//! and past it on a loaded one, which is two verdicts of one content.
//!
//! What kept a run waiting is read off `/proc` for each thread of its processes between two
//! readings: the time it was ready and had no core (`schedstat`), all of it where it is ready or in
//! an uninterruptible sleep and ran not at all. The run waited as long as the thread of it that
//! waited longest. A run that sleeps by itself, a deadlock among them, waits for no machine,
//! so all of that is its own. Where `/proc` says nothing, all the time that passed is.

use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::time::{Duration, Instant};

/// What `/proc` says of one thread: the state's letter, and since it started the time it ran
/// and the time it was ready and waited, in nanoseconds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Thread {
    state: char,
    ran: u64,
    waited: u64,
}

/// The threads of a run, by their ids.
type Threads = HashMap<u32, Thread>;

/// The clock of one run, started with it: [`OwnTime::spent`] reads it.
pub struct OwnTime {
    root: u32,
    group: Option<u32>,
    seen: Threads,
    at: Instant,
    spent: Duration,
}

impl OwnTime {
    /// The clock of the process `root` and all it started, and of its process group where it
    /// leads one (a process of it whose parent ended is no longer below `root`).
    pub fn of(root: u32, group: Option<u32>) -> OwnTime {
        OwnTime {
            root,
            group,
            seen: threads(root, group),
            at: Instant::now(),
            spent: Duration::ZERO,
        }
    }

    /// The time of its own the run has taken so far. It is read as often as [`pace`] says, since
    /// what kept the run waiting is known between two readings only.
    pub fn spent(&mut self) -> Duration {
        let now = Instant::now();
        let passed = now - self.at;
        let threads = threads(self.root, self.group);
        self.spent += passed - kept(passed, &self.seen, &threads);
        (self.seen, self.at) = (threads, now);
        self.spent
    }
}

/// How often a run held to `limit` of its own time is read.
pub fn pace(limit: Duration) -> Duration {
    (limit / 10).clamp(Duration::from_millis(10), Duration::from_secs(1))
}

/// Of the time `passed` between two readings, what the machine kept the run waiting.
fn kept(passed: Duration, before: &Threads, now: &Threads) -> Duration {
    now.iter()
        .map(|(id, thread)| {
            let was = before.get(id).map_or((0, 0), |t| (t.ran, t.waited));
            if thread.ran <= was.0 && matches!(thread.state, 'R' | 'D') {
                passed
            } else {
                Duration::from_nanos(thread.waited.saturating_sub(was.1)).min(passed)
            }
        })
        .max()
        .unwrap_or(Duration::ZERO)
}

/// A process's or a thread's `stat`: the state's letter, the parent and the process group. The
/// name before them is in parentheses and may hold any character.
fn stat(text: &str) -> Option<(char, u32, u32)> {
    let mut fields = text.rsplit_once(')')?.1.split_whitespace();
    Some((
        fields.next()?.chars().next()?,
        fields.next()?.parse().ok()?,
        fields.next()?.parse().ok()?,
    ))
}

/// Of `processes` (id, parent, group), those of a run: `root`, every process below it, and
/// every process of `group`.
fn members(processes: &[(u32, u32, u32)], root: u32, group: Option<u32>) -> HashSet<u32> {
    let mut found = HashSet::new();
    let mut todo: Vec<u32> = processes
        .iter()
        .filter(|(id, _, of)| *id == root || Some(*of) == group)
        .map(|(id, _, _)| *id)
        .collect();
    while let Some(id) = todo.pop() {
        if found.insert(id) {
            todo.extend(
                processes
                    .iter()
                    .filter(|(_, parent, _)| *parent == id)
                    .map(|(child, _, _)| *child),
            );
        }
    }
    found
}

/// The entries of a directory whose names are numbers.
fn numbered(dir: &Path) -> Vec<u32> {
    std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|entry| entry.file_name().to_str()?.parse().ok())
        .collect()
}

/// The threads of a run now, less the one that reads them, which runs while it does.
fn threads(root: u32, group: Option<u32>) -> Threads {
    let proc = Path::new("/proc");
    let reader: Option<u32> = std::fs::read_link(proc.join("thread-self"))
        .ok()
        .and_then(|path| path.file_name()?.to_str()?.parse().ok());
    let processes: Vec<(u32, u32, u32)> = numbered(proc)
        .into_iter()
        .filter_map(|id| {
            let text = std::fs::read_to_string(proc.join(id.to_string()).join("stat")).ok()?;
            stat(&text).map(|(_, parent, of)| (id, parent, of))
        })
        .collect();
    let mut out = Threads::new();
    for id in members(&processes, root, group) {
        let tasks = proc.join(id.to_string()).join("task");
        for task in numbered(&tasks).into_iter().filter(|t| Some(*t) != reader) {
            let read =
                |file: &str| std::fs::read_to_string(tasks.join(task.to_string()).join(file));
            let (Ok(text), Ok(times)) = (read("stat"), read("schedstat")) else {
                continue;
            };
            let mut times = times.split_whitespace().map(str::parse::<u64>);
            let (Some((state, _, _)), Some(Ok(ran)), Some(Ok(waited))) =
                (stat(&text), times.next(), times.next())
            else {
                continue;
            };
            out.insert(task, Thread { state, ran, waited });
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const SECOND: Duration = Duration::from_secs(1);

    fn at(threads: &[(u32, char, u64, u64)]) -> Threads {
        threads
            .iter()
            .map(|&(id, state, ran, waited)| {
                let (ran, waited) = (ran * 1_000_000, waited * 1_000_000);
                (id, Thread { state, ran, waited })
            })
            .collect()
    }

    /// What `kept` says of a second between two readings, in milliseconds.
    fn kept_ms(before: &[(u32, char, u64, u64)], now: &[(u32, char, u64, u64)]) -> u128 {
        kept(SECOND, &at(before), &at(now)).as_millis()
    }

    #[test]
    fn a_run_is_kept_waiting_for_the_machine_alone() {
        // Red when the time a run had a core, or slept by itself, is taken for the machine's: no
        // run that loops or is deadlocked would ever be past its limit.
        assert_eq!(kept_ms(&[(1, 'R', 5, 0)], &[(1, 'R', 1005, 0)]), 0);
        assert_eq!(kept_ms(&[(1, 'S', 5, 7)], &[(1, 'S', 5, 7)]), 0);
        // Red when the time it was ready with no core is taken for its own.
        assert_eq!(kept_ms(&[(1, 'R', 5, 0)], &[(1, 'R', 405, 600)]), 600);
        // Red when a thread that waits all along, whose wait the kernel counts at its end, or one
        // that waits for a disk, is taken for one that sleeps.
        assert_eq!(kept_ms(&[(1, 'R', 5, 0)], &[(1, 'R', 5, 0)]), 1000);
        assert_eq!(kept_ms(&[(1, 'S', 5, 0)], &[(1, 'D', 5, 0)]), 1000);
        // Red when a wait counted at its end is more than the time that passed.
        assert_eq!(kept_ms(&[(1, 'R', 5, 0)], &[(1, 'R', 9, 5000)]), 1000);
    }

    #[test]
    fn a_run_waits_as_long_as_the_thread_that_waits_longest() {
        // Red when the waits are summed, or a thread that started since is read as one that ran
        // before: a pool on one core waits for it as long as one thread does.
        assert_eq!(
            kept_ms(
                &[(1, 'S', 5, 0), (2, 'R', 0, 0)],
                &[(1, 'S', 5, 0), (2, 'R', 500, 500), (3, 'R', 250, 750)]
            ),
            750
        );
        assert_eq!(kept_ms(&[], &[]), 0);
    }

    #[test]
    fn a_stat_is_read_past_the_name_it_holds() {
        // Red when a name that holds a parenthesis or a space moves the fields.
        assert_eq!(
            stat("12 (a) b (c) S 3 4 5 6\n"),
            Some(('S', 3, 4)),
            "the fields after the last parenthesis"
        );
        assert_eq!(stat("12 gone"), None);
    }

    #[test]
    fn a_run_is_its_process_what_it_started_and_its_group() {
        let processes = [
            (1, 0, 1),
            (10, 1, 10),
            (11, 10, 10),
            (12, 11, 12),
            (13, 1, 10),
            (14, 13, 14),
            (20, 1, 20),
        ];
        let ids = |root, group| {
            let mut ids: Vec<u32> = members(&processes, root, group).into_iter().collect();
            ids.sort_unstable();
            ids
        };
        // Red when a process below one it started is left out, or one that is neither is in.
        assert_eq!(ids(10, None), [10, 11, 12]);
        // Red when a process of the group whose parent ended is left out, or what that one started.
        assert_eq!(ids(10, Some(10)), [10, 11, 12, 13, 14]);
        assert_eq!(ids(99, None), [] as [u32; 0]);
    }

    #[test]
    #[cfg(target_os = "linux")]
    fn the_threads_of_this_process_are_read_and_the_reader_is_not_one() {
        let (told, done) = std::sync::mpsc::channel::<()>();
        let other = std::thread::spawn(move || {
            let _ = done.recv();
        });
        let mine = std::fs::read_link("/proc/thread-self").expect("this thread");
        let mine: u32 = mine
            .file_name()
            .and_then(|name| name.to_str()?.parse().ok())
            .expect("this thread's id");
        let read = threads(std::process::id(), None);
        drop(told);
        other.join().expect("the other thread");
        // Red when no thread is read, or the one that reads is: it runs at every reading, and a run
        // that waits for nothing would be read as one that waits.
        assert!(
            !read.is_empty() && !read.contains_key(&mine),
            "{read:?} {mine}"
        );
    }

    #[test]
    fn a_clock_is_read_often_enough_for_its_limit() {
        assert_eq!(pace(Duration::from_secs(300)), SECOND);
        assert_eq!(pace(Duration::from_secs(1)), Duration::from_millis(100));
        assert_eq!(pace(Duration::ZERO), Duration::from_millis(10));
    }
}
