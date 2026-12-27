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
//!   may hold back what the program wrote. The table of them is long to read, so it is read again
//!   only where a segment was sent since none of them did;
//! - no thread ran while all this was read: each was given the processor as often as before.
//!
//! What a file says of a thread that ends meanwhile is `src/task.rs`'s to judge.

use std::cell::Cell;
use std::collections::HashSet;
use std::fmt;
use std::fs;
use std::io;
use std::net::UdpSocket;

use crate::task::{Image, Task};

/// A thread on the clock.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Thread {
    pub process: i32,
    pub tid: i32,
    /// When it began, in ticks since the host did.
    pub began: u64,
    pub image: Image,
    /// Whether it is over, and only its parent's look at how it ended is left of it.
    pub has_ended: bool,
    /// How often it was given the processor.
    runs: u64,
}

impl Thread {
    pub fn task(&self) -> Task {
        Task::thread(self.process, self.tid)
    }
}

/// A thread of each process that has one which has not ended: what the threads of a process have in
/// common, its descriptors and its memory, is asked of that one.
pub fn one_of_each_process(threads: &[Thread]) -> Vec<&Thread> {
    let mut living: Vec<&Thread> = threads.iter().filter(|thread| !thread.has_ended).collect();
    living.dedup_by_key(|thread| thread.process);
    living
}

/// What the kernel says of a thread that runs, or of what is on its way to one.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Moving {
    /// This thread runs, or takes memory or a file from the host.
    Thread(String),
    /// A thread ran, or ended, while the others were read.
    Threads,
    Packet,
    Acknowledgement,
}

impl fmt::Display for Moving {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Moving::Thread(which) => write!(out, "{which} runs"),
            Moving::Threads => write!(out, "threads run"),
            Moving::Packet => write!(out, "a packet is queued for the kernel's receive"),
            Moving::Acknowledgement => write!(out, "a socket waits for an acknowledgement"),
        }
    }
}

/// The TCP segments sent in this network, of `/proc/net/snmp`.
fn segments_sent(text: &str) -> Option<u64> {
    let mut rows = text.lines().filter_map(|line| line.strip_prefix("Tcp:"));
    let (names, values) = (rows.next()?, rows.next()?);
    let mut columns = names.split_whitespace().zip(values.split_whitespace());
    columns.find(|(name, _)| *name == "OutSegs")?.1.parse().ok()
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

/// The text of a table of the network, which a kernel without its protocol does not have.
fn table(path: &str) -> io::Result<String> {
    match fs::read_to_string(path) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(String::new()),
        text => text,
    }
}

