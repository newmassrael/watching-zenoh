// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The model checker of a build with the `model` feature: a scenario of threads is run under
//! every schedule of them up to a bound, one schedule after another, and a deadlock, a panic or a
//! schedule the scenario does not reproduce fails the search instead of hanging it or passing by
//! luck. A crate's tests turn the feature on (a dev-dependency on this crate with it), so no
//! library a program links carries it.
//!
//! The threads of a model's run are the host's own threads, each with its stack and its
//! thread-locals, but only one of them runs at a time: each waits for its turn at every point where
//! it could let another thread run, and the checker says whose turn comes next. The points are this
//! crate's synchronisations (each take and release of a lock, a park and an unpark, a notification,
//! a wait on a word, a sleep, a thread's start and end), so the order of the steps between two of
//! them, which another thread cannot see, is never searched: the systematic testing of CHESS
//! (Musuvathi, Qadeer, Ball, Basler, Nainar and Neamtiu, "Finding and reproducing heisenbugs in
//! concurrent programs", OSDI 2008). The search is a depth-first walk of the choices of thread,
//! each run replaying the choices of the one before up to the last it can change, and it bounds
//! how many times a run switches away from a thread that could go on ([`PREEMPTIONS`]): iterative
//! context bounding (Musuvathi and Qadeer, PLDI 2007), whose bound of two reached the faults of
//! threads its authors found in practice.
//!
//! Where the bounded search is too wide to run whole, a search may also sample schedules of any
//! depth by the randomized scheduler of PCT (Burckhardt, Kothari, Musuvathi and Nagarakatte, "A
//! randomized scheduler with probabilistic guarantees of finding bugs", ASPLOS 2010): each thread
//! is given a random priority and the highest that could go on runs, and at `depth - 1` decisions
//! drawn at random the thread that reaches one drops below every other, so a fault that needs
//! `depth` orderings of steps to be taken is met by each run with a probability its paper bounds
//! from below ([`Sampled`]). The draws are a seeded generator's, so the runs a seed makes are the
//! same on every host and a failure names the seed and the run that reproduce it.
//!
//! Every wait of a thread of a run is the model's (this crate's waits on a word, its sleeps and its
//! joins), and so is its clock: the clock moves only when every thread of the run sleeps, and then to
//! the earliest deadline one of them sleeps to, waking each thread that sleeps to it. A timed wait
//! ends at its deadline exactly, no thread is overtaken by the clock while it runs, and every
//! schedule reads the same times, as a discrete-event simulation does. With every thread asleep and
//! no deadline left, the run is a deadlock, and says which thread sleeps on what.
//!
//! The atomic types of `crate::atomic` are the model's too. Each load, store and read-modify-write
//! of one on a thread of a run is a point, and the model keeps the stores of each location in their
//! modification order with each store's thread and that thread's vector clock, as the model
//! checkers of the C11 memory model do (CDSChecker: Norris and Demsky, OOPSLA 2013; `loom`). A load
//! may read any store of its location not hidden from it: one is hidden when a later store of the
//! location happens before the load, when the loading thread already read or wrote a later one
//! (coherence), or, for a `SeqCst` load, when a later `SeqCst` store precedes it in the one order
//! of the run. Which store it reads is a choice the search makes as it makes the choice of thread,
//! the latest first, and an older one counts against the bound as a preemption does: a context
//! bound of threads whose views of the memory differ, as of their steps (Abdulla, Arora, Atig and
//! Krishna, "Verification of programs under the release-acquire semantics", PLDI 2019, bounds the
//! same switches of view). A read-modify-write reads the latest store. A store that releases carries its
//! thread's clock, and an acquiring load that reads it joins that clock; a read-modify-write carries
//! on the release of the store it read (a release sequence). A release fence makes the stores its
//! thread makes after it release its clock at the fence, and an acquire fence joins the releases of
//! the stores its thread read before it. A `SeqCst` fence joins what the thread of every `SeqCst`
//! fence and store before it in the run had done by then, a little more order than it has.
//!
//! The words this crate's own synchronisations are made of (`crate::word`) carry their releases by
//! the same rules, so a lock orders one holder before the next and not a thread that only found it
//! held, a wake orders what its own word does, and a sleep orders nothing. A thread starts with the
//! clock of the one that started it, and the one that joins it joins its clock. So a fault that
//! mixes a lock with the atomics it does not order is one the search reaches.
//!
//! A thread that is not a thread of a run (every thread of a test that does not call [`check`])
//! waits, wakes and reads the clock through the host, as in a build without the feature. A run's
//! threads must not wait on a thread outside it: such a wait is a deadlock to the model, but for
//! that of a lock of the process's, which a thread outside may hold as one of the run takes it. A
//! lock's word is at any time the run's or the outside's, whole: a thread of the run that finds it
//! held from outside reads it on the host's time until it is free, which is no step of the
//! schedule, and a thread outside that finds it the run's reads it the same way and marks nothing
//! in it. One search runs at a time in a process.
//!
//! A run that failed leaves no lock of the process's taken: each of its threads goes on outside
//! the model until it has let go of the locks it holds or waits for, and then waits for good. A
//! lock whose holder then waits for another thread of the run stays with it, and a thread that
//! comes to take it later fails with what failed that run instead of waiting for good.

extern crate std;

use core::cell::Cell;
use core::ffi::c_void;
#[cfg(feature = "std-thread")]
use core::marker::PhantomData;
use core::panic::AssertUnwindSafe;
use core::sync::atomic::{AtomicU64, Ordering};
use core::time::Duration;
use std::boxed::Box;
use std::collections::BTreeMap;
use std::format;
use std::string::{String, ToString};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::vec::Vec;

use super::host;

/// How many times a run may switch away from a thread that could go on, unless the search says
/// otherwise ([`Search`]).
pub const PREEMPTIONS: usize = 2;

/// How many runs a search may make, unless it says otherwise ([`Search`]): a search that needs
/// more fails, so a search is never cut short without saying so.
pub const RUNS: usize = 100_000;

/// The most points one run may pass: a run that passes more has a thread that never sleeps, which
/// waits by reading the clock until it moves, and in the model it never does.
const POINTS: usize = 1 << 20;

/// How long of the host's time the thread whose turn it is may run without reaching a point of the
/// model, or a run may pass points with the model's clock standing still, before the run fails,
/// unless the search says otherwise ([`Search`]): a thread that waits on what the model does not
/// see (a lock, a sleep or a socket of the host's) would otherwise hang the search, in one wait
/// longer than this or again and again in shorter ones between which it reaches a point, and no
/// run of a test goes this long before every thread of it waits on the model.
pub const STUCK: Duration = Duration::from_secs(60);

/// The stack of each thread of a run: the host's default for a thread a program starts.
const STACK_BYTES: usize = 2 << 20;

/// Where the model's clock starts, in nanoseconds: a reading of zero is one a caller may keep for
/// "never".
const START_NS: u64 = 1_000_000_000;

/// The date the model's wall clock reads at the start of each run, in seconds since the Unix
/// epoch: 2026-01-01T00:00:00Z.
const WALL_START_SECS: u64 = 1_767_225_600;

/// What a search may do: how many preemptions a run may make and how many runs the search may.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Search {
    /// The most times a run switches away from a thread that could go on, or lets a load read a
    /// store older than the latest: a load made before the other threads' stores overtook it, which
    /// is a preemption of its thread that only its memory sees.
    pub preemptions: usize,
    /// The most runs; a search that needs more fails.
    pub runs: usize,
    /// How long of the host's time a thread may run between two points, or the run's threads pass
    /// points with the model's clock standing still, before the run fails.
    pub stuck: Duration,
    /// The schedules sampled once the bounded search has ended, if any.
    pub sampled: Option<Sampled>,
    /// Whether the bounded search runs: a scenario whose runs are long, with many threads woken
    /// at one deadline, has more schedules within any bound than a search can make, and is
    /// searched by its sampled runs alone.
    pub bounded: bool,
}

impl Default for Search {
    fn default() -> Self {
        Self {
            preemptions: PREEMPTIONS,
            runs: RUNS,
            stuck: STUCK,
            sampled: None,
            bounded: true,
        }
    }
}

/// Schedules drawn by PCT's priorities: `runs` runs, the n-th from the generator seeded with
/// `seed` and n, each with `depth - 1` changes of priority. A fault that `depth` orderings of
/// steps bring about is met by each run with a probability of at least `1 / (t * k^(depth - 1))`
/// for `t` threads and `k` decisions in a run, whatever the program; in practice far more often.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Sampled {
    /// What the generator of every run is seeded from.
    pub seed: u64,
    /// How many runs are drawn.
    pub runs: usize,
    /// How many orderings a fault met with the bound above may need: at least one.
    pub depth: usize,
}

/// The step of SplitMix64 (Steele, Lea and Flood, OOPSLA 2014): the next draw of `state`.
fn split_mix(state: &mut u64) -> u64 {
    *state = state.wrapping_add(0x9e37_79b9_7f4a_7c15);
    let mut z = *state;
    z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    z ^ (z >> 31)
}

/// The priorities of one run of PCT: every thread's, the highest that could go on chosen at each
/// decision.
struct Priorities {
    state: u64,
    depth: u64,
    /// Each thread's by its place: at least `depth` until it drops.
    of: Vec<u64>,
    /// The decisions, by their index in the run, at which the thread that reached them drops: the
    /// i-th listed to the priority i + 1, below every priority a thread is given.
    changes: Vec<usize>,
}

impl Priorities {
    /// The priorities of a run seeded with `seed`, its changes drawn among `decisions` decisions.
    fn new(seed: u64, depth: usize, decisions: usize) -> Self {
        let mut priorities = Self {
            state: seed,
            depth: u64::try_from(depth.max(1)).unwrap_or(u64::MAX),
            of: Vec::new(),
            changes: Vec::new(),
        };
        let span = u64::try_from(decisions.max(1)).unwrap_or(u64::MAX);
        for _ in 1..depth {
            let at = split_mix(&mut priorities.state) % span;
            priorities
                .changes
                .push(usize::try_from(at).unwrap_or(usize::MAX));
        }
        priorities
    }

    /// A priority for a thread that starts: drawn above every one a change gives.
    fn add(&mut self) {
        let drawn = split_mix(&mut self.state) >> 24;
        self.of.push(self.depth.saturating_add(drawn));
    }

