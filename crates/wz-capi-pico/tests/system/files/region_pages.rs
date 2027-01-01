// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
//
//! The resident pages of a listening session's reservation on a host, read as faces come and go:
//! the measurement a change of the open's layout (the region form against the lent one) is kept
//! by. A peer listens on a port of this host, and clients dial it, each a face of the peer's and
//! each a process of its own (this test run again as a client), so the peer's reservation is the
//! one the process holds and no limit of the sessions a process opens bounds the faces. The
//! peer's reservation (its head and arena, one mapping of the system's fresh pages, `HostPages`)
//! is found as the largest range the peer's `z_open` mapped, before its read task's stack, and
//! its pages are read at five points:
//!
//! ```text
//! region-pages: range start=<hex> bytes=<b>          (each range the peer's open mapped)
//! region-pages: no reservation                       (the open mapped none)
//! region-pages: <point> faces=<n> anon_kib=<k> grown_kib=<k>
//! region-pages: <point> faces=<n> reserved=<b> resident=<b> read=<b> vma_rss_kib=<k> vm_hwm_kib=<k>
//! region-pages: map <point> pages=<runs>             (the held pages by index, `a-b,c`)
//! region-pages: <point> <pools|stack> reserved=<b> resident=<b> read=<b>
//! region-pages: pool <kind> slots=<n> slot_bytes=<b> bytes=<b>
//! region-pages: row count=<n> entry_bytes=<b> bytes=<b> basis=<limit> part=<name>
//! ```
//!
//! `pools` is what the process's first config mapped, the pools every object a program holds lies in,
//! and `stack` the one its read task runs on, at the size the host gives a thread; the pools are then
//! read kind by kind in a build that answers them (`object-pool`), and the session's parts as the
//! library states them in one that answers those (`session-memory`). The first client says the same
//! lines of its own process, each after `region-pages: dialler:`, so a session that listens is read
//! beside one that listens for none.
//!
//! The points are `open` (the peer open, its read task running, no face), `one-face`,
//! `max-faces` (clients dialled until the peer refuses one, at most ten), `all-left`
//! (every client closed) and `closed`.
//! `resident` is the reservation's pages the process holds as its own (written), read from
//! `/proc/self/pagemap` page by page over the reservation's own range, so a mapping the kernel
//! joined to it beside adds nothing; `read` is its pages only read, each the system's shared page
//! of zeros, which no process pays for; `vma_rss_kib` is the `Rss` of the `/proc/self/smaps` mapping that holds the
//! reservation's first byte, which is that mapping whole. `vm_hwm_kib` is the peer's process's
//! peak. `anon_kib` is the process's written pages wherever they lie (the `Anonymous` of
//! `/proc/self/smaps_rollup`), and `grown_kib` what it gained since just before the peer's open.
//!
//! The form of the open is the build's: the same features measured at two commits compare the two
//! forms. The test is `#[ignore]`d, a MEASUREMENT: it asserts only that each step answers `Z_OK`
//! and that the peer admits a face. What it measures is held by one that is judged, over a transport
//! in memory: `two_sessions_hold_no_more_pages_than_counted`. Linux only: the pages are read from `/proc`.

#[cfg(all(target_os = "linux", feature = "link-tcp"))]
use std::ffi::CString;
#[cfg(all(target_os = "linux", feature = "link-tcp"))]
use std::io::Read;
#[cfg(all(target_os = "linux", feature = "link-tcp"))]
use std::process::{Child, Command, Stdio};

#[cfg(all(target_os = "linux", feature = "link-tcp"))]
use wz_capi_pico::{
    z_close, z_config_default, z_config_loan_mut, z_config_move, z_open, z_open_options_default,
    z_open_options_t, z_owned_config_t, z_owned_session_t, z_session_drop, z_session_loan_mut,
    z_session_move, zp_config_insert, zp_start_read_task, Z_CONFIG_CONNECT_KEY,
    Z_CONFIG_LISTEN_KEY, Z_CONFIG_MODE_KEY, Z_OK,
};
#[cfg(all(target_os = "linux", feature = "link-tcp"))]
use wz_codegen_build::{enter_network, libtest_name, NetworkRun};
#[cfg(all(target_os = "linux", feature = "link-tcp"))]
use wz_host_test_support::stall::until;

#[cfg(all(
    target_os = "linux",
    feature = "link-tcp",
    feature = "app-transport",
    feature = "query",
    feature = "queryable"
))]
#[path = "../../support/pipe_pair.rs"]
mod pipe_pair;

/// The bytes of a page, as `/proc/self/pagemap` counts them.
#[cfg(all(target_os = "linux", feature = "link-tcp"))]
const PAGE: usize = 4096;

/// The variable that runs the test as a client of the endpoint it names.
#[cfg(all(target_os = "linux", feature = "link-tcp"))]
const CLIENT_OF: &str = "WZ_REGION_PAGES_CLIENT_OF";

/// The clients a run dials at most: each is a process with its links' files open, so a run of
/// a build's thousand faces would meet the host's bound of open files first.
#[cfg(all(target_os = "linux", feature = "link-tcp"))]
const MOST_CLIENTS: usize = 10;

/// The ranges `maps` names, one `start-end` each, from the lines of `/proc/self/maps`.
fn ranges(maps: &str) -> Vec<(usize, usize)> {
    maps.lines()
        .filter_map(|line| {
            let (start, end) = line.split_whitespace().next()?.split_once('-')?;
            Some((
                usize::from_str_radix(start, 16).ok()?,
                usize::from_str_radix(end, 16).ok()?,
            ))
        })
        .collect()
}

/// Whether a mapping of `maps` that grants no access ends at `start`: the guard page a thread's
/// stack is mapped behind, so a range behind one is a stack and not a reservation.
fn behind_a_guard(maps: &str, start: usize) -> bool {
    maps.lines().any(|line| {
        let mut fields = line.split_whitespace();
        let end = fields
            .next()
            .and_then(|range| range.split_once('-'))
            .and_then(|(_, end)| usize::from_str_radix(end, 16).ok());
        let perms = fields.next().unwrap_or("");
        end == Some(start) && perms.starts_with("---")
    })
}

/// Whether the mapping of `maps` that `at` lies in grants any access.
fn grants_access(maps: &str, at: usize) -> bool {
    maps.lines().any(|line| {
        let within = ranges(line)
            .first()
            .is_some_and(|&(start, end)| (start..end).contains(&at));
        let perms = line.split_whitespace().nth(1).unwrap_or("");
        within && !perms.starts_with("---")
    })
}

/// The parts of the ranges of `after` that no range of `before` covers: what was mapped between
/// the two reads, each part a range of its own, in address order.
fn added(before: &[(usize, usize)], after: &[(usize, usize)]) -> Vec<(usize, usize)> {
    let mut parts = Vec::new();
    for &(start, end) in after {
        let mut at = start;
        let mut covering: Vec<(usize, usize)> = before
            .iter()
            .copied()
            .filter(|&(s, e)| s < end && e > start)
            .collect();
        covering.sort_unstable();
        for (s, e) in covering {
            if s > at {
                parts.push((at, s.min(end)));
            }
            at = at.max(e);
        }
        if at < end {
            parts.push((at, end));
        }
    }
    parts
}

/// What was mapped between `before` and `after`, two reads of `/proc/self/maps`: the largest of the
/// stacks and the largest of the rest, each none when none was mapped. A range behind a guard is a
/// thread's stack for its first `thread_stack` bytes alone: the kernel joins a mapping made beside
/// another of the same grants to it, so a reservation may lie above the stack in the one range. A
/// range that grants no access is neither: it is room the process keeps for later, as the
/// allocator of the host keeps tens of megabytes for a thread's first block.
fn mapped_between(before: &str, after: &str, thread_stack: usize) -> [Option<(usize, usize)>; 2] {
    let (mut stacks, mut rest) = (Vec::new(), Vec::new());
    for (start, end) in added(&ranges(before), &ranges(after)) {
        if behind_a_guard(after, start) {
            let top = end.min(start.saturating_add(thread_stack));
            stacks.push((start, top));
            if top < end {
                rest.push((top, end));
            }
        } else if grants_access(after, start) {
            rest.push((start, end));
        }
    }
    [stacks, rest].map(|found| found.into_iter().max_by_key(|&(start, end)| end - start))
}

/// The bytes the host gives a thread's stack where the thread names none, of `limits`
/// (`/proc/self/limits`): the soft limit of the process's stack, as glibc takes it. None where that
/// is not a number.
fn thread_stack(limits: &str) -> Option<usize> {
    limits
        .lines()
        .find_map(|line| line.strip_prefix("Max stack size"))?
        .split_whitespace()
        .next()?
        .parse()
        .ok()
}

/// The pages of `[start, end)` the system holds for this process alone: present (bit 63 of each
/// page's entry of `/proc/self/pagemap`) and mapped exclusively (bit 56), as a page the process
/// wrote is. A page only read is the system's shared page of zeros, present and not exclusive:
/// counted apart (`read_pages`), as `Rss` does not count it.
#[cfg(all(target_os = "linux", feature = "link-tcp"))]
fn resident_pages(start: usize, end: usize) -> usize {
    present_pages(start, end)
        .into_iter()
        .filter(|held| *held)
        .count()
}

/// The pages of `[start, end)` mapped and not the process's own: pages read and never written,
/// each the system's shared page of zeros.
#[cfg(all(target_os = "linux", feature = "link-tcp"))]
fn read_pages(start: usize, end: usize) -> usize {
    page_entries(start, end)
        .into_iter()
        .filter(|word| word >> 63 == 1 && (word >> 56) & 1 == 0)
        .count()
}

/// Whether the process holds each page of `[start, end)` as its own, in page order.
#[cfg(all(target_os = "linux", feature = "link-tcp"))]
fn present_pages(start: usize, end: usize) -> Vec<bool> {
    page_entries(start, end)
        .into_iter()
        .map(|word| word >> 63 == 1 && (word >> 56) & 1 == 1)
        .collect()
}

/// The `/proc/self/pagemap` entry of each page of `[start, end)`, in page order.
#[cfg(all(target_os = "linux", feature = "link-tcp"))]
fn page_entries(start: usize, end: usize) -> Vec<u64> {
    use std::io::{Read, Seek, SeekFrom};
    let mut map = std::fs::File::open("/proc/self/pagemap").expect("the process's page map");
    let first = start / PAGE;
    let pages = end.div_ceil(PAGE).saturating_sub(first);
    map.seek(SeekFrom::Start((first * 8) as u64))
        .expect("the page map seeks to the range");
    let mut entries = vec![0u8; pages * 8];
    map.read_exact(&mut entries).expect("the page map reads");
    let (words, _) = entries.as_chunks::<8>();
    words
        .iter()
        .map(|entry| u64::from_le_bytes(*entry))
        .collect()
}

/// The bytes of each page of `[start, end)` the process holds as its own, by page index, the pages
/// it does not hold left out. The system copies them (`/proc/self/mem`): a thread of the session may
/// write a page meanwhile, and a load of this thread's would be a data race with it, also where the
/// threads were seen to wait ([`at_rest`]), which orders nothing between them and this one.
#[cfg(all(target_os = "linux", feature = "link-tcp"))]
fn held_bytes(start: usize, end: usize) -> impl Iterator<Item = (usize, Vec<u8>)> {
    use std::os::unix::fs::FileExt;
    let memory = std::fs::File::open("/proc/self/mem").expect("the process's memory");
    present_pages(start, end)
        .into_iter()
        .enumerate()
        .filter(|(_, held)| *held)
        .map(move |(page, _)| {
            let first = start + page * PAGE;
            let mut bytes = vec![0_u8; PAGE.min(end - first)];
            memory
                .read_exact_at(&mut bytes, first as u64)
                .expect("a page held is read");
            (page, bytes)
        })
}

/// The bytes of each page of `[start, end)` the process holds as its own that are not zero, by page
/// index, the pages it does not hold left out: what was written where, a byte written zero aside.
#[cfg(all(target_os = "linux", feature = "link-tcp"))]
fn written_bytes(start: usize, end: usize) -> Vec<(usize, usize)> {
    held_bytes(start, end)
        .map(|(page, bytes)| (page, bytes.iter().filter(|byte| **byte != 0).count()))
        .collect()
}

/// The spans of `bytes` that are not zero, each `(first, last)` by offset, two spans fewer than
/// `gap` zero bytes apart joined: where the open's writes lie, to be read against the layout
/// of what holds them.
fn nonzero_spans(bytes: &[u8], gap: usize) -> Vec<(usize, usize)> {
    let mut spans: Vec<(usize, usize)> = Vec::new();
    for (at, _) in bytes.iter().enumerate().filter(|(_, byte)| **byte != 0) {
        match spans.last_mut() {
            Some((_, last)) if at - *last <= gap => *last = at,
            _ => spans.push((at, at)),
        }
    }
    spans
}

