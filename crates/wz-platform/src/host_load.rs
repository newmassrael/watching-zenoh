// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What a host says of the load on it, for a node that reports its own resources: how busy the
//! machine's CPUs were between two readings, and how many threads the process runs.
//!
//! - The CPU use is read from the jiffy counters of `/proc/stat`. It is the machine's, not the
//!   process's: a node on a shared host reports how loaded the host it runs on is. The first
//!   reading has no earlier one to subtract and says nothing.
//! - The threads are the process's, from `/proc/self/status`.
//!
//! A host without `/proc` answers neither. [`HostLoadReader::read`] alone asks the host; what its
//! answers say is [`HostLoadReader::read_from`]'s, which takes their text.

/// One reading of the host's load, each part `None` where the host did not say.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct HostLoad {
    /// The share of the time the machine's CPUs were busy since the last reading, in
    /// thousandths.
    pub cpu_permille: Option<u16>,
    /// The threads of this process, at most `u16::MAX`.
    pub threads: Option<u16>,
}

/// The jiffies the machine's CPUs have spent since it started.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct CpuJiffies {
    busy: u64,
    total: u64,
}

impl CpuJiffies {
    /// From the first line of `/proc/stat`
    /// (`cpu  user nice system idle iowait irq softirq steal ...`). Idle time and the time spent
    /// waiting for input and output are not busy; guest time is already in user time and is not
    /// added again.
    fn parse(stat: &str) -> Option<Self> {
        let line = stat.lines().next()?;
        let mut fields = line.split_whitespace();
        if fields.next()? != "cpu" {
            return None;
        }
        let mut counts = [0u64; 8];
        for slot in &mut counts {
            *slot = fields.next()?.parse().ok()?;
        }
        let [user, nice, system, idle, iowait, irq, softirq, steal] = counts;
        let busy = [nice, system, irq, softirq, steal]
            .iter()
            .try_fold(user, |sum, count| sum.checked_add(*count))?;
        let total = busy.checked_add(idle)?.checked_add(iowait)?;
        Some(Self { busy, total })
    }

    /// The share of the time busy since `earlier`, in thousandths. `None` when no time passed
    /// between them, or a counter went backwards (a reset the reader cannot tell from a wrap).
    fn busy_permille_since(self, earlier: Self) -> Option<u16> {
        let busy = self.busy.checked_sub(earlier.busy)?;
        let total = self.total.checked_sub(earlier.total)?;
        if busy > total {
            return None;
        }
        let share = u128::from(busy)
            .checked_mul(1000)?
            .checked_div(u128::from(total))?;
        u16::try_from(share).ok()
    }
}

/// The threads of the process, from the `Threads:` line of `/proc/self/status`.
fn parse_threads(status: &str) -> Option<u16> {
    let count: u64 = status
        .lines()
        .find_map(|line| line.strip_prefix("Threads:"))?
        .trim()
        .parse()
        .ok()?;
    Some(u16::try_from(count).unwrap_or(u16::MAX))
}

/// Reads the host's load, holding the CPU counters of the last reading, which the next one's
/// share is taken since.
#[derive(Clone, Copy, Debug, Default)]
pub struct HostLoadReader {
    previous: Option<CpuJiffies>,
}

impl HostLoadReader {
    /// A reader with no earlier reading, so its first answer has no CPU use.
    pub const fn new() -> Self {
        Self { previous: None }
    }

    /// Read the host's load now.
    pub fn read(&mut self) -> HostLoad {
        let text = |path: &str| std::fs::read_to_string(path).ok();
        self.read_from(
            text("/proc/stat").as_deref(),
            text("/proc/self/status").as_deref(),
        )
    }

