// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The checkpoints a node watches and whether every one is healthy (the observation plane's
//! deadlines an application feeds).
//!
//! An application that must keep making progress feeds a checkpoint on every pass. Each checkpoint
//! is a [`supervision`](crate::supervision) machine with a deadline of its own. The supervisor is
//! healthy only while every checkpoint it holds is armed, so a node that feeds a hardware watchdog
//! feeds it from [`Supervisor::health`] and from nowhere else: a hung checkpoint stops the feed.
//!
//! # What is the host's
//!
//! The supervisor reads no clock, starts no task and calls no hook. The host hands it the time on
//! every call (`now`, a tick count of the monotonic time source, any width up to 32 bits and wrapping
//! at 2^32), calls [`Supervisor::check`] on its own cadence, and runs the hook a checkpoint's
//! expiry asks for. The cooperative engine calls `check` every turn of its loop; a build with tasks
//! gives it one.
//!
//! # The deadline
//!
//! A deadline has passed when `now - last_feed >= timeout`, the difference taken modulo 2^32
//! ([`elapsed`]). Written that way a wrap of the counter between the feed and the check is the
//! ordinary case and not a special one, and a `timeout` of at most `2^31 - 1` ticks is told apart
//! from a counter that went round; a longer one is refused where it is set.
//!
//! # After an expiry
//!
//! A checkpoint whose deadline passed runs its expiry hook once ([`Check::hook`]), and cannot be
//! stopped while the hook runs ([`Stop::Refused`]). Once the host reports the hook done it is
//! `Expired`, where a feed is ignored: a late feed does not hide a missed deadline. With
//! [`AfterExpiry::Rearm`] the next feed after an expiry starts the checkpoint again; with
//! [`AfterExpiry::Latch`], the default and the behaviour of a watchdog, it stays expired until it
//! is stopped and started.

use crate::duty_outbox::{Duties, DutyOutbox};
use crate::supervision::{
    SupervisionActions, SupervisionEvent, SupervisionMachine, SupervisionPolicy, SupervisionState,
};
use sce_rust_runtime::helpers::session_id::SessionId;

/// The id every checkpoint's machine is built under (SCE ADR 0045: the host gives a machine its
/// id). A constant, so the generated constructor never refuses it.
const SUPERVISION_SESSION_ID: SessionId = sce_rust_runtime::session_id!("supervision");

// The deadline comparison is the one the resource sampler also asks, so it lives in
// `wrapping_ticks`; these are the names it has always had here.
pub use crate::wrapping_ticks::{elapsed, MAX_TIMEOUT_TICKS};

/// What a checkpoint that expired does when the next feed comes: the `supervision-after-expiry`
/// policy itself. `Latch` leaves it expired until it is stopped and started again, `Rearm` starts
/// it again on the feed.
pub use crate::policy::SupervisionAfterExpiry as AfterExpiry;

/// The most checkpoints one supervisor watches: a [`Check`] reports the expiries of one pass in one
/// 64-bit word, a bit per checkpoint.
pub const MAX_CHECKPOINTS: usize = 64;

/// Stops the compilation of a supervisor of `checkpoints` checkpoints unless it has one to
/// [`MAX_CHECKPOINTS`]. [`Supervisor::new`] evaluates it in a `const` block, so the count is judged
/// for each `N` a program names, when the program is compiled, and never at run time.
const fn assert_checkpoint_count(checkpoints: usize) {
    assert!(
        checkpoints >= 1,
        "a supervisor of no checkpoint is never healthy, so it would never feed a watchdog"
    );
    assert!(
        checkpoints <= MAX_CHECKPOINTS,
        "the expiry set of a check is one 64-bit word"
    );
}

/// The supervisor a build has: storage for the build's `SUPERVISION_CHECKPOINTS` checkpoints, the
/// most a runtime may state.
pub type BuildSupervisor = Supervisor<{ crate::caps::SUPERVISION_CHECKPOINTS }>;