    /// The option to run at the run's decision `at`, which `reaching` reached.
    fn pick(&mut self, options: &[usize], at: usize, reaching: usize) -> usize {
        for (index, change) in self.changes.iter().enumerate() {
            if *change == at {
                if let Some(priority) = self.of.get_mut(reaching) {
                    *priority = u64::try_from(index + 1).unwrap_or(0);
                }
            }
        }
        options
            .iter()
            .enumerate()
            .max_by_key(|(_, place)| {
                (
                    self.of.get(**place).copied().unwrap_or(0),
                    core::cmp::Reverse(**place),
                )
            })
            .map_or(0, |(option, _)| option)
    }
}

/// What a thread of a run sleeps on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Key {
    /// A word, by its address.
    Word(usize),
    /// The end of a thread of the run, by its place.
    End(usize),
    /// A sleep of a thread, by its place, which nothing wakes but its deadline.
    Sleep(usize),
}

/// A thread of a run.
#[derive(Clone, Copy, Debug)]
enum Status {
    /// It may run when its turn comes.
    Ready,
    /// Asleep on `on` until woken or until the clock reads its deadline; `since` orders the
    /// sleepers of one key, so a wake of one wakes the first to sleep.
    Asleep {
        on: Key,
        deadline_ns: Option<u64>,
        since: u64,
    },
    /// Its body has returned.
    Ended,
}

/// A point where more than one thread could run: the threads that could, the current one first
/// when it could go on, and the one chosen.
struct Decision {
    options: Vec<usize>,
    chosen: usize,
    /// The option that is no preemption, where the others are: the thread that reached the point,
    /// when it could go on, or the latest store of a location.
    continuing: Option<usize>,
    /// The preemptions the run made before this point.
    preemptions_before: usize,
}

/// How a run ended.
enum Outcome {
    /// Every thread's body returned.
    Done,
    /// A thread panicked, the threads deadlocked, or the run did not reproduce the one it replays.
    Failed(String),
}

/// One run of a scenario.
struct Run {
    id: u64,
    /// The run's threads by their place: the scenario's first, then each in the order it started.
    threads: Vec<Status>,
    /// The thread whose turn it is.
    current: usize,
    now_ns: u64,
    /// How often the run's threads read its clock as the host's ([`clock_reads`]).
    clock_reads: usize,
    next_since: u64,
    points: usize,
    preemptions: usize,
    /// The choice to make at each decision, with the threads the run it comes from could choose
    /// from there, which this run must offer too.
    replay: Vec<(usize, Vec<usize>)>,
    /// Where the run is one of PCT's: the choice at each decision, in place of the replay.
    priorities: Option<Priorities>,
    decisions: Vec<Decision>,
    outcome: Option<Outcome>,
    /// The generator a thread of the run draws the host's randomness from: the same bytes in
    /// every run, so a schedule replayed is the run it replays.
    entropy: u64,
    /// Each thread's vector clock, by its place: the atomic events of each thread it has
    /// synchronised with, counted by that thread.
    clocks: Vec<Vec<u64>>,
    /// The join of the clocks of the threads that made a `SeqCst` fence, each at its fence.
    seq_cst_fences: Vec<u64>,
    /// Each thread's count at its latest `SeqCst` store, by its place.
    seq_cst_stores: Vec<u64>,
    /// The stores of each atomic location the run reached, by its address.
    locations: BTreeMap<usize, Location>,
    /// Each thread's fences, by its place.
    fences: Vec<Fences>,
    /// The locks whose words are the run's now, by address: how many of its threads hold each or
    /// wait for it.
    locks: BTreeMap<usize, usize>,
    /// The one order the run's turns go in, where its scenario states it ([`in_one_order`]).
    order: Option<OneOrder>,
}

/// The one order a run's turns go in ([`in_one_order`]).
#[derive(Default)]
struct OneOrder {
    /// The threads that stood back, by their place, the first to have done it first, each with the
    /// time of the run's clock before which it does not go on at all.
    back: Vec<(usize, u64)>,
    /// The threads that are to stand back, each with the points it passes before and how long it
    /// then stands still.
    due: Vec<(usize, usize, u64)>,
}

impl OneOrder {
    /// The thread `reaching` reached a point at `now_ns`: where it passed those it was to, it
    /// stands back.
    fn reached(&mut self, reaching: usize, now_ns: u64) {
        let Some(at) = self.due.iter().position(|(place, ..)| *place == reaching) else {
            return;
        };
        match self.due.get_mut(at) {
            Some((_, points @ 1.., _)) => *points -= 1,
            Some((_, _, still_ns)) => {
                let until_ns = now_ns.saturating_add(*still_ns);
                self.due.remove(at);
                self.back.retain(|(place, _)| *place != reaching);
                self.back.push((reaching, until_ns));
            }
            None => {}
        }
    }

    /// Until when the thread at `place` stands still, if it does at `now_ns`.
    fn still_until(&self, place: usize, now_ns: u64) -> Option<u64> {
        let mut back = self.back.iter();
        let until = back.find_map(|(back, until)| (*back == place).then_some(*until))?;
        (until > now_ns).then_some(until)
    }

    /// The one of `options` whose turn it is.
    fn pick(&self, options: &[usize]) -> Option<usize> {
        let mut back = self.back.iter().map(|(place, _)| place);
        let ahead = options
            .iter()
            .find(|option| self.back.iter().all(|(place, _)| place != *option));
        ahead
            .or_else(|| back.find(|place| options.contains(place)))
            .copied()
    }
}

/// What a thread's fences order.
#[derive(Clone, Default)]
struct Fences {
    /// The thread's clock at its latest release fence: a store after it releases that clock, as
    /// a store that releases its own would.
    released: Option<Vec<u64>>,
    /// The releases of the stores the thread read without acquiring them, which its next acquire
    /// fence joins.
    pending: Vec<u64>,
}

/// Where every run's randomness starts.
const ENTROPY_SEED: u64 = 0x6d6f_6465_6c5f_7273;

impl Run {
    fn new(id: u64, replay: Vec<(usize, Vec<usize>)>, priorities: Option<Priorities>) -> Self {
        let mut priorities = priorities;
        if let Some(priorities) = priorities.as_mut() {
            priorities.add();
        }
        Self {
            id,
            priorities,
            threads: std::vec![Status::Ready],
            current: 0,
            entropy: ENTROPY_SEED,
            now_ns: START_NS,
            clock_reads: 0,
            next_since: 0,
            points: 0,
            preemptions: 0,
            replay,
            decisions: Vec::new(),
            outcome: None,
            clocks: std::vec![Vec::new()],
            seq_cst_fences: Vec::new(),
            seq_cst_stores: Vec::new(),
            locations: BTreeMap::new(),
            fences: Vec::new(),
            locks: BTreeMap::new(),
            order: None,
        }
    }

    /// A thread that starts, ready: its place. It starts with the clock of the thread that
    /// started it, whose turn it is.
    fn add_thread(&mut self) -> usize {
        self.threads.push(Status::Ready);
        let parent = self.clocks.get(self.current).cloned().unwrap_or_default();
        self.clocks.push(parent);
        if let Some(priorities) = self.priorities.as_mut() {
            priorities.add();
        }
        self.threads.len() - 1
    }

    /// Whether the run has started no thread past the scenario's own. There is nothing to choose then,
    /// and every step made so far happens before each step of a thread started later, which starts
    /// with its starter's clock: no load can read a store older than the latest of now, and no
    /// release or fence of now orders more than the start does. So the run keeps no history of its
    /// atomics while this holds, and a location's begins with what it holds at the first access after
    /// ([`Self::location`]).
    fn is_alone(&self) -> bool {
        self.threads.len() == 1
    }

    fn fail(&mut self, failure: String) {
        if self.outcome.is_none() {
            self.outcome = Some(Outcome::Failed(failure));
        }
    }

    fn ready(&self) -> Vec<usize> {
        self.threads
            .iter()
            .enumerate()
            .filter(|(_, status)| matches!(status, Status::Ready))
            .map(|(place, _)| place)
            .filter(|place| self.still_until(*place).is_none())
            .collect()
    }

    /// Until when the thread at `place` stands still in a run of one order, if it does now.
    fn still_until(&self, place: usize) -> Option<u64> {
        self.order.as_ref()?.still_until(place, self.now_ns)
    }

    /// Wake at most `most` threads asleep on `on`, the first to sleep first.
    fn wake(&mut self, on: Key, most: usize) {
        let mut asleep: Vec<(u64, usize)> = self
            .threads
            .iter()
            .enumerate()
            .filter_map(|(place, status)| match *status {
                Status::Asleep { on: key, since, .. } if key == on => Some((since, place)),
                _ => None,
            })
            .collect();
        asleep.sort_unstable();
        for (_, place) in asleep.into_iter().take(most) {
            if let Some(status) = self.threads.get_mut(place) {
                *status = Status::Ready;
            }
        }
    }

    /// Every thread sleeps or stands still: move the clock to the earliest deadline one sleeps to
    /// or stands still until, and wake each that sleeps to it. Whether it did either: a thread woken
    /// may stand still past its deadline, and its turn then comes as the clock moves once more.
    fn pass_time(&mut self) -> bool {
        let Some(next_ns) = self
            .threads
            .iter()
            .enumerate()
            .filter_map(|(place, status)| match *status {
                Status::Asleep { deadline_ns, .. } => deadline_ns,
                Status::Ready => self.still_until(place),
                Status::Ended => None,
            })
            .min()
        else {
            return false;
        };
        let mut passed = next_ns > self.now_ns;
        self.now_ns = self.now_ns.max(next_ns);
        let now_ns = self.now_ns;
        for status in &mut self.threads {
            if let Status::Asleep {
                deadline_ns: Some(deadline),
                ..
            } = *status
            {
                if deadline <= now_ns {
                    *status = Status::Ready;
                    passed = true;
                }
            }
        }
        passed
    }

