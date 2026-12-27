// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A path's receive task: an owner of the session's faces as a thread of the process's pool is
//! (`owners`), turning its faces by the same turn (`Session::own_pass`), with its own readiness
//! set and its own mark in the session's record of who owns each row, past the pool's places. It
//! differs from a pool's owner in two things. It is the session's and the path's, never the
//! process's: a face of the path goes to it alone, never to the pool, and it takes no face of
//! another owner. And it is a task of the session's, run as the read task is (`path_tasks`).
//!
//! A face comes to the task as it comes to the pool: the read in the seat brings its link up and,
//! once it may be owned, hands it on, here to the task of the path its endpoint belongs to
//! (`Session::give_path`). Until the task runs in the session's run of read tasks the seat reads
//! the face. Where the session's stack makes no readiness sets the session runs no path's receive
//! task, and its read reads every link.

use alloc::sync::Arc;
use alloc::vec::Vec;

use wz_runtime_coop::session_drive::{AnySet, LinkWaits, WaitOn};

use super::super::leader_seat::LentSet;
use super::super::owners::{Owned, OwnedRun, MOST_OWNERS};
use super::super::{lock, ClockSource, CoopLinks, EngineCallbacks, Session};
use super::{PathRun, PathTask, PathTasks, MOST_PATH_TASKS};
use crate::atomic::Ordering;
use wz_platform::os;

/// The most faces one wait of a path's set answers: one that finds more answers the rest at the
/// next, which finds them ready at once.
const PATH_KEYS: usize = 16;

/// What a path's receive task holds of the faces it reads, under the task's lock.
#[derive(Default)]
pub(super) struct ReadHeld {
    /// Whether the task's thread reads the faces it is given: set as its body begins in the run
    /// current, cleared under the lock as it ends, so a face is given only to a body that will
    /// take it in.
    live: bool,
    /// The run of read tasks the body reads in, while it is live.
    body_run: usize,
    /// The faces given since the task's last turn took them in.
    given: Vec<Owned>,
    /// The faces the task holds, its turns' list kept apart by its thread: what a close made on
    /// the task's own thread lets go of, from below the turn that holds that list.
    faces: Vec<Owned>,
    /// The task's readiness set, made at its first start and kept for the session's life.
    pub(super) set: Option<Arc<AnySet>>,
}

impl PathTasks {
    /// The receive task of the path `path`, where it asks one.
    fn read_of(&self, path: u8) -> Option<usize> {
        self.tasks
            .get(..self.reads)?
            .iter()
            .position(|task| task.path == path)
    }

    /// Whether the calling thread runs a task of the session's paths that calls the program: a
    /// receive task, or a dispatch task.
    pub(in super::super) fn runs_here(&self) -> bool {
        let here = os::current_word();
        let on_here = |tasks: &[PathTask]| {
            tasks
                .iter()
                .any(|task| task.on.load(Ordering::Acquire) == here)
        };
        #[cfg(feature = "link-dispatch")]
        if on_here(self.tasks.get(self.leases_end()..).unwrap_or_default()) {
            return true;
        }
        on_here(self.tasks.get(..self.reads).unwrap_or_default())
    }
}

/// The owner a path's receive task `task` is in the session's record of who owns each row: past
/// the pool's.
const fn member_of(task: usize) -> usize {
    MOST_OWNERS.saturating_add(task)
}