/// The spans of the bytes not zero on each page of `[start, end)` the process holds, by offset
/// from `start`, joined as [`nonzero_spans`] joins them within a page: where in a reservation
/// too large to read whole its writes lie, to be read against its layout.
#[cfg(all(target_os = "linux", feature = "link-tcp"))]
fn written_spans(start: usize, end: usize, gap: usize) -> Vec<(usize, usize)> {
    held_bytes(start, end)
        .flat_map(|(page, bytes)| {
            let first = page * PAGE;
            nonzero_spans(&bytes, gap)
                .into_iter()
                .map(move |(low, high)| (first + low, first + high))
        })
        .collect()
}

/// `written` as `page:bytes` by page index, and the sum of the bytes.
#[cfg(all(target_os = "linux", feature = "link-tcp"))]
fn written_runs(written: &[(usize, usize)]) -> (usize, String) {
    let sum = written.iter().map(|(_, bytes)| bytes).sum();
    let each: Vec<String> = written
        .iter()
        .map(|(page, bytes)| format!("{page}:{bytes}"))
        .collect();
    (sum, each.join(","))
}

/// Where the session's body ends in `present`, the held pages of a block whose first `state` bytes
/// are the session's state: at the first two pages in a row that are not held, from the state's last
/// page on. A build whose state has a longer part nothing wrote holds pages on both sides of it, and
/// those past it are the body's too. A single page not held is a field as long as a page.
#[cfg(all(
    target_os = "linux",
    feature = "link-tcp",
    feature = "app-transport",
    feature = "query",
    feature = "queryable",
    not(feature = "gossip")
))]
fn body_end(present: &[bool], state: usize) -> usize {
    let last = state.saturating_sub(1) / PAGE;
    present
        .windows(2)
        .skip(last)
        .position(|pair| pair == [false, false])
        .map_or(present.len(), |past| last + past)
}

/// The held pages of `present` past the session's body ([`body_end`]).
#[cfg(all(
    target_os = "linux",
    feature = "link-tcp",
    feature = "app-transport",
    feature = "query",
    feature = "queryable",
    not(feature = "gossip")
))]
fn pages_apart(present: &[bool], state: usize) -> usize {
    present[body_end(present, state)..]
        .iter()
        .filter(|held| **held)
        .count()
}

/// The held pages of the body of `present` ([`body_end`]) before a part of it nothing wrote, two
/// pages long or longer: none where the body has no such part, whose pages are its size's.
#[cfg(all(
    target_os = "linux",
    feature = "link-tcp",
    feature = "app-transport",
    feature = "query",
    feature = "queryable",
    not(feature = "gossip")
))]
fn pages_ahead(present: &[bool], state: usize) -> usize {
    present[..body_end(present, state)]
        .windows(2)
        .position(|pair| pair == [false, false])
        .map_or(0, |gap| present[..gap].iter().filter(|held| **held).count())
}

/// The runs of held pages of `present`, each `first-last` by page index (`first` alone for a
/// run of one), in page order: where in a reservation its resident pages lie.
fn held_runs(present: &[bool]) -> String {
    let mut runs = Vec::new();
    let mut at = 0;
    while at < present.len() {
        if !present[at] {
            at += 1;
            continue;
        }
        let first = at;
        while at < present.len() && present[at] {
            at += 1;
        }
        let last = at - 1;
        runs.push(if first == last {
            format!("{first}")
        } else {
            format!("{first}-{last}")
        });
    }
    runs.join(",")
}

/// The `Rss` of the mapping of `smaps` that holds `at`, in KiB.
fn vma_rss_kib(smaps: &str, at: usize) -> Option<u64> {
    let mut inside = false;
    for line in smaps.lines() {
        if let Some((start, end)) = line
            .split_whitespace()
            .next()
            .and_then(|range| range.split_once('-'))
            .and_then(|(s, e)| {
                Some((
                    usize::from_str_radix(s, 16).ok()?,
                    usize::from_str_radix(e, 16).ok()?,
                ))
            })
        {
            inside = start <= at && at < end;
            continue;
        }
        if inside {
            if let Some(kib) = line.strip_prefix("Rss:") {
                return kib.trim().trim_end_matches("kB").trim().parse().ok();
            }
        }
    }
    None
}

/// The process's `VmHWM` of `status`, in KiB.
fn vm_hwm_kib(status: &str) -> Option<u64> {
    status
        .lines()
        .find_map(|line| line.strip_prefix("VmHWM:"))
        .and_then(|kib| kib.trim().trim_end_matches("kB").trim().parse().ok())
}

/// The process's `Anonymous` of `rollup` (`/proc/self/smaps_rollup`), in KiB: the private pages
/// it wrote, wherever they lie. A page only read is the shared page of zeros and is not counted.
fn anonymous_kib(rollup: &str) -> Option<u64> {
    rollup
        .lines()
        .find_map(|line| line.strip_prefix("Anonymous:"))
        .and_then(|kib| kib.trim().trim_end_matches("kB").trim().parse().ok())
}

/// The process's written pages now, in KiB (`anonymous_kib`).
#[cfg(all(target_os = "linux", feature = "link-tcp"))]
fn written_kib() -> u64 {
    let rollup =
        std::fs::read_to_string("/proc/self/smaps_rollup").expect("the process's rolled-up map");
    anonymous_kib(&rollup).expect("the rolled-up map counts anonymous pages")
}

/// Held by each test that opens a session and reads what its open mapped: another's open between
/// its two reads would be read as its own.
#[cfg(all(target_os = "linux", feature = "link-tcp"))]
fn alone() -> std::sync::MutexGuard<'static, ()> {
    static OPENS: std::sync::Mutex<()> = std::sync::Mutex::new(());
    OPENS
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// The voluntary switches of the thread whose `status` (`/proc/self/task/<tid>/status`) this is, one
/// each time it began to wait, while it waits now; none while it runs or can.
fn waits(status: &str) -> Option<u64> {
    let field = |name: &str| status.lines().find_map(|line| line.strip_prefix(name));
    field("State:")?
        .trim_start()
        .starts_with('S')
        .then(|| field("voluntary_ctxt_switches:")?.trim().parse().ok())?
}

/// Every thread of the process but this one with the switches [`waits`] reads of it, in the order of
/// their ids; none while one runs or can, or ended as it was read.
#[cfg(all(target_os = "linux", feature = "link-tcp"))]
fn others_waiting() -> Option<Vec<(String, u64)>> {
    let own = std::fs::read_link("/proc/thread-self").expect("this thread's directory");
    let mut others = Vec::new();
    for task in std::fs::read_dir("/proc/self/task").expect("the process's threads") {
        let task = task.expect("a thread's directory");
        if own.file_name() == Some(&task.file_name()) {
            continue;
        }
        let status = std::fs::read_to_string(task.path().join("status")).ok()?;
        others.push((
            task.file_name().to_string_lossy().into_owned(),
            waits(&status)?,
        ));
    }
    others.sort_unstable();
    Some(others)
}

/// Wait until the sessions of the process have done all they were woken for: every thread but this
/// one waits, and none woke between two reads of them all, so there was an instant at which each
/// waited. A byte sent to a link of this host wakes its reader in the call that sends it, so none is
/// on its way then.
#[cfg(all(target_os = "linux", feature = "link-tcp"))]
fn at_rest() {
    until("every thread of the process to wait", || {
        others_waiting().is_some_and(|first| others_waiting() == Some(first))
    });
}

/// The peers `session` holds links to (`z_info_peers_zid`), every dialler here being one.
///
/// # Safety
/// `session` is open.
#[cfg(all(target_os = "linux", feature = "link-tcp"))]
unsafe fn faces(session: &z_owned_session_t) -> usize {
    use wz_capi_pico::zid::{z_closure_zid, z_closure_zid_move, z_id_t, z_info_peers_zid};
    extern "C" fn counted(_: *const z_id_t, seen: *mut std::ffi::c_void) {
        // SAFETY: the context is the count of the frame below, which outlives the call.
        unsafe { *seen.cast::<usize>() += 1 };
    }
    let mut seen = 0_usize;
    // SAFETY: the session is the caller's, open; the closure and the count are this frame's, and the
    // call has run and dropped the closure by its return.
    unsafe {
        let mut closure = std::mem::zeroed();
        let context = std::ptr::from_mut(&mut seen).cast();
        assert_eq!(
            z_closure_zid(&mut closure, Some(counted), None, context),
            Z_OK
        );
        let session = wz_capi_pico::z_session_loan(session);
        assert_eq!(
            z_info_peers_zid(session, z_closure_zid_move(&mut closure)),
            Z_OK
        );
    }
    seen
}

/// Wait until `session` holds links to `count` nodes ([`faces`]), and what the last of them sent and
/// was sent is read ([`at_rest`]).
///
/// # Safety
/// `session` is open.
#[cfg(all(target_os = "linux", feature = "link-tcp"))]
unsafe fn holds(session: &z_owned_session_t, count: usize) {
    until(format_args!("the session to hold {count} faces"), || {
        // SAFETY: the session is the caller's, open.
        unsafe { faces(session) == count }
    });
    at_rest();
}

/// The process's mappings now, as `/proc/self/maps` lists them.
#[cfg(all(target_os = "linux", feature = "link-tcp"))]
fn mappings() -> String {
    std::fs::read_to_string("/proc/self/maps").expect("the mappings")
}

/// What a process mapped for a session beside the session's own reservation.
#[cfg(all(target_os = "linux", feature = "link-tcp"))]
struct Beside {
    pools: Option<(usize, usize)>,
    stack: Option<(usize, usize)>,
}

#[cfg(all(target_os = "linux", feature = "link-tcp"))]
impl Beside {
    /// Print what each holds at `point`.
    fn report(&self, point: &str) {
        for (name, range) in [("pools", self.pools), ("stack", self.stack)] {
            let Some((start, end)) = range else {
                println!("region-pages: {point} {name} none");
                continue;
            };
            println!(
                "region-pages: {point} {name} reserved={} resident={} read={}",
                end - start,
                resident_pages(start, end) * PAGE,
                read_pages(start, end) * PAGE,
            );
            println!(
                "region-pages: map {point} {name} pages={}",
                held_runs(&present_pages(start, end))
            );
            let (sum, each) = written_runs(&written_bytes(start, end));
            println!("region-pages: written {point} {name} bytes={sum} pages={each}");
            let spans: Vec<String> = written_spans(start, end, 16)
                .iter()
                .map(|(first, last)| format!("{first}-{last}"))
                .collect();
            println!("region-pages: spans {point} {name} {}", spans.join(","));
        }
    }
}

/// A session with what its process mapped for it.
#[cfg(all(target_os = "linux", feature = "link-tcp"))]
struct Opened {
    session: z_owned_session_t,
    reservation: Option<(usize, usize)>,
    beside: Beside,
    written_before: u64,
}

/// Open a session of the config `made` makes and start its read task, reading the process's
/// mappings around each step. No byte of the session's memory is read.
#[cfg(all(target_os = "linux", feature = "link-tcp"))]
unsafe fn open_read(made: impl FnOnce() -> z_owned_config_t) -> Opened {
    let bare = mappings();
    let cfg = made();
    let configured = mappings();
    let written_before = written_kib();
    let mut session = unsafe { open(cfg) };
    let opened = mappings();
    unsafe { read_task(&mut session) };
    let reading = mappings();
    for (start, end) in added(&ranges(&configured), &ranges(&opened)) {
        println!(
            "region-pages: range start={start:#x} bytes={} stack={}",
            end - start,
            behind_a_guard(&opened, start)
        );
    }
    let limits = std::fs::read_to_string("/proc/self/limits").expect("the process's limits");
    let thread_stack = thread_stack(&limits).expect("the host bounds a stack by a number");
    let [_, reservation] = mapped_between(&configured, &opened, thread_stack);
    if reservation.is_none() {
        println!("region-pages: no reservation");
    }
    let [_, pools] = mapped_between(&bare, &configured, thread_stack);
    let [stack, _] = mapped_between(&opened, &reading, thread_stack);
    Opened {
        session,
        reservation,
        beside: Beside { pools, stack },
        written_before,
    }
}

/// [`open_read`], and print what the open wrote once the session is at rest.
///
/// # Safety
/// As [`open_read`].
#[cfg(all(target_os = "linux", feature = "link-tcp"))]
unsafe fn open_measured(made: impl FnOnce() -> z_owned_config_t) -> Opened {
    // SAFETY: as the caller promises.
    let opened = unsafe { open_read(made) };
    at_rest();
    opened.beside.report("open");
    print_pools();
    print_rows(&opened.session);
    opened
}

