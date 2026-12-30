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

use alloc::vec::Vec;

use wz_runtime_coop::kept::Shared;
use wz_runtime_coop::session_drive::{AnySet, LinkWaits, WaitOn};

use super::super::leader_seat::LentSet;
use super::super::owners::{Owned, OwnedRun, RowOwner, MOST_OWNERS};
use super::super::{lock, ClockSource, CoopLinks, EngineCallbacks, Session};
use super::{PathTask, PathTaskTable, MOST_PATH_TASKS};
use crate::atomic::Ordering;
use wz_platform::os;
use wz_session_core::link::HeapRefused;

/// The most faces one wait of a path's set answers: one that finds more answers the rest at the
/// next, which finds them ready at once.
const PATH_KEYS: usize = 16;

/// What a path's receive task holds of the faces it reads, under the task's lock.
#[derive(Default)]
pub(super) struct ReadHeld {
    /// The owner of rows the task's body is while it takes in the faces it is given, in the run it
    /// reads in: put here as the body begins, taken back as it ends. A face is given to this owner
    /// and let go of by it, so no row is marked with a run its body does not let go of it in.
    reader: Option<RowOwner>,
    /// The faces given since the task's last turn took them in.
    given: Vec<Owned>,
    /// The faces the task holds, its turns' list kept apart by its thread: what a close made on
    /// the task's own thread lets go of, from below the turn that holds that list.
    faces: Vec<Owned>,
    /// The task's readiness set, made at its first start and kept for the session's life.
    pub(super) set: Option<Shared<AnySet>>,
}

impl PathTaskTable {
    /// The receive task of the path `path`, where it asks one.
    fn read_of(&self, path: u8) -> Option<usize> {
        self.tasks
            .get(..self.reads)?
            .iter()
            .position(|task| task.path == path)
    }