impl BuildSupervisor {
    /// A supervisor of the build's size that watches the checkpoints `rows` lends it from the
    /// runtime's limits, under the `supervision-after-expiry` policy of `policy`: the snapshots of
    /// the runtime that supervises.
    pub fn of_snapshots(
        policy: &crate::policy::SessionPolicy,
        rows: &crate::process_limits::ProcessRows,
    ) -> Self {
        Self::watching(
            policy.supervision_after_expiry(),
            rows.supervision_checkpoints,
        )
    }
}

/// Why a checkpoint could not be started.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StartRefused {
    /// There is no checkpoint of that number.
    NoSuchCheckpoint,
    /// The timeout is `0` or longer than [`MAX_TIMEOUT_TICKS`].
    TimeoutOutOfRange,
}

/// What a request to stop a checkpoint came to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stop {
    /// The checkpoint is not supervised now.
    Stopped,
    /// Its expiry hook is running; the checkpoint does not stop until the hook is done.
    Refused,
    /// There is no checkpoint of that number.
    NoSuchCheckpoint,
}

/// The expiry hooks a [`Supervisor::check`] asks the host to run, one per checkpoint that expired.
/// The host runs each and calls [`Supervisor::hook_done`] for it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Check {
    expired: u64,
}

impl Check {
    /// Whether checkpoint `index` expired and its hook is to run.
    pub const fn hook(self, index: usize) -> bool {
        index < MAX_CHECKPOINTS && self.expired & (1 << index) != 0
    }

    /// Whether no checkpoint expired.
    pub const fn is_clear(self) -> bool {
        self.expired == 0
    }
}

struct DeadlineBinding {
    duties: DutyOutbox,
}

impl DeadlineBinding {
    const ARM: u8 = 1 << 0;
    const CANCEL: u8 = 1 << 1;
    const HOOK: u8 = 1 << 2;
}

impl SupervisionActions for DeadlineBinding {
    const REALIZATION: ::sce_rust_runtime::ActionRealization =
        ::sce_rust_runtime::ActionRealization::Performs;

    fn arm_deadline(&mut self) {
        self.duties.record(Self::ARM);
    }

    fn cancel_deadline(&mut self) {
        self.duties.record(Self::CANCEL);
    }

    fn run_expiry_hook(&mut self) {
        self.duties.record(Self::HOOK);
    }
}

struct Checkpoint {
    engine: SupervisionMachine<DeadlineBinding>,
    last_feed: u32,
    timeout: u32,
}

impl Checkpoint {
    fn new() -> Self {
        let mut engine = SupervisionMachine::new(SupervisionPolicy::new_with_checked_session_id(
            SUPERVISION_SESSION_ID,
            DeadlineBinding {
                duties: DutyOutbox::default(),
            },
        ));
        // W3C SCXML 3.3: enter the initial `Disarmed` leaf. Entering it is the start and asks for
        // nothing, so the duty it recorded is dropped.
        engine.initialize().unwrap_or_else(|never| match never {});
        let _ = engine.policy().actions().duties.take();
        Self {
            engine,
            last_feed: 0,
            timeout: 0,
        }
    }

    fn drive(&mut self, event: SupervisionEvent) -> Duties {
        self.engine.process_event(event);
        self.engine.policy().actions().duties.take()
    }

    fn state(&self) -> SupervisionState {
        self.engine.get_current_state()
    }
}

/// Storage for `N` checkpoints, the first `watched` of which it supervises, and the rule that the
/// node is healthy only while all of those are armed.
pub struct Supervisor<const N: usize> {
    checkpoints: [Checkpoint; N],
    watched: usize,
    after_expiry: AfterExpiry,
}

impl<const N: usize> Supervisor<N> {
    /// `N` checkpoints, none supervised, and what an expired one does on the next feed. A program
    /// that names an `N` of 0 or past [`MAX_CHECKPOINTS`] does not compile.
    pub fn new(after_expiry: AfterExpiry) -> Self {
        Self::watching(after_expiry, N)
    }

    /// Storage for `N` checkpoints of which the first `checkpoints` are supervised, at most `N`:
    /// a checkpoint past them is one there is none of. The storage is the build's, and a runtime
    /// that states fewer checkpoints watches fewer of them.
    pub fn watching(after_expiry: AfterExpiry, checkpoints: usize) -> Self {
        const { assert_checkpoint_count(N) };
        Self {
            checkpoints: core::array::from_fn(|_| Checkpoint::new()),
            watched: checkpoints.min(N),
            after_expiry,
        }
    }

