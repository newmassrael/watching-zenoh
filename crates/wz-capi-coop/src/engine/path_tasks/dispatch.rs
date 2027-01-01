// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A path's dispatch task (`link-dispatch`, `docs/design/link-paths.md` section 4): the samples
//! the path's links deliver are copied into a lane of the path's own, bounded by the bytes its
//! statement names (`dispatch_bytes`), and the subscribers' callbacks run on a task
//! `<path>/dispatch`, in the order the samples came in. Upstream runs a link's callbacks inside its
//! receive task's read (`io/zenoh-transport/src/unicast/universal/link.rs` @
//! `transport.read_messages(batch, link,`), so a callback that blocks stops that link's read at
//! once; here the read goes on until the bytes waiting reach the bound, and then waits for the
//! task to catch up before it reads again (`Session::wait_dispatched`): a slow callback holds
//! back its path's peers by the links' own flow control, and the lane loses nothing.
//!
//! The lane takes a sample in from the start that made the task's thread, before any read of the
//! session's, or, on a thread of the program's, from the run of its body, until that body ends with
//! nothing left (`DispatchHeld::live`); outside that a Push is handed where it is read, as every
//! other record of the path's links is. A Push of a path that asks the task is never handed apart from the
//! session's hold, nor repeated by a kept run (`pinned`), so every one goes through the one check
//! of the lane and none overtakes one waiting in it. What waits past the area for room is held
//! beside it, at most what one turn of the path's read brings in, and a sample larger than the
//! whole area is handed out alone once the lane is empty.
//!
//! A path may bound its lane by events and callbacks besides bytes, and state what a full lane
//! does (`dispatch_overload`): `block`, the default, holds the sample and the read waits as above;
//! `reject` refuses it and `keep-latest` takes the newest queued sample out for it, each lost
//! sample counted (`Session::dispatch_dropped_of`), and the path's read never waits for the task.

use alloc::vec::Vec;
use core::mem::MaybeUninit;
use core::ptr::addr_of_mut;

use wz_heap::Block;

#[cfg(feature = "push")]
use wz_session_core::delivery_lane::copied::Admission;
use wz_session_core::delivery_lane::copied::{CopiedLane, LaneBounds, LaneSample};
#[cfg(all(feature = "push", wz_two_ways))]
use wz_session_core::driver_loop::InPlaceRecord;
use wz_session_core::key_gate::ClassId;
use wz_session_core::limits::SessionLimits;
use wz_session_core::link_restriction::FaceLink;
use wz_session_core::link_settings::RowPath;
#[cfg(feature = "push")]
use wz_session_core::policy::SubscriberOverload;
use wz_session_core::session_tables::PinnedFanOut;
#[cfg(feature = "push")]
use wz_session_core::sink::SampleRef;

use super::super::pinned::Walk;
use super::super::{lock, ClockSource, CoopLinks, EngineCallbacks, Session};
use super::{PathRun, PathTask, PathTaskTable};
use crate::atomic::Ordering;
use wz_platform::os;

/// The name of a path's dispatch task below the path's own.
pub(super) const DISPATCH_TASK: &str = "dispatch";

/// What a sample's fan-out reads of the face it came over, kept beside it in the lane: the key
/// gate's class of the face's peer and the face's link.
#[derive(Clone, Copy)]
pub(super) struct Came {
    class: Option<ClassId>,
    link: FaceLink,
    /// The place of the face a Push of a number came on, and how it came.
    #[cfg(wz_two_ways)]
    way: Option<(usize, super::super::two_ways::Way)>,
}

/// What a path's dispatch task holds under its lock.
pub(super) struct DispatchHeld {
    lane: CopiedLane<Came>,
    /// What the lane does with a sample it has no room for, as the path states it: read where a
    /// Push is handed, which a build without `push` hands none of.
    #[cfg(feature = "push")]
    overload: SubscriberOverload,
    /// Whether the task's body takes samples out of the lane, or will: set as the start that made
    /// its thread stands (`Session::open_dispatch_lanes`) or as it begins on the program's, cleared
    /// under the lock once its run is over and the lane is empty, so a sample goes in only where a
    /// body will take it out.
    live: bool,
}

