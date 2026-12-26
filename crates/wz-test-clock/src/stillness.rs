// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! Whether every thread on the clock waits and nothing is on its way to one of them: the one state
//! in which the clock may move.
//!
//! It is read from the kernel and not from what the processes say of themselves, so a wait for no
//! time (a lock, a pipe, a child's end) counts as one without a word from the program.
//!
//! The processes and the keeper share one processor. So while the keeper runs, none of their
//! threads does, and the kernel is not half way through handing a packet on: it does that on the
//! processor the packet was sent from, and lets nothing run there until it is done. What is left is
//! read:
//!
//! - each thread is off the processor and not queued for it. `/proc/<pid>/task/<tid>/syscall` says
//!   that, which waits for a thread that is on its way to sleep; the state letter alone calls such a
//!   thread asleep already;
//! - no packet is queued for the kernel's receive on that processor;
//! - no TCP socket of the processes waits for its peer's acknowledgement: until it comes the kernel
//!   may hold back what the program wrote;
//! - no thread ran while all this was read: each has the switches it had before.

use std::collections::HashSet;
use std::fs;
use std::io;
use std::net::UdpSocket;

/// A thread, and how often the processor was taken from it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Thread {
    pub process: i32,
    pub tid: i32,
    switches: u64,
}

/// What `/proc/<pid>/task/<tid>/status` says of a thread.
#[derive(Debug, PartialEq, Eq)]
struct Status {
    state: char,
    switches: u64,
}

fn status_of(text: &str) -> Option<Status> {
    let field = |name: &str| {
        let line = text.lines().find_map(|line| line.strip_prefix(name))?;
        line.split_whitespace().next()
    };
    let count = |name: &str| field(name)?.parse::<u64>().ok();
    Some(Status {
        state: field("State:")?.chars().next()?,
        switches: count("voluntary_ctxt_switches:")? + count("nonvoluntary_ctxt_switches:")?,
    })
}

/// Whether the text of a thread's `syscall` file is of one that waits in a system call.
fn waits_in_a_call(text: &str) -> bool {
    text.starts_with(|first: char| first.is_ascii_digit())
}

/// The packets queued for the kernel's receive on `processor`, of `/proc/net/softnet_stat`.
fn queued(text: &str, processor: usize) -> Option<u32> {
    let row = |line: &str| {
        let columns: Option<Vec<u32>> = line
            .split_whitespace()
            .map(|column| u32::from_str_radix(column, 16).ok())
            .collect();
        let columns = columns?;
        (*columns.get(12)? as usize == processor).then_some(columns[11])
    };
    text.lines().find_map(row)
}

/// The inodes of the sockets of `/proc/net/tcp` that wait for an acknowledgement: their
/// retransmission timer runs (`1`). One whose peer has no room has another (`4`).
fn unacknowledged(text: &str) -> impl Iterator<Item = u64> + '_ {
    text.lines().skip(1).filter_map(|line| {
        let columns: Vec<&str> = line.split_whitespace().collect();
        let waits = columns.get(5)?.starts_with("01:");
        waits.then(|| columns.get(9)?.parse().ok()).flatten()
    })
}

/// None where the process or thread the file is of has ended.
fn read_of_a_living(path: String) -> io::Result<Option<String>> {
    match fs::read_to_string(&path) {
        Ok(text) => Ok(Some(text)),
        Err(error) if matches!(error.raw_os_error(), Some(libc::ENOENT | libc::ESRCH)) => Ok(None),
        Err(error) => Err(io::Error::new(error.kind(), format!("{path}: {error}"))),
    }
}

/// The status of the thread `of`, a directory of `/proc`; none of one that has ended.
fn status_at(of: &str) -> io::Result<Option<Status>> {
    let Some(text) = read_of_a_living(format!("{of}/status"))? else {
        return Ok(None);
    };
    let unread = || io::Error::other(format!("{of}/status is not read: {text}"));
    status_of(&text).ok_or_else(unread).map(Some)
}

