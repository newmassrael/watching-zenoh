// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! How many workers a pool of this workspace's tools starts: the one count every pool follows,
//! the Python ones' too (`scripts/lib/jobs.py`, whose docstring gives the rule). What the caller
//! asks (`WZ_JOBS`), else the least of what the run was given: the CPUs of its mask, its
//! cgroup's CPU quota, the cores bx granted (`BX_GRANT_CORES`) and the workers of [`WORKER_MB`]
//! the memory it may still take holds; at least one, never more than the mask. The Python pools
//! say the count on stderr; a gate here does not, since its output is compared byte for byte with
//! its script's.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

/// The variable a caller asks for workers with.
pub const JOBS_ENV: &str = "WZ_JOBS";
/// The cores bx granted the run, one limit of the count where no caller asks.
pub const GRANT_ENV: &str = "BX_GRANT_CORES";
/// The memory in MB bx granted the run, one limit of the memory the workers fit in.
pub const MEM_GRANT_ENV: &str = "BX_GRANT_MEM_MB";
/// The memory one worker may take at its peak, in MB (`jobs.WORKER_MB`, where it was measured).
pub const WORKER_MB: u64 = 768;

/// What a run was given (`jobs.Limits`): the CPUs of its mask, its cgroup's CPU quota in whole
/// CPUs, and the memory in MB it may still take.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Limits {
    pub cpus: usize,
    pub quota: Option<usize>,
    pub memory_mb: Option<u64>,
}

/// How many workers a pool starts: [`derive`] of `WZ_JOBS`, `BX_GRANT_CORES` and [`limits`].
pub fn jobs() -> usize {
    derive(
        std::env::var(JOBS_ENV).ok().as_deref(),
        std::env::var(GRANT_ENV).ok().as_deref(),
        &limits(),
    )
}

/// What this process was given: `jobs.limits`.
pub fn limits() -> Limits {
    let text = |p: &Path| std::fs::read_to_string(p).ok();
    let cgroup = text(Path::new("/proc/self/cgroup")).and_then(|t| cgroup_of(&t));
    let root = Path::new("/sys/fs/cgroup");
    let memory = [
        text(Path::new("/proc/meminfo")).and_then(|t| available_mb(&t)),
        cgroup_memory_mb(root, cgroup.as_deref()),
        count(std::env::var(MEM_GRANT_ENV).ok().as_deref()).map(|n| n as u64),
    ]
    .into_iter()
    .flatten()
    .min();
    Limits {
        cpus: std::thread::available_parallelism().map_or(1, usize::from),
        quota: cpu_quota(root, cgroup.as_deref()),
        memory_mb: memory,
    }
}

/// `jobs.cgroup_of`: the cgroup v2 path of a `/proc/<pid>/cgroup` text.
pub fn cgroup_of(text: &str) -> Option<String> {
    text.lines()
        .find_map(|l| l.strip_prefix("0::"))
        .filter(|p| p.starts_with('/') && !p.contains(char::is_whitespace))
        .map(str::to_string)
}

/// The directories of `cgroup` and of each cgroup above it, below `root`, nearest first.
fn levels(root: &Path, cgroup: Option<&str>) -> Vec<PathBuf> {
    let Some(cgroup) = cgroup else {
        return vec![];
    };
    let parts: Vec<&str> = cgroup.split('/').filter(|p| !p.is_empty()).collect();
    (0..=parts.len())
        .rev()
        .map(|n| {
            parts[..n]
                .iter()
                .fold(root.to_path_buf(), |at, p| at.join(p))
        })
        .collect()
}

fn trimmed(path: &Path) -> String {
    std::fs::read_to_string(path)
        .map(|t| t.trim().to_string())
        .unwrap_or_default()
}

fn digits(s: &str) -> Option<u64> {
    if s.is_empty() || !s.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    s.parse().ok()
}