/// Print each pool the process keeps, by its kind.
#[cfg(all(target_os = "linux", feature = "link-tcp", feature = "object-pool"))]
fn print_pools() {
    use wz_capi_pico::object_pool::{
        zext_object_pool_get_kind, zext_object_pool_kind_t, ZEXT_OBJECT_POOL_KIND_GET,
        ZEXT_OBJECT_POOL_KIND_PAYLOAD, ZEXT_OBJECT_POOL_KIND_SAMPLE,
    };

    for kind in 0..=ZEXT_OBJECT_POOL_KIND_PAYLOAD {
        let mut pool = zext_object_pool_kind_t::default();
        // SAFETY: `pool` is this frame's, of the size it states.
        if unsafe { zext_object_pool_get_kind(kind, &mut pool) } != Z_OK || pool.bytes == 0 {
            continue;
        }
        let name = match kind {
            ZEXT_OBJECT_POOL_KIND_SAMPLE => "samples",
            ZEXT_OBJECT_POOL_KIND_GET => "gets",
            ZEXT_OBJECT_POOL_KIND_PAYLOAD => "payload-bytes",
            _ => "other",
        };
        println!(
            "region-pages: pool {kind}:{name} slots={} slot_bytes={} bytes={}",
            pool.slots, pool.slot_bytes, pool.bytes
        );
    }
}

/// The same in a build that does not answer its pools: nothing.
#[cfg(all(
    target_os = "linux",
    feature = "link-tcp",
    not(feature = "object-pool")
))]
fn print_pools() {}

/// What the library states of `session`'s memory: its total, and each row with its part and its
/// basis.
#[cfg(all(target_os = "linux", feature = "link-tcp", feature = "session-memory"))]
fn stated(
    session: &z_owned_session_t,
) -> (
    wz_capi_pico::session_memory::zext_session_memory_t,
    Vec<(
        String,
        String,
        wz_capi_pico::session_memory::zext_session_memory_row_t,
    )>,
) {
    use std::ffi::CStr;
    use wz_capi_pico::session_memory::{
        zext_session_get_memory, zext_session_get_memory_row, zext_session_memory_row_t,
        zext_session_memory_t,
    };

    // SAFETY: the session is open and held by the caller, each struct is this frame's, of the size
    // it states, and the strings of a row are the library's own.
    unsafe {
        let session = wz_capi_pico::z_session_loan(session);
        let mut held = zext_session_memory_t::default();
        assert_eq!(zext_session_get_memory(session, &mut held), Z_OK);
        let rows = (0..held.rows)
            .map(|index| {
                let mut row: zext_session_memory_row_t = std::mem::zeroed();
                row.struct_size = std::mem::size_of::<zext_session_memory_row_t>();
                assert_eq!(zext_session_get_memory_row(session, index, &mut row), Z_OK);
                let text = |text| CStr::from_ptr(text).to_str().expect("UTF-8").to_owned();
                (text(row.part), text(row.basis), row)
            })
            .collect();
        (held, rows)
    }
}

/// The bytes of `session`'s state, which leads its block.
#[cfg(all(
    target_os = "linux",
    feature = "link-tcp",
    feature = "app-transport",
    feature = "query",
    feature = "queryable",
    feature = "session-memory",
    not(feature = "gossip")
))]
fn state_bytes(session: &z_owned_session_t) -> usize {
    let (_, rows) = stated(session);
    let (part, _, row) = rows.first().expect("the library states a row");
    assert_eq!(part, "session state", "the state leads the rows");
    row.total_bytes
}

/// The bytes of `session`'s body: its state and the rows laid behind it up to the end of its first
/// link's, which the open and that link write.
#[cfg(all(
    target_os = "linux",
    feature = "link-tcp",
    feature = "app-transport",
    feature = "query",
    feature = "queryable",
    feature = "session-memory",
    not(feature = "gossip")
))]
fn body_bytes(session: &z_owned_session_t) -> usize {
    let (_, rows) = stated(session);
    let links = rows
        .iter()
        .position(|(part, ..)| part == "link rows")
        .expect("the library states the links' rows");
    let before: usize = rows[..links].iter().map(|(.., row)| row.total_bytes).sum();
    before + rows[links].2.entry_bytes
}

/// Whether the queue of `session`'s first program link is a page long or longer, so that no row laid
/// past it lies on the page of its front.
#[cfg(all(
    target_os = "linux",
    feature = "link-tcp",
    feature = "app-transport",
    feature = "query",
    feature = "queryable",
    feature = "session-memory",
    not(feature = "gossip")
))]
fn queue_parts_its_page(session: &z_owned_session_t) -> bool {
    let (_, rows) = stated(session);
    rows.iter()
        .any(|(part, _, row)| part == "first program link queue" && row.total_bytes >= PAGE)
}

/// Print each part of what `session` reserves, as the library states it.
#[cfg(all(target_os = "linux", feature = "link-tcp", feature = "session-memory"))]
fn print_rows(session: &z_owned_session_t) {
    let (held, rows) = stated(session);
    println!("region-pages: rows total={}", held.total_bytes);
    // A row of the block starts where the rows before it in the block end, read as the open lays
    // them one after another; a row outside the block names no place in it.
    let mut from = 0;
    for (part, basis, row) in rows {
        let at = if OUTSIDE_THE_BLOCK.contains(&part.as_str()) {
            String::from("outside")
        } else {
            let at = from;
            from += row.total_bytes;
            format!("{at} page={}", at / PAGE)
        };
        println!(
            "region-pages: row count={} entry_bytes={} bytes={} from={at} basis={basis:?} part={part:?}",
            row.count, row.entry_bytes, row.total_bytes,
        );
    }
}

/// The same in a build that does not answer it: nothing.
#[cfg(all(
    target_os = "linux",
    feature = "link-tcp",
    not(feature = "session-memory")
))]
fn print_rows(_session: &z_owned_session_t) {}

/// Print the reading at `point`, `faces` clients dialled in: the process's pages written since
/// `before` KiB were (`grown_kib`), which reads a session whose tables come from the allocator
/// as well as one that maps a reservation, and the reservation's pages where the open mapped one.
#[cfg(all(target_os = "linux", feature = "link-tcp"))]
fn report(point: &str, faces: usize, reservation: Option<(usize, usize)>, before: u64) {
    let written = written_kib();
    println!(
        "region-pages: {point} faces={faces} anon_kib={written} grown_kib={}",
        i128::from(written) - i128::from(before)
    );
    let Some((start, end)) = reservation else {
        return;
    };
    let smaps = std::fs::read_to_string("/proc/self/smaps").expect("the process's mappings");
    let status = std::fs::read_to_string("/proc/self/status").expect("the process's status");
    println!(
        "region-pages: {point} faces={faces} reserved={} resident={} read={} vma_rss_kib={} vm_hwm_kib={}",
        end - start,
        resident_pages(start, end) * PAGE,
        read_pages(start, end) * PAGE,
        vma_rss_kib(&smaps, start).map_or(-1, |kib| kib as i64),
        vm_hwm_kib(&status).map_or(-1, |kib| kib as i64),
    );
    println!(
        "region-pages: map {point} pages={}",
        held_runs(&present_pages(start, end))
    );
    let (sum, each) = written_runs(&written_bytes(start, end));
    println!("region-pages: written {point} bytes={sum} pages={each}");
    let spans: Vec<String> = written_spans(start, end, 16)
        .iter()
        .map(|(first, last)| format!("{first}-{last}"))
        .collect();
    println!("region-pages: spans {point} {}", spans.join(","));
}

/// A config of `mode` with `endpoint` under `key`.
#[cfg(all(target_os = "linux", feature = "link-tcp"))]
unsafe fn config(mode: &std::ffi::CStr, key: u8, endpoint: &str) -> z_owned_config_t {
    let mut cfg: z_owned_config_t = unsafe { std::mem::zeroed() };
    assert_eq!(unsafe { z_config_default(&mut cfg) }, Z_OK);
    assert_eq!(
        unsafe {
            zp_config_insert(
                z_config_loan_mut(&mut cfg),
                Z_CONFIG_MODE_KEY,
                mode.as_ptr(),
            )
        },
        Z_OK
    );
    let endpoint = CString::new(endpoint).expect("an endpoint has no NUL");
    assert_eq!(
        unsafe { zp_config_insert(z_config_loan_mut(&mut cfg), key, endpoint.as_ptr()) },
        Z_OK
    );
    cfg
}

/// Open a session of `cfg` whose read task [`read_task`] starts, so what is mapped while this runs
/// is the open's own: a thread maps its stack, and a sanitizer maps more beside it, which may be
/// larger than the session's block.
#[cfg(all(target_os = "linux", feature = "link-tcp"))]
unsafe fn open(mut cfg: z_owned_config_t) -> z_owned_session_t {
    let mut session: z_owned_session_t = unsafe { std::mem::zeroed() };
    let mut options: z_open_options_t = unsafe { std::mem::zeroed() };
    unsafe { z_open_options_default(&mut options) };
    options.auto_start_read_task = false;
    assert_eq!(
        unsafe { z_open(&mut session, z_config_move(&mut cfg), &options) },
        Z_OK
    );
    session
}

/// Start the read task of `session`.
#[cfg(all(target_os = "linux", feature = "link-tcp"))]
unsafe fn read_task(session: &mut z_owned_session_t) {
    assert_eq!(
        unsafe { zp_start_read_task(z_session_loan_mut(session), std::ptr::null()) },
        Z_OK
    );
}

/// The client's part, in a process of its own: open a session that dials `endpoint`, in the peer
/// mode so the listening session lists it ([`faces`]), and hold it until
/// the peer's process closes this one's input.
#[cfg(all(target_os = "linux", feature = "link-tcp"))]
fn be_a_client(endpoint: &str) {
    // SAFETY: the handles are this process's, made and used on this thread.
    let opened = unsafe { open_measured(|| config(c"peer", Z_CONFIG_CONNECT_KEY, endpoint)) };
    report("open", 1, opened.reservation, opened.written_before);
    let mut rest = Vec::new();
    let _ = std::io::stdin().read_to_end(&mut rest);
    unsafe { close(opened.session) };
}

/// Run this test again as a client of `endpoint`, and give it back once `peer` holds its face, the
/// `count`th; none when its open was refused (the peer holds every face it admits), which ends it.
///
/// # Safety
/// `peer` is open.
#[cfg(all(target_os = "linux", feature = "link-tcp"))]
unsafe fn dial(endpoint: &str, peer: &z_owned_session_t, count: usize) -> Option<Child> {
    let mut client = Command::new(std::env::current_exe().expect("the test's executable"))
        .args([
            "--ignored",
            "--exact",
            &libtest_name!(a_listening_sessions_resident_pages_measured),
            "--nocapture",
            "--test-threads=1",
        ])
        .env(CLIENT_OF, endpoint)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .expect("a client process");
    let joined = until("the client's face, or its end", || {
        // Asked before the faces, so one it held before it ended is found.
        let ended = client.try_wait().expect("the client's state").is_some();
        // SAFETY: the session is the caller's, open.
        let held = unsafe { faces(peer) } == count;
        (held || ended).then_some(held)
    });
    joined.then_some(client)
}

/// Let `client` go and give back what it read of its own process, once it ended.
#[cfg(all(target_os = "linux", feature = "link-tcp"))]
fn let_go(client: Child) -> String {
    // Its input is closed first, which is what it holds its session until.
    let out = client.wait_with_output().expect("the client's end");
    String::from_utf8_lossy(&out.stdout).into_owned()
}

/// Close `session` and let its handle go.
#[cfg(all(target_os = "linux", feature = "link-tcp"))]
unsafe fn close(mut session: z_owned_session_t) {
    unsafe {
        z_close(z_session_loan_mut(&mut session), std::ptr::null());
        z_session_drop(z_session_move(&mut session));
    }
}