    /// Whose turn comes next, made the current thread: `continuing` is the thread at the point
    /// when it could go on. `None` when the run is over: every thread ended, or it failed.
    ///
    /// A thread that `yields` waits by spinning on what another thread does: another ready thread
    /// is chosen where there is one, the clock first moved on to the earliest deadline where every
    /// other thread sleeps, and it goes on only where none is, which is no preemption. Without it a
    /// spin that a preemption left waiting on a thread the bound no longer lets run would spin for
    /// ever: the fair scheduling of Musuvathi and Qadeer ("Fair stateless model checking",
    /// PLDI 2008), in which a thread that yields gives way to the threads it waits on.
    fn choose(&mut self, continuing: Option<usize>, yields: bool) -> Option<usize> {
        self.points += 1;
        if self.points > POINTS {
            self.fail(format!(
                "a run passed {POINTS} points: a thread of it waits by reading the clock or a \
                 word until it moves instead of sleeping until it is woken or yielding \
                 (`crate::spin_loop`, `crate::yield_now`); the thread that passed the last \
                 one:\n{}",
                std::backtrace::Backtrace::force_capture()
            ));
            return None;
        }
        if self.is_alone() && !yields && self.order.is_none() && continuing.is_some() {
            return continuing;
        }
        let (reaching, now_ns) = (self.current, self.now_ns);
        if let Some(order) = self.order.as_mut() {
            order.reached(reaching, now_ns);
        }
        let mut options = self.ready();
        if let Some(me) = continuing.filter(|_| yields) {
            let others = |run: &Self| -> Vec<usize> {
                run.ready()
                    .into_iter()
                    .filter(|&other| other != me)
                    .collect()
            };
            let mut rest = others(self);
            while rest.is_empty() && self.pass_time() {
                rest = others(self);
            }
            if !rest.is_empty() {
                options = rest;
            }
        }
        while options.is_empty() && self.pass_time() {
            options = self.ready();
        }
        if options.is_empty() {
            if self
                .threads
                .iter()
                .all(|status| matches!(status, Status::Ended))
            {
                self.outcome.get_or_insert(Outcome::Done);
            } else {
                let failure = self.deadlock();
                self.fail(failure);
            }
            return None;
        }
        if let Some(at) = continuing.and_then(|me| options.iter().position(|&o| o == me)) {
            let me = options.remove(at);
            options.insert(0, me);
        }
        if let Some(next) = (self.order.as_ref()).and_then(|order| order.pick(&options)) {
            options = std::vec![next];
        }
        let chosen = if options.len() == 1 {
            0
        } else {
            let at = self.decisions.len();
            let reaching = self.current;
            let drawn = self
                .priorities
                .as_mut()
                .map(|priorities| priorities.pick(&options, at, reaching));
            let chosen = match (drawn, self.replay.get(at)) {
                (Some(chosen), _) => chosen,
                (None, Some((chosen, offered))) if *offered == options => *chosen,
                (None, Some((_, offered))) => {
                    let failure = format!(
                        "the scenario is not deterministic: at its choice {at} of thread a run \
                         could run threads {options:?} where the run it replays could run \
                         {offered:?}: something it reads differs between runs (a clock or a \
                         number of the host, a map's order, a value its first run made)"
                    );
                    self.fail(failure);
                    return None;
                }
                (None, None) => 0,
            };
            self.decisions.push(Decision {
                options: options.clone(),
                chosen,
                continuing: continuing.filter(|me| options.first() == Some(me)),
                preemptions_before: self.preemptions,
            });
            chosen
        };
        let next = *options.get(chosen)?;
        if continuing.is_some_and(|me| me != next && options.first() == Some(&me)) {
            self.preemptions += 1;
        }
        self.current = next;
        Some(next)
    }

    /// What a deadlock is: each thread and what it sleeps on.
    fn deadlock(&self) -> String {
        let mut text =
            String::from("deadlock: every thread of the run sleeps, none to a deadline:");
        for (place, status) in self.threads.iter().enumerate() {
            let thread = place + 1;
            match *status {
                Status::Asleep {
                    on: Key::Word(at), ..
                } => text.push_str(&format!(" thread {thread} on the word at {at:#x};")),
                Status::Asleep {
                    on: Key::End(other),
                    ..
                } => text.push_str(&format!(
                    " thread {thread} on the end of thread {};",
                    other + 1
                )),
                Status::Asleep {
                    on: Key::Sleep(_), ..
                } => text.push_str(&format!(" thread {thread} in a sleep;")),
                Status::Ended => text.push_str(&format!(" thread {thread} ended;")),
                Status::Ready => text.push_str(&format!(" thread {thread} ready;")),
            }
        }
        text
    }
}

/// The run under way, if one is.
static RUN: Mutex<Option<Run>> = Mutex::new(None);
/// What a thread of a run waits on for its turn, and the search for the run's end.
static TURN: Condvar = Condvar::new();
/// Held by a search for as long as it runs: one search at a time in a process.
static SEARCHES: Mutex<()> = Mutex::new(());
/// The number of the next run.
static NEXT_RUN: AtomicU64 = AtomicU64::new(1);

/// A thread of a run: the run's number and the thread's place in it.
#[derive(Clone, Copy, Debug)]
struct Member {
    run: u64,
    place: usize,
}

std::thread_local! {
    static ME: Cell<Option<Member>> = const { Cell::new(None) };
    /// How many locks the thread of a run holds or waits for.
    static IN_LOCKS: Cell<usize> = const { Cell::new(0) };
    /// The run that failed which the thread left, to let go of the locks it was in ([`leaves`]).
    static LEFT: Cell<Option<u64>> = const { Cell::new(None) };
}

/// A run that failed, for as long as the process goes on.
struct FailedRun {
    failure: String,
    ended: std::time::Instant,
    /// How long after its end a lock one of its threads is still in counts as kept for good
    /// ([`Search::stuck`]).
    stuck: Duration,
    /// [`Run::locks`], as its threads let go of them.
    locks: BTreeMap<usize, usize>,
}

/// The runs that failed, by number. Taken with [`RUN`] held.
static FAILED: Mutex<BTreeMap<u64, FailedRun>> = Mutex::new(BTreeMap::new());

fn failed_runs() -> MutexGuard<'static, BTreeMap<u64, FailedRun>> {
    FAILED.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The run whose thread the calling one is, or was until the run failed.
fn run_or_left() -> Option<u64> {
    member().map(|me| me.run).or_else(|| LEFT.with(Cell::get))
}

/// `change` made on the locks the threads of run `id` are in, whether it is under way or failed.
fn with_locks<R>(id: u64, change: impl FnOnce(&mut BTreeMap<usize, usize>) -> R) -> Option<R> {
    let mut guard = lock();
    if let Some(run) = guard.as_mut().filter(|run| run.id == id) {
        return Some(change(&mut run.locks));
    }
    failed_runs().get_mut(&id).map(|run| change(&mut run.locks))
}

/// The calling thread as a thread of a run, if it is one.
fn member() -> Option<Member> {
    ME.try_with(Cell::get).ok().flatten()
}

fn lock() -> MutexGuard<'static, Option<Run>> {
    RUN.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The run `me` is a thread of, while it is under way.
fn run_of(guard: &mut Option<Run>, me: Member) -> Option<&mut Run> {
    guard.as_mut().filter(|run| run.id == me.run)
}

/// The run `me` is a thread of, unless it is over.
fn run_under_way(guard: &mut Option<Run>, me: Member) -> Option<&mut Run> {
    run_of(guard, me).filter(|run| run.outcome.is_none())
}

/// Wait until it is `me`'s turn. A thread of a run that failed waits for good, since what it would
/// do next is not part of any schedule, but for one in a lock, which leaves the run first.
fn wait_turn(
    mut guard: MutexGuard<'static, Option<Run>>,
    me: Member,
) -> MutexGuard<'static, Option<Run>> {
    loop {
        match guard.as_ref().filter(|run| run.id == me.run) {
            Some(run) if run.outcome.is_none() => {
                if run.current == me.place {
                    return guard;
                }
            }
            _ => {
                if leaves() {
                    return guard;
                }
            }
        }
        guard = TURN.wait(guard).unwrap_or_else(PoisonError::into_inner);
    }
}

/// The calling thread's run failed: whether the thread goes on outside it, being in a lock that a
/// thread outside may need.
fn leaves() -> bool {
    if IN_LOCKS.with(Cell::get) == 0 {
        return false;
    }
    LEFT.with(|left| left.set(member().map(|me| me.run)));
    ME.with(|me| me.set(None));
    true
}

/// The calling thread is to take the lock whose word is at `address`, or to wait for it: whether
/// it is a thread of a run no other thread of which is in that lock, so that whoever holds it is
/// outside the run.
pub(crate) fn enter_lock(address: usize) -> bool {
    let Some(run) = run_or_left() else {
        return false;
    };
    IN_LOCKS.with(|locks| locks.set(locks.get() + 1));
    let first = with_locks(run, |locks| {
        let threads = locks.entry(address).or_default();
        *threads += 1;
        *threads == 1
    });
    member().is_some() && first == Some(true)
}

/// The calling thread let go of the lock whose word is at `address`, or gave up its take of it. One
/// that left its run, and is in no lock any more, waits for good.
pub(crate) fn leave_lock(address: usize) {
    let Some(run) = run_or_left() else {
        return;
    };
    let _ = with_locks(run, |locks| {
        if let Some(threads) = locks.get_mut(&address) {
            *threads -= 1;
            if *threads == 0 {
                locks.remove(&address);
            }
        }
    });
    let locks = IN_LOCKS.with(|locks| {
        locks.set(locks.get().saturating_sub(1));
        locks.get()
    });
    if member().is_none() && locks == 0 {
        wait_for_good();
    }
}

/// What `mark`, an exchange of the calling thread on the word at `address` of a lock it found held,
/// comes to: made at once by a thread of a run, and by a thread outside while no run has the lock.
/// `None`, nothing marked, where one has, or where a thread of a run that failed is still in it:
/// a sleep on such a lock could not say why it never ends ([`nap`]).
pub(crate) fn mark_lock<R>(address: usize, mark: impl FnOnce() -> R) -> Option<R> {
    if member().is_some() {
        return Some(mark());
    }
    // Held over the exchange, so no thread of a run enters the lock between the look and it.
    let guard = lock();
    if guard
        .as_ref()
        .is_some_and(|run| run.locks.contains_key(&address))
    {
        return None;
    }
    let outside = LEFT.with(Cell::get).is_none();
    if outside
        && failed_runs()
            .values()
            .any(|run| run.locks.contains_key(&address))
    {
        return None;
    }
    Some(mark())
}

/// A wait between two reads of the word at `address` of a lock the other side holds, on the host's
/// time: no point of the model. Fails the caller where a thread of a run that failed is in the lock
/// for good, with what failed the run: the caller's wait would be the only sign of it.
pub(crate) fn nap(address: usize) {
    std::thread::sleep(Duration::from_micros(20));
    if LEFT.with(Cell::get).is_some() {
        return;
    }
    let kept = {
        let _run = lock();
        failed_runs()
            .values()
            .find(|run| run.locks.contains_key(&address) && run.ended.elapsed() >= run.stuck)
            .map(|run| run.failure.clone())
    };
    if let Some(failure) = kept {
        // The take is given up, so the lock is not kept by the caller's run too.
        leave_lock(address);
        panic!(
            "the lock at {address:#x} is kept by a thread of an earlier run of the model that \
             failed: {failure}"
        );
    }
}