    /// How many checkpoints are supervised: their numbers are `0` to one less than this.
    pub fn checkpoints(&self) -> usize {
        self.watched
    }

    // `watched` is at most `N`, which `watching` holds it to.
    fn held(&self) -> &[Checkpoint] {
        self.checkpoints.get(..self.watched).unwrap_or_default()
    }

    fn held_mut(&mut self) -> &mut [Checkpoint] {
        self.checkpoints.get_mut(..self.watched).unwrap_or_default()
    }

    /// Begin supervising checkpoint `index`: its deadline is `timeout` ticks after `now`, and
    /// after each feed. A checkpoint that is already supervised is not started again.
    pub fn start(&mut self, index: usize, now: u32, timeout: u32) -> Result<(), StartRefused> {
        if timeout == 0 || timeout > MAX_TIMEOUT_TICKS {
            return Err(StartRefused::TimeoutOutOfRange);
        }
        let checkpoint = self
            .held_mut()
            .get_mut(index)
            .ok_or(StartRefused::NoSuchCheckpoint)?;
        if checkpoint.state() == SupervisionState::Disarmed {
            checkpoint.last_feed = now;
            checkpoint.timeout = timeout;
            checkpoint.drive(SupervisionEvent::SupervisionStart);
        }
        Ok(())
    }

    /// The application made progress at `now`. Ignored by a checkpoint that is not armed, except
    /// that under [`AfterExpiry::Rearm`] a feed to one that expired starts it again.
    pub fn feed(&mut self, index: usize, now: u32) {
        let after_expiry = self.after_expiry;
        let Some(checkpoint) = self.held_mut().get_mut(index) else {
            return;
        };
        match checkpoint.state() {
            SupervisionState::Armed => {
                checkpoint.last_feed = now;
                checkpoint.drive(SupervisionEvent::SupervisionFeed);
            }
            SupervisionState::Expired if after_expiry == AfterExpiry::Rearm => {
                checkpoint.last_feed = now;
                checkpoint.drive(SupervisionEvent::SupervisionRearm);
            }
            _ => {}
        }
    }

    /// Stop supervising checkpoint `index`.
    pub fn stop(&mut self, index: usize) -> Stop {
        let Some(checkpoint) = self.held_mut().get_mut(index) else {
            return Stop::NoSuchCheckpoint;
        };
        if checkpoint.state() == SupervisionState::Expiring {
            return Stop::Refused;
        }
        checkpoint.drive(SupervisionEvent::SupervisionStop);
        Stop::Stopped
    }

    /// Look at every armed checkpoint at `now`. Each whose deadline has passed expires, and the
    /// result says which hooks the host is to run.
    pub fn check(&mut self, now: u32) -> Check {
        let mut check = Check::default();
        for (index, checkpoint) in self.held_mut().iter_mut().enumerate() {
            if checkpoint.state() == SupervisionState::Armed
                && elapsed(now, checkpoint.last_feed, checkpoint.timeout)
            {
                let duties = checkpoint.drive(SupervisionEvent::DeadlineExpired);
                if duties.has(DeadlineBinding::HOOK) {
                    check.expired |= 1 << index;
                }
            }
        }
        check
    }

    /// The expiry hook of checkpoint `index` returned.
    pub fn hook_done(&mut self, index: usize) {
        if let Some(checkpoint) = self.held_mut().get_mut(index) {
            if checkpoint.state() == SupervisionState::Expiring {
                checkpoint.drive(SupervisionEvent::HookDone);
            }
        }
    }

    /// The state of checkpoint `index`, or `None` if there is none.
    pub fn state(&self, index: usize) -> Option<SupervisionState> {
        self.held().get(index).map(Checkpoint::state)
    }

