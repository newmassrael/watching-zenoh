// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! How many workers a pool of this workspace's tools starts: the one count every pool follows,
//! the Python ones' too (`scripts/lib/jobs.py`). The count is the runner's to give: what the
//! caller asks (`WZ_JOBS`), else what bx granted the run (`BX_GRANT_CORES`), else one, since a
//! run shares its machine with builds and other runs.

use std::sync::atomic::{AtomicUsize, Ordering};

/// The variable a caller asks for workers with.
pub const JOBS_ENV: &str = "WZ_JOBS";
/// The cores bx granted the run, the count where no caller asks.
pub const GRANT_ENV: &str = "BX_GRANT_CORES";

/// How many workers a pool starts: what `WZ_JOBS` asks, else what `BX_GRANT_CORES` grants, else
/// one, and never more than the CPUs this process may run on
/// (`std::thread::available_parallelism`, which reads its affinity mask).
pub fn jobs() -> usize {
    let cpus = std::thread::available_parallelism().map_or(1, usize::from);
    jobs_of(
        std::env::var(JOBS_ENV).ok().as_deref(),
        std::env::var(GRANT_ENV).ok().as_deref(),
        cpus,
    )
}

/// A positive count as a variable spells it: ASCII digits alone, as `scripts/lib/jobs.py` reads
/// them; one too large for a `usize` is every CPU.
fn count(value: Option<&str>) -> Option<usize> {
    let v = value.filter(|v| !v.is_empty() && v.bytes().all(|b| b.is_ascii_digit()))?;
    Some(v.parse::<usize>().unwrap_or(usize::MAX)).filter(|n| *n > 0)
}

/// [`jobs`] of what it reads: the two variables' values and the CPUs. A value that is no positive
/// count is read as unset.
pub fn jobs_of(asked: Option<&str>, granted: Option<&str>, cpus: usize) -> usize {
    let wanted = count(asked).or_else(|| count(granted)).unwrap_or(1);
    wanted.min(cpus).max(1)
}

/// `f` of every item, in their order, over [`jobs`] workers.
pub fn par_map<T: Sync, R: Send>(items: &[T], f: impl Fn(&T) -> R + Sync) -> Vec<R> {
    par_map_in(jobs(), items, f)
}

/// `f` of every item, in their order, over at most `workers` threads, each taking the next item
/// in turn; what it returns does not depend on `workers`. A panic of `f` is raised here.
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
    let mut done: Vec<(usize, R)> = std::thread::scope(|scope| {
        let handles: Vec<_> = (0..workers)
            .map(|_| {
                scope.spawn(|| {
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
    fn jobs_of_is_the_count_asked_else_granted_else_one_at_most_the_cpus() {
        // Red if a pool starts more than one worker unasked, more than the variable asks, or more
        // than the CPUs of its mask.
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
        assert_eq!(got, vec![1, 1, 4, 8, 1, 1, 1, 8, 6, 8, 2, 6, 1]);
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
        // before the ask, or does not hold to this process's CPU mask.
        assert_eq!(
            (
                run(None, None),
                run(wide.clone(), None),
                run(None, wide.clone()),
                run(Some("1".into()), wide)
            ),
            (1, cpus, cpus, 1)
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