/// A point where the checker may run another thread of the calling thread's run. Nothing on a
/// thread that is not one.
pub(crate) fn point() {
    step(false);
}

/// A point where the calling thread of a run waits by spinning on what another does, and gives
/// way to the others (`Run::choose`). Nothing on a thread that is not one.
pub(crate) fn yield_point() {
    step(true);
}

fn step(yields: bool) {
    let Some(me) = member() else {
        return;
    };
    let mut guard = lock();
    if let Some(run) = run_under_way(&mut guard, me) {
        if run.choose(Some(me.place), yields) == Some(me.place) {
            return;
        }
        TURN.notify_all();
    }
    drop(wait_turn(guard, me));
}

/// Sleep `me` on `on` until woken or until the deadline `deadline` makes of the clock, unless
/// `still` says, under the run's lock, that it no longer has to: the wait of a word on its value
/// is atomic with every wake of it, as the host's wait on an address is.
fn sleep_on(
    me: Member,
    on: Key,
    deadline: impl FnOnce(u64) -> Option<u64>,
    still: impl FnOnce(&Run) -> bool,
) {
    let mut guard = lock();
    let Some(run) = run_under_way(&mut guard, me) else {
        drop(wait_turn(guard, me));
        return;
    };
    let deadline_ns = deadline(run.now_ns);
    if !still(run) || deadline_ns.is_some_and(|deadline| run.now_ns >= deadline) {
        return;
    }
    let since = run.next_since;
    run.next_since += 1;
    if let Some(status) = run.threads.get_mut(me.place) {
        *status = Status::Asleep {
            on,
            deadline_ns,
            since,
        };
    }
    let _ = run.choose(None, false);
    TURN.notify_all();
    drop(wait_turn(guard, me));
}

/// Sleep `me` until the thread of its run at `place` has ended, and join its clock: what the
/// thread did, its joiner's next step comes after.
fn sleep_until_ended(me: Member, place: usize) {
    sleep_on(
        me,
        Key::End(place),
        |_| None,
        |run| !matches!(run.threads.get(place), Some(Status::Ended) | None),
    );
    if member().is_none() {
        // The run failed, so the thread at `place` may never end, and its joiner must not go on as
        // if it had.
        wait_for_good();
    }
    if let Some(run) = run_of(&mut lock(), me) {
        run.join(me.place, place);
    }
}

/// Wake at most `most` threads of the calling thread's run asleep on `on`. A wake from a thread
/// outside a run wakes none of its threads: none of them sleeps on what one outside wakes, a lock
/// held outside being read and not slept on ([`enter_lock`]).
fn wake(on: Key, most: usize) {
    let Some(me) = member() else {
        return;
    };
    if let Some(run) = run_of(&mut lock(), me) {
        run.wake(on, most);
    }
}

/// The options of a choice of which store a load reads, as a decision lists them: apart from every
/// place of a thread, so a replay that offers one where the run it replays offered the other is a
/// run that is not deterministic.
const STORE_OPTION: usize = 1 << (usize::BITS - 1);

/// A store of an atomic location, in the location's modification order.
struct Store {
    value: u64,
    /// The thread that made it, by its place; `None` for the value the location held when the run
    /// first reached it, which every access happens after.
    thread: Option<usize>,
    /// The thread's count of its own atomic events at the store.
    stamp: u64,
    /// The clock an acquiring load that reads it joins: the storing thread's where the store
    /// releases, carried on by a read-modify-write of it.
    release: Option<Vec<u64>>,
}

/// An atomic location as a run knows it.
struct Location {
    stores: Vec<Store>,
    /// The latest store each thread has read or written, by its place: a thread reads none before
    /// it (coherence).
    seen: Vec<usize>,
    /// The latest `SeqCst` store.
    last_seq_cst: usize,
}

fn joined(into: &mut Vec<u64>, from: &[u64]) {
    if into.len() < from.len() {
        into.resize(from.len(), 0);
    }
    for (mine, theirs) in into.iter_mut().zip(from) {
        *mine = (*mine).max(*theirs);
    }
}

fn acquires(order: Ordering) -> bool {
    matches!(
        order,
        Ordering::Acquire | Ordering::AcqRel | Ordering::SeqCst
    )
}

fn releases(order: Ordering) -> bool {
    matches!(
        order,
        Ordering::Release | Ordering::AcqRel | Ordering::SeqCst
    )
}

impl Run {
    /// The thread at `place` joins the one at `ended`, which has ended.
    fn join(&mut self, place: usize, ended: usize) {
        let theirs = self.clocks.get(ended).cloned().unwrap_or_default();
        if let Some(clock) = self.clocks.get_mut(place) {
            joined(clock, &theirs);
        }
    }

    /// The fences of the thread at `place`.
    fn fences_of(&mut self, place: usize) -> &mut Fences {
        if self.fences.len() <= place {
            self.fences.resize(place + 1, Fences::default());
        }
        &mut self.fences[place]
    }

    /// What a store or read reads: an acquiring access joins it now, any other leaves it for the
    /// thread's next acquire fence.
    fn read_release(&mut self, place: usize, release: Option<&[u64]>, order: Ordering) {
        let Some(release) = release else {
            return;
        };
        if acquires(order) {
            if let Some(clock) = self.clocks.get_mut(place) {
                joined(clock, release);
            }
        } else {
            joined(&mut self.fences_of(place).pending, release);
        }
    }

    /// A fence of the thread at `place`: an acquire fence joins the releases its reads before
    /// it read, a release fence makes its stores after it release its clock, and a `SeqCst` fence
    /// does both, after every `SeqCst` fence and store before it.
    fn fence(&mut self, place: usize, order: Ordering) {
        if self.is_alone() {
            return;
        }
        self.tick(place);
        if acquires(order) {
            let pending = core::mem::take(&mut self.fences_of(place).pending);
            if let Some(clock) = self.clocks.get_mut(place) {
                joined(clock, &pending);
            }
        }
        if order == Ordering::SeqCst {
            if let Some(clock) = self.clocks.get_mut(place) {
                joined(clock, &self.seq_cst_fences);
                joined(clock, &self.seq_cst_stores);
                joined(&mut self.seq_cst_fences, clock);
            }
        }
        if releases(order) {
            let clock = self.clocks.get(place).cloned().unwrap_or_default();
            self.fences_of(place).released = Some(clock);
        }
    }

    /// The next atomic event of the thread at `place`: its count.
    fn tick(&mut self, place: usize) -> u64 {
        if self.clocks.len() <= place {
            self.clocks.resize(place + 1, Vec::new());
        }
        let clock = &mut self.clocks[place];
        if clock.len() <= place {
            clock.resize(place + 1, 0);
        }
        clock[place] += 1;
        clock[place]
    }

    /// Which of `count` stores a load reads, the latest first: a decision of the search, as a
    /// choice of thread is.
    fn choose_store(&mut self, count: usize) -> usize {
        // A run in one order is one schedule: each load reads the latest store.
        if count <= 1 || self.order.is_some() {
            return 0;
        }
        let at = self.decisions.len();
        let options: Vec<usize> = (0..count).map(|option| STORE_OPTION + option).collect();
        let chosen = match (self.priorities.as_mut(), self.replay.get(at)) {
            (Some(priorities), _) => {
                let span = u64::try_from(count).unwrap_or(u64::MAX);
                usize::try_from(split_mix(&mut priorities.state) % span).unwrap_or(0)
            }
            (None, Some((chosen, offered))) if *offered == options => *chosen,
            (None, Some((_, offered))) => {
                let failure = format!(
                    "the scenario is not deterministic: at its choice {at} a run could read one of                      {count} stores where the run it replays could choose {offered:?}: something                      it reads differs between runs (a clock or a number of the host, a map's                      order, a value its first run made)"
                );
                self.fail(failure);
                0
            }
            (None, None) => 0,
        };
        self.decisions.push(Decision {
            options,
            chosen,
            continuing: Some(STORE_OPTION),
            preemptions_before: self.preemptions,
        });
        self.preemptions += usize::from(chosen != 0);
        chosen
    }

    /// The location at `address`, its history started again from `latest` where its last store
    /// is not what the location holds: a value made at an address another one left, or written
    /// past the model.
    fn location(&mut self, address: usize, latest: u64) -> &mut Location {
        let stale = self
            .locations
            .get(&address)
            .is_none_or(|location| location.stores.last().map(|store| store.value) != Some(latest));
        if stale {
            self.locations.insert(
                address,
                Location {
                    stores: std::vec![Store {
                        value: latest,
                        thread: None,
                        stamp: 0,
                        release: None,
                    }],
                    seen: Vec::new(),
                    last_seq_cst: 0,
                },
            );
        }
        self.locations
            .get_mut(&address)
            .unwrap_or_else(|| unreachable!("the location was made above"))
    }

    /// The stores of the location at `address` a load of the thread at `place` may read: the first
    /// and the last of them, by their index in its modification order.
    fn readable(&self, place: usize, address: usize, order: Ordering) -> (usize, usize) {
        // What a load must not read past: what its thread happens after, and, for a `SeqCst`
        // load, what came before a `SeqCst` fence the run has made.
        let mut clock = self.clocks.get(place).cloned().unwrap_or_default();
        if order == Ordering::SeqCst {
            joined(&mut clock, &self.seq_cst_fences);
        }
        let location = &self.locations[&address];
        let mut first = location.seen.get(place).copied().unwrap_or(0);
        if order == Ordering::SeqCst {
            first = first.max(location.last_seq_cst);
        }
        let last = location.stores.len() - 1;
        if let Some(after) = location
            .stores
            .iter()
            .enumerate()
            .skip(first + 1)
            .rev()
            .find(|(_, store)| {
                store
                    .thread
                    .is_none_or(|thread| clock.get(thread).copied().unwrap_or(0) >= store.stamp)
            })
            .map(|(index, _)| index)
        {
            first = after;
        }
        (first, last)
    }

    /// The stores a load of the thread at `place` may read ([`Self::readable`]) that it can tell
    /// apart, the latest first: of neighbours with one value whose releases add the same to what
    /// the thread has joined, the later alone, as a load of either leaves the thread the same.
    fn told_apart(&self, place: usize, address: usize, order: Ordering) -> Vec<usize> {
        let (first, last) = self.readable(place, address, order);
        if first == last {
            return std::vec![last];
        }
        let base = if acquires(order) {
            self.clocks.get(place)
        } else {
            self.fences.get(place).map(|fences| &fences.pending)
        };
        let stores = &self.locations[&address].stores;
        let mut options: Vec<usize> = Vec::new();
        let mut before: Option<(u64, Vec<u64>)> = None;
        for index in (first..=last).rev() {
            let store = &stores[index];
            let mut joins = base.cloned().unwrap_or_default();
            if let Some(release) = &store.release {
                joined(&mut joins, release);
            }
            while joins.last() == Some(&0) {
                joins.pop();
            }
            let read = (store.value, joins);
            if before.as_ref() != Some(&read) {
                options.push(index);
                before = Some(read);
            }
        }
        options
    }