    /// Whether the node is healthy: every checkpoint that is supervised is armed. `None` with
    /// nothing under watch, so a node that feeds a hardware watchdog from here does not feed it on
    /// the strength of nothing.
    pub fn health(&self) -> Option<bool> {
        let mut health = None;
        for checkpoint in self.held() {
            match checkpoint.state() {
                SupervisionState::Armed => health = Some(true),
                SupervisionState::Disarmed => {}
                SupervisionState::Expiring | SupervisionState::Expired => return Some(false),
            }
        }
        health
    }
}

#[cfg(test)]
mod tests {
    extern crate std;

    use super::*;
    use std::vec::Vec;

    use crate::process_limits::ProcessRows;

    #[test]
    fn the_build_supervisor_has_the_builds_checkpoints_and_none_supervised() {
        let supervisor = BuildSupervisor::of_snapshots(
            &crate::policy::SessionPolicy::defaults(),
            &ProcessRows::BUILD,
        );
        assert_eq!(
            supervisor.checkpoints(),
            crate::caps::SUPERVISION_CHECKPOINTS
        );
        assert!(supervisor
            .state(crate::caps::SUPERVISION_CHECKPOINTS - 1)
            .is_some());
        assert!(supervisor
            .state(crate::caps::SUPERVISION_CHECKPOINTS)
            .is_none());
        assert_eq!(supervisor.health(), None);
    }

    /// A supervisor takes its after-expiry rule from the snapshot it is built with: every value
    /// the build's domain holds is carried, and the build defaults give the build's.
    #[test]
    fn a_supervisor_takes_the_after_expiry_rule_of_its_snapshot() {
        use crate::policy::SessionPolicy;
        use crate::policy_binding::PolicyValue;
        assert_eq!(
            BuildSupervisor::of_snapshots(&SessionPolicy::defaults(), &ProcessRows::BUILD)
                .after_expiry,
            AfterExpiry::DEFAULT
        );
        for &rule in <AfterExpiry as PolicyValue>::ALL {
            let mut policy = SessionPolicy::defaults();
            if policy.select_supervision_after_expiry(rule).is_err()
                || AfterExpiry::DOMAIN.is_singleton()
            {
                continue;
            }
            assert_eq!(
                BuildSupervisor::of_snapshots(&policy, &ProcessRows::BUILD).after_expiry,
                rule,
                "{}",
                rule.id()
            );
        }
    }

    /// A runtime that states fewer checkpoints than the build's storage holds watches that many:
    /// the next one is none to start, feed, stop or read, and it never counts against health.
    #[test]
    fn a_supervisor_watches_the_checkpoints_its_runtime_lends_it() {
        let rows = ProcessRows {
            supervision_checkpoints: 1,
            ..ProcessRows::BUILD
        };
        let mut supervisor =
            Supervisor::<2>::watching(AfterExpiry::Latch, rows.supervision_checkpoints);
        assert_eq!(supervisor.checkpoints(), 1);
        assert_eq!(supervisor.start(0, 0, 5), Ok(()));
        assert_eq!(
            supervisor.start(1, 0, 5),
            Err(StartRefused::NoSuchCheckpoint)
        );
        assert_eq!(supervisor.stop(1), Stop::NoSuchCheckpoint);
        assert_eq!(supervisor.state(1), None);
        supervisor.feed(1, 3);
        assert_eq!(supervisor.health(), Some(true));
        assert!(supervisor.check(5).hook(0));
        assert!(!supervisor.check(50).hook(1));
    }

    /// A count past the storage watches the whole storage and no more.
    #[test]
    fn a_supervisor_watches_no_more_than_its_storage() {
        let supervisor = Supervisor::<2>::watching(AfterExpiry::Latch, 9);
        assert_eq!(supervisor.checkpoints(), 2);
        assert!(supervisor.state(1).is_some());
        assert!(supervisor.state(2).is_none());
        assert_eq!(Supervisor::<3>::new(AfterExpiry::Latch).checkpoints(), 3);
    }