/// Whether the thread `of`, whose status was `status`, waits in a system call. The kernel refuses to
/// say it of a thread that is ending or taking another program, which runs.
fn waits_at(of: &str, status: &Status) -> io::Result<bool> {
    match read_of_a_living(format!("{of}/syscall")) {
        Ok(call) => Ok(call.is_some_and(|call| waits_in_a_call(&call))),
        Err(error) if status_at(of)?.as_ref() == Some(status) => Err(error),
        Err(_) => Ok(false),
    }
}

/// The names in `directory` that are numbers; none of a process that has ended.
fn numbers_in(directory: String) -> io::Result<Vec<i32>> {
    let entries = match fs::read_dir(&directory) {
        Ok(entries) => entries,
        Err(error) if matches!(error.raw_os_error(), Some(libc::ENOENT | libc::ESRCH)) => {
            return Ok(Vec::new())
        }
        Err(error) => {
            return Err(io::Error::new(
                error.kind(),
                format!("{directory}: {error}"),
            ))
        }
    };
    let number = |entry: io::Result<fs::DirEntry>| entry.ok()?.file_name().to_str()?.parse().ok();
    let mut numbers: Vec<i32> = entries.filter_map(number).collect();
    numbers.sort_unstable();
    Ok(numbers)
}

/// Reads whether the descendants of this process are still.
pub struct Watch {
    keeper: i32,
    processor: usize,
    /// A socket that sends to itself. What it sends is taken after every packet queued before it.
    fence: UdpSocket,
}

impl Watch {
    /// A watch of this process's descendants, which run on `processor` alone, as it does.
    pub fn on(processor: usize) -> io::Result<Watch> {
        let fence = UdpSocket::bind("127.0.0.1:0")?;
        fence.connect(fence.local_addr()?)?;
        let keeper = std::process::id() as i32;
        let watch = Watch {
            keeper,
            processor,
            fence,
        };
        if watch.packets_queued()?.is_none() {
            let missing = "/proc/net/softnet_stat does not tell the processors apart";
            return Err(io::Error::new(io::ErrorKind::Unsupported, missing));
        }
        // A kernel without the file would have every process pass for one without children.
        fs::read_to_string(format!("/proc/{keeper}/task/{keeper}/children"))?;
        Ok(watch)
    }

    fn packets_queued(&self) -> io::Result<Option<u32>> {
        let text = fs::read_to_string("/proc/net/softnet_stat")?;
        Ok(queued(&text, self.processor))
    }

    /// Every descendant of this process.
    pub fn processes(&self) -> io::Result<Vec<i32>> {
        let mut found = Vec::new();
        let mut unread = vec![self.keeper];
        while let Some(process) = unread.pop() {
            for tid in numbers_in(format!("/proc/{process}/task"))? {
                let path = format!("/proc/{process}/task/{tid}/children");
                let children = read_of_a_living(path)?.unwrap_or_default();
                let children = children.split_whitespace().filter_map(|c| c.parse().ok());
                let children: Vec<i32> = children.collect();
                unread.extend(&children);
                found.extend(children);
            }
        }
        Ok(found)
    }

    /// The threads of `processes`, or none where one of them does not wait.
    fn all_waiting(&self, processes: &[i32]) -> io::Result<Option<Vec<Thread>>> {
        let mut threads = Vec::new();
        for &process in processes {
            for tid in numbers_in(format!("/proc/{process}/task"))? {
                let of = format!("/proc/{process}/task/{tid}");
                let Some(status) = status_at(&of)? else {
                    return Ok(None);
                };
                let Status { state, switches } = status;
                let has_ended = matches!(state, 'Z' | 'X');
                if !has_ended && (state != 'S' || !waits_at(&of, &status)?) {
                    return Ok(None);
                }
                threads.push(Thread {
                    process,
                    tid,
                    switches,
                });
            }
        }
        Ok(Some(threads))
    }