    /// A load of the thread at `place`: the value of the store it reads.
    fn load(&mut self, place: usize, address: usize, latest: u64, order: Ordering) -> u64 {
        assert!(
            !matches!(order, Ordering::Release | Ordering::AcqRel),
            "there is no such thing as a releasing load"
        );
        if self.is_alone() {
            return latest;
        }
        self.tick(place);
        self.location(address, latest);
        let options = self.told_apart(place, address, order);
        let chosen = self.choose_store(options.len());
        let read = options.get(chosen).copied().unwrap_or(0);
        let location = self.locations.get_mut(&address).expect("made above");
        if location.seen.len() <= place {
            location.seen.resize(place + 1, 0);
        }
        location.seen[place] = location.seen[place].max(read);
        let store = &location.stores[read];
        let (value, release) = (store.value, store.release.clone());
        self.read_release(place, release.as_deref(), order);
        value
    }

    /// What a store of the thread at `place` releases: the release it `carried` on, a
    /// read-modify-write's, joined by the thread's clock where the store releases and by its
    /// clock at the last release fence.
    fn released(
        &self,
        place: usize,
        order: Ordering,
        carried: Option<Vec<u64>>,
    ) -> Option<Vec<u64>> {
        let mut release = carried;
        if releases(order) {
            if let Some(clock) = self.clocks.get(place) {
                joined(release.get_or_insert_with(Vec::new), clock);
            }
        }
        if let Some(fenced) = self
            .fences
            .get(place)
            .and_then(|fences| fences.released.as_ref())
        {
            joined(release.get_or_insert_with(Vec::new), fenced);
        }
        release
    }

    /// Whether the thread at `place` may read of the word at `address` a store before its latest,
    /// `latest`, whose value `of` names: one no store it happens after hides.
    fn may_read(
        &mut self,
        place: usize,
        address: usize,
        latest: u64,
        of: impl Fn(u64) -> bool,
    ) -> bool {
        if self.is_alone() {
            return false;
        }
        self.location(address, latest);
        let (first, last) = self.readable(place, address, Ordering::Relaxed);
        let stores = &self.locations[&address].stores;
        (first..last).any(|index| stores.get(index).is_some_and(|store| of(store.value)))
    }

    /// A store of `value` by the thread at `place`, after every store of its location.
    fn store(
        &mut self,
        place: usize,
        address: usize,
        latest: u64,
        value: u64,
        order: Ordering,
        release: Option<Vec<u64>>,
    ) {
        if self.is_alone() {
            return;
        }
        let stamp = self.tick(place);
        let release = self.released(place, order, release);
        if order == Ordering::SeqCst {
            if self.seq_cst_stores.len() <= place {
                self.seq_cst_stores.resize(place + 1, 0);
            }
            self.seq_cst_stores[place] = stamp;
        }
        let location = self.location(address, latest);
        location.stores.push(Store {
            value,
            thread: Some(place),
            stamp,
            release,
        });
        let index = location.stores.len() - 1;
        if location.seen.len() <= place {
            location.seen.resize(place + 1, 0);
        }
        location.seen[place] = index;
        if order == Ordering::SeqCst {
            location.last_seq_cst = index;
        }
    }

    /// A read-modify-write of the thread at `place`: it reads the latest store, and writes `next`
    /// of it after it where `next` gives a value, `Ok` of the value read; `Err` of it where it
    /// gives none, a load under `failure`.
    fn read_modify_write(
        &mut self,
        place: usize,
        address: usize,
        latest: u64,
        next: impl FnOnce(u64) -> Option<u64>,
        success: Ordering,
        failure: Ordering,
    ) -> Result<u64, u64> {
        if self.is_alone() {
            return next(latest).map(|_| latest).ok_or(latest);
        }
        let location = self.location(address, latest);
        let index = location.stores.len() - 1;
        let (read, release) = {
            let store = &location.stores[index];
            (store.value, store.release.clone())
        };
        let written = next(read);
        let order = if written.is_some() { success } else { failure };
        self.read_release(place, release.as_deref(), order);
        match written {
            Some(value) => {
                self.store(place, address, latest, value, success, release);
                Ok(read)
            }
            None => {
                self.tick(place);
                let location = self.location(address, latest);
                if location.seen.len() <= place {
                    location.seen.resize(place + 1, 0);
                }
                location.seen[place] = index;
                Err(read)
            }
        }
    }
}

/// An atomic access of the calling thread of a run, made at its turn after a point where another
/// thread may run: what `access` made of the run and the thread's place. `None` on a thread of no
/// run, which makes the access as `core` does.
fn atomic_turn<R>(access: impl FnOnce(&mut Run, usize) -> R) -> Option<R> {
    let me = member()?;
    let mut guard = lock();
    let continues = run_of(&mut guard, me)?.choose(Some(me.place), false) == Some(me.place);
    if !continues {
        TURN.notify_all();
        guard = wait_turn(guard, me);
    }
    let run = run_of(&mut guard, me)?;
    Some(access(run, me.place))
}

/// A load of the location at `address`, whose latest store left `latest`: the value read, or
/// `None` on a thread of no run.
pub(crate) fn atomic_load(
    address: usize,
    latest: &dyn Fn() -> u64,
    order: Ordering,
) -> Option<u64> {
    atomic_turn(|run, place| run.load(place, address, latest(), order))
}

/// A store of `word` to the location at `address`, which `set` makes: `false` on a thread of no
/// run, which stores as `core` does.
pub(crate) fn atomic_store(
    address: usize,
    latest: &dyn Fn() -> u64,
    set: &dyn Fn(u64),
    word: u64,
    order: Ordering,
) -> bool {
    atomic_turn(|run, place| {
        run.store(place, address, latest(), word, order, None);
        set(word);
    })
    .is_some()
}

/// A read-modify-write of the location at `address`, the value `next` gives written by `set`:
/// `Ok` of the value read where it wrote, `Err` where `next` gave none; `None` on a thread of no
/// run.
pub(crate) fn atomic_rmw(
    address: usize,
    latest: &dyn Fn() -> u64,
    set: &dyn Fn(u64),
    next: impl FnOnce(u64) -> Option<u64>,
    success: Ordering,
    failure: Ordering,
) -> Option<Result<u64, u64>> {
    atomic_turn(|run, place| {
        let mut written = None;
        let read = run.read_modify_write(
            place,
            address,
            latest(),
            |old| {
                written = next(old);
                written
            },
            success,
            failure,
        );
        if let Some(word) = written {
            set(word);
        }
        read
    })
}

/// A fence of the calling thread of a run: `false` on a thread of no run, which fences as `core`
/// does.
pub(crate) fn atomic_fence(order: Ordering) -> bool {
    atomic_turn(|run, place| run.fence(place, order)).is_some()
}

/// The location at `address` is let go: a value made later there starts a history of its own.
pub(crate) fn atomic_forget(address: usize) {
    let Some(me) = member() else {
        return;
    };
    if let Some(run) = run_of(&mut lock(), me) {
        run.locations.remove(&address);
        run.locks.remove(&address);
    }
}

/// Run `access` on the calling thread's run and place. Nothing on a thread of no run.
fn in_run<R>(access: impl FnOnce(&mut Run, usize) -> R) -> Option<R> {
    let me = member()?;
    run_of(&mut lock(), me).map(|run| access(run, me.place))
}

/// The calling thread of a run read `value` of the word at `address` (`crate::word`).
pub(crate) fn word_read(address: usize, value: u64, order: Ordering) {
    let _ =
        in_run(|run, place| run.read_modify_write(place, address, value, |_| None, order, order));
}

/// The calling thread of a run stored `value` in the word at `address`, which held `old`.
pub(crate) fn word_written(address: usize, old: u64, value: u64, order: Ordering) {
    let _ = in_run(|run, place| run.store(place, address, old, value, order, None));
}

/// The calling thread of a run read `read` of the word at `address` and wrote `written`, in one
/// step.
pub(crate) fn word_exchanged(address: usize, read: u64, written: u64, order: Ordering) {
    let _ = in_run(|run, place| {
        run.read_modify_write(place, address, read, |_| Some(written), order, order)
    });
}

/// Whether the calling thread of a run reads of the word at `address`, whose latest store is
/// `latest`, an older one whose value `of` names: a choice of the search where it may. An exchange
/// that fails is a load, which may be stale.
pub(crate) fn word_read_stale(address: usize, latest: u64, of: impl Fn(u64) -> bool) -> bool {
    in_run(|run, place| run.may_read(place, address, latest, of) && run.choose_store(2) != 0)
        .unwrap_or(false)
}

fn word_key(word: &crate::word::AtomicU32) -> Key {
    Key::Word(core::ptr::from_ref(word) as usize)
}

/// The body of `me` has returned: wake its joiners and hand the turn on.
fn ended(me: Member) {
    let mut guard = lock();
    if let Some(run) = run_of(&mut guard, me) {
        if let Some(status) = run.threads.get_mut(me.place) {
            *status = Status::Ended;
        }
        run.wake(Key::End(me.place), usize::MAX);
        let _ = run.choose(None, false);
    }
    TURN.notify_all();
}

/// The body of `me` panicked: the run fails with what it said.
fn panicked(me: Member, payload: Box<dyn core::any::Any + Send>) {
    let said = payload
        .downcast_ref::<&str>()
        .map(|text| (*text).to_string())
        .or_else(|| payload.downcast_ref::<String>().cloned())
        .unwrap_or_else(|| String::from("a panic that said nothing"));
    let mut guard = lock();
    if let Some(run) = run_of(&mut guard, me) {
        run.fail(format!("thread {} panicked: {said}", me.place + 1));
    }
    TURN.notify_all();
}

/// Have a panic of a run's thread said as the run's, and by no hook that was there before: the run
/// fails with what it said ([`panicked`]), whichever test asked for the search.
fn say_panics_of_runs() {
    static SAID: std::sync::Once = std::sync::Once::new();
    SAID.call_once(|| {
        let before = std::panic::take_hook();
        std::panic::set_hook(Box::new(move |info| {
            if run_or_left().is_some() {
                std::eprintln!("a thread of a model's run {info}");
            } else {
                before(info);
            }
        }));
    });
}