#[cfg(all(target_os = "linux", feature = "link-tcp"))]
#[test]
#[ignore = "a measurement of a listening session's resident pages; run with --ignored --nocapture"]
fn a_listening_sessions_resident_pages_measured() {
    let _program = crate::programs::admit();
    if let Ok(endpoint) = std::env::var(CLIENT_OF) {
        be_a_client(&endpoint);
        return;
    }
    // A port of the test's own network, which no other process has: not the network a lane runs its
    // tests in, which they share.
    if enter_network(
        "multicast-loopback",
        &libtest_name!(a_listening_sessions_resident_pages_measured),
        &[],
    ) == NetworkRun::RanInChild
    {
        return;
    }
    let endpoint = "tcp/127.0.0.1:7447";
    let _alone = alone();
    // SAFETY (every unsafe call below): the handles are this test's, made and used on this thread.
    let Opened {
        session: mut peer,
        reservation,
        beside,
        written_before,
    } = unsafe { open_measured(|| config(c"peer", Z_CONFIG_LISTEN_KEY, endpoint)) };
    report("open", 0, reservation, written_before);
    // A second session of the same process, dialling the first: what one more session takes of
    // the pools both lie beside and of its own reservation.
    let second = unsafe { open_measured(|| config(c"peer", Z_CONFIG_CONNECT_KEY, endpoint)) };
    unsafe { holds(&peer, 1) };
    report(
        "second-session",
        1,
        second.reservation,
        second.written_before,
    );
    report("second-session-peer", 1, reservation, written_before);
    beside.report("second-session");
    // The same session with a subscriber of its own: what the first declaration has written by the
    // time its call returns.
    unsafe {
        subscribe(
            wz_capi_pico::z_session_loan(&second.session),
            &view(c"probe/one"),
        );
    }
    report(
        "second-session-subscriber",
        1,
        second.reservation,
        second.written_before,
    );
    unsafe { close(second.session) };
    unsafe { holds(&peer, 0) };
    let mut clients = Vec::new();
    while clients.len() < wz_session_core::caps::MAX_FACES.min(MOST_CLIENTS) {
        let Some(client) = (unsafe { dial(endpoint, &peer, clients.len() + 1) }) else {
            break;
        };
        clients.push(client);
        at_rest();
        if clients.len() == 1 {
            report("one-face", 1, reservation, written_before);
        }
    }
    assert!(!clients.is_empty(), "the peer admits a face");
    report("max-faces", clients.len(), reservation, written_before);
    beside.report("max-faces");
    for (at, client) in clients.into_iter().enumerate() {
        let read = let_go(client);
        // The harness opens the test's first line, so a reading is found within its line.
        for (_, read) in read
            .lines()
            .filter(|_| at == 0)
            .filter_map(|line| line.split_once("region-pages: "))
        {
            println!("region-pages: dialler: {read}");
        }
    }
    unsafe { holds(&peer, 0) };
    report("all-left", 0, reservation, written_before);
    unsafe {
        z_close(z_session_loan_mut(&mut peer), std::ptr::null());
    }
    report("closed", 0, reservation, written_before);
    unsafe { z_session_drop(z_session_move(&mut peer)) };
}

/// The view of `key`.
#[cfg(all(target_os = "linux", feature = "link-tcp"))]
unsafe fn view(key: &std::ffi::CStr) -> wz_capi_pico::z_view_keyexpr_t {
    let mut view = unsafe { std::mem::zeroed() };
    assert_eq!(
        unsafe { wz_capi_pico::z_view_keyexpr_from_str(&mut view, key.as_ptr()) },
        Z_OK
    );
    view
}

/// The C sample callback of the measured subscribers: nothing is published, so it is never called.
#[cfg(all(target_os = "linux", feature = "link-tcp"))]
unsafe extern "C" fn on_sample(
    _sample: *const wz_capi_pico::z_loaned_sample_t,
    _ctx: *mut std::ffi::c_void,
) {
}

/// The C query callback of the measured queryables: nothing is asked, so it is never called.
#[cfg(all(target_os = "linux", feature = "link-tcp", feature = "queryable"))]
unsafe extern "C" fn on_query(
    _query: *const wz_capi_pico::z_loaned_query_t,
    _ctx: *mut std::ffi::c_void,
) {
}

/// Declare on `session` one entity of each kind a program of the default build declares, all of
/// `key`: a key expression, a subscriber, a publisher, a queryable, a querier and a liveliness token.
/// Their handles are left to the session, which the process ends with.
#[cfg(all(target_os = "linux", feature = "link-tcp"))]
unsafe fn declare_one_of_each(session: &z_owned_session_t, key: &std::ffi::CStr) {
    use std::mem::zeroed;
    use std::ptr::null;
    use wz_capi_pico::z_view_keyexpr_loan;
    unsafe {
        let session = wz_capi_pico::z_session_loan(session);
        let key = view(key);
        let mut declared = zeroed();
        assert_eq!(
            wz_capi_pico::z_declare_keyexpr(session, &mut declared, z_view_keyexpr_loan(&key)),
            Z_OK
        );
        subscribe(session, &key);
        let mut publisher = zeroed();
        assert_eq!(
            wz_capi_pico::z_declare_publisher(
                session,
                &mut publisher,
                z_view_keyexpr_loan(&key),
                null(),
            ),
            Z_OK
        );
        #[cfg(feature = "queryable")]
        {
            let mut closure = zeroed();
            assert_eq!(
                wz_capi_pico::z_closure_query(
                    &mut closure,
                    Some(on_query),
                    None,
                    std::ptr::null_mut()
                ),
                Z_OK
            );
            let mut queryable = zeroed();
            assert_eq!(
                wz_capi_pico::z_declare_queryable(
                    session,
                    &mut queryable,
                    z_view_keyexpr_loan(&key),
                    wz_capi_pico::z_closure_query_move(&mut closure),
                    null(),
                ),
                Z_OK
            );
        }
        #[cfg(feature = "query")]
        {
            let mut querier = zeroed();
            assert_eq!(
                wz_capi_pico::z_declare_querier(
                    session,
                    &mut querier,
                    z_view_keyexpr_loan(&key),
                    std::ptr::null_mut(),
                ),
                Z_OK
            );
        }
        #[cfg(feature = "liveliness")]
        {
            let mut token = zeroed();
            assert_eq!(
                wz_capi_pico::liveliness::z_liveliness_declare_token(
                    session,
                    &mut token,
                    z_view_keyexpr_loan(&key),
                    null(),
                ),
                Z_OK
            );
        }
    }
}

/// Declare a subscriber of `key` on `session`, left to the session as the entities of
/// [`declare_one_of_each`] are.
///
/// # Safety
/// `session` is a loan of an open session.
#[cfg(all(target_os = "linux", feature = "link-tcp"))]
unsafe fn subscribe(
    session: *const wz_capi_pico::z_loaned_session_t,
    key: &wz_capi_pico::z_view_keyexpr_t,
) {
    use std::mem::zeroed;
    unsafe {
        let mut closure = zeroed();
        assert_eq!(
            wz_capi_pico::z_closure_sample(
                &mut closure,
                Some(on_sample),
                None,
                std::ptr::null_mut()
            ),
            Z_OK
        );
        let mut subscriber = zeroed();
        assert_eq!(
            wz_capi_pico::z_declare_subscriber(
                session,
                &mut subscriber,
                wz_capi_pico::z_view_keyexpr_loan(key),
                wz_capi_pico::z_closure_sample_move(&mut closure),
                std::ptr::null(),
            ),
            Z_OK
        );
    }
}

/// The pages each of two sessions writes as it opens, once a face joins the two, and once each has
/// declared one, two, four and eight entities of each kind and was told the other's: a listener and
/// the session that dials it. `grown_kib` is of both sessions together, as they share the process.
#[cfg(all(target_os = "linux", feature = "link-tcp"))]
#[test]
#[ignore = "a measurement of the pages an entity writes; run with --ignored --nocapture"]
fn the_pages_an_open_and_each_entity_write_measured() {
    let _program = crate::programs::admit();
    // A port of the test's own network, which no other process has: not the network a lane runs its
    // tests in, which they share.
    if enter_network(
        "multicast-loopback",
        &libtest_name!(the_pages_an_open_and_each_entity_write_measured),
        &[],
    ) == NetworkRun::RanInChild
    {
        return;
    }
    let endpoint = "tcp/127.0.0.1:7447";
    let _alone = alone();
    // SAFETY (every unsafe call below): the handles are this test's, made and used on this thread.
    let listener = unsafe { open_measured(|| config(c"peer", Z_CONFIG_LISTEN_KEY, endpoint)) };
    let before = listener.written_before;
    report("listener-open", 0, listener.reservation, before);
    let dialler = unsafe { open_measured(|| config(c"peer", Z_CONFIG_CONNECT_KEY, endpoint)) };
    let both = |point: &str| {
        unsafe { holds(&listener.session, 1) };
        report(
            &format!("listener-{point}"),
            1,
            listener.reservation,
            before,
        );
        report(&format!("dialler-{point}"), 1, dialler.reservation, before);
    };
    both("joined");
    let mut declared = 0;
    for count in [1, 2, 4, 8] {
        while declared < count {
            declared += 1;
            for (who, opened) in [("dial", &dialler), ("listen", &listener)] {
                let key = CString::new(format!("probe/{who}/{declared}")).expect("no NUL");
                unsafe { declare_one_of_each(&opened.session, &key) };
            }
        }
        both(&format!("declared-{count}"));
    }
}

/// The pages two sessions hold once a face joins them over a transport the program supplies, whose
/// links keep their rows and queues with their session: each one's block, and what the join mapped
/// beside the two.
#[cfg(all(
    target_os = "linux",
    feature = "link-tcp",
    feature = "app-transport",
    feature = "query",
    feature = "queryable"
))]
#[test]
#[ignore = "a measurement of the pages of a program's links; run with --ignored --nocapture"]
fn the_pages_of_two_sessions_over_a_programs_transport_measured() {
    let _program = crate::programs::admit();
    let _alone = alone();
    let joined = Joined::open();
    joined.report("joined");
    for (start, end) in added(&ranges(&joined.before_the_dialler), &ranges(&mappings())) {
        println!(
            "region-pages: program-joined beside start={start:#x} bytes={} resident={}",
            end - start,
            resident_pages(start, end) * PAGE,
        );
    }
    joined.close();
}

/// Two sessions a face joins over an in-memory pipe, whose links keep their rows and queues with
/// their session, and what the process mapped for them.
#[cfg(all(
    target_os = "linux",
    feature = "link-tcp",
    feature = "app-transport",
    feature = "query",
    feature = "queryable"
))]
struct Joined {
    pipe: std::sync::Arc<pipe_pair::Pipe>,
    teller: std::thread::JoinHandle<()>,
    listener: Opened,
    dialler: Opened,
    /// The mappings once the listener was open and before the dialler was.
    before_the_dialler: String,
}

#[cfg(all(
    target_os = "linux",
    feature = "link-tcp",
    feature = "app-transport",
    feature = "query",
    feature = "queryable"
))]
impl Joined {
    /// The two sessions, both open, each holding the other's face and at rest.
    fn open() -> Self {
        use pipe_pair::{config_over, make_transport, Pipe, Side};
        let (pipe, teller) = Pipe::start();
        let transports = [Side::Listening, Side::Dialling].map(|side| make_transport(&pipe, side));
        // SAFETY (every unsafe call of these methods): the handles are this value's, made and used on
        // one thread, and the transports outlive the sessions over them.
        let listener = unsafe { open_measured(|| config_over(Z_CONFIG_LISTEN_KEY, transports[0])) };
        let before_the_dialler = mappings();
        let dialler = unsafe {
            open_measured(|| {
                let mut cfg = config_over(Z_CONFIG_CONNECT_KEY, transports[1]);
                assert_eq!(
                    zp_config_insert(
                        z_config_loan_mut(&mut cfg),
                        Z_CONFIG_MODE_KEY,
                        c"peer".as_ptr()
                    ),
                    Z_OK
                );
                cfg
            })
        };
        unsafe { holds(&listener.session, 1) };
        Self {
            pipe,
            teller,
            listener,
            dialler,
            before_the_dialler,
        }
    }

    /// Print what each holds at `point`.
    fn report(&self, point: &str) {
        let before = self.listener.written_before;
        for (which, opened) in [("listener", &self.listener), ("dialler", &self.dialler)] {
            report(
                &format!("program-{which}-{point}"),
                1,
                opened.reservation,
                before,
            );
            if point == "joined" {
                print_rows(&opened.session);
            }
        }
    }

    /// The pages the process holds of the listener's block and of the dialler's.
    #[cfg(all(feature = "session-memory", not(feature = "gossip")))]
    fn held(&self) -> [HeldPages; 2] {
        [&self.listener, &self.dialler].map(|opened| {
            let (start, end) = opened.reservation.expect("the session's block");
            let (present, state) = (present_pages(start, end), state_bytes(&opened.session));
            HeldPages {
                apart: pages_apart(&present, state),
                ahead: pages_ahead(&present, state),
                all: present.iter().filter(|held| **held).count(),
                body: body_bytes(&opened.session).div_ceil(PAGE),
                queue_parts: queue_parts_its_page(&opened.session),
            }
        })
    }

    /// End both sessions and what they were opened over.
    fn close(self) {
        use pipe_pair::{drop_transport, Side};
        unsafe {
            close(self.dialler.session);
            close(self.listener.session);
        }
        self.pipe.stop(self.teller);
        drop_transport(&self.pipe, Side::Dialling);
        drop_transport(&self.pipe, Side::Listening);
    }
}

/// What pages of a session's block the process holds.
#[cfg(all(
    target_os = "linux",
    feature = "link-tcp",
    feature = "app-transport",
    feature = "query",
    feature = "queryable",
    feature = "session-memory",
    not(feature = "gossip")
))]
#[derive(Clone, Copy, Debug)]
struct HeldPages {
    /// Those apart from the session's own body ([`pages_apart`]).
    apart: usize,
    /// Those of the body before a part of it nothing wrote ([`pages_ahead`]).
    ahead: usize,
    all: usize,
    /// The pages the body spans as the library states its rows ([`body_bytes`]).
    body: usize,
    /// Whether the rows past the first program link's queue lie off the page of its front
    /// ([`queue_parts_its_page`]).
    queue_parts: bool,
}