    /// The ends of the count a supervisor compiles with: one checkpoint, and as many as a check
    /// reports, the last of which reports its expiry in the last bit of the word.
    #[test]
    fn a_supervisor_of_one_checkpoint_and_one_of_the_most_are_built() {
        const { assert_checkpoint_count(1) };
        const { assert_checkpoint_count(MAX_CHECKPOINTS) };
        let mut one = Supervisor::<1>::new(AfterExpiry::Latch);
        one.start(0, 0, 5).unwrap();
        assert_eq!(one.health(), Some(true));

        let last = MAX_CHECKPOINTS - 1;
        let mut most = Supervisor::<MAX_CHECKPOINTS>::new(AfterExpiry::Latch);
        most.start(last, 0, 5).unwrap();
        let check = most.check(5);
        assert!(check.hook(last) && !check.hook(0));
        assert_eq!(most.state(MAX_CHECKPOINTS), None);
    }

    /// The count `Supervisor::new` judges when it is compiled, judged here at run time to show
    /// which counts it refuses: none, which is never healthy.
    #[test]
    #[should_panic(expected = "never healthy")]
    fn a_supervisor_of_no_checkpoint_is_refused() {
        assert_checkpoint_count(core::hint::black_box(0));
    }

    /// And more than the one word of a check holds.
    #[test]
    #[should_panic(expected = "one 64-bit word")]
    fn a_supervisor_of_more_checkpoints_than_a_check_reports_is_refused() {
        assert_checkpoint_count(core::hint::black_box(MAX_CHECKPOINTS + 1));
    }

    #[test]
    fn a_checkpoint_armed_and_fed_does_not_expire_and_one_not_fed_does() {
        let mut supervisor = Supervisor::<2>::new(AfterExpiry::Latch);
        supervisor.start(0, 0, 10).unwrap();
        supervisor.start(1, 0, 10).unwrap();
        assert_eq!(supervisor.health(), Some(true));

        supervisor.feed(0, 9);
        supervisor.feed(1, 9);
        assert!(supervisor.check(18).is_clear(), "both were fed at 9");
        supervisor.feed(0, 18);
        let check = supervisor.check(19);
        assert!(
            check.hook(1) && !check.hook(0),
            "only the one not fed expired"
        );
        assert_eq!(
            supervisor.health(),
            Some(false),
            "a hung checkpoint stops the feed"
        );
    }

    #[test]
    fn the_hook_runs_once_per_expiry_and_the_checkpoint_does_not_stop_while_it_runs() {
        let mut supervisor = Supervisor::<1>::new(AfterExpiry::Latch);
        supervisor.start(0, 0, 5).unwrap();
        assert!(supervisor.check(5).hook(0));
        assert_eq!(supervisor.state(0), Some(SupervisionState::Expiring));
        assert!(
            supervisor.check(50).is_clear(),
            "the hook is not asked for twice"
        );
        assert_eq!(supervisor.stop(0), Stop::Refused);
        assert_eq!(supervisor.state(0), Some(SupervisionState::Expiring));

        supervisor.hook_done(0);
        assert_eq!(supervisor.state(0), Some(SupervisionState::Expired));
        assert_eq!(supervisor.stop(0), Stop::Stopped);
        assert_eq!(supervisor.state(0), Some(SupervisionState::Disarmed));
    }

    #[test]
    fn a_latched_checkpoint_ignores_a_late_feed_and_a_rearming_one_takes_it() {
        for (policy, expect) in [
            (AfterExpiry::Latch, SupervisionState::Expired),
            (AfterExpiry::Rearm, SupervisionState::Armed),
        ] {
            let mut supervisor = Supervisor::<1>::new(policy);
            supervisor.start(0, 0, 5).unwrap();
            supervisor.check(5);
            supervisor.hook_done(0);
            supervisor.feed(0, 6);
            assert_eq!(supervisor.state(0), Some(expect), "{policy:?}");
        }
    }

    #[test]
    fn a_latched_checkpoint_is_supervised_again_by_stopping_and_starting_it() {
        let mut supervisor = Supervisor::<1>::new(AfterExpiry::Latch);
        supervisor.start(0, 0, 5).unwrap();
        supervisor.check(5);
        supervisor.hook_done(0);
        supervisor.stop(0);
        supervisor.start(0, 100, 5).unwrap();
        assert_eq!(supervisor.health(), Some(true));
        assert!(supervisor.check(104).is_clear());
        assert!(supervisor.check(105).hook(0));
    }