impl DispatchHeld {
    /// The lane of `path`, of the bytes, events and callbacks it names and answering a full lane
    /// as it states, held to the delivery-lane limits of `limits` it leaves unstated, no body
    /// taking from it yet: made in a block of its own, where it stays. `None` for a path that asks
    /// no dispatch task, and, with nothing taken, when the heap has no room for the lane.
    pub(super) fn of(path: &RowPath, limits: &SessionLimits) -> Option<Block<Self>> {
        let tasks = path.tasks();
        let bounds = LaneBounds {
            bytes: tasks.dispatch_bytes?,
            events: tasks.dispatch_events,
            callbacks: tasks.dispatch_callbacks,
        };
        // SAFETY: any bytes are a `MaybeUninit`.
        let mut place = unsafe { Block::<MaybeUninit<Self>>::try_zeroed() }?;
        let at = place.as_mut_ptr();
        // SAFETY: `at` points at storage for one `Self` that holds no value, reached through
        // nothing else here, and a `MaybeUninit` of a field lies where the field does.
        let lane =
            unsafe { &mut *addr_of_mut!((*at).lane).cast::<MaybeUninit<CopiedLane<Came>>>() };
        CopiedLane::try_bounded_in(lane, limits, bounds)?;
        // SAFETY: the lane is written above and the other fields here, each once, so the value is
        // whole in the block, whose place, of the same layout, is handed on once.
        unsafe {
            #[cfg(feature = "push")]
            addr_of_mut!((*at).overload).write(tasks.dispatch_overload);
            addr_of_mut!((*at).live).write(false);
            Some(Block::from_raw(Block::into_raw(place).cast::<Self>()))
        }
    }

    /// The samples the lane lost since the open: refused, taken out for a newer one, or left
    /// waiting when the session ended, whatever their reliability.
    #[cfg(any(feature = "link-facts", all(test, wz_owners, wz_host_listen_tests)))]
    fn lost(&self) -> u64 {
        let stats = self.lane.stats();
        let lost = stats
            .dropped_best_effort
            .saturating_add(stats.dropped_reliable);
        u64::try_from(lost).unwrap_or(u64::MAX)
    }
}

impl PathTaskTable {
    /// The dispatch task of the path `path`, where it asks one.
    #[cfg(any(feature = "push", feature = "link-facts", wz_owners))]
    fn dispatch_of(&self, path: u8) -> Option<&PathTask> {
        self.tasks
            .get(self.leases_end()..)?
            .iter()
            .find(|task| task.path == path)
    }

    /// The dispatch task of the path the link in row `at` stands at, where it asks one: what
    /// the hand of the link's Pushes reads.
    #[cfg(feature = "push")]
    pub(in super::super) fn dispatch_of_row(&self, at: usize) -> Option<&PathTask> {
        self.dispatch_of(self.of_row(at)?)
    }
}