/// The most pages the blocks of two joined sessions hold apart from each session's own body,
/// `[listener, dialler]`, once the two are
/// open and at rest, and once each has done the first of what it does while it runs. A page is held
/// whole for one byte written, so a row an open or a first call writes apart from the others is one
/// more here. A step that brings two of them onto one page lowers its number. In all, a block holds
/// these and the pages its body spans, which is the size the build's features and limits give it and
/// is read of the library ([`HeldPages::body`]): so rows that move from the body's last page to one of
/// their own, or back, do not pass for a page won or lost. The dialler answers a query, whose row lies
/// past the first program link's queue: on the page of the queue's front, or, past a queue as long as
/// a page, on one more ([`HeldPages::queue_parts`]). The process's pools
/// are not counted: this harness states their share by the host's threads. Not judged in a build with
/// gossip, whose tables of nodes and faces an open writes whole, nor in one that does not answer
/// what a session holds (`session-memory`): where its state ends is read of nothing else, and a
/// state with a part of two pages nothing wrote would have its own pages counted as apart from it.
#[cfg(all(
    target_os = "linux",
    feature = "link-tcp",
    feature = "app-transport",
    feature = "query",
    feature = "queryable",
    feature = "session-memory",
    not(feature = "gossip")
))]
const MOST_PAGES_APART: [(&str, [usize; 2]); 2] = [("joined", [2, 2]), ("running", [4, 3])];

/// The most pages a session's body holds before a part of it nothing wrote ([`pages_ahead`]): what
/// an open writes there fits one, unless a part as long as the build's limits make it, which the
/// open leaves unwritten, lies ahead of it and moves it onto the next.
#[cfg(all(
    target_os = "linux",
    feature = "link-tcp",
    feature = "app-transport",
    feature = "query",
    feature = "queryable",
    feature = "session-memory",
    not(feature = "gossip")
))]
const MOST_PAGES_AHEAD: usize = 1;

/// Two joined sessions hold no more pages than counted ([`MOST_PAGES_APART`]), once open and once
/// the listener was told of a subscriber and a queryable of the dialler's, declared a publisher,
/// put twice (the second as the first prepared it) and asked once: what was written is read off
/// the process's page map, so neither the time a step took nor where a block lies is judged.
/// Turned red by a table whose first row an open or a first call writes on a page of its own, and
/// by a part of the state the limits size lying ahead of what an open writes
/// ([`MOST_PAGES_AHEAD`]).
#[cfg(all(
    target_os = "linux",
    feature = "link-tcp",
    feature = "app-transport",
    feature = "query",
    feature = "queryable",
    feature = "session-memory",
    not(feature = "gossip")
))]
#[test]
fn two_sessions_hold_no_more_pages_than_counted() {
    use pipe_pair::{
        declare_queryable, declare_subscriber, get, payload, query_closure, reply_closure,
        sample_closure, Counts, ANSWERED_GET_TIMEOUT_MS, ASK_KEY, DATA_KEY,
    };
    use std::sync::atomic::Ordering;
    let _program = crate::programs::admit();
    // A process of the test's own: what another test maps is not read as a session's block.
    if enter_network(
        "multicast-loopback",
        &libtest_name!(two_sessions_hold_no_more_pages_than_counted),
        &[],
    ) == NetworkRun::RanInChild
    {
        return;
    }
    let _alone = alone();
    let joined = Joined::open();
    joined.report("joined");
    let mut held = vec![joined.held()];
    let counts = std::sync::Arc::new(Counts::default());
    // SAFETY (every unsafe call below): the handles are this test's, made and used on this thread;
    // the entities are left to their sessions, which end them.
    unsafe {
        let mut closure = sample_closure(&counts);
        let mut subscriber = std::mem::zeroed();
        assert_eq!(
            declare_subscriber(
                &joined.dialler.session,
                DATA_KEY,
                &mut closure,
                &mut subscriber
            ),
            Z_OK
        );
        let mut closure = query_closure(&counts);
        let mut queryable = std::mem::zeroed();
        assert_eq!(
            declare_queryable(
                &joined.dialler.session,
                ASK_KEY,
                &mut closure,
                &mut queryable
            ),
            Z_OK
        );
        at_rest();
        let key = view(DATA_KEY);
        let mut publisher = std::mem::zeroed();
        assert_eq!(
            wz_capi_pico::z_declare_publisher(
                wz_capi_pico::z_session_loan(&joined.listener.session),
                &mut publisher,
                wz_capi_pico::z_view_keyexpr_loan(&key),
                std::ptr::null(),
            ),
            Z_OK
        );
        for put in 1..=2 {
            let mut bytes = payload();
            assert_eq!(
                wz_capi_pico::z_publisher_put(
                    wz_capi_pico::z_publisher_loan(&publisher),
                    wz_capi_pico::z_bytes_move(&mut bytes),
                    std::ptr::null(),
                ),
                Z_OK
            );
            until(format_args!("put {put} to be heard"), || {
                counts.heard.load(Ordering::SeqCst) == put
            });
        }
        let mut closure = reply_closure(&counts);
        assert_eq!(
            get(
                &joined.listener.session,
                &mut closure,
                ANSWERED_GET_TIMEOUT_MS
            ),
            Z_OK
        );
        until("the get to end", || {
            counts.gets_over.load(Ordering::SeqCst) == 1
        });
        assert_eq!(counts.replies.load(Ordering::SeqCst), 1, "it is answered");
    }
    at_rest();
    joined.report("running");
    held.push(joined.held());
    joined.close();
    for ((point, most), held) in MOST_PAGES_APART.iter().zip(&held) {
        let answered = *point == "running" && held[1].queue_parts;
        let most = [most[0], most[1] + usize::from(answered)];
        assert!(
            held.iter()
                .zip(most)
                .all(|(held, apart)| held.apart <= apart && held.all <= held.body + apart),
            "{point}: [listener, dialler] hold {held:?} pages, at most {most:?} apart from the body \
             and as many more in all than it spans"
        );
        assert!(
            held.iter().all(|held| held.ahead <= MOST_PAGES_AHEAD),
            "{point}: [listener, dialler] hold {held:?} pages, at most {MOST_PAGES_AHEAD} ahead of \
             what nothing wrote"
        );
    }
}

/// The most pages the block of a dialling session holds at rest, its one link up: the head of its
/// state, five of the fields its open writes, its link's rows and its link's buffers, and one of its
/// queue.
#[cfg(all(
    target_os = "linux",
    feature = "link-tcp",
    feature = "app-transport",
    feature = "query",
    feature = "queryable",
    not(feature = "session-memory"),
    not(feature = "gossip")
))]
const MOST_PAGES_DIALLING: usize = 7;

/// The runs those pages lie in, each part of [`MOST_PAGES_DIALLING`] one run.
#[cfg(all(
    target_os = "linux",
    feature = "link-tcp",
    feature = "app-transport",
    feature = "query",
    feature = "queryable",
    feature = "session-memory",
    not(feature = "gossip")
))]
const MOST_RUNS_DIALLING: usize = 3;

/// A dialling session at rest holds no more pages than counted ([`MOST_PAGES_DIALLING`]), whatever
/// bounds the build gives its tables. A build that reports what a session holds has the fields of its
/// features in the body, whose pages are their size's (`HeldPages::body`): there the pages apart from
/// the body and ahead of it are counted, and the runs they all lie in. Turned red by a part of the
/// state as long as those bounds that lies among the fields an open writes and moves the link's
/// buffers behind them onto a page of their own, as the sets of the rows told do inside the tables
/// (`RowSetsApart`).
#[cfg(all(
    target_os = "linux",
    feature = "link-tcp",
    feature = "app-transport",
    feature = "query",
    feature = "queryable",
    not(feature = "gossip")
))]
#[test]
fn a_dialling_session_at_rest_holds_no_more_pages_than_counted() {
    let _program = crate::programs::admit();
    // A process of the test's own: what another test maps is not read as a session's block.
    if enter_network(
        "multicast-loopback",
        &libtest_name!(a_dialling_session_at_rest_holds_no_more_pages_than_counted),
        &[],
    ) == NetworkRun::RanInChild
    {
        return;
    }
    let _alone = alone();
    let joined = Joined::open();
    at_rest();
    let (start, end) = joined.dialler.reservation.expect("the dialler's block");
    let held = present_pages(start, end);
    #[cfg(feature = "session-memory")]
    let state = state_bytes(&joined.dialler.session);
    joined.close();
    let runs = held_runs(&held);
    #[cfg(not(feature = "session-memory"))]
    {
        let pages = held.iter().filter(|held| **held).count();
        assert!(
            pages <= MOST_PAGES_DIALLING,
            "a dialling session holds {pages} pages, at most {MOST_PAGES_DIALLING}: {runs}"
        );
    }
    #[cfg(feature = "session-memory")]
    {
        let (_, [_, most_apart]) = MOST_PAGES_APART[0];
        let apart = pages_apart(&held, state);
        assert!(
            apart <= most_apart,
            "a dialling session holds {apart} pages apart from its body, at most {most_apart}: {runs}"
        );
        let ahead = pages_ahead(&held, state);
        assert!(
            ahead <= MOST_PAGES_AHEAD,
            "it holds {ahead} pages before what nothing wrote, at most {MOST_PAGES_AHEAD}: {runs}"
        );
        assert!(
            runs.split(',').count() <= MOST_RUNS_DIALLING,
            "they lie in at most {MOST_RUNS_DIALLING} runs: {runs}"
        );
    }
}

/// An advanced subscriber's declaration writes few pages of its session's block, however long the
/// span it holds samples back in is, and one past the subscribers a session holds is refused for
/// want of memory. Turned red by a declaration that writes the span it reserves, or by a session
/// whose block has no room for the subscribers it counts.
#[cfg(all(
    target_os = "linux",
    feature = "link-tcp",
    feature = "app-transport",
    feature = "query",
    feature = "queryable",
    feature = "advanced"
))]
#[test]
fn an_advanced_subscribers_declaration_writes_few_pages() {
    use wz_capi_pico::advanced::{
        ze_advanced_subscriber_options_default, ze_declare_advanced_subscriber,
    };
    use wz_session_core::caps::MAX_ADVANCED_SUBSCRIBERS;
    let _program = crate::programs::admit();
    /// More pages than one declaration writes, and far fewer than its span has.
    const MOST: usize = 12;
    // A process of the test's own: what another test maps is not read as a session's block.
    if enter_network(
        "multicast-loopback",
        &libtest_name!(an_advanced_subscribers_declaration_writes_few_pages),
        &[],
    ) == NetworkRun::RanInChild
    {
        return;
    }
    let _alone = alone();
    let joined = Joined::open();
    let (start, end) = joined.listener.reservation.expect("the listener's block");
    // SAFETY: the handles are this test's, made and used on this thread; a subscriber declared is
    // left to its session, which ends it.
    let declare = || unsafe {
        let mut options = std::mem::zeroed();
        ze_advanced_subscriber_options_default(&mut options);
        options.recovery.is_enabled = true;
        let mut closure = std::mem::zeroed();
        assert_eq!(
            wz_capi_pico::z_closure_sample(
                &mut closure,
                Some(on_sample),
                None,
                std::ptr::null_mut()
            ),
            Z_OK
        );
        let mut subscriber = std::mem::zeroed();
        ze_declare_advanced_subscriber(
            wz_capi_pico::z_session_loan(&joined.listener.session),
            &mut subscriber,
            wz_capi_pico::z_view_keyexpr_loan(&view(c"probe/held")),
            wz_capi_pico::z_closure_sample_move(&mut closure),
            &mut options,
        )
    };
    let mut held = vec![resident_pages(start, end)];
    for _ in 0..MAX_ADVANCED_SUBSCRIBERS {
        assert_eq!(declare(), Z_OK);
        at_rest();
        held.push(resident_pages(start, end));
    }
    let past = declare();
    println!("region-pages: a listener of {held:?} pages, joined and after each declaration");
    joined.close();
    assert_eq!(past, wz_capi_pico::result::Z_ERR_SYSTEM_OUT_OF_MEMORY);
    let mut grown = held.windows(2).map(|of| of[1].saturating_sub(of[0]));
    assert!(
        grown.all(|pages| pages <= MOST),
        "{held:?}: a declaration writes at most {MOST}"
    );
}

