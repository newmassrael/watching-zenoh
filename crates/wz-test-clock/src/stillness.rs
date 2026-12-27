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

use std::cell::Cell;
use std::collections::HashSet;
use std::fmt;
use std::fs;
use std::io;
use std::net::UdpSocket;

/// A thread on the clock.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Thread {
    pub process: i32,
    pub tid: i32,
    pub image: Image,
    /// Whether it is over, and only its parent's look at how it ended is left of it.
    has_ended: bool,
    /// How often it was given the processor.
    runs: u64,
}

/// Where a process's program and its environment lie, which a process that takes another program
/// has anew.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Image([u64; 3]);

impl Image {
    /// Whether it is that of a thread that has given its memory up, which is ending or has ended.
    /// The kernel no longer lets anyone but root see what else such a thread has.
    fn is_given_up(&self) -> bool {
        self.0[0] == 0
    }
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

/// What `/proc/<pid>/task/<tid>/stat` says of a thread.
#[derive(Debug, PartialEq, Eq)]
struct Stat {
    name: String,
    state: char,
    image: Image,
}

fn stat_of(text: &str) -> Option<Stat> {
    // The name may hold any character, a bracket too.
    let (name, fields) = text.rsplit_once(") ")?;
    let (_, name) = name.split_once(" (")?;
    // The first of them is the third of the file's.
    let fields: Vec<&str> = fields.split_whitespace().collect();
    let number = |field: usize| fields.get(field - 3)?.parse().ok();
    Some(Stat {
        name: name.to_owned(),
        state: fields.first()?.chars().next()?,
        image: Image([number(26)?, number(50)?, number(51)?]),
    })
}

/// How often a thread was given the processor, of its `schedstat`.
fn runs_of(text: &str) -> Option<u64> {
    text.split_whitespace().nth(2)?.parse().ok()
}

/// The TCP segments sent in this network, of `/proc/net/snmp`.
fn segments_sent(text: &str) -> Option<u64> {
    let mut rows = text.lines().filter_map(|line| line.strip_prefix("Tcp:"));
    let (names, values) = (rows.next()?, rows.next()?);
    let mut columns = names.split_whitespace().zip(values.split_whitespace());
    columns.find(|(name, _)| *name == "OutSegs")?.1.parse().ok()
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

/// What a file that is there but does not read as it should is told as.
fn unread(path: &str, text: &str) -> io::Error {
    io::Error::other(format!("{path} is not read: {text}"))
}

/// The state of the thread `of`, a directory of `/proc`; none of one that has ended.
fn stat_at(of: &str) -> io::Result<Option<Stat>> {
    let path = format!("{of}/stat");
    let Some(text) = read_of_a_living(path.clone())? else {
        return Ok(None);
    };
    stat_of(&text).ok_or_else(|| unread(&path, &text)).map(Some)
}

/// How often the thread `of` was given the processor; none of one that has ended.
fn runs_at(of: &str) -> io::Result<Option<u64>> {
    let path = format!("{of}/schedstat");
    let Some(text) = read_of_a_living(path.clone())? else {
        return Ok(None);
    };
    runs_of(&text).ok_or_else(|| unread(&path, &text)).map(Some)
}

/// Whether the thread `of` is ending or has ended.
fn is_ending(of: &str) -> io::Result<bool> {
    let stat = stat_at(of)?;
    Ok(stat.is_none_or(|stat| matches!(stat.state, 'Z' | 'X') || stat.image.is_given_up()))
}

/// Whether the thread `of`, given the processor `runs` times, waits in a system call. The kernel
/// refuses to say it of a thread that is ending or taking another program, which runs.
fn waits_at(of: &str, runs: u64) -> io::Result<bool> {
    match read_of_a_living(format!("{of}/syscall")) {
        Ok(call) => Ok(call.is_some_and(|call| waits_in_a_call(&call))),
        Err(error) if runs_at(of)? == Some(runs) => Err(error),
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
        if runs_at(&format!("/proc/{keeper}/task/{keeper}"))?.is_none_or(|runs| runs == 0) {
            let missing = "/proc/<pid>/schedstat does not count how often a thread ran";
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

    /// The threads of `processes`, where every one of them waits.
    fn all_waiting(&self, processes: &[i32]) -> io::Result<Result<Vec<Thread>, Moving>> {
        let mut threads = Vec::new();
        for &process in processes {
            for tid in numbers_in(format!("/proc/{process}/task"))? {
                let of = format!("/proc/{process}/task/{tid}");
                let (Some(runs), Some(stat)) = (runs_at(&of)?, stat_at(&of)?) else {
                    return Ok(Err(Moving::Threads));
                };
                let has_ended = matches!(stat.state, 'Z' | 'X');
                let sleeps = stat.state == 'S' && !stat.image.is_given_up();
                if !has_ended && !(sleeps && waits_at(&of, runs)?) {
                    let which = format!("thread {tid} ({}) of process {process}", stat.name);
                    return Ok(Err(Moving::Thread(which)));
                }
                threads.push(Thread {
                    process,
                    tid,
                    image: stat.image,
                    has_ended,
                    runs,
                });
            }
        }
        Ok(Ok(threads))
    }

    /// Whether a socket of the processes of `threads`, or one a process has let go of, waits for its
    /// peer's acknowledgement.
    fn awaits_an_acknowledgement(&self, threads: &[Thread]) -> io::Result<bool> {
        let sent = fs::read_to_string("/proc/net/snmp")?;
        let sent = segments_sent(&sent).ok_or_else(|| unread("/proc/net/snmp", &sent))?;
        // What waits for an acknowledgement was sent, and nothing was since none did.
        if self.settled_at.get() == Some(sent) {
            return Ok(false);
        }
        let mut waiting = Vec::new();
        for table in ["/proc/net/tcp", "/proc/net/tcp6"] {
            let table = read_of_a_living(table.to_owned())?.unwrap_or_default();
            waiting.extend(unacknowledged(&table));
        }
        if waiting.contains(&0) {
            return Ok(true);
        }
        let waiting: HashSet<String> = waiting.iter().map(|i| format!("socket:[{i}]")).collect();
        // The threads of a process have its descriptors in common, and one that has ended has none.
        let mut holders: Vec<&Thread> = threads.iter().filter(|thread| !thread.has_ended).collect();
        holders.dedup_by_key(|thread| thread.process);
        for Thread { process, tid, .. } in holders.into_iter().filter(|_| !waiting.is_empty()) {
            let directory = format!("/proc/{process}/task/{tid}/fd");
            let fds = match numbers_in(directory.clone()) {
                Ok(fds) => fds,
                // One that began to end since it was seen to wait: to be looked at anew.
                Err(_) if is_ending(&format!("/proc/{process}/task/{tid}"))? => return Ok(true),
                Err(error) => return Err(error),
            };
            for fd in fds {
                let of = fs::read_link(format!("{directory}/{fd}"));
                if of.is_ok_and(|of| of.to_str().is_some_and(|of| waiting.contains(of))) {
                    return Ok(true);
                }
            }
        }
        self.settled_at.set(Some(sent));
        Ok(false)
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
        if self.awaits_an_acknowledgement(&threads)? {
            return Ok(Err(Moving::Acknowledgement));
        }
        let after = self.all_waiting(&self.processes()?)?;
        if after.as_ref() != Ok(&threads) {
            return Ok(Err(Moving::Threads));
        }
        Ok(after)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_threads_state_is_read_past_a_name_with_brackets() {
        let after_the_state: String = (4..=52).map(|field| format!(" {field}")).collect();
        let text = format!("77 (a) S (b) R{after_the_state}\n");
        let stat = Stat {
            name: "a) S (b".to_owned(),
            state: 'R',
            image: Image([26, 50, 51]),
        };
        assert_eq!(stat_of(&text), Some(stat));
        assert_eq!(stat_of("77 (a) S 1 2\n"), None);
    }

    /// Turned red by a thread that is ending asked for what the kernel then hides.
    #[test]
    fn a_thread_that_gave_its_memory_up_is_ending() {
        let of = |code: u32| {
            let fields: String = (4..=52).map(|_| format!(" {code}")).collect();
            let stat = stat_of(&format!("77 (a) S{fields}\n"));
            stat.unwrap().image.is_given_up()
        };
        assert!(of(0));
        assert!(!of(4096));
    }

    #[test]
    fn a_threads_runs_are_the_last_of_the_three() {
        assert_eq!(runs_of("81204 9 12\n"), Some(12));
        assert_eq!(runs_of("81204 9\n"), None);
    }

    #[test]
    fn the_segments_sent_are_found_by_their_name() {
        let text = "Ip: Forwarding OutSegs\nIp: 1 5\nTcp: InSegs OutSegs InErrs\nTcp: 7 8 9\n";
        assert_eq!(segments_sent(text), Some(8));
        assert_eq!(segments_sent("Tcp: InSegs\nTcp: 7\n"), None);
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