/// `jobs.cpu_quota`: the tightest `cpu.max` of `cgroup` and above it, in whole CPUs rounded up.
pub fn cpu_quota(root: &Path, cgroup: Option<&str>) -> Option<usize> {
    levels(root, cgroup)
        .iter()
        .filter_map(|level| {
            let text = trimmed(&level.join("cpu.max"));
            let (quota, period) = text.split_once(' ')?;
            let (quota, period) = (digits(quota)?, digits(period)?);
            (period > 0).then(|| (quota.div_ceil(period) as usize).max(1))
        })
        .min()
}

/// `jobs.cgroup_memory_mb`: the least room in MB of `cgroup` and above it (`memory.max` less
/// `memory.current`).
pub fn cgroup_memory_mb(root: &Path, cgroup: Option<&str>) -> Option<u64> {
    levels(root, cgroup)
        .iter()
        .filter_map(|level| {
            let limit = digits(&trimmed(&level.join("memory.max")))?;
            let used = digits(&trimmed(&level.join("memory.current")))?;
            Some(limit.saturating_sub(used) >> 20)
        })
        .min()
}

/// `jobs.available_mb`: `MemAvailable` of a `/proc/meminfo` text, in MB.
pub fn available_mb(text: &str) -> Option<u64> {
    text.lines().find_map(|l| {
        let kb = l
            .strip_prefix("MemAvailable:")?
            .trim()
            .strip_suffix(" kB")?;
        digits(kb.trim()).map(|kb| kb / 1024)
    })
}

/// `jobs.derive`'s count: what `asked` asks, at most the mask; else the least of the mask, the
/// quota, `granted` and the workers of [`WORKER_MB`] the memory holds; at least one.
pub fn derive(asked: Option<&str>, granted: Option<&str>, given: &Limits) -> usize {
    if let Some(wanted) = count(asked) {
        return wanted.min(given.cpus).max(1);
    }
    let fits = given
        .memory_mb
        .map(|mb| usize::try_from(mb / WORKER_MB).unwrap_or(usize::MAX));
    [Some(given.cpus), given.quota, count(granted), fits]
        .into_iter()
        .flatten()
        .min()
        .unwrap_or(1)
        .min(given.cpus)
        .max(1)
}

/// A positive count as a variable spells it: ASCII digits alone, as `scripts/lib/jobs.py` reads
/// them; one too large for a `usize` is every CPU.
fn count(value: Option<&str>) -> Option<usize> {
    let v = value.filter(|v| !v.is_empty() && v.bytes().all(|b| b.is_ascii_digit()))?;
    Some(v.parse::<usize>().unwrap_or(usize::MAX)).filter(|n| *n > 0)
}

/// [`derive`] where only the CPU mask is known (`jobs.jobs_of`). A value that is no positive
/// count is read as unset.
pub fn jobs_of(asked: Option<&str>, granted: Option<&str>, cpus: usize) -> usize {
    derive(
        asked,
        granted,
        &Limits {
            cpus,
            quota: None,
            memory_mb: None,
        },
    )
}

/// `f` of every item, in their order, over [`jobs`] workers.
pub fn par_map<T: Sync, R: Send>(items: &[T], f: impl Fn(&T) -> R + Sync) -> Vec<R> {
    par_map_in(jobs(), items, f)
}