/// Start the host thread of `me`, named `name` where one is given, which waits for its turn, runs
/// `body` and ends: the thread, or `None` where the host gave none.
fn start(
    me: Member,
    name: Option<String>,
    body: impl FnOnce() + Send + 'static,
) -> Option<std::thread::JoinHandle<()>> {
    say_panics_of_runs();
    let builder = std::thread::Builder::new().stack_size(STACK_BYTES);
    let builder = match name {
        Some(name) => builder.name(name),
        None => builder,
    };
    builder
        .spawn(move || {
            ME.with(|cell| cell.set(Some(me)));
            drop(wait_turn(lock(), me));
            match std::panic::catch_unwind(AssertUnwindSafe(body)) {
                Ok(()) => ended(me),
                Err(payload) => panicked(me, payload),
            }
            ME.with(|cell| cell.set(None));
        })
        .ok()
}

/// The pointer a thread's start hands it, which the record it points at keeps valid until the
/// thread has run (`crate::enter`'s contract).
struct Arg(*mut c_void);

// SAFETY: the record is reached from the started thread alone until it lets the record go
// (`crate::ThreadRecord`'s `Sync`), as a pointer a host's thread start hands over is.
unsafe impl Send for Arg {}

/// Start a thread of `me`'s run that calls `crate::enter` with `arg`, and let it run first if
/// the schedule says so: the thread and its number.
///
/// # Safety
/// `arg` is what `crate::enter` is to be called with, valid until it has run.
unsafe fn spawn_in_run(me: Member, arg: *mut c_void) -> Option<(usize, usize)> {
    let place = {
        let mut guard = lock();
        let run = run_of(&mut guard, me)?;
        run.add_thread()
    };
    let arg = Arg(arg);
    let started = start(Member { run: me.run, place }, None, move || {
        let arg = arg;
        // SAFETY: `arg` is what this thread was started for (the caller's contract).
        unsafe { crate::enter(arg.0) };
    })
    .is_some();
    if !started {
        if let Some(status) = run_of(&mut lock(), me).and_then(|run| run.threads.get_mut(place)) {
            *status = Status::Ended;
        }
        return None;
    }
    point();
    Some((place, place + 1))
}

/// Start `body` on a thread of `std`'s named `name` as a thread of the calling thread's run, and
/// let it run first if the schedule says so: the thread and its place, or the host's refusal of
/// one. `Err` hands `body` back on a thread of no run, which starts it as `std` does.
#[cfg(feature = "std-thread")]
pub(crate) fn spawn_named<F: FnOnce() + Send + 'static>(
    name: &str,
    body: F,
) -> Result<std::io::Result<(std::thread::JoinHandle<()>, usize)>, F> {
    let Some(me) = member() else {
        return Err(body);
    };
    let place = {
        let mut guard = lock();
        let Some(run) = run_of(&mut guard, me) else {
            return Err(body);
        };
        run.add_thread()
    };
    let Some(handle) = start(Member { run: me.run, place }, Some(name.to_string()), body) else {
        if let Some(status) = run_of(&mut lock(), me).and_then(|run| run.threads.get_mut(place)) {
            *status = Status::Ended;
        }
        return Ok(Err(std::io::Error::other("the host gave no thread")));
    };
    point();
    Ok(Ok((handle, place)))
}

/// Wait, on a thread of a run, until the thread of the run at `place` has ended: a sleep of the
/// model's that its end wakes. Nothing on a thread of no run.
#[cfg(feature = "std-thread")]
pub(crate) fn join_place(place: usize) {
    if let Some(me) = member() {
        sleep_until_ended(me, place);
    }
}

/// Whether the thread of the calling thread's run at `place` has ended, as the model says; `true`
/// once the run is over.
#[cfg(feature = "std-thread")]
pub(crate) fn place_ended(place: usize) -> bool {
    let Some(me) = member() else {
        return true;
    };
    run_of(&mut lock(), me)
        .is_none_or(|run| matches!(run.threads.get(place), Some(Status::Ended) | None))
}

/// What a run has come to: the points it passed, the choices it made and what its clock reads.
type Progress = (usize, usize, u64);

/// The guard against a run whose threads wait on what the model does not see: what it has come to
/// at each look, by the host's time since it began.
struct Watch {
    stuck: Duration,
    /// When the run was last seen to have moved, and to what.
    moved: (Duration, Option<Progress>),
    /// When its clock was last seen to have moved, and what it read. A point passed is no sign the
    /// run goes on, nor is a choice: threads that wait on the host in waits shorter than `stuck`,
    /// reaching points between them, pass points and choose between one another while they hold the
    /// turn of every thread that could end their waits. A run goes on where its clock moves, which it
    /// does once every thread waits on the model.
    ticked: (Duration, Option<u64>),
}

impl Watch {
    const fn new(stuck: Duration) -> Self {
        Self {
            stuck,
            moved: (Duration::ZERO, None),
            ticked: (Duration::ZERO, None),
        }
    }

    /// Look at the run `at` after it began: what the thread whose turn it is does that fails the
    /// run, if it does.
    fn look(&mut self, at: Duration, progress: Progress) -> Option<String> {
        let ms = self.stuck.as_millis();
        if Some(progress.2) != self.ticked.1 {
            self.ticked = (at, Some(progress.2));
        }
        if Some(progress) != self.moved.1 {
            self.moved = (at, Some(progress));
            return (at.saturating_sub(self.ticked.0) >= self.stuck).then(|| {
                format!(
                    "ran {ms} ms of the host's time reaching points of the model while the model's \
                     clock stood still: its threads wait again and again, each wait shorter than \
                     that, on what the model does not see (a poll, a sleep or a lock of the \
                     host's), and what they wait for can come only from a thread whose turn they \
                     hold"
                )
            });
        }
        (at.saturating_sub(self.moved.0) >= self.stuck).then(|| {
            format!(
                "ran {ms} ms of the host's time without reaching a point of the model: it waits on \
                 what the model does not see (a lock, a sleep or a socket of the host's)"
            )
        })
    }
}

/// Run the scenario once, replaying `replay`: the decisions the run made, and how it ended.
fn execute(
    scenario: &Arc<dyn Fn() + Sync + Send>,
    replay: Vec<(usize, Vec<usize>)>,
    priorities: Option<Priorities>,
    stuck: Duration,
) -> (Vec<Decision>, Result<(), String>) {
    let id = NEXT_RUN.fetch_add(1, Ordering::Relaxed);
    *lock() = Some(Run::new(id, replay, priorities));
    let body = Arc::clone(scenario);
    let first = Member { run: id, place: 0 };
    if start(first, None, move || body()).is_none() {
        let run = lock().take();
        let decisions = run.map(|run| run.decisions).unwrap_or_default();
        return (
            decisions,
            Err(String::from("the host gave the scenario no thread")),
        );
    }
    let mut guard = lock();
    let began = std::time::Instant::now();
    let mut watch = Watch::new(stuck);
    while let Some(run) = guard.as_mut() {
        if run.outcome.is_some() {
            break;
        }
        let progress = (run.points, run.decisions.len(), run.now_ns);
        if let Some(waits) = watch.look(began.elapsed(), progress) {
            let current = run.current;
            run.fail(format!("thread {current} {waits}"));
            break;
        }
        guard = TURN
            .wait_timeout(guard, stuck)
            .unwrap_or_else(PoisonError::into_inner)
            .0;
    }
    let taken = guard.take();
    if let Some(Run {
        id,
        outcome: Some(Outcome::Failed(failure)),
        decisions,
        locks,
        ..
    }) = &taken
    {
        let failed = FailedRun {
            failure: format!("{failure} ({})", shown(decisions)),
            ended: std::time::Instant::now(),
            stuck,
            locks: locks.clone(),
        };
        failed_runs().insert(*id, failed);
    }
    // The threads of a run failed here, its turns standing still, are told that it is over.
    TURN.notify_all();
    let Some(run) = taken else {
        return (Vec::new(), Err(String::from("the run was lost")));
    };
    let outcome = match run.outcome {
        Some(Outcome::Failed(failure)) => Err(failure),
        _ => Ok(()),
    };
    (run.decisions, outcome)
}

/// The choices of a run as a failure names them: how many it made, and where it chose other than
/// the first thread it could, with what.
fn shown(decisions: &[Decision]) -> String {
    let other: Vec<(usize, usize)> = decisions
        .iter()
        .enumerate()
        .filter(|(_, decision)| decision.chosen != 0)
        .map(|(at, decision)| (at, decision.chosen))
        .collect();
    format!(
        "{} choices, of which these took other than the first thread offered, by place and \
         option: {other:?}",
        decisions.len()
    )
}

/// The schedule the search runs next: the choices of `decisions` up to the last that has an
/// alternative left within `preemptions`, that one changed to it. `None` once none has.
fn next_schedule(decisions: &[Decision], preemptions: usize) -> Option<Vec<(usize, Vec<usize>)>> {
    for (at, decision) in decisions.iter().enumerate().rev() {
        for chosen in decision.chosen + 1..decision.options.len() {
            let preempts = decision
                .continuing
                .is_some_and(|me| decision.options.get(chosen) != Some(&me));
            if decision.preemptions_before + usize::from(preempts) <= preemptions {
                let mut next: Vec<(usize, Vec<usize>)> = decisions
                    .get(..at)?
                    .iter()
                    .map(|decision| (decision.chosen, decision.options.clone()))
                    .collect();
                next.push((chosen, decision.options.clone()));
                return Some(next);
            }
        }
    }
    None
}

/// Run `scenario` under every schedule of its threads that switches away from a thread that could
/// go on at most [`PREEMPTIONS`] times: a panic of any of its threads in any run, a deadlock among
/// them, or a run that does not reproduce the schedule it replays fails the call, with the run that
/// did. The scenario's threads are those it starts through this crate ([`crate::spawn_fn`]) and
/// the one it runs on.
///
/// The scenario runs once first, alone: a value of the process that its first reach makes (a
/// [`crate::OnceLock`], a pool's table) is then made before the search, so every run of the
/// search starts from the same process.
pub fn check(scenario: impl Fn() + Sync + Send + 'static) {
    let _runs = check_with(Search::default(), scenario);
}