impl<L: CoopLinks + 'static, C: ClockSource + Clone + 'static, Abi: EngineCallbacks>
    Session<L, C, Abi>
{
    /// How many dispatch tasks of its paths the session runs: one for each path that asks one,
    /// where it runs the paths' receive tasks, whose reads they hold back, and none elsewhere,
    /// where the session's read reads every link and hands what it reads itself.
    pub(super) fn dispatches_run(&self) -> usize {
        if self.reads_run() == 0 {
            return 0;
        }
        self.paths.dispatches
    }

    /// Copy `sample`, which came as `came` says, into the lane of the dispatch task `task`,
    /// for the task to hand: `false`, with nothing done, where no body of the task takes from
    /// the lane, the caller then handing it itself. A Push of a number, `way` where the place of the
    /// face it came on is `at`, is judged as it is handed: one the lane loses was handed to nobody.
    // Out of line: what the copy works with is in no frame of a callback the caller runs itself.
    #[cfg(feature = "push")]
    #[inline(never)]
    pub(in super::super) fn dispatch_sample(
        &self,
        task: &PathTask,
        sample: &SampleRef<'_>,
        &(_, class, link): &super::super::registry::PushCame,
        #[cfg(wz_two_ways)] (at, record): (usize, &InPlaceRecord<'_, '_>),
    ) -> bool {
        let came = Came {
            class,
            link,
            #[cfg(wz_two_ways)]
            way: super::super::two_ways::Way::of(record).map(|way| (at, way)),
        };
        let mut held = lock(&task.held);
        let Some(dispatch) = held.dispatch.as_mut().filter(|dispatch| dispatch.live) else {
            return false;
        };
        // Under `block` the lane refuses nothing it could ever hold; under the other answers it
        // counts the sample it refuses or takes out, and the read goes on.
        let overload = dispatch.overload;
        if dispatch.lane.admit_with(sample, overload, came) != Admission::Refused {
            task.woken.notify_all();
        }
        true
    }

    /// The samples the dispatch lane of the path `path` lost since the open
    /// (`DispatchHeld::lost`): none where it asks no dispatch task. Read by the link facts door
    /// alone.
    #[cfg(feature = "link-facts")]
    pub(crate) fn dispatch_dropped_of(&self, path: u8) -> u64 {
        self.paths
            .dispatch_of(path)
            .and_then(|task| lock(&task.held).dispatch.as_ref().map(|lane| lane.lost()))
            .unwrap_or(0)
    }

    /// The samples the dispatch lanes of every path of the session lost since the open, summed,
    /// saturating. Read by the session's counts, and by a test of a lane that refuses.
    #[cfg(any(feature = "session-counts", all(test, wz_owners, wz_host_listen_tests)))]
    pub(crate) fn dispatch_dropped(&self) -> u64 {
        self.paths
            .tasks
            .get(self.paths.leases_end()..)
            .unwrap_or_default()
            .iter()
            .filter_map(|task| lock(&task.held).dispatch.as_ref().map(|lane| lane.lost()))
            .fold(0, u64::saturating_add)
    }

    /// Whether samples wait outside the lane of the dispatch task of the path `path`, as its read
    /// finds them (`Self::wait_dispatched`).
    #[cfg(all(test, wz_owners, wz_host_listen_tests))]
    pub(crate) fn dispatch_holds(&self, path: u8) -> bool {
        self.paths.dispatch_of(path).is_some_and(|task| {
            lock(&task.held)
                .dispatch
                .as_ref()
                .is_some_and(|dispatch| dispatch.lane.holds())
        })
    }

    /// Wait, on the receive task of the path `path` in the run `run`, while samples its links
    /// delivered wait outside the lane of the path's dispatch task: the path's links are not read
    /// until the task took them in, or until the run is over or the session ended.
    #[cfg(wz_owners)]
    pub(super) fn wait_dispatched(&self, path: u8, run: usize) {
        let Some(task) = self.paths.dispatch_of(path) else {
            return;
        };
        let mut held = lock(&task.held);
        while held
            .dispatch
            .as_ref()
            .is_some_and(|dispatch| dispatch.live && dispatch.lane.holds())
            && self.runs_in(run)
        {
            #[cfg(test)]
            self.takes.dispatch_waits.fetch_add(1, Ordering::Relaxed);
            held = task.drained.wait(held);
        }
    }

    /// Have the lane of each dispatch task whose thread the library made take samples in, before the
    /// start that made it stands: no thread of the run has read yet, and each of these has a body to
    /// come, which hands what its lane took in even where its run is over before it begins.
    pub(in super::super) fn open_dispatch_lanes(&self) {
        let tasks = self.paths.tasks.get(self.paths.leases_end()..);
        for task in tasks.unwrap_or_default() {
            let mut held = lock(&task.held);
            let made = matches!(held.run, Some(PathRun::Own(..)));
            if let Some(dispatch) = held.dispatch.as_mut().filter(|_| made) {
                dispatch.live = true;
            }
        }
    }

    /// The body of the dispatch task `index` in the run `run`: each sample of its lane, in
    /// order, handed to the subscribers its key reaches, the lane completed and what waited
    /// beside it taken in after each, until the run is over and the lane is empty, or the session
    /// ended, which hands nothing more.
    pub(super) fn run_dispatch(&self, index: usize, run: usize) {
        let Some(task) = self.paths.tasks.get(index) else {
            return;
        };
        #[cfg(all(test, feature = "std", wz_owners))]
        wz_host_test_support::stall::until("the test to let the dispatch task begin", || {
            !self.takes.dispatch_late.load(Ordering::SeqCst)
        });
        {
            let mut held = lock(&task.held);
            let Some(dispatch) = held.dispatch.as_mut() else {
                return;
            };
            dispatch.live = true;
        }
        task.on.store(os::current_word(), Ordering::Release);
        let mut scratch = Vec::new();
        while let Some((meta, came, in_lane)) = self.next_dispatched(task, run, &mut scratch) {
            #[cfg(test)]
            self.takes.dispatched.fetch_add(1, Ordering::Relaxed);
            let sample = LaneSample::of(&scratch, &meta);
            let record = sample.record();
            if let Some(held) = self.live() {
                let mut fan = PinnedFanOut::new(record.keyexpr, came.class).through(came.link);
                #[cfg(wz_two_ways)]
                let mut held = held;
                #[cfg(wz_two_ways)]
                let _runs;
                #[cfg(wz_two_ways)]
                if let Some(way) = came.way {
                    _runs = self.handed_once(&mut held, &mut fan, way);
                }
                let reached = self.pin_and_call(held, Walk::Sample(&record, &mut fan), false);
                #[cfg(all(test, feature = "push"))]
                if reached > 0 {
                    self.takes.pinned_samples.fetch_add(1, Ordering::Relaxed);
                }
                #[cfg(not(all(test, feature = "push")))]
                let _ = reached;
            }
            let mut held = lock(&task.held);
            if let Some(dispatch) = held.dispatch.as_mut() {
                if in_lane {
                    dispatch.lane.complete();
                }
                dispatch.lane.admit_held();
            }
            task.drained.notify_all();
        }
        task.on.store(0, Ordering::Release);
    }

    /// The next sample of the dispatch task `task`'s lane, copied out into `scratch`, and
    /// whether it holds the lane's head, which the task completes once handed: waited for while
    /// none is there and the run `run` goes on. `None` once the run is over and the lane
    /// empty, the body then no longer live, or once the session ended, what waits then lost.
    fn next_dispatched(
        &self,
        task: &PathTask,
        run: usize,
        scratch: &mut Vec<u8>,
    ) -> Option<(
        wz_session_core::delivery_lane::copied::SampleMeta,
        Came,
        bool,
    )> {
        let mut held = lock(&task.held);
        loop {
            let dispatch = held.dispatch.as_mut()?;
            if self.shut().is_some() {
                dispatch.lane.lose_held();
                dispatch.live = false;
                task.drained.notify_all();
                return None;
            }
            if let Some((meta, came)) = dispatch.lane.take_head_with(scratch) {
                return Some((meta, came, true));
            }
            if let Some((meta, came)) = dispatch.lane.take_alone_with(scratch) {
                return Some((meta, came, false));
            }
            if dispatch.lane.is_broken() {
                // A lane whose slots disagree with its counts hands nothing more out, and the read
                // waiting for it would wait for ever: the session ends as when its links end it.
                dispatch.lane.lose_held();
                dispatch.live = false;
                task.drained.notify_all();
                drop(held);
                self.end_with_links();
                return None;
            }
            if !self.runs_in(run) {
                dispatch.live = false;
                task.drained.notify_all();
                return None;
            }
            held = task.woken.wait(held);
        }
    }
}