    #[test]
    fn nothing_under_watch_is_not_healthy_and_a_stopped_checkpoint_does_not_count() {
        let mut supervisor = Supervisor::<2>::new(AfterExpiry::Latch);
        assert_eq!(supervisor.health(), None, "no checkpoint is supervised");
        supervisor.start(0, 0, 5).unwrap();
        assert_eq!(
            supervisor.health(),
            Some(true),
            "the other is not supervised, and does not count"
        );
        supervisor.stop(0);
        assert_eq!(supervisor.health(), None);
    }

    #[test]
    fn a_timeout_out_of_range_and_a_missing_checkpoint_are_refused_where_they_are_set() {
        let mut supervisor = Supervisor::<1>::new(AfterExpiry::Latch);
        assert_eq!(
            supervisor.start(0, 0, 0),
            Err(StartRefused::TimeoutOutOfRange)
        );
        assert_eq!(
            supervisor.start(0, 0, MAX_TIMEOUT_TICKS + 1),
            Err(StartRefused::TimeoutOutOfRange)
        );
        assert_eq!(supervisor.start(0, 0, MAX_TIMEOUT_TICKS), Ok(()));
        assert_eq!(
            supervisor.start(1, 0, 5),
            Err(StartRefused::NoSuchCheckpoint)
        );
        assert_eq!(supervisor.stop(1), Stop::NoSuchCheckpoint);
        assert_eq!(supervisor.state(1), None);
    }

    /// Every order of the five operations, up to length 6, over one checkpoint, under both
    /// policies: a hook is running exactly while one was asked for and not reported done, and
    /// nothing but the hook's end takes a checkpoint out of `Expiring`.
    #[test]
    fn whatever_the_order_of_events_the_rules_of_the_machine_hold() {
        #[derive(Clone, Copy, Debug)]
        enum Op {
            Start,
            Feed,
            Stop,
            Check,
            HookDone,
        }
        const OPS: [Op; 5] = [Op::Start, Op::Feed, Op::Stop, Op::Check, Op::HookDone];
        let mut sequences: Vec<Vec<Op>> = std::vec![Vec::new()];
        for _ in 0..6 {
            let mut next = Vec::new();
            for sequence in &sequences {
                for op in OPS {
                    let mut longer = sequence.clone();
                    longer.push(op);
                    next.push(longer);
                }
            }
            for sequence in &next {
                run(sequence);
            }
            sequences = next;
        }

        fn run(sequence: &[Op]) {
            for policy in [AfterExpiry::Latch, AfterExpiry::Rearm] {
                let mut supervisor = Supervisor::<1>::new(policy);
                let mut now = 0u32;
                let mut hooks_asked = 0u32;
                let mut hooks_done = 0u32;
                for op in sequence {
                    now += 3;
                    let before = supervisor.state(0).unwrap();
                    match op {
                        Op::Start => {
                            let _ = supervisor.start(0, now, 4);
                        }
                        Op::Feed => supervisor.feed(0, now),
                        Op::Stop => {
                            let stopped = supervisor.stop(0);
                            assert_eq!(
                                stopped == Stop::Refused,
                                before == SupervisionState::Expiring,
                                "{sequence:?}"
                            );
                        }
                        Op::Check => {
                            if supervisor.check(now).hook(0) {
                                hooks_asked += 1;
                            }
                        }
                        Op::HookDone => {
                            if before == SupervisionState::Expiring {
                                hooks_done += 1;
                            }
                            supervisor.hook_done(0);
                        }
                    }
                    let after = supervisor.state(0).unwrap();
                    assert_eq!(
                        after == SupervisionState::Expiring,
                        hooks_asked > hooks_done,
                        "a hook is running exactly while one was asked and not done: {sequence:?}"
                    );
                    if before == SupervisionState::Expiring && !matches!(op, Op::HookDone) {
                        assert_eq!(after, SupervisionState::Expiring, "{sequence:?}");
                    }
                }
            }
        }
    }
}