    /// The load `stat`, the text of `/proc/stat`, and `status`, that of `/proc/self/status`, say,
    /// each `None` where the host gave none. A reading with no CPU counters leaves the last ones
    /// where they were: the next share spans the gap.
    pub fn read_from(&mut self, stat: Option<&str>, status: Option<&str>) -> HostLoad {
        let now = stat.and_then(CpuJiffies::parse);
        let cpu_permille = match (self.previous, now) {
            (Some(earlier), Some(later)) => later.busy_permille_since(earlier),
            _ => None,
        };
        if now.is_some() {
            self.previous = now;
        }
        HostLoad {
            cpu_permille,
            threads: status.and_then(parse_threads),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const STAT: &str = "cpu  100 20 30 700 50 5 5 10 0 0\ncpu0 50 10 15 350 25 2 2 5 0 0\nintr 1\n";

    fn jiffies(busy: u64, total: u64) -> CpuJiffies {
        CpuJiffies { busy, total }
    }

    /// Turned red by a count of the line read as another's, or idle time taken for busy.
    #[test]
    fn the_cpu_line_of_proc_stat_gives_busy_and_total_jiffies() {
        // busy = user + nice + system + irq + softirq + steal = 100 + 20 + 30 + 5 + 5 + 10;
        // total adds idle 700 and iowait 50.
        assert_eq!(CpuJiffies::parse(STAT), Some(jiffies(170, 920)));
        for (text, why) in [
            ("cpu0 1 2 3 4 5 6 7 8\n", "not the total line"),
            ("cpu  1 2 3\n", "too few fields"),
            ("", "no line"),
            ("cpu  a 2 3 4 5 6 7 8\n", "not numbers"),
            (
                "cpu  18446744073709551615 1 0 0 0 0 0 0\n",
                "a sum past the counters",
            ),
        ] {
            assert_eq!(CpuJiffies::parse(text), None, "{why}");
        }
    }

    /// Turned red by a share answered where the two readings bound none.
    #[test]
    fn the_share_busy_is_taken_between_two_readings_and_refuses_what_is_not_one() {
        let share = |earlier: (u64, u64), later: (u64, u64)| {
            jiffies(later.0, later.1).busy_permille_since(jiffies(earlier.0, earlier.1))
        };
        assert_eq!(share((0, 0), (250, 1000)), Some(250));
        assert_eq!(share((100, 400), (100, 800)), Some(0), "all idle");
        assert_eq!(share((0, 0), (500, 500)), Some(1000), "all busy");
        assert_eq!(share((10, 10), (10, 10)), None, "no time passed");
        assert_eq!(share((10, 100), (5, 200)), None, "a counter went backwards");
        assert_eq!(
            share((0, 0), (300, 200)),
            None,
            "more busy than there was time"
        );
    }

    /// Turned red by a count past the field's width wrapped into it.
    #[test]
    fn the_threads_of_the_process_are_read_from_the_status_file() {
        assert_eq!(
            parse_threads("Name:\tx\nThreads:\t12\nSigQ:\t0/1\n"),
            Some(12)
        );
        assert_eq!(
            parse_threads("Threads:\t999999\n"),
            Some(u16::MAX),
            "clamped, not wrapped"
        );
        assert_eq!(parse_threads("Name:\tx\n"), None);
        assert_eq!(parse_threads("Threads:\tmany\n"), None);
    }

    /// The threads are answered at once and the CPU use from the second reading on, each share
    /// taken since the last reading that had counters. Turned red by a reading with none that
    /// forgets the last, or by a share taken since the first reading of all.
    #[test]
    fn a_reader_answers_threads_at_once_and_the_cpu_since_its_last_reading() {
        let mut reader = HostLoadReader::new();
        let mut read = |stat: Option<&str>| reader.read_from(stat, Some("Threads:\t3\n"));
        let load = |cpu_permille| HostLoad {
            cpu_permille,
            threads: Some(3),
        };
        assert_eq!(read(Some("cpu 100 0 0 900 0 0 0 0\n")), load(None));
        assert_eq!(read(Some("cpu 200 0 0 1200 0 0 0 0\n")), load(Some(250)));
        assert_eq!(read(None), load(None), "the host gave no counters");
        assert_eq!(
            read(Some("cpu 300 0 0 1200 0 0 0 0\n")),
            load(Some(1000)),
            "since the last reading that had them"
        );
        assert_eq!(
            reader.read_from(None, None),
            HostLoad::default(),
            "a host without /proc"
        );
    }

    /// The files [`HostLoadReader::read`] names are the ones this host answers in: the process has
    /// a thread at least, and a first reading no share. Turned red by a path the host has not.
    #[cfg(target_os = "linux")]
    #[test]
    fn a_linux_host_answers_the_files_the_reader_names() {
        let mut reader = HostLoadReader::new();
        let first = reader.read();
        assert!(first.threads.is_some_and(|threads| threads >= 1));
        assert_eq!(first.cpu_permille, None, "no earlier reading to subtract");
        assert!(reader.previous.is_some(), "the counters were read");
    }
}