    /// Whether the row `at` stands at a path that asks a receive task, which has its face
    /// (`Session::give_path`).
    #[cfg(feature = "task-attributes")]
    pub(in super::super) fn reads_row(&self, at: usize) -> bool {
        self.of_row(at)
            .is_some_and(|path| self.read_of(path).is_some())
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
    /// Make the set of a path's receive task at its first start: refused where the heap has no room
    /// for it, or the stack makes none.
    pub(super) fn path_set(&self, held: &mut ReadHeld) -> Result<(), os::ThreadRefused> {
        if held.set.is_none() {
            let made = LinkWaits::ready_set(self.rooms.waits())
                .map_err(|HeapRefused| os::ThreadRefused::NoRoom)?
                .ok_or(os::ThreadRefused::NoThread)?;
            let set = Shared::try_boxed(made).map_err(|_| os::ThreadRefused::NoRoom)?;
            held.set = Some(set);
        }
        Ok(())
    }

    /// Give the face of row `at`, whose link's own entry of a wait is `on`, to the receive task
    /// of its path where its link stands at an endpoint a path's receive task reads: `None` where
    /// none does, the face then the pool's to have; `Some(false)` where no body of the task takes
    /// faces in the run `run`, the face then the seat's: a body of a run that is over is given
    /// none, whatever it still does; nor is one the heap has no room to give. The task has its set hold the link as it takes the face in, as
    /// it alone does: the number of a socket its turn closed may be the new link's, and the set lets
    /// go of the ended one after that turn. Its caller holds the reader's lock,
    /// under which `run` is the run now, and wakes the task (`Session::give_owner`).
    pub(in super::super) fn give_path(&self, at: usize, on: WaitOn, run: usize) -> Option<bool> {
        let index = self.paths.read_of(self.paths.of_row(at)?)?;
        let task = self.paths.tasks.get(index)?;
        let mut held = lock(&task.held);
        let row = self.direct.get(at)?;
        let reader = held.read.reader.filter(|reader| reader.run() == run);
        let Some(reader) = reader.filter(|_| held.read.set.is_some()) else {
            return Some(false);
        };
        if self.shut().is_some() {
            return Some(false);
        }
        // The task takes in what it was given with no allocation of its list's.
        let ReadHeld { given, faces, .. } = &mut held.read;
        if given.try_reserve(1).is_err()
            || faces.try_reserve(given.len().saturating_add(1)).is_err()
        {
            return Some(false);
        }
        self.owners.give(at, reader);
        given.push(Owned {
            at,
            on: Some(on),
            link: row.words.gate.link(),
            room: false,
            owed: true,
        });
        Some(true)
    }

    /// Whether the calling thread runs the receive task that is the owner `member` of a row: `None`
    /// where `member` is none of the session's receive tasks, a thread of the pool's.
    #[cfg(wz_reads_on)]
    pub(in super::super) fn path_task_here(&self, member: usize) -> Option<bool> {
        let index = member.checked_sub(MOST_OWNERS)?;
        let task = self.paths.tasks.get(index)?;
        Some(task.on.load(Ordering::Acquire) == os::current_word())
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

    /// Let go of every face the task `task`, whose turn the calling thread is in, holds or was
    /// given, and give them back to the seat: its turn finds none of them its own from here. A
    /// dispatch task holds none.
    pub(super) fn let_go_here(&self, task: &PathTask) {
        let mut back = LentSet::new();
        {
            let mut held = lock(&task.held);
            let ReadHeld {
                reader,
                given,
                faces,
                set,
            } = &mut held.read;
            let Some(reader) = reader.take() else {
                return;
            };
            faces.append(given);
            for mut owned in faces.drain(..) {
                if let (Some(set), Some(face)) = (set.as_ref(), self.direct.get(owned.at)) {
                    owned.let_go(super::super::direct::held_link(face, owned.link), set);
                }
                if self.owners.release(owned.at, reader) {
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
        let reader = RowOwner::new(member, run);
        let set = {
            let mut held = lock(&path.held);
            let Some(set) = held.read.set.clone().filter(|_| self.run_now() == run) else {
                return;
            };
            held.read.reader = Some(reader);
            set
        };
        path.on.store(os::current_word(), Ordering::Release);
        let mut mine = OwnedRun::default();
        let mut keys = [0usize; PATH_KEYS];
        let mut found = 0usize;
        loop {
            let mut back = LentSet::new();
            {
                let mut held = lock(&path.held);
                let ReadHeld { given, faces, .. } = &mut held.read;
                if mine.faces.try_reserve(given.len()).is_err() {
                    // No room to turn them in: they are the seat's again, which reads them.
                    for owned in given.drain(..) {
                        if self.owners.release(owned.at, reader) {
                            back.lend(owned.at);
                        }
                    }
                }
                for owned in given.iter_mut() {
                    if owned.on.is_some_and(|on| !set.hold(on, owned.at, false)) {
                        // Asked again at its first turn, which gives the face back where refused.
                        owned.on = None;
                    }
                }
                faces.extend_from_slice(given);
                mine.faces.append(given);
            }
            self.back_owned(back);
            let came = keys.get(..found).unwrap_or_default();
            // What the path's links delivered past its dispatch task's bound is taken in first.
            #[cfg(feature = "link-dispatch")]
            self.wait_dispatched(path.path, run);
            let pass = self.own_pass(member, run, 0, &mut mine, came, &set);
            if !pass.gone.none() {
                self.leave_path(path, &set, reader, |at| pass.gone.holds(at));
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
                reader,
                given,
                faces,
                ..
            } = &mut held.read;
            *reader = None;
            faces.append(given);
        }
        self.leave_path(path, &set, reader, |_| true);
        path.on.store(0, Ordering::Release);
        wz_session_core::diag::flush();
    }

    /// The faces of the receive task `path` that `which` names are its body `reader`'s no longer:
    /// each let go of by its set and its row's owner released, then given back to the session's
    /// seat.
    /// A face a close on the task's own thread let go of already (`Self::stop_path_tasks`) is no
    /// longer among them.
    fn leave_path(
        &self,
        path: &PathTask,
        set: &AnySet,
        reader: RowOwner,
        which: impl Fn(usize) -> bool,
    ) {
        let mut back = LentSet::new();
        lock(&path.held).read.faces.retain_mut(|owned| {
            if !which(owned.at) {
                return true;
            }
            if let Some(face) = self.direct.get(owned.at) {
                owned.let_go(super::super::direct::held_link(face, owned.link), set);
            }
            if self.owners.release(owned.at, reader) {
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
            .is_some_and(|task| lock(&task.held).read.reader.is_some())
    }
}

// A row's mark holds the place of its owner in a byte, the pool's and the receive tasks' alike.
const _: () = assert!(MOST_OWNERS + MOST_PATH_TASKS < u8::MAX as usize);