/// An advanced publisher with a cache beside one with none writes no page of their session's block
/// the first did not, its first sample kept: its object and the front of the caches' memory lie on the
/// page of the first one's object. Turned red by the two on pages of their own, a page of 4 KiB for
/// each session whose publisher keeps a cache.
#[cfg(all(
    target_os = "linux",
    feature = "link-tcp",
    feature = "app-transport",
    feature = "query",
    feature = "queryable",
    feature = "advanced"
))]
#[test]
fn a_first_cache_lies_on_the_page_of_its_publisher() {
    use wz_capi_pico::advanced::{
        ze_advanced_publisher_loan, ze_advanced_publisher_options_default,
        ze_advanced_publisher_put, ze_declare_advanced_publisher, ze_owned_advanced_publisher_t,
    };
    let _program = crate::programs::admit();
    // A process of the test's own: what another test maps is not read as a session's block.
    if enter_network(
        "multicast-loopback",
        &libtest_name!(a_first_cache_lies_on_the_page_of_its_publisher),
        &[],
    ) == NetworkRun::RanInChild
    {
        return;
    }
    let _alone = alone();
    let joined = Joined::open();
    let (start, end) = joined.listener.reservation.expect("the listener's block");
    // SAFETY: the handles are this test's, made and used on this thread; a publisher declared is
    // left to its session, which ends it.
    let publish = |cached: bool| unsafe {
        let mut options = std::mem::zeroed();
        ze_advanced_publisher_options_default(&mut options);
        options.cache.is_enabled = cached;
        let mut publisher: ze_owned_advanced_publisher_t = std::mem::zeroed();
        assert_eq!(
            ze_declare_advanced_publisher(
                wz_capi_pico::z_session_loan(&joined.listener.session),
                &mut publisher,
                wz_capi_pico::z_view_keyexpr_loan(&view(c"probe/kept")),
                &options,
            ),
            Z_OK
        );
        let mut payload = std::mem::zeroed();
        assert_eq!(
            wz_capi_pico::z_bytes_copy_from_str(&mut payload, c"kept".as_ptr()),
            Z_OK
        );
        assert_eq!(
            ze_advanced_publisher_put(
                ze_advanced_publisher_loan(&publisher),
                wz_capi_pico::z_bytes_move(&mut payload),
                std::ptr::null_mut(),
            ),
            Z_OK
        );
    };
    publish(false);
    at_rest();
    let plain = present_pages(start, end);
    publish(true);
    at_rest();
    let kept = present_pages(start, end);
    joined.close();
    let (before, after) = (held_runs(&plain), held_runs(&kept));
    assert!(
        kept.iter().zip(&plain).all(|(now, was)| *was || !*now),
        "the pages held with a publisher of no cache, {before}, and with one of a cache, {after}"
    );
}

/// Undeclaring publishers none of which put anything writes no page of their session's block the
/// session did not hold, more of them declared than have their filters' words where the open writes.
/// Turned red by an undeclaration that writes a word of every publisher that stands
/// (`FilterVerdicts::writes`), a page of 4 KiB a session.
#[cfg(all(
    target_os = "linux",
    feature = "link-tcp",
    feature = "app-transport",
    feature = "query",
    feature = "queryable"
))]
#[test]
fn undeclaring_publishers_that_never_put_writes_no_page() {
    use wz_capi_pico::{z_declare_publisher, z_publisher_drop, z_publisher_move};
    let _program = crate::programs::admit();
    const MANY: usize = 96;
    if wz_session_core::caps::MAX_PUBLISHERS < MANY {
        return;
    }
    // A process of the test's own: what another test maps is not read as a session's block.
    if enter_network(
        "multicast-loopback",
        &libtest_name!(undeclaring_publishers_that_never_put_writes_no_page),
        &[],
    ) == NetworkRun::RanInChild
    {
        return;
    }
    let _alone = alone();
    let joined = Joined::open();
    let (start, end) = joined.listener.reservation.expect("the listener's block");
    // SAFETY (both unsafe blocks): the handles are this test's, made and used on this thread, each
    // publisher dropped once.
    let publishers: Vec<_> = (0..MANY)
        .map(|_| unsafe {
            let mut publisher = std::mem::zeroed();
            assert_eq!(
                z_declare_publisher(
                    wz_capi_pico::z_session_loan(&joined.listener.session),
                    &mut publisher,
                    wz_capi_pico::z_view_keyexpr_loan(&view(c"probe/quiet")),
                    std::ptr::null(),
                ),
                Z_OK
            );
            publisher
        })
        .collect();
    at_rest();
    let declared = present_pages(start, end);
    for mut publisher in publishers {
        unsafe { z_publisher_drop(z_publisher_move(&mut publisher)) };
    }
    at_rest();
    let undeclared = present_pages(start, end);
    joined.close();
    let (before, after) = (held_runs(&declared), held_runs(&undeclared));
    assert!(
        undeclared
            .iter()
            .zip(&declared)
            .all(|(now, was)| *was || !*now),
        "the pages held once declared, {before}, and once undeclared, {after}"
    );
}

/// Every open of a session that opens says nothing of the memory it was given: whether the session
/// dials nothing, one place, or each count up to the most the build dials, as a client and as a peer
/// that listens. Turned red by an open that asks for a block of another size than its session's
/// before it knows that size, which its log then tells as a memory with none to give.
#[cfg(all(
    target_os = "linux",
    feature = "link-tcp",
    feature = "app-transport",
    feature = "query",
    feature = "queryable",
    feature = "log-sink"
))]
#[test]
fn a_session_that_opens_tells_no_want_of_memory() {
    let _program = crate::programs::admit();
    // A process of the test's own, whose log holds these opens' lines alone.
    if enter_network(
        "multicast-loopback",
        &libtest_name!(a_session_that_opens_tells_no_want_of_memory),
        &[],
    ) == NetworkRun::RanInChild
    {
        return;
    }
    let _alone = alone();
    tell_log();
    const HEARD: u16 = 7450;
    let (opened, heard) = open_listener(HEARD);
    assert_eq!(opened, Z_OK, "a session that dials nothing");
    // The first place is the listener's and answers; nothing listens at the rest.
    let opens = |peer: bool, dials: u16| {
        // SAFETY: the config and the session are this frame's, the config consumed by the open and
        // the session closed once.
        unsafe {
            let mut cfg = if peer {
                config(c"peer", Z_CONFIG_LISTEN_KEY, "tcp/127.0.0.1:7449")
            } else {
                config(
                    c"client",
                    Z_CONFIG_CONNECT_KEY,
                    &format!("tcp/127.0.0.1:{HEARD}"),
                )
            };
            for at in u16::from(!peer)..dials {
                let place = CString::new(format!("tcp/127.0.0.1:{}", HEARD + at)).expect("no NUL");
                let cfg = z_config_loan_mut(&mut cfg);
                assert_eq!(
                    zp_config_insert(cfg, Z_CONFIG_CONNECT_KEY, place.as_ptr()),
                    Z_OK
                );
            }
            let mut session: z_owned_session_t = std::mem::zeroed();
            let opened = z_open(&mut session, z_config_move(&mut cfg), std::ptr::null());
            if opened == Z_OK {
                close(session);
            }
            opened
        }
    };
    let mut most = 0;
    for dials in 1..=u16::MAX {
        let answers = [false, true].map(|peer| opens(peer, dials));
        if answers == [wz_capi_pico::result::Z_ERR_CONFIG_INVALID_VALUE; 2] {
            break;
        }
        assert_eq!(answers, [Z_OK; 2], "a session that dials {dials} places");
        most = dials;
    }
    println!("region-pages: a session dials {most} places at most");
    assert!(most > 0, "CONTROL: a session that dials opens");
    // SAFETY: the session is this test's, open, and closed once.
    unsafe { close(heard) };
    let told = TOLD.lock().expect("no sink panics with it held");
    assert!(
        !told.iter().any(|line| line.contains("the system gave no")),
        "{told:?}"
    );
}

/// What the library's log told the sink of the process ([`tell_log`]).
#[cfg(all(
    target_os = "linux",
    feature = "link-tcp",
    feature = "app-transport",
    feature = "query",
    feature = "queryable",
    feature = "log-sink"
))]
static TOLD: std::sync::Mutex<Vec<String>> = std::sync::Mutex::new(Vec::new());

/// Hand the library's log to [`TOLD`] for the rest of the process.
#[cfg(all(
    target_os = "linux",
    feature = "link-tcp",
    feature = "app-transport",
    feature = "query",
    feature = "queryable",
    feature = "log-sink"
))]
fn tell_log() {
    use wz_capi_pico::log_sink::{
        zext_log_record_t, zext_log_set_callback, zext_log_set_level, zext_log_sink_t,
        ZEXT_LOG_LEVEL_WARN,
    };
    unsafe extern "C" fn keep(_: *mut std::ffi::c_void, record: *const zext_log_record_t) {
        // SAFETY: the record is the library's for the call, its message NUL-terminated.
        let message = unsafe { std::ffi::CStr::from_ptr((*record).message) };
        TOLD.lock()
            .expect("no test panics with it held")
            .push(message.to_string_lossy().into_owned());
    }
    let sink = zext_log_sink_t {
        struct_size: std::mem::size_of::<zext_log_sink_t>(),
        context: std::ptr::null_mut(),
        write: Some(keep),
        drop: None,
    };
    // SAFETY: the sink's function reads its record alone, and stands as long as the process.
    assert_eq!(unsafe { zext_log_set_callback(&sink) }, Z_OK);
    assert_eq!(zext_log_set_level(ZEXT_LOG_LEVEL_WARN), Z_OK);
}

/// The bytes of addresses the process holds.
#[cfg(all(
    target_os = "linux",
    feature = "link-tcp",
    feature = "app-transport",
    feature = "query",
    feature = "queryable"
))]
fn mapped_bytes() -> usize {
    let pages: usize = std::fs::read_to_string("/proc/self/statm")
        .expect("the process's sizes")
        .split_whitespace()
        .next()
        .and_then(|pages| pages.parse().ok())
        .expect("the pages it mapped");
    pages * PAGE
}

/// Bound the process to `bytes` of addresses (`RLIMIT_AS`), as one of 32-bit addresses is by the
/// width, or to as many as it may have for `None`.
#[cfg(all(
    target_os = "linux",
    feature = "link-tcp",
    feature = "app-transport",
    feature = "query",
    feature = "queryable"
))]
fn bound_addresses(bytes: Option<usize>) {
    // SAFETY: the limits are this frame's, and moving its own soft bound is the process's to do.
    unsafe {
        let mut limits = std::mem::zeroed::<libc::rlimit>();
        assert_eq!(libc::getrlimit(libc::RLIMIT_AS, &mut limits), 0);
        limits.rlim_cur = bytes.map_or(limits.rlim_max, |bytes| bytes as libc::rlim_t);
        assert_eq!(libc::setrlimit(libc::RLIMIT_AS, &limits), 0);
    }
}

/// Refuse the process every thread more, by a bound of none (`RLIMIT_NPROC`), or give it back as many
/// as it may have. The bound takes no address of the process, so what its runtime maps for itself, a
/// sanitizer's above all, is refused nothing, as it is under a bound of addresses.
#[cfg(all(
    target_os = "linux",
    feature = "link-tcp",
    feature = "app-transport",
    feature = "multi-thread",
    feature = "query",
    feature = "queryable"
))]
fn refuse_threads(refused: bool) {
    // SAFETY: the limits are this frame's, and moving its own soft bound is the process's to do.
    unsafe {
        let mut limits = std::mem::zeroed::<libc::rlimit>();
        assert_eq!(libc::getrlimit(libc::RLIMIT_NPROC, &mut limits), 0);
        limits.rlim_cur = if refused { 0 } else { limits.rlim_max };
        assert_eq!(libc::setrlimit(libc::RLIMIT_NPROC, &limits), 0);
    }
    if refused {
        assert!(
            std::thread::Builder::new().spawn(|| ()).is_err(),
            "CONTROL: the host gives no thread, but to the superuser, whom the bound does not hold"
        );
    }
}

/// What the open of a session that listens on `port` answers, and the session.
#[cfg(all(
    target_os = "linux",
    feature = "link-tcp",
    feature = "app-transport",
    feature = "query",
    feature = "queryable"
))]
fn open_listener(port: u16) -> (wz_capi_pico::result::ZResult, z_owned_session_t) {
    // SAFETY: the config and the session are this frame's, the config consumed by the open.
    unsafe {
        let endpoint = format!("tcp/127.0.0.1:{port}");
        let mut cfg = config(c"peer", Z_CONFIG_LISTEN_KEY, &endpoint);
        let mut session: z_owned_session_t = std::mem::zeroed();
        let opened = z_open(&mut session, z_config_move(&mut cfg), std::ptr::null());
        (opened, session)
    }
}

/// Whether the library's log told a line that starts with `said` ([`tell_log`]).
#[cfg(all(
    target_os = "linux",
    feature = "link-tcp",
    feature = "app-transport",
    feature = "query",
    feature = "queryable",
    feature = "log-sink"
))]
fn assert_told(said: &str) {
    let told = TOLD.lock().expect("no sink panics with it held");
    assert!(told.iter().any(|line| line.starts_with(said)), "{told:?}");
}