#[cfg(all(test, feature = "std"))]
mod tests {
    use super::*;
    use crate::tests::redial_heap::{held_after, refusal_owed, refuse_after};
    use core::alloc::Layout;
    use core::num::NonZeroUsize;
    use wz_session_core::link_settings::{
        LinkSettings, LinkStatements, PathTasks as Asked, RowStatements,
    };
    use wz_session_core::transport_refusal::EndpointAt;

    /// The bytes of the lane a path asks.
    const LANE: usize = 4_099;

    /// One path, of one endpoint, whose read is its own and whose lane holds `dispatch_bytes`.
    fn one_path(dispatch_bytes: Option<NonZeroUsize>) -> RowStatements {
        let mut statements = LinkStatements::new();
        let tasks = Asked {
            receive: true,
            dispatch_bytes,
            ..Asked::NONE
        };
        statements
            .state_path("p", &["tcp/127.0.0.1:7000"], LinkSettings::default(), tasks)
            .expect("a path of one endpoint");
        statements
            .bind([(EndpointAt::Dial(0), "tcp/127.0.0.1:7000")].into_iter())
            .expect("the heap has room")
    }

    fn path(statements: &RowStatements) -> &RowPath {
        statements.paths().next().expect("the path stated")
    }

    /// A path that asks no dispatch task has no lane, and one that asks it a lane no body takes
    /// from yet, answering a full lane as the path states, which gives back all it took. Turned
    /// red by a lane made for a path that dispatches nothing, or one made live.
    #[test]
    fn a_path_that_asks_a_dispatch_task_alone_has_a_lane_no_body_takes_from_yet() {
        let limits = SessionLimits::defaults();
        assert!(DispatchHeld::of(path(&one_path(None)), &limits).is_none());
        let asked = one_path(NonZeroUsize::new(LANE));
        let held = held_after(|| {
            let lane = DispatchHeld::of(path(&asked), &limits).expect("room");
            assert!(!lane.live, "no body takes from it yet");
            assert!(!lane.lane.holds(), "nothing waits beside it");
            #[cfg(feature = "push")]
            assert_eq!(lane.overload, path(&asked).tasks().dispatch_overload);
        });
        assert_eq!(held, 0, "the lane gives back what it took");
    }

    /// The heap refusing the lane's block or its area refuses the lane with nothing left taken.
    /// Turned red by a refusal of the area that keeps the block taken before it, or by an
    /// allocation there the heap is not let refuse.
    #[test]
    fn a_refusal_of_the_lanes_block_or_area_leaves_nothing_taken() {
        let limits = SessionLimits::defaults();
        let asked = one_path(NonZeroUsize::new(LANE));
        let area = Layout::array::<u8>(LANE).expect("a lane's area");
        for (at, layout) in [Layout::new::<DispatchHeld>(), area]
            .into_iter()
            .enumerate()
        {
            let mut refused = false;
            let held = held_after(|| {
                refuse_after(layout, 0);
                refused = DispatchHeld::of(path(&asked), &limits).is_none();
            });
            assert!(!refusal_owed(), "place {at}: the heap was never asked");
            assert!(refused, "place {at}: the lane is refused");
            assert_eq!(held, 0, "place {at}: something stayed taken");
        }
    }
}