    /// Whether a socket of `processes`, or one a process has let go of, waits for its peer's
    /// acknowledgement.
    fn awaits_an_acknowledgement(&self, processes: &[i32]) -> io::Result<bool> {
        let mut waiting = Vec::new();
        for table in ["/proc/net/tcp", "/proc/net/tcp6"] {
            let table = read_of_a_living(table.to_owned())?.unwrap_or_default();
            waiting.extend(unacknowledged(&table));
        }
        if waiting.is_empty() || waiting.contains(&0) {
            return Ok(!waiting.is_empty());
        }
        let waiting: HashSet<String> = waiting.iter().map(|i| format!("socket:[{i}]")).collect();
        for process in processes {
            for fd in numbers_in(format!("/proc/{process}/fd"))? {
                let of = fs::read_link(format!("/proc/{process}/fd/{fd}"));
                if of.is_ok_and(|of| of.to_str().is_some_and(|of| waiting.contains(of))) {
                    return Ok(true);
                }
            }
        }
        Ok(false)
    }

    /// The threads on the clock, where every one of them waits and nothing is on its way to one.
    pub fn still(&self) -> io::Result<Option<Vec<Thread>>> {
        let processes = self.processes()?;
        let Some(threads) = self.all_waiting(&processes)? else {
            return Ok(None);
        };
        self.fence.send(&[0])?;
        self.fence.recv(&mut [0])?;
        if self.packets_queued()? != Some(0) || self.awaits_an_acknowledgement(&processes)? {
            return Ok(None);
        }
        let after = self.all_waiting(&self.processes()?)?;
        Ok(after.filter(|after| *after == threads))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_status_gives_the_state_and_every_switch() {
        let text = "Name:\tx\nState:\tS (sleeping)\nvoluntary_ctxt_switches:\t7\n\
                    nonvoluntary_ctxt_switches:\t2\n";
        let status = Status {
            state: 'S',
            switches: 9,
        };
        assert_eq!(status_of(text), Some(status));
        assert_eq!(status_of("State:\tS (sleeping)\n"), None);
    }

    /// Turned red by a thread on its way to sleep, or one stopped at a page, read as one that waits.
    #[test]
    fn a_thread_waits_where_the_kernel_names_its_call() {
        assert!(waits_in_a_call("202 0x1 0x80 0x0 0x0 0x0 0x0 0x7f 0x7f\n"));
        assert!(!waits_in_a_call("running\n"));
        assert!(!waits_in_a_call("-1 0x7ffd 0x7f12\n"));
    }

    #[test]
    fn the_packets_queued_are_read_from_the_processors_own_row() {
        let row = |queued: &str, processor: &str| {
            format!(
                "00c735a8{} {queued} {processor} 00000000 00000000\n",
                " 00000000".repeat(10)
            )
        };
        let text = row("00000000", "00000000") + &row("0000001f", "0000000a");
        assert_eq!(queued(&text, 0), Some(0));
        assert_eq!(queued(&text, 10), Some(31));
        assert_eq!(queued(&text, 1), None);
        assert_eq!(queued("00c735a8 00000000 00000006\n", 0), None);
    }

    /// Turned red by a socket whose peer has no room, which waits for as long as the peer reads
    /// nothing, read as one that waits for an acknowledgement.
    #[test]
    fn a_socket_waits_for_an_acknowledgement_while_its_retransmission_runs() {
        let row = |timer: &str, inode: u32| {
            format!(
                "  0: 0100007F:1D17 0100007F:9C40 01 00000010:00000000 {timer}:00000014 00000000  \
                 1000        0 {inode} 2 0000 20 4 30 10 -1\n"
            )
        };
        let text = "  sl  local_address rem_address\n".to_owned()
            + &row("00", 11)
            + &row("01", 12)
            + &row("04", 13)
            + &row("01", 14);
        assert_eq!(unacknowledged(&text).collect::<Vec<_>>(), [12, 14]);
    }
}