/// The opens refused for want of a thread one after another, past the first: more than the pages the
/// host's allocator grows its heap by at once, so a page kept by each of them is told from that.
#[cfg(all(
    target_os = "linux",
    feature = "link-tcp",
    feature = "app-transport",
    feature = "multi-thread",
    feature = "query",
    feature = "queryable"
))]
const REFUSED_OPENS: usize = 128;

/// An open whose read task the host gives no thread is refused as zenoh-pico's is, whose task creation
/// fails, by the one code of a thread not given
/// ([`each_function_that_starts_a_task_answers_one_code_for_no_thread`]), the log telling that it was
/// the thread; none of many keeps a page of addresses, and the next open given a thread is answered.
/// What the first keeps is not judged: the host's allocator and its cache of stacks keep what they
/// mapped for later. Under a sanitizer (`wz_sanitized`, `build.rs`) the addresses are not
/// judged at all: its runtime maps its own for each allocation and thread, and the lane judges the
/// answers and every access of the refusal's path. Turned red by a refusal with no record, or by one
/// that keeps the block or a page of it.
#[cfg(all(
    target_os = "linux",
    feature = "link-tcp",
    feature = "app-transport",
    feature = "multi-thread",
    feature = "query",
    feature = "queryable"
))]
#[test]
fn an_open_whose_read_task_gets_no_thread_says_so_and_keeps_nothing() {
    let _program = crate::programs::admit();
    // A process of the test's own, which alone the bound is set for.
    if enter_network(
        "multicast-loopback",
        &libtest_name!(an_open_whose_read_task_gets_no_thread_says_so_and_keeps_nothing),
        &[],
    ) == NetworkRun::RanInChild
    {
        return;
    }
    let _alone = alone();
    #[cfg(feature = "log-sink")]
    tell_log();
    let (opened, session) = open_listener(7450);
    assert_eq!(opened, Z_OK, "CONTROL: the host gives a thread");
    // SAFETY: the session is this test's, open, and closed once.
    unsafe { close(session) };
    refuse_threads(true);
    let (refused, _) = open_listener(7450);
    #[cfg(not(wz_sanitized))]
    let before = mapped_bytes();
    let again: Vec<_> = (0..REFUSED_OPENS).map(|_| open_listener(7450).0).collect();
    #[cfg(not(wz_sanitized))]
    let kept = mapped_bytes().saturating_sub(before);
    refuse_threads(false);
    assert_eq!(refused, wz_capi_pico::result::Z_ERR_SYSTEM_TASK_FAILED);
    assert_eq!(again, [refused; REFUSED_OPENS]);
    #[cfg(not(wz_sanitized))]
    assert!(
        kept < REFUSED_OPENS * PAGE,
        "{REFUSED_OPENS} refused opens keep {kept} bytes of addresses"
    );
    #[cfg(feature = "log-sink")]
    assert_told("the system gave no thread for the session's read task");
    let (opened, session) = open_listener(7450);
    assert_eq!(opened, Z_OK, "the port and the memory were given back");
    // SAFETY: the session is this test's, open, and closed once.
    unsafe { close(session) };
}

/// Every function that starts a task answers the same code where the host gives no thread for it,
/// and starts the task once the host does: the program's own task, the read task by its start and
/// by the start of a session left prepared, and the stream supervisor's ([`refuse_threads`]). Turned
/// red by any of them answered by another's code, or by one that keeps a refused task as running.
#[cfg(all(
    target_os = "linux",
    feature = "link-tcp",
    feature = "app-transport",
    feature = "multi-thread",
    feature = "query",
    feature = "queryable"
))]
#[test]
fn each_function_that_starts_a_task_answers_one_code_for_no_thread() {
    use wz_capi_pico::result::ZResult;
    use wz_capi_pico::sync::{z_owned_task_t, z_task_init, z_task_join, z_task_move};
    let _program = crate::programs::admit();
    // A process of the test's own, which alone the bound is set for.
    if enter_network(
        "multicast-loopback",
        &libtest_name!(each_function_that_starts_a_task_answers_one_code_for_no_thread),
        &[],
    ) == NetworkRun::RanInChild
    {
        return;
    }
    extern "C" fn returns(_: *mut std::ffi::c_void) -> *mut std::ffi::c_void {
        std::ptr::null_mut()
    }
    let _alone = alone();
    // SAFETY (every unsafe call of this test): the handles are this frame's, made and used on this
    // thread, and what a supervisor is lent outlives it.
    let mut session = unsafe { open(config(c"peer", Z_CONFIG_LISTEN_KEY, "tcp/127.0.0.1:7450")) };
    #[cfg(feature = "open-declared")]
    let mut prepared = unsafe {
        use wz_capi_pico::open_declared::{
            zext_open, zext_open_options_default, zext_open_options_t, ZEXT_OPEN_START_LATER,
        };
        let mut cfg = config(c"peer", Z_CONFIG_LISTEN_KEY, "tcp/127.0.0.1:7451");
        let mut ext: zext_open_options_t = std::mem::zeroed();
        ext.struct_size = std::mem::size_of::<zext_open_options_t>();
        zext_open_options_default(&mut ext);
        ext.start = ZEXT_OPEN_START_LATER;
        let mut session: z_owned_session_t = std::mem::zeroed();
        assert_eq!(
            zext_open(
                &mut session,
                z_config_move(&mut cfg),
                std::ptr::null(),
                &ext
            ),
            Z_OK
        );
        session
    };
    #[cfg(feature = "e2e-supervision")]
    let mut table = vec![
        0u8;
        unsafe {
            let mut len = 0;
            assert_eq!(
                wz_capi_pico::stream_supervision::zext_stream_supervisor_storage_size(
                    1, 8, &mut len
                ),
                Z_OK
            );
            len
        }
    ];
    #[cfg(feature = "e2e-supervision")]
    let mut supervisor = unsafe {
        let mut made = std::mem::zeroed();
        assert_eq!(
            wz_capi_pico::stream_supervision::zext_stream_supervisor_new_in(
                &mut made,
                table.as_mut_ptr().cast(),
                table.len(),
                1,
                8,
                0,
                std::ptr::null(),
            ),
            Z_OK
        );
        made
    };
    let mut task: z_owned_task_t = unsafe { std::mem::zeroed() };
    let mut program = || unsafe {
        z_task_init(
            &mut task,
            std::ptr::null_mut(),
            Some(returns),
            std::ptr::null_mut(),
        )
    };
    let mut read =
        || unsafe { zp_start_read_task(z_session_loan_mut(&mut session), std::ptr::null()) };
    #[cfg(feature = "e2e-supervision")]
    let polls = || unsafe {
        use wz_capi_pico::stream_supervision::{
            zext_stream_supervisor_loan, zext_stream_supervisor_start_task,
        };
        zext_stream_supervisor_start_task(zext_stream_supervisor_loan(&supervisor), 1000)
    };

    refuse_threads(true);
    let mut refused: Vec<(&str, ZResult)> = Vec::with_capacity(8);
    refused.push(("z_task_init", program()));
    refused.push(("zp_start_read_task", read()));
    #[cfg(feature = "open-declared")]
    refused.push(("zext_session_start", unsafe {
        wz_capi_pico::open_declared::zext_session_start(wz_capi_pico::z_session_loan(&prepared))
    }));
    #[cfg(feature = "e2e-supervision")]
    refused.push(("zext_stream_supervisor_start_task", polls()));
    refuse_threads(false);
    for (function, code) in refused {
        assert_eq!(code, -79, "{function}");
    }

    assert_eq!(program(), Z_OK);
    assert_eq!(read(), Z_OK);
    #[cfg(feature = "e2e-supervision")]
    assert_eq!(polls(), Z_OK);
    unsafe {
        #[cfg(feature = "open-declared")]
        {
            read_task(&mut prepared);
            close(prepared);
        }
        #[cfg(feature = "e2e-supervision")]
        wz_capi_pico::stream_supervision::zext_stream_supervisor_drop(
            wz_capi_pico::stream_supervision::zext_stream_supervisor_move(&mut supervisor),
        );
        assert_eq!(z_task_join(z_task_move(&mut task)), Z_OK);
        close(session);
    }
}

/// An open the process has no addresses left for is refused for want of memory and told of in the
/// log by the bytes it asked for, the sessions open before it go on, and the addresses a close gives
/// back open the next. The process is bounded to the addresses of one session more
/// (`RLIMIT_AS`), as one of 32-bit addresses is by the width. Turned red by a refusal of another
/// code or with no record, by one that keeps what it took, or by one that ends a session beside it.
#[cfg(all(
    target_os = "linux",
    feature = "link-tcp",
    feature = "app-transport",
    feature = "query",
    feature = "queryable"
))]
#[test]
fn an_open_with_no_addresses_left_is_refused_and_the_sessions_before_it_go_on() {
    use pipe_pair::{declare_subscriber, payload, sample_closure, Counts, DATA_KEY};
    use std::sync::atomic::Ordering;
    let _program = crate::programs::admit();
    // A process of the test's own, which alone the bound is set for.
    if enter_network(
        "multicast-loopback",
        &libtest_name!(an_open_with_no_addresses_left_is_refused_and_the_sessions_before_it_go_on),
        &[],
    ) == NetworkRun::RanInChild
    {
        return;
    }
    let _alone = alone();
    #[cfg(feature = "log-sink")]
    tell_log();
    let joined = Joined::open();
    let (start, end) = joined.listener.reservation.expect("the listener's block");
    let block = end - start;
    println!("region-pages: a session of {block} bytes of addresses");
    bound_addresses(Some(mapped_bytes() + block + block / 2));
    let (first, more) = open_listener(7450);
    assert_eq!(first, Z_OK, "the addresses of one session are left");
    let (past, _) = open_listener(7451);
    assert_eq!(past, wz_capi_pico::result::Z_ERR_SYSTEM_OUT_OF_MEMORY);
    #[cfg(feature = "log-sink")]
    assert_told("z_open: the system gave no ");
    let counts = std::sync::Arc::new(Counts::default());
    // SAFETY: the handles are this test's, made and used on this thread; the subscriber is left to
    // its session, which ends it.
    unsafe {
        let mut closure = sample_closure(&counts);
        let mut subscriber = std::mem::zeroed();
        assert_eq!(
            declare_subscriber(
                &joined.dialler.session,
                DATA_KEY,
                &mut closure,
                &mut subscriber
            ),
            Z_OK
        );
        at_rest();
        let mut bytes = payload();
        assert_eq!(
            wz_capi_pico::z_put(
                wz_capi_pico::z_session_loan(&joined.listener.session),
                wz_capi_pico::z_view_keyexpr_loan(&view(DATA_KEY)),
                wz_capi_pico::z_bytes_move(&mut bytes),
                std::ptr::null(),
            ),
            Z_OK
        );
        until("the put to be heard", || {
            counts.heard.load(Ordering::SeqCst) == 1
        });
        close(more);
        let (again, more) = open_listener(7452);
        assert_eq!(again, Z_OK, "the refused open and the close gave all back");
        close(more);
    }
    joined.close();
}

/// The parts `zext_session_get_memory_row` states that lie outside the block of a session whose
/// tables are placed at its open.
#[cfg(all(target_os = "linux", feature = "link-tcp", feature = "session-memory"))]
const OUTSIDE_THE_BLOCK: &[&str] = &[
    "program link queues",
    "process supervisor",
    "message catalog entries",
    "stream supervisor rows",
    "e2e receiver sender slots",
    "instance keyer fields",
    "instance keyer instances",
];

/// The rows of the memory door that lie in a session's one block add up to the pages its open
/// mapped for it, for a listener and for the session that dials it: the host is asked how much
/// was mapped, so a row priced off anything but the layout the open reserved by is found here. Turned red by a row left out, counted twice or priced by
/// another table's row.
#[cfg(all(target_os = "linux", feature = "link-tcp", feature = "session-memory"))]
#[test]
fn the_session_memory_door_states_the_bytes_the_open_mapped() {
    let _program = crate::programs::admit();
    // A port of the test's own network, which no other process has: not the network a lane runs its
    // tests in, which they share.
    if enter_network(
        "multicast-loopback",
        &libtest_name!(the_session_memory_door_states_the_bytes_the_open_mapped),
        &[],
    ) == NetworkRun::RanInChild
    {
        return;
    }
    let endpoint = "tcp/127.0.0.1:7447";
    let _alone = alone();
    // SAFETY (every unsafe call below): the handles are this test's, made and used on this thread.
    let listener = unsafe { open_read(|| config(c"peer", Z_CONFIG_LISTEN_KEY, endpoint)) };
    let dialler = unsafe { open_read(|| config(c"client", Z_CONFIG_CONNECT_KEY, endpoint)) };
    for (opened, which) in [(&listener, "the listener"), (&dialler, "the dialler")] {
        let (held, rows) = stated(&opened.session);
        assert!(held.total_bytes > 0, "{which} states its memory");
        let (start, end) = opened
            .reservation
            .expect("an open maps its session's block");
        let block: usize = rows
            .iter()
            .filter(|(part, _, _)| !OUTSIDE_THE_BLOCK.contains(&part.as_str()))
            .map(|(_, _, row)| row.total_bytes)
            .sum();
        assert_eq!(
            block.next_multiple_of(PAGE),
            end - start,
            "{which}: the rows of its block against the block"
        );
    }
    unsafe {
        close(dialler.session);
        close(listener.session);
    }
}