/// [`check`] within `search`: how many runs the search made, the first one apart, the sampled
/// ones counted.
pub fn check_with(search: Search, scenario: impl Fn() + Sync + Send + 'static) -> usize {
    let _one = SEARCHES.lock().unwrap_or_else(PoisonError::into_inner);
    let scenario: Arc<dyn Fn() + Sync + Send> = Arc::new(scenario);
    let (first, outcome) = execute(&scenario, Vec::new(), None, search.stuck);
    if let Err(failure) = outcome {
        panic!("{failure} (the first run, which makes what the process makes once)");
    }
    let mut replay = Vec::new();
    let mut searched = (!search.bounded).then_some(0);
    let mut span = first.len();
    for run in (1..=search.runs).take_while(|_| search.bounded) {
        let (decisions, outcome) = execute(&scenario, replay, None, search.stuck);
        if let Err(failure) = outcome {
            panic!("{failure} (run {run} of the search, {})", shown(&decisions));
        }
        span = span.max(decisions.len());
        match next_schedule(&decisions, search.preemptions) {
            Some(next) => replay = next,
            None => {
                searched = Some(run);
                break;
            }
        }
    }
    let Some(searched) = searched else {
        panic!(
            "the search did not end within {} runs: the scenario has more schedules than its \
             search may make, so it has fewer threads or steps to give, or a search that says \
             how many",
            search.runs
        );
    };
    let Some(sampled) = search.sampled else {
        return searched;
    };
    for drawn in 0..sampled.runs {
        let mut state = sampled.seed ^ u64::try_from(drawn).unwrap_or(u64::MAX);
        let seed = split_mix(&mut state);
        let priorities = Priorities::new(seed, sampled.depth, span);
        let (decisions, outcome) = execute(&scenario, Vec::new(), Some(priorities), search.stuck);
        if let Err(failure) = outcome {
            panic!(
                "{failure} (sampled run {drawn} of the seed {:#x} at depth {}, {})",
                sampled.seed,
                sampled.depth,
                shown(&decisions)
            );
        }
        span = span.max(decisions.len());
    }
    searched + sampled.runs
}

/// Run `scenario`, whose one thread is the only one of its run, once on the model's clock: the
/// clock moves only where the scenario sleeps, and then by exactly what it sleeps, so a wait on
/// time is the same on every host however the host schedules the test. A scenario of one thread
/// has one schedule, so its one run is the whole search; a run in which the model could choose
/// between threads (a thread the scenario started, or one a call it made started) fails, as a
/// scenario that has more schedules than one is [`check`]'s to search.
pub fn simulate(scenario: impl FnOnce() + Send + 'static) {
    let once = Mutex::new(Some(scenario));
    let scenario: Arc<dyn Fn() + Sync + Send> = Arc::new(move || {
        let body = once.lock().unwrap_or_else(PoisonError::into_inner).take();
        if let Some(body) = body {
            body();
        }
    });
    let _one = SEARCHES.lock().unwrap_or_else(PoisonError::into_inner);
    let (decisions, outcome) = execute(&scenario, Vec::new(), None, STUCK);
    if let Err(failure) = outcome {
        panic!("{failure} (the one run of a simulation)");
    }
    assert!(
        decisions.is_empty(),
        "a simulation had more schedules than one: its run chose between threads {} times, so \
         it is a scenario for the search of `check`",
        decisions.len()
    );
}

/// Threads of the calling thread's run that borrow from it, each started in `body` and ended
/// before this returns ([`Scope::spawn`]), as `std::thread::scope`'s are: a wait the host makes for
/// a thread is one the model does not see, so a scenario that shares what it borrowed starts its
/// threads here. Fails on a thread of no run.
///
/// A panic of `body` fails the run, as any thread's does, and the calling thread then waits for
/// good and never unwinds past what its threads borrow.
#[cfg(feature = "std-thread")]
pub fn scope<'env, T>(body: impl for<'scope> FnOnce(&'scope Scope<'scope, 'env>) -> T) -> T {
    let Some(me) = member() else {
        panic!("a scope of threads of a model's run was opened on a thread of none");
    };
    let scope = Scope {
        me,
        places: Mutex::new(Vec::new()),
        scope: PhantomData,
        env: PhantomData,
    };
    match std::panic::catch_unwind(AssertUnwindSafe(|| body(&scope))) {
        Ok(value) => {
            // One at a time and with no guard kept: a thread waited for may start another.
            while let Some(place) = scope.take_place() {
                join_or_wait_for_good(place);
            }
            value
        }
        Err(payload) => {
            panicked(me, payload);
            wait_for_good()
        }
    }
}

/// The scope of a run's threads that borrow from the thread that opened it ([`scope`]).
#[cfg(feature = "std-thread")]
pub struct Scope<'scope, 'env: 'scope> {
    me: Member,
    /// The places of the threads started, which the scope waits for as it ends.
    places: Mutex<Vec<usize>>,
    /// Invariant in both, as `std::thread::Scope` is: neither may be shortened to let a thread
    /// keep a borrow the scope does not outlive.
    scope: PhantomData<&'scope mut &'scope ()>,
    env: PhantomData<&'env mut &'env ()>,
}

/// A thread of a [`Scope`], which the scope waits for whether or not it is joined.
#[cfg(feature = "std-thread")]
pub struct ScopedThread<'scope, T> {
    place: usize,
    value: Arc<Mutex<Option<T>>>,
    scope: PhantomData<&'scope ()>,
}

#[cfg(feature = "std-thread")]
impl<'scope, 'env> Scope<'scope, 'env> {
    /// The place of a thread started and not yet waited for.
    fn take_place(&self) -> Option<usize> {
        self.places
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .pop()
    }

    /// Run `body` on a thread of the run, and let it run first if the schedule says so. A panic
    /// of `body` fails the run.
    pub fn spawn<T: Send + 'scope>(
        &'scope self,
        body: impl FnOnce() -> T + Send + 'scope,
    ) -> ScopedThread<'scope, T> {
        let place = run_of(&mut lock(), self.me).map(Run::add_thread);
        let Some(place) = place else {
            wait_for_good();
        };
        let value = Arc::new(Mutex::new(None));
        let made = Arc::clone(&value);
        let body: Box<dyn FnOnce() + Send + 'scope> = Box::new(move || {
            let answer = body();
            *made.lock().unwrap_or_else(PoisonError::into_inner) = Some(answer);
        });
        // SAFETY: the body is run and dropped before its thread's place ends (`start`), and what
        // it borrows outlives that: `scope` returns only once every place it started has ended,
        // and waits for good where the run failed, so the frames borrowed from are never left.
        let body: Box<dyn FnOnce() + Send + 'static> = unsafe { core::mem::transmute(body) };
        let me = Member {
            run: self.me.run,
            place,
        };
        if start(me, None, body).is_none() {
            panic!("the host gave the scope no thread");
        }
        self.places
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(place);
        point();
        ScopedThread {
            place,
            value,
            scope: PhantomData,
        }
    }
}

#[cfg(feature = "std-thread")]
impl<T> ScopedThread<'_, T> {
    /// Wait until the thread has ended: what its body made.
    pub fn join(self) -> T {
        join_or_wait_for_good(self.place);
        let value = self
            .value
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take();
        match value {
            Some(value) => value,
            None => wait_for_good(),
        }
    }
}

/// Wait until the thread of the calling thread's run at `place` has ended; for good where the run
/// is over before it has.
#[cfg(feature = "std-thread")]
fn join_or_wait_for_good(place: usize) {
    join_place(place);
    let ended = member().is_some_and(|me| {
        run_of(&mut lock(), me)
            .is_some_and(|run| matches!(run.threads.get(place), Some(Status::Ended)))
    });
    if !ended {
        wait_for_good();
    }
}

/// What a thread of a run that failed does: nothing more, its frames kept for the threads that
/// borrow from them.
#[cfg(feature = "std-thread")]
fn wait_for_good() -> ! {
    loop {
        std::thread::park();
    }
}

/// What a thread did before it gave something to a stack of the host's, for the thread that takes that
/// from it. A network orders the two, as no atomic of theirs does: the kernel takes what is written
/// under its own locks and hands it out under them, on the machine and past it, so nothing is read before
/// what its sender did ahead of sending it. The world of a scenario that stands in for such a stack, whose
/// own lock the checker does not see, keeps one beside what it carries: without it a run in which a
/// thread reads the answer to what another asked, and a flag as it stood before the asking, would be a
/// fault no host shows. Neither side is a point where another thread may run.
#[derive(Clone, Debug, Default)]
pub struct Handover(Vec<u64>);

impl Handover {
    /// The calling thread gives the stack something: what it did so far goes with it.
    pub fn give(&mut self) {
        let _ = in_run(|run, place| {
            if let Some(clock) = run.clocks.get(place) {
                joined(&mut self.0, clock);
            }
        });
    }

    /// The calling thread takes what was given: it comes after all that was done before.
    pub fn take(&self) {
        let _ = in_run(|run, place| {
            if let Some(clock) = run.clocks.get_mut(place) {
                joined(clock, &self.0);
            }
        });
    }
}

/// A point where the checker may run another thread, for a test's own step between two reads or
/// writes that it means to be taken apart.
pub fn switch_point() {
    point();
}

/// From here on the turns of the calling thread's run go in one order, so a scenario of several
/// threads is one schedule and [`simulate`] runs it: the thread that reached a point goes on while it
/// can, then the first started that can, and those that stood back ([`stand_back_after`]) only where
/// no other can. What a test names an order of steps by that it was found to need.
pub fn in_one_order() {
    let _ = in_run(|run, _| run.order.get_or_insert_with(OneOrder::default).due.len());
}

/// Run `body` with the turns of the calling thread's run in one order ([`in_one_order`]), and search
/// its schedules again from where `body` returns: the steps of a scenario that bring about what its
/// threads overlap on, or read what came of it, which a search would else take in every schedule of
/// each. An overlap the search is of belongs outside `body`, since of its own it sees one schedule. In
/// a run that is in one order already `body` runs as part of it.
pub fn unsearched<R>(body: impl FnOnce() -> R) -> R {
    let stated = in_run(|run, _| {
        let stated = run.order.is_none();
        run.order.get_or_insert_with(OneOrder::default);
        stated
    });
    let value = body();
    if stated == Some(true) {
        let _ = in_run(|run, _| run.order = None);
    }
    value
}

/// Once it has passed `points` more, the calling thread stands back: it does not go on for `still_ns`
/// of the run's clock, as a thread the host keeps off its processors, and then only where every
/// thread that does not stand back sleeps or has ended, behind each that stood back before it. In a
/// run in one order ([`in_one_order`]).
pub fn stand_back_after(points: usize, still_ns: u64) {
    let _ = in_run(|run, place| {
        if let Some(order) = run.order.as_mut() {
            order.due.retain(|(due, ..)| *due != place);
            order.due.push((place, points, still_ns));
        }
    });
}