impl<L: CoopLinks + 'static, C: ClockSource + Clone + 'static, Abi: EngineCallbacks>
    Session<L, C, Abi>
{
    /// The set of a path's receive task, made at its first start where the stack makes one.
    pub(super) fn path_set(&self, held: &mut ReadHeld) -> Option<Arc<AnySet>> {
        if held.set.is_none() {
            held.set = LinkWaits::ready_set(self.rooms.waits()).map(Arc::new);
        }
        held.set.clone()
    }

    /// Give the face of row `at`, whose link's own entry of a wait is `on`, to the receive task
    /// of its path where its link stands at an endpoint a path's receive task reads: `None` where
    /// none does, the face then the pool's to have; `Some(false)` where the task does not run in
    /// the run `run` or its set refused the link, the face then the seat's.
    pub(in super::super) fn give_path(&self, at: usize, on: WaitOn, run: usize) -> Option<bool> {
        let index = self.paths.read_of(self.paths.of_row(at)?)?;
        let task = self.paths.tasks.get(index)?;
        let mut held = lock(&task.held);
        let runs = match held.run.as_ref() {
            Some(PathRun::Own(_)) => true,
            Some(PathRun::Running { run: ran }) => *ran == run,
            _ => false,
        };
        if !(runs && held.read.live) || self.run_now() != run || self.closed.load(Ordering::Acquire)
        {
            return Some(false);
        }
        let Some(set) = held.read.set.clone() else {
            return Some(false);
        };
        if !set.hold(on, at, false) {
            return Some(false);
        }
        self.owners.give(at, member_of(index), run);
        held.read.given.push(Owned {
            at,
            on: Some(on),
            room: false,
            owed: true,
        });
        drop(held);
        set.wake();
        Some(true)
    }

    /// Wake the receive task that is the owner `member` of a row: `false` where `member` is
    /// none of the session's receive tasks, a thread of the pool's.
    pub(in super::super) fn wake_path_task(&self, member: usize) -> bool {
        let Some(index) = member
            .checked_sub(MOST_OWNERS)
            .filter(|&index| index < self.paths.reads)
        else {
            return false;
        };
        self.wake_task(index);
        true
    }

    /// Let go of every face the receive task `index`, whose turn the calling thread is in, holds
    /// or was given, and give them back to the seat: its turn finds none of them its own from
    /// here.
    pub(super) fn let_go_here(&self, index: usize, task: &PathTask) {
        let member = member_of(index);
        let mut back = LentSet::new();
        {
            let mut held = lock(&task.held);
            let ReadHeld {
                live,
                given,
                faces,
                set,
                body_run,
            } = &mut held.read;
            *live = false;
            faces.append(given);
            for owned in faces.drain(..) {
                if let (Some(set), Some(on)) = (set.as_ref(), owned.on) {
                    set.let_go(on);
                }
                if self.owners.release(owned.at, member, *body_run) {
                    back.lend(owned.at);
                }
            }
        }
        self.back_owned(back);
    }

    /// The body of the receive task `index` in the run `run`: its faces' turns
    /// ([`Self::own_pass`]), each followed by one wait on its set bounded as the turn asked, until
    /// the run is over or the session ended. Every face it holds then goes back to the seat.
    pub(super) fn run_path(&self, index: usize, run: usize) {
        let Some(path) = self.paths.tasks.get(index) else {
            return;
        };
        let member = member_of(index);
        let set = {
            let mut held = lock(&path.held);
            if self.run_now() != run {
                return;
            }
            held.read.live = true;
            held.read.body_run = run;
            held.read.set.clone()
        };
        let Some(set) = set else {
            lock(&path.held).read.live = false;
            return;
        };
        path.on.store(os::current_word(), Ordering::Release);
        let mut mine = OwnedRun::default();
        let mut keys = [0usize; PATH_KEYS];
        let mut found = 0usize;
        loop {
            {
                let mut held = lock(&path.held);
                let ReadHeld { given, faces, .. } = &mut held.read;
                faces.extend_from_slice(given);
                mine.faces.append(given);
            }
            let came = keys.get(..found).unwrap_or_default();
            // What the path's links delivered past its dispatch task's bound is taken in first.
            #[cfg(feature = "link-dispatch")]
            self.wait_dispatched(path.path, run);
            let pass = self.own_pass(member, run, 0, &mut mine, came, &set);
            if !pass.gone.none() {
                self.leave_path(path, &set, member, run, |at| pass.gone.holds(at));
                mine.faces.retain(|owned| !pass.gone.holds(owned.at));
            }
            let Some(wait_ms) = pass.wait_ms else {
                break;
            };
            wz_session_core::diag::flush();
            found = set.wait(&mut keys, wait_ms);
        }
        // Given no face from here on: the ones given since the last turn go back with the rest.
        {
            let mut held = lock(&path.held);
            let ReadHeld {
                live, given, faces, ..
            } = &mut held.read;
            *live = false;
            faces.append(given);
        }
        self.leave_path(path, &set, member, run, |_| true);
        path.on.store(0, Ordering::Release);
        wz_session_core::diag::flush();
    }

    /// The faces of the receive task `path` that `which` names are the task's no longer: each
    /// let go of by its set and its row's owner released, then given back to the session's seat.
    /// A face a close on the task's own thread let go of already (`Self::stop_path_tasks`) is no
    /// longer among them.
    fn leave_path(
        &self,
        path: &PathTask,
        set: &AnySet,
        member: usize,
        run: usize,
        which: impl Fn(usize) -> bool,
    ) {
        let mut back = LentSet::new();
        lock(&path.held).read.faces.retain(|owned| {
            if !which(owned.at) {
                return true;
            }
            if let Some(on) = owned.on {
                set.let_go(on);
            }
            if self.owners.release(owned.at, member, run) {
                back.lend(owned.at);
            }
            false
        });
        self.back_owned(back);
    }
}

// Read by the listening host's tests alone (`tests::listen_host`), built where they are.
#[cfg(all(
    test,
    feature = "std",
    feature = "listen",
    feature = "query",
    feature = "queryable"
))]
impl<L: CoopLinks + 'static, C: ClockSource + Clone + 'static, Abi: EngineCallbacks>
    Session<L, C, Abi>
{
    /// How many rows of the session the receive task `task` owns now.
    pub(crate) fn rows_of_path_task(&self, task: usize) -> usize {
        (0..crate::arena::MAX_FACE_SETS)
            .filter(|&at| self.owners.owner_of(at) == Some(member_of(task)))
            .count()
    }

    /// Whether the body of the receive task `task` takes in the faces it is given.
    // Read by the search beside a stop alone (`tests::owned_faces`), built where it is.
    #[cfg(all(feature = "driven-reader", feature = "model", feature = "push"))]
    pub(crate) fn path_reads(&self, task: usize) -> bool {
        self.paths
            .tasks
            .get(task)
            .is_some_and(|task| lock(&task.held).read.live)
    }
}

// A row's mark holds the place of its owner in a byte, the pool's and the receive tasks' alike.
const _: () = assert!(MOST_OWNERS + MOST_PATH_TASKS < u8::MAX as usize);