/// Reads whether the descendants of this process are still.
pub struct Watch {
    keeper: i32,
    processor: usize,
    /// A socket that sends to itself. What it sends is taken after every packet queued before it.
    fence: UdpSocket,
    /// The segments that had been sent when no socket waited for an acknowledgement.
    settled_at: Cell<Option<u64>>,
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
            settled_at: Cell::new(None),
        };
        if watch.packets_queued()?.is_none() {
            let missing = "/proc/net/softnet_stat does not tell the processors apart";
            return Err(io::Error::new(io::ErrorKind::Unsupported, missing));
        }
        // One that keeps no count says 0 of every thread, and this one runs.
        let own = Task::thread(keeper, keeper);
        if own.runs()?.is_none_or(|runs| runs == 0) {
            let missing = "/proc/<pid>/task/<tid>/schedstat does not count how often a thread ran";
            return Err(io::Error::new(io::ErrorKind::Unsupported, missing));
        }
        // A kernel without the file would have every process pass for one without children.
        if own.children()?.is_none() {
            let missing = "/proc/<pid>/task/<tid>/children is not there";
            return Err(io::Error::new(io::ErrorKind::Unsupported, missing));
        }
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
            for tid in Task::process(process).threads()?.unwrap_or_default() {
                let children = Task::thread(process, tid).children()?.unwrap_or_default();
                unread.extend(&children);
                found.extend(children);
            }
        }
        Ok(found)
    }

    /// The threads of `processes`, where every one of them waits.
    fn all_waiting(&self, processes: &[i32]) -> io::Result<Result<Vec<Thread>, Moving>> {
        let mut threads = Vec::new();
        for &process in processes {
            let tids = Task::process(process).threads()?.unwrap_or_default();
            for &tid in &tids {
                let task = Task::thread(process, tid);
                let (Some(runs), Some(stat)) = (task.runs()?, task.stat()?) else {
                    return Ok(Err(Moving::Threads));
                };
                // A list read while threads came and went may have passed over one.
                if stat.threads != tids.len() {
                    return Ok(Err(Moving::Threads));
                }
                let has_ended = stat.has_ended();
                let waits = || -> io::Result<bool> {
                    Ok(stat.state == 'S' && !stat.is_ending() && task.waits()?.unwrap_or(false))
                };
                if !has_ended && !waits()? {
                    let which = format!("thread {tid} ({}) of process {process}", stat.name);
                    return Ok(Err(Moving::Thread(which)));
                }
                threads.push(Thread {
                    process,
                    tid,
                    began: stat.began,
                    image: stat.image,
                    has_ended,
                    runs,
                });
            }
        }
        Ok(Ok(threads))
    }

    fn segments_sent(&self) -> io::Result<u64> {
        let text = fs::read_to_string("/proc/net/snmp")?;
        let unread = || io::Error::other(format!("/proc/net/snmp is not understood: {text}"));
        segments_sent(&text).ok_or_else(unread)
    }

    /// What is on its way where a socket of the processes of `threads`, or one a process has let go
    /// of, waits for its peer's acknowledgement.
    fn unsettled(&self, threads: &[Thread]) -> io::Result<Option<Moving>> {
        let mut waiting = HashSet::new();
        for path in ["/proc/net/tcp", "/proc/net/tcp6"] {
            waiting.extend(unacknowledged(&table(path)?));
        }
        if waiting.contains(&0) {
            return Ok(Some(Moving::Acknowledgement));
        }
        if waiting.is_empty() {
            return Ok(None);
        }
        for holder in one_of_each_process(threads) {
            let Some(held) = holder.task().sockets()? else {
                return Ok(Some(Moving::Threads));
            };
            if held.iter().any(|socket| waiting.contains(socket)) {
                return Ok(Some(Moving::Acknowledgement));
            }
        }
        Ok(None)
    }

    /// The threads on the clock, where every one of them waits and nothing is on its way to one.
    pub fn still(&self) -> io::Result<Result<Vec<Thread>, Moving>> {
        let processes = self.processes()?;
        let threads = match self.all_waiting(&processes)? {
            Ok(threads) => threads,
            Err(moving) => return Ok(Err(moving)),
        };
        self.fence.send(&[0])?;
        self.fence.recv(&mut [0])?;
        if self.packets_queued()? != Some(0) {
            return Ok(Err(Moving::Packet));
        }
        // What waits for an acknowledgement was sent, and nothing was since none did.
        let sent = self.segments_sent()?;
        if self.settled_at.get() != Some(sent) {
            if let Some(moving) = self.unsettled(&threads)? {
                return Ok(Err(moving));
            }
        }
        let after = self.all_waiting(&self.processes()?)?;
        if after.as_ref() != Ok(&threads) {
            return Ok(Err(Moving::Threads));
        }
        self.settled_at.set(Some(sent));
        Ok(after)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_segments_sent_are_found_by_their_name() {
        let text = "Ip: Forwarding OutSegs\nIp: 1 5\nTcp: InSegs OutSegs InErrs\nTcp: 7 8 9\n";
        assert_eq!(segments_sent(text), Some(8));
        assert_eq!(segments_sent("Tcp: InSegs\nTcp: 7\n"), None);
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