/// Once the calling thread stood back as it was told to before ([`stand_back_after`]) and passed
/// `points` more, it stands back once more, as that says.
pub fn stand_back_again_after(points: usize, still_ns: u64) {
    let _ = in_run(|run, place| {
        if let Some(order) = run.order.as_mut() {
            order.due.push((place, points, still_ns));
        }
    });
}

/// Whether the calling thread passed the points it was to stand back after
/// ([`stand_back_after`], [`stand_back_again_after`]).
pub fn stood_back() -> bool {
    in_run(|run, place| {
        let order = run.order.as_ref();
        order.is_some_and(|order| order.due.iter().all(|(due, ..)| *due != place))
    })
    .unwrap_or(false)
}

/// The clock of the calling thread's run, or the host's monotonic clock on a thread of none: what
/// [`crate::monotonic_ns`] reads, uncounted by [`clock_reads`].
pub fn now_ns() -> u64 {
    member()
        .and_then(hooked::run_now)
        .unwrap_or_else(host::monotonic_ns)
}

/// How often the threads of the calling thread's run read the host's monotonic clock
/// ([`crate::monotonic_ns`]) so far, naught on a thread of none: what a test of a body that is to
/// take its time from elsewhere reads around it.
pub fn clock_reads() -> usize {
    member()
        .and_then(|me| run_of(&mut lock(), me).map(|run| run.clock_reads))
        .unwrap_or(0)
}

/// The host's calls a thread of no run makes and the model's a thread of a run makes: what the
/// crate reaches as `sys` in a build with the model checker.
pub(crate) mod hooked {
    use super::{host, member, sleep_on, word_key, Key, Member, Ordering};
    use crate::word::AtomicU32;

    pub(crate) use super::host::{
        commit_pages, env_var, map_addresses, map_pages, page_bytes, resident_bytes, unmap_pages,
    };

    /// The clock of `me`'s run, while it is under way.
    pub(super) fn run_now(me: Member) -> Option<u64> {
        super::run_of(&mut super::lock(), me).map(|run| run.now_ns)
    }

    pub(crate) fn wait(word: &AtomicU32, expected: u32, deadline_ns: Option<u64>) {
        let Some(me) = member() else {
            host::wait(word.host(), expected, deadline_ns);
            return;
        };
        // Between the caller's last look at what it waits for and the wait, another thread may
        // run: the window a lost wake falls in.
        super::point();
        sleep_on(
            me,
            word_key(word),
            |_| deadline_ns,
            |_| word.host().load(Ordering::Relaxed) == expected,
        );
    }

    /// As the host's: the run's clock counts the time, and no thread of the run read it.
    pub(crate) fn wait_for(word: &AtomicU32, expected: u32, within_ns: u64) -> bool {
        let Some(me) = member() else {
            return host::wait_for(word.host(), expected, within_ns);
        };
        super::point();
        let mut deadline_ns = 0;
        sleep_on(
            me,
            word_key(word),
            |now_ns| {
                deadline_ns = now_ns.saturating_add(within_ns);
                Some(deadline_ns)
            },
            |_| word.host().load(Ordering::Relaxed) == expected,
        );
        run_now(me).is_some_and(|now_ns| now_ns >= deadline_ns)
    }

    /// The host's randomness to a thread of no run; to one of a run, the run's own generator's,
    /// which no other source moves.
    pub(crate) fn random_fill(buf: &mut [u8]) -> bool {
        let Some(me) = member() else {
            return host::random_fill(buf);
        };
        let mut guard = super::lock();
        let Some(run) = super::run_of(&mut guard, me) else {
            return host::random_fill(buf);
        };
        for chunk in buf.chunks_mut(8) {
            let word = super::split_mix(&mut run.entropy).to_le_bytes();
            chunk.copy_from_slice(&word[..chunk.len()]);
        }
        true
    }

    pub(crate) fn wake_one(word: &AtomicU32) {
        host::wake_one(word.host());
        super::wake(word_key(word), 1);
    }

    pub(crate) fn wake_all(word: &AtomicU32) {
        host::wake_all(word.host());
        super::wake(word_key(word), usize::MAX);
    }

    pub(crate) fn wall_clock() -> Option<(u64, u32)> {
        let Some(now_ns) = member().and_then(run_now) else {
            return host::wall_clock();
        };
        let since = now_ns.saturating_sub(super::START_NS);
        let nanos = u32::try_from(since % 1_000_000_000).ok()?;
        Some((
            super::WALL_START_SECS.saturating_add(since / 1_000_000_000),
            nanos,
        ))
    }

    pub(crate) fn monotonic_ns() -> u64 {
        member()
            .and_then(|me| {
                super::run_of(&mut super::lock(), me).map(|run| {
                    run.clock_reads += 1;
                    run.now_ns
                })
            })
            .unwrap_or_else(host::monotonic_ns)
    }

    /// A thread the host started, or one of a run.
    #[derive(Clone, Copy)]
    pub(crate) enum Thread {
        Host(host::Thread),
        Model(usize),
    }

    /// # Safety
    /// `arg` is what `crate::enter` is to be called with, valid until it has run.
    pub(crate) unsafe fn spawn(arg: *mut core::ffi::c_void) -> Option<(Thread, usize)> {
        match member() {
            // SAFETY: the caller's contract.
            Some(me) => unsafe { super::spawn_in_run(me, arg) }
                .map(|(place, id)| (Thread::Model(place), id)),
            // SAFETY: the caller's contract.
            None => unsafe { host::spawn(arg) }.map(|(thread, id)| (Thread::Host(thread), id)),
        }
    }

    /// [`spawn`] on a stack of `stack_bytes`: a thread of a run is the model's, which has no
    /// stack of its own to size.
    ///
    /// # Safety
    /// As [`spawn`].
    #[cfg(feature = "thread-stacks")]
    pub(crate) unsafe fn spawn_sized(
        arg: *mut core::ffi::c_void,
        stack_bytes: usize,
    ) -> Option<(Thread, usize)> {
        match member() {
            // SAFETY: the caller's contract.
            Some(me) => unsafe { super::spawn_in_run(me, arg) }
                .map(|(place, id)| (Thread::Model(place), id)),
            // SAFETY: the caller's contract.
            None => unsafe { host::spawn_sized(arg, stack_bytes) }
                .map(|(thread, id)| (Thread::Host(thread), id)),
        }
    }

    pub(crate) fn current_thread() -> usize {
        member().map_or_else(host::current_thread, |me| me.place + 1)
    }

    /// # Safety
    /// `thread` is a started thread that nothing has joined or detached.
    pub(crate) unsafe fn join(thread: Thread) {
        match thread {
            // SAFETY: the caller's contract.
            Thread::Host(thread) => unsafe { host::join(thread) },
            Thread::Model(place) => {
                if let Some(me) = member() {
                    super::sleep_until_ended(me, place);
                } else if super::LEFT.with(super::Cell::get).is_some() {
                    super::wait_for_good();
                }
            }
        }
    }

    /// # Safety
    /// As [`join`].
    pub(crate) unsafe fn detach(thread: Thread) {
        if let Thread::Host(thread) = thread {
            // SAFETY: the caller's contract.
            unsafe { host::detach(thread) };
        }
    }

    pub(crate) fn sleep_ms(ms: u64) {
        if member().is_none() {
            host::sleep_ms(ms);
            return;
        }
        sleep_us(ms.saturating_mul(1_000));
    }

    /// A sleep of the model's clock on a thread of a run, a point where another may run even when
    /// `us` is zero; the host's sleep on any other.
    pub(crate) fn sleep_us(us: u64) {
        let Some(me) = member() else {
            host::sleep_us(us);
            return;
        };
        super::point();
        sleep_on(
            me,
            Key::Sleep(me.place),
            |now_ns| Some(now_ns.saturating_add(us.saturating_mul(1_000))),
            |_| true,
        );
    }

    /// [`sleep_us`] on a thread of a run, the host's finest sleep on any other.
    pub(crate) fn sleep_fine_us(us: u32) {
        if member().is_some() {
            sleep_us(u64::from(us));
        } else {
            host::sleep_fine_us(us);
        }
    }

    /// A yield of the model's on a thread of a run (`super::yield_point`), the host's on any other.
    pub(crate) fn yield_now() {
        if member().is_some() {
            super::yield_point();
        } else {
            host::yield_now();
        }
    }

    /// One CPU on a thread of a run, so a team made as wide as the CPUs is one thread there.
    pub(crate) fn cpus_allowed() -> Option<usize> {
        if member().is_some() {
            Some(1)
        } else {
            host::cpus_allowed()
        }
    }
}

/// The model's own parts, on numbers: what a search of threads cannot hold still.
#[cfg(test)]
mod models {
    use super::*;

    const STUCK_FOR: Duration = Duration::from_millis(100);

    /// What a watch says first of the looks `looks` takes, each a time in milliseconds and what the
    /// run had come to by then, and at which of them.
    fn first_failure(looks: impl IntoIterator<Item = (u64, Progress)>) -> Option<(u64, String)> {
        let mut watch = Watch::new(STUCK_FOR);
        looks
            .into_iter()
            .find_map(|(ms, seen)| Some((ms, watch.look(Duration::from_millis(ms), seen)?)))
    }

    /// A run that reaches no point for the bound fails at the bound, counted from the last point it
    /// reached. Turned red by a guard that counts from the run's start, or not at all.
    #[test]
    fn a_run_that_reaches_no_point_for_the_bound_fails_at_the_bound() {
        let (ms, failure) = first_failure((0..30).map(|look| {
            let ms = look * 10;
            (ms, (usize::from(ms >= 60), 0, START_NS))
        }))
        .expect("the run stands still");
        assert_eq!(ms, 160);
        assert!(failure.contains("without reaching a point of the model"));
    }

    /// A run that passes points and makes choices for the bound with its clock standing still fails at
    /// the bound. Turned red by a guard that reads a point passed or a choice made as the run going on.
    #[test]
    fn a_run_whose_clock_stands_still_for_the_bound_fails_though_it_passes_points() {
        let (ms, failure) =
            first_failure((0..30).map(|look| (look as u64 * 10, (look, look, START_NS))))
                .expect("the clock stands still");
        assert_eq!(ms, 100);
        assert!(failure.contains("while the model's clock stood still"));
    }

    /// CONTROL of the two above: a run that takes many times the bound goes on while its clock moves.
    /// Turned red by a guard that fails a run on the host's time alone.
    #[test]
    fn a_run_whose_clock_moves_between_its_waits_goes_on_past_the_bound() {
        let looks = (0..300_u64).map(|look| (look * 10, (1, 1, START_NS + look / 9)));
        assert_eq!(first_failure(looks), None);
    }
}