/// `f` of every item, in their order, over at most `workers` threads, each taking the next item
/// in turn; what it returns does not depend on `workers`. What `f` reads is read by the caller's run
/// ([`crate::trace`]). A panic of `f` is raised here.
pub fn par_map_in<T: Sync, R: Send>(
    workers: usize,
    items: &[T],
    f: impl Fn(&T) -> R + Sync,
) -> Vec<R> {
    let workers = workers.min(items.len());
    if workers <= 1 {
        return items.iter().map(f).collect();
    }
    let next = AtomicUsize::new(0);
    let runs = crate::trace::carried();
    let mut done: Vec<(usize, R)> = std::thread::scope(|scope| {
        let handles: Vec<_> = (0..workers)
            .map(|_| {
                scope.spawn(|| {
                    runs.over(|| {
                        let mut got = Vec::new();
                        loop {
                            let i = next.fetch_add(1, Ordering::Relaxed);
                            let Some(item) = items.get(i) else {
                                return got;
                            };
                            got.push((i, f(item)));
                        }
                    })
                })
            })
            .collect();
        handles
            .into_iter()
            .flat_map(|handle| {
                handle
                    .join()
                    .unwrap_or_else(|panic| std::panic::resume_unwind(panic))
            })
            .collect()
    });
    done.sort_by_key(|(i, _)| *i);
    done.into_iter().map(|(_, value)| value).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The child run of [`jobs_reads_wz_jobs_the_grant_and_the_cpus_of_its_mask`] prints what it
    /// counts.
    const CHILD: &str = "WZ_JOBS_TEST_CHILD";

    #[test]
    fn jobs_of_is_the_count_asked_else_the_least_of_the_cpus_and_the_grant() {
        // Red if a pool starts more than the variable asks or the grant gives, more than the CPUs
        // of its mask, or fewer than the CPUs where nothing else bounds it.
        let got: Vec<usize> = [
            (None, None, 32),
            (Some(""), None, 32),
            (Some("4"), None, 32),
            (Some("64"), None, 8),
            (Some("0"), None, 8),
            (Some("x"), None, 8),
            (Some("+4"), None, 8),
            (Some("99999999999999999999999"), None, 8),
            (None, Some("6"), 32),
            (None, Some("64"), 8),
            (Some("2"), Some("6"), 32),
            (Some("x"), Some("6"), 32),
            (None, Some("0"), 32),
        ]
        .iter()
        .map(|(asked, granted, cpus)| jobs_of(*asked, *granted, *cpus))
        .collect();
        // Red if the grant is read where WZ_JOBS asks, or not read where it does not.
        assert_eq!(got, vec![32, 32, 4, 8, 8, 8, 8, 8, 6, 8, 2, 6, 32]);
    }

    /// `jobs.derive`'s cases. Red if the memory is not read as workers of WORKER_MB, a quota or a
    /// grant does not bound the count, or WZ_JOBS does not override all of them but the mask.
    #[test]
    fn derive_is_the_least_of_what_the_run_was_given() {
        let given = |cpus, quota, memory_mb| Limits {
            cpus,
            quota,
            memory_mb,
        };
        let ample = given(4, None, Some(64000));
        let tight = given(32, None, Some(3072));
        assert_eq!(
            [
                derive(None, None, &ample),
                derive(None, None, &tight),
                derive(None, None, &given(32, Some(6), Some(64000))),
                derive(None, Some("8"), &given(32, None, Some(64000))),
                derive(Some("20"), None, &tight),
                derive(Some("64"), None, &ample),
                derive(None, None, &given(8, None, Some(500))),
                derive(None, None, &given(8, None, None)),
            ],
            [4, (3072 / WORKER_MB) as usize, 6, 8, 20, 4, 1, 8]
        );
    }

    /// `jobs`'s reading of the kernel's files. Red if a quota is not the tightest of the cgroup
    /// and those above it rounded up, a cgroup's room is not its limit less its use, or `max` is
    /// read as a limit.
    #[test]
    fn the_limits_are_read_from_the_cgroup_and_meminfo() {
        let dir = std::env::temp_dir().join(format!("wz-jobs-test-{}", std::process::id()));
        let root = dir.join("cg");
        std::fs::create_dir_all(root.join("a/b")).unwrap();
        for (name, text) in [
            ("cpu.max", "max 100000\n".to_string()),
            ("a/cpu.max", "max 100000\n".to_string()),
            ("a/b/cpu.max", "250000 100000\n".to_string()),
            ("memory.max", "max\n".to_string()),
            ("memory.current", "1\n".to_string()),
            ("a/memory.max", format!("{}\n", 4u64 << 30)),
            ("a/memory.current", format!("{}\n", 1u64 << 30)),
            ("a/b/memory.max", "max\n".to_string()),
            ("a/b/memory.current", "5\n".to_string()),
        ] {
            std::fs::write(root.join(name), text).unwrap();
        }
        let read = (
            cgroup_of("1:cpu:/x\n0::/a/b\n"),
            cpu_quota(&root, Some("/a/b")),
            cgroup_memory_mb(&root, Some("/a/b")),
            cpu_quota(&root, Some("/a")),
            cgroup_memory_mb(&root, None),
            available_mb("MemTotal:       65536000 kB\nMemAvailable:   32768000 kB\n"),
            available_mb("MemTotal:       65536000 kB\n"),
        );
        std::fs::write(root.join("a/cpu.max"), "100000 100000\n").unwrap();
        let tighter = cpu_quota(&root, Some("/a/b"));
        std::fs::remove_dir_all(&dir).unwrap();
        assert_eq!(
            read,
            (
                Some("/a/b".to_string()),
                Some(3),
                Some(3072),
                None,
                None,
                Some(32000),
                None
            )
        );
        assert_eq!(tighter, Some(1));
    }

    #[test]
    fn jobs_reads_wz_jobs_the_grant_and_the_cpus_of_its_mask() {
        if std::env::var_os(CHILD).is_some() {
            // On a line of its own: the harness prints the test's name in front of its output.
            println!("\nwz-jobs-count={}", jobs());
            return;
        }
        let cpus = std::thread::available_parallelism().map_or(1, usize::from);
        let run = |asked: Option<String>, granted: Option<String>| {
            let mut cmd = std::process::Command::new(std::env::current_exe().expect("this test"));
            cmd.args([
                "--exact",
                "jobs::tests::jobs_reads_wz_jobs_the_grant_and_the_cpus_of_its_mask",
                "--nocapture",
                "--test-threads=1",
            ])
            .env(CHILD, "1")
            .env_remove(JOBS_ENV)
            .env_remove(GRANT_ENV);
            if let Some(asked) = asked {
                cmd.env(JOBS_ENV, asked);
            }
            if let Some(granted) = granted {
                cmd.env(GRANT_ENV, granted);
            }
            let out = cmd.output().expect("the child run");
            let said = String::from_utf8_lossy(&out.stdout).to_string();
            said.lines()
                .find_map(|l| l.strip_prefix("wz-jobs-count="))
                .and_then(|n| n.trim().parse::<usize>().ok())
                .unwrap_or_else(|| panic!("the child said no count: {said}"))
        };
        let wide = Some((cpus + 7).to_string());
        // Red if `jobs` reads other variables than WZ_JOBS and BX_GRANT_CORES, puts the grant
        // before the ask, or does not hold to this process's CPU mask. What the machine's other
        // limits allow moves with its memory, so where they bound the count only its range holds.
        let open = run(None, None);
        assert!((1..=cpus).contains(&open), "{open} of {cpus}");
        assert_eq!(
            (
                run(wide.clone(), None),
                run(None, Some("1".into())),
                run(Some("1".into()), wide)
            ),
            (cpus, 1, 1)
        );
    }

    #[test]
    fn par_map_gives_the_same_answer_for_any_number_of_workers() {
        let items: Vec<u64> = (0..257).collect();
        let f = |n: &u64| n * n + 1;
        let alone: Vec<u64> = items.iter().map(f).collect();
        // Red if a pool's answer depends on how many workers made it, or loses the items' order.
        for workers in [0, 1, 2, 3, 8, 300] {
            assert_eq!(par_map_in(workers, &items, f), alone, "{workers} worker(s)");
        }
        assert_eq!(par_map(&items, f), alone);
    }

    #[test]
    #[should_panic(expected = "the item that fails")]
    fn par_map_raises_a_workers_panic() {
        par_map_in(3, &[1, 2, 3, 4], |n| {
            assert!(*n != 3, "the item that fails");
            *n
        });
    }
}