/// A range mapped between two reads is found whole, a range that grew is found by its new part
/// alone, and a range that was there already is not found. Turned red by a range read again as
/// mapped, or a grown range found from its old start.
#[test]
fn what_was_mapped_between_two_reads_is_found_by_its_new_parts() {
    let _program = crate::programs::admit();
    let before = [(0x1000, 0x3000), (0x8000, 0x9000)];
    let after = [(0x1000, 0x3000), (0x5000, 0x7000), (0x8000, 0xb000)];
    assert_eq!(added(&before, &after), [(0x5000, 0x7000), (0x9000, 0xb000)]);
    assert!(added(&after, &after).is_empty(), "nothing new");
}

/// What a step mapped is found apart from the stack it mapped, and the other way round, also where
/// the kernel joined the two into one range. Turned red by a stack taken for a reservation, a
/// smaller range for the largest, a joined range given whole to either, or the room an allocator
/// keeps taken for a reservation.
#[test]
fn a_stack_and_a_reservation_mapped_together_are_told_apart() {
    let _program = crate::programs::admit();
    let before = "1000-3000 rw-p 00000000 00:00 0\n";
    let after = "1000-3000 rw-p 00000000 00:00 0\n\
                 5000-6000 rw-p 00000000 00:00 0\n\
                 8000-c000 rw-p 00000000 00:00 0\n\
                 20000-21000 ---p 00000000 00:00 0\n\
                 21000-31000 rw-p 00000000 00:00 0\n";
    assert_eq!(
        mapped_between(before, after, 0x10000),
        [Some((0x21000, 0x31000)), Some((0x8000, 0xc000))]
    );
    assert_eq!(
        mapped_between(before, after, 0x8000),
        [Some((0x21000, 0x29000)), Some((0x29000, 0x31000))],
        "the range behind the guard holds a stack and what lies above it"
    );
    assert_eq!(mapped_between(after, after, 0x10000), [None, None]);
    let kept = format!("{after}40000-90000 ---p 00000000 00:00 0\n");
    assert_eq!(
        mapped_between(before, &kept, 0x10000),
        [Some((0x21000, 0x31000)), Some((0x8000, 0xc000))],
        "room that grants no access is no reservation, however large"
    );
}

/// The size of a thread's stack is the soft limit, and a process without one states none. Turned
/// red by the hard limit read in its place.
#[test]
fn a_threads_stack_is_the_soft_limit_of_the_process() {
    let _program = crate::programs::admit();
    let head = "Limit                     Soft Limit           Hard Limit           Units\n";
    let of = |soft: &str| {
        format!("{head}Max stack size            {soft}              unlimited            bytes\n")
    };
    assert_eq!(thread_stack(&of("8388608")), Some(8_388_608));
    assert_eq!(thread_stack(&of("unlimited")), None);
    assert_eq!(thread_stack(head), None);
}

/// The held pages are read as runs by page index. Turned red by a run that ends a page early or
/// late, or by a run of one written as a range.
#[test]
fn held_pages_are_read_as_runs() {
    let _program = crate::programs::admit();
    assert_eq!(
        held_runs(&[true, true, false, true, false, false, true, true, true]),
        "0-1,3,6-8"
    );
    assert_eq!(held_runs(&[false, false]), "");
}

/// The held pages past the body are counted, and a single page left unwritten inside it does not end
/// it, nor does a longer part before the state's last page: the pages before that part are counted
/// apart. Turned red by a count that takes the body's own pages, that ends it at the first page not
/// held or inside the state, or that carries it over two past the state.
#[cfg(all(
    target_os = "linux",
    feature = "link-tcp",
    feature = "app-transport",
    feature = "query",
    feature = "queryable",
    not(feature = "gossip")
))]
#[test]
fn the_pages_held_apart_from_the_first_run_are_counted() {
    let _program = crate::programs::admit();
    let read = |pages: &[usize], state: usize| {
        let mut present = [false; 16];
        for &page in pages {
            present[page] = true;
        }
        (pages_apart(&present, state), pages_ahead(&present, state))
    };
    let held = |pages: &[usize]| read(pages, 0).0;
    assert_eq!(held(&[]), 0);
    assert_eq!(held(&[0, 1, 2]), 0);
    assert_eq!(
        held(&[0, 1, 3, 4]),
        0,
        "one page inside the body is not held"
    );
    assert_eq!(held(&[0, 1, 4]), 1, "two are its end");
    assert_eq!(held(&[0, 1, 4, 5, 9]), 3, "each page past it is one");
    let state = 5 * PAGE;
    assert_eq!(
        read(&[0, 1, 4, 5, 9], state),
        (1, 2),
        "the state's last page is the body's, and two pages lie before what nothing wrote"
    );
    assert_eq!(read(&[0, 4, 5, 9], state), (1, 1));
    assert_eq!(
        read(&[0, 1, 3, 4, 7], state),
        (1, 0),
        "a body of no such part holds none before one"
    );
    assert_eq!(
        read(&[0, 1, 4, 5, 9], state + 1),
        (1, 2),
        "a state one byte longer ends on the next page, held here"
    );
}

/// A range behind a mapping that grants no access is a stack, and one behind any other mapping or
/// none is not. Turned red by a guard read off another mapping's start, or off its permissions.
#[test]
fn a_range_behind_a_guard_is_a_stack() {
    let _program = crate::programs::admit();
    let maps = "1000-2000 ---p 0 0:0 0\n2000-4000 rw-p 0 0:0 0\n4000-5000 rw-p 0 0:0 0\n";
    assert!(behind_a_guard(maps, 0x2000));
    assert!(
        !behind_a_guard(maps, 0x4000),
        "behind a mapping that grants access"
    );
    assert!(!behind_a_guard(maps, 0x1000), "behind nothing");
}

/// The lines of `/proc/self/maps` are read as ranges, and a line that is no range is passed over.
/// Turned red by a range read in decimal or with its ends swapped.
#[test]
fn the_maps_lines_are_read_as_ranges() {
    let _program = crate::programs::admit();
    let maps = "7f00a000-7f00c000 rw-p 00000000 00:00 0\nnot a mapping\n10-20 r--p 0 0:0 0 [x]\n";
    assert_eq!(ranges(maps), [(0x7f00_a000, 0x7f00_c000), (0x10, 0x20)]);
}

/// The `Rss` read is the one of the mapping that holds the address, not of the one before it.
/// Turned red by a read of the first `Rss` line.
#[test]
fn the_rss_read_is_the_mappings_that_holds_the_address() {
    let _program = crate::programs::admit();
    let smaps = "1000-2000 rw-p 0 0:0 0\nSize: 4 kB\nRss: 4 kB\n\
                 5000-9000 rw-p 0 0:0 0\nSize: 16 kB\nRss: 8 kB\n";
    assert_eq!(vma_rss_kib(smaps, 0x6000), Some(8));
    assert_eq!(vma_rss_kib(smaps, 0x1000), Some(4));
    assert_eq!(vma_rss_kib(smaps, 0x3000), None, "no mapping holds it");
    assert_eq!(
        vm_hwm_kib("Name: x\nVmHWM:\t  1234 kB\nVmRSS: 1 kB\n"),
        Some(1234)
    );
}

/// The written pages are read off the rolled-up map's `Anonymous` line and no other. Turned red
/// by a read of `Rss` or of the first number of the file.
#[test]
fn the_written_pages_are_the_rolled_up_maps_anonymous() {
    let _program = crate::programs::admit();
    let rollup = "00400000-7fff [rollup]\nRss: 900 kB\nPss: 800 kB\nAnonymous:\t  412 kB\n";
    assert_eq!(anonymous_kib(rollup), Some(412));
    assert_eq!(anonymous_kib("Rss: 900 kB\n"), None, "no anonymous line");
}

/// A thread that waits is read with the times it began to, and one that runs, or ran out of its
/// turn, is not at rest. Turned red by a count read of the turns taken from a thread, or by a thread
/// that can run read as one that waits.
#[test]
fn a_thread_that_waits_is_read_with_its_switches() {
    let _program = crate::programs::admit();
    let status = |state: &str| {
        format!(
            "Name:\tread\nState:\t{state}\nvoluntary_ctxt_switches:\t41\nnonvoluntary_ctxt_switches:\t7\n"
        )
    };
    assert_eq!(waits(&status("S")), Some(41));
    for state in ["R", "D", "Z"] {
        assert_eq!(waits(&status(state)), None, "{state}");
    }
}

/// The bytes not zero are read as spans, two closer than the gap joined. Turned red by a span
/// that ends past its last byte not zero, or by two spans the gap holds left apart.
#[test]
fn the_bytes_not_zero_are_read_as_spans() {
    let _program = crate::programs::admit();
    let mut bytes = vec![0u8; 64];
    for at in [3, 4, 10, 40, 63] {
        bytes[at] = 1;
    }
    assert_eq!(nonzero_spans(&bytes, 8), [(3, 10), (40, 40), (63, 63)]);
    assert_eq!(
        nonzero_spans(&bytes, 0),
        [(3, 3), (4, 4), (10, 10), (40, 40), (63, 63)]
    );
    assert!(nonzero_spans(&[0; 8], 8).is_empty());
}

/// The bytes written are summed and listed by page, and a page of none is listed with none.
/// Turned red by a sum of another column or a page listed by its bytes in place of its index.
#[cfg(all(target_os = "linux", feature = "link-tcp"))]
#[test]
fn the_written_bytes_are_listed_by_page() {
    let _program = crate::programs::admit();
    assert_eq!(
        written_runs(&[(0, 12), (3, 0), (9, 4096)]),
        (4108, String::from("0:12,3:0,9:4096"))
    );
    assert_eq!(written_runs(&[]), (0, String::new()));
}

/// Of the pages a block holds, the bytes not zero are counted on the page they lie on. Turned red
/// by a count of a page's zero bytes, or of a byte on the page after it.
#[cfg(all(target_os = "linux", feature = "link-tcp"))]
#[test]
fn the_bytes_a_block_wrote_are_counted_on_their_page() {
    let _program = crate::programs::admit();
    let mut block = vec![0u8; 4 * PAGE];
    let first = (block.as_ptr() as usize).div_ceil(PAGE) * PAGE - block.as_ptr() as usize;
    block[first] = 1;
    block[first + 7] = 2;
    block[first + PAGE + 1] = 3;
    let start = block.as_ptr() as usize + first;
    let written = written_bytes(start, start + 2 * PAGE);
    assert_eq!(written.iter().find(|(page, _)| *page == 0), Some(&(0, 2)));
    assert_eq!(written.iter().find(|(page, _)| *page == 1), Some(&(1, 1)));
}

/// The spans of a block's pages are read by offset from its start, each page's apart. Turned red
/// by a span read off a page's own offset in place of the block's, or by a page not held read.
#[cfg(all(target_os = "linux", feature = "link-tcp"))]
#[test]
fn the_spans_of_a_blocks_pages_are_read_by_offset() {
    let _program = crate::programs::admit();
    let mut block = vec![0u8; 4 * PAGE];
    let first = (block.as_ptr() as usize).div_ceil(PAGE) * PAGE - block.as_ptr() as usize;
    block[first + 5] = 1;
    block[first + 9] = 1;
    block[first + PAGE + 2] = 1;
    let start = block.as_ptr() as usize + first;
    assert_eq!(
        written_spans(start, start + 2 * PAGE, 8),
        [(5, 9), (PAGE + 2, PAGE + 2)]
    );
}

/// The present bit is read off the page map: a block whose pages this test wrote has each of
/// them present. Turned red by a read of another bit, or of entries off the block's pages.
#[cfg(all(target_os = "linux", feature = "link-tcp"))]
#[test]
fn the_pages_a_block_wrote_are_read_present() {
    let _program = crate::programs::admit();
    let mut block = vec![0u8; 16 * PAGE];
    for page in [0, 5, 15] {
        block[page * PAGE] = 1;
    }
    let start = block.as_ptr() as usize;
    let first = start.div_ceil(PAGE) * PAGE;
    let present = resident_pages(first, first + 8 * PAGE);
    assert!(present >= 1, "a page written within the range is present");
    assert!(present <= 8, "no page outside the range is read");
    assert_eq!(block[5 * PAGE], 1);
}
