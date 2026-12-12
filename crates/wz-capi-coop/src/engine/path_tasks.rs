// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The receive task of a path (`link-tasks`, `docs/design/link-paths.md` section 4): a thread of
//! its own, named as the path is, that reads every link standing at an endpoint the path bundles,
//! while no other reader of the session reads them. A link that floods, or a callback that blocks
//! on one, delays no link outside the path, and a link outside the path delays none of the path's,
//! as upstream gives each link a receive task of its own
//! (`io/zenoh-transport/src/unicast/universal/link.rs` @
//! `.spawn_with_rt(zenoh_runtime::ZRuntime::RX, task);`).
//!
//! The task is an owner of the session's faces as a thread of the process's pool is (`owners`),
//! and turns its faces by the same turn (`Session::own_pass`): its own readiness set, its own
//! mark in the session's record of who owns each row, past the pool's places. It differs from a
//! pool's owner in two things. It is the session's and the path's, never the process's: a face
//! of the path goes to it alone, never to the pool, and it takes no face of another owner. And it
//! is a task of the session's, run as the read task is: on a thread the library makes at the read
//! task's start, or armed for a thread the program makes and run there
//! ([`Session::arm_path_task`], [`Session::run_path_task`]), ended by the read task's stop.
//!
//! A face comes to the task as it comes to the pool: the read in the seat brings its link up and,
//! once it may be owned, hands it on, here to the task of the path its endpoint belongs to
//! (`Self::give_path`). Until the task runs in the session's run of read tasks the seat reads
//! the face. Where the session's stack makes no readiness sets the session runs no path's task
//! (`Self::path_task_count`), and its read reads every link.

use alloc::ffi::CString;
use alloc::string::String;
use alloc::sync::Arc;
use alloc::vec::Vec;
use core::ffi::CStr;

use wz_platform::os::{self, JoinHandle};
use wz_runtime_coop::session_drive::{LinkWaits, ReadySet, WaitOn};
use wz_session_core::link_settings::LinkStatements;

use super::leader_seat::LentSet;
use super::owners::{Owned, OwnedRun, MOST_OWNERS};
use super::{lock, ClockSource, CoopLinks, EngineCallbacks, ProgramTaskRefused, Session};
use crate::arena::MAX_FACE_SETS;
use crate::atomic::{AtomicU8, AtomicUsize, Ordering};

/// The most paths of one session that run a receive task: each owns rows under a mark of its own
/// past the pool's places (`owners`), which a row's mark holds in a byte.
pub(crate) const MOST_PATH_TASKS: usize = 8;

/// A row that stands at no endpoint of a path that runs a task.
const NO_PATH: u8 = u8::MAX;

/// The most faces one wait of a path's set answers: one that finds more answers the rest at the
/// next, which finds them ready at once.
const PATH_KEYS: usize = 16;

/// The receive tasks of a session's paths, in the order the statements bundle the paths, and the
/// path each row's link stands at.
pub(super) struct PathTasks {
    tasks: Vec<PathTask>,
    /// The task of the path the link in each row stands at, [`NO_PATH`] for none: written as a
    /// link is placed in the row, read as the row's face is given.
    of_row: [AtomicU8; MAX_FACE_SETS],
}

/// One path's receive task.
struct PathTask {
    /// The path's name, the task's: what the session's task doors name it by.
    name: CString,
    /// The endpoints the path bundles, as the config writes them.
    members: Vec<String>,
    /// The word of the thread the task's body runs on while it runs, `0` while none does: what
    /// tells a stop or a start from a callback of the task's turn, with no lock taken.
    on: AtomicUsize,
    held: os::Mutex<PathHeld>,
    /// Notified, under `held`, when a run of the task on the program's thread returns or its arm
    /// is withdrawn: what a stop waits on, as it joins the library's thread.
    ended: os::Condvar,
}

/// What a path's task holds under its lock.
#[derive(Default)]
struct PathHeld {
    run: Option<PathRun>,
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
    set: Option<Arc<dyn ReadySet>>,
}

/// Who runs a path's task, in which run of read tasks.
enum PathRun {
    /// A thread the library made, joined by a stop.
    Own(JoinHandle),
    /// Armed for a thread the program makes, in the run current when it was armed.
    Armed { run: usize },
    /// Running on a thread of the program's.
    Running { run: usize },
}

impl PathRun {
    /// The run of the program's task, armed or running.
    fn program_run(&self) -> Option<usize> {
        match self {
            Self::Armed { run } | Self::Running { run } => Some(*run),
            Self::Own(_) => None,
        }
    }
}

impl PathTasks {
    /// A task for each path of `statements` that asks its links read apart (`receive`), at most
    /// [`MOST_PATH_TASKS`], which the open judged (`admit_path_tasks`).
    pub(super) fn of(statements: &LinkStatements) -> Self {
        let tasks = statements
            .paths()
            .filter(|path| path.tasks().receive)
            .take(MOST_PATH_TASKS)
            .map(|path| PathTask {
                // A path's name holds no NUL (`LinkStatements::state_path`).
                name: CString::new(path.name()).unwrap_or_default(),
                members: path.members().map(String::from).collect(),
                on: AtomicUsize::new(0),
                held: os::Mutex::new(PathHeld::default()),
                ended: os::Condvar::new(),
            })
            .collect();
        Self {
            tasks,
            of_row: core::array::from_fn(|_| AtomicU8::new(NO_PATH)),
        }
    }

    /// The task of the path that bundles `endpoint`, as the config writes it.
    fn task_of(&self, endpoint: &str) -> Option<usize> {
        self.tasks
            .iter()
            .position(|task| task.members.iter().any(|member| member == endpoint))
    }

    /// The link placed in row `at` stands at `endpoint`, none known with `None`: its face goes
    /// to the task of the path that bundles it, where one does.
    pub(super) fn place(&self, at: usize, endpoint: Option<&str>) {
        let task = endpoint
            .and_then(|endpoint| self.task_of(endpoint))
            .and_then(|task| u8::try_from(task).ok())
            .unwrap_or(NO_PATH);
        if let Some(row) = self.of_row.get(at) {
            row.store(task, Ordering::Release);
        }
    }

    /// The task row `at`'s face goes to.
    fn of_row(&self, at: usize) -> Option<usize> {
        let task = self.of_row.get(at)?.load(Ordering::Acquire);
        (task != NO_PATH).then_some(usize::from(task))
    }

    /// Whether the calling thread runs a path's task of the session.
    pub(super) fn runs_here(&self) -> bool {
        let here = os::current_word();
        self.tasks
            .iter()
            .any(|task| task.on.load(Ordering::Acquire) == here)
    }
}

/// The owner a path's task is in the session's record of who owns each row: past the pool's.
const fn member_of(task: usize) -> usize {
    MOST_OWNERS.saturating_add(task)
}

impl<L: CoopLinks + 'static, C: ClockSource + Clone + 'static, Abi: EngineCallbacks>
    Session<L, C, Abi>
{
    /// How many tasks of its paths the session runs: none where its stack makes no readiness sets,
    /// whose read reads every link, or where it has one reader (its `concurrent-reads` policy off,
    /// which the open refused for a path that asks a task).
    pub(crate) fn path_task_count(&self) -> usize {
        if self.sole_reader || !self.makes_owner_sets() {
            return 0;
        }
        self.paths.tasks.len()
    }

    /// The name of the session's path task `task`: its path's.
    pub(crate) fn path_task_name(&self, task: usize) -> Option<&CStr> {
        (task < self.path_task_count())
            .then(|| self.paths.tasks.get(task))
            .flatten()
            .map(|task| task.name.as_c_str())
    }

    /// The set of the path task `task`, made at its first start where the stack makes one.
    fn path_set(&self, held: &mut PathHeld) -> Option<Arc<dyn ReadySet>> {
        if held.set.is_none() {
            held.set = LinkWaits::ready_set(self.rooms.waits()).map(Arc::from);
        }
        held.set.clone()
    }

    /// Give the face of row `at`, whose link's own entry of a wait is `on`, to the task of its
    /// path where its link stands at an endpoint a path's task reads: `None` where none does,
    /// the face then the pool's to have; `Some(false)` where the task does not run in the run
    /// `run` or its set refused the link, the face then the seat's.
    pub(super) fn give_path(&self, at: usize, on: WaitOn, run: usize) -> Option<bool> {
        let index = self.paths.of_row(at)?;
        let task = self.paths.tasks.get(index)?;
        let mut held = lock(&task.held);
        let runs = match held.run.as_ref() {
            Some(PathRun::Own(_)) => true,
            Some(PathRun::Running { run: ran }) => *ran == run,
            _ => false,
        };
        if !(runs && held.live)
            || self.reader_run.load(Ordering::Acquire) != run
            || self.closed.load(Ordering::Acquire)
        {
            return Some(false);
        }
        let Some(set) = held.set.clone() else {
            return Some(false);
        };
        if !set.hold(on, at, false) {
            return Some(false);
        }
        self.owners.give(at, member_of(index), run);
        held.given.push(Owned {
            at,
            on,
            room: false,
            fresh: true,
        });
        drop(held);
        set.wake();
        Some(true)
    }

    /// Wake the path task that is the owner `member` of a row: `false` where `member` is none
    /// of the session's path tasks, a thread of the pool's.
    pub(super) fn wake_path_task(&self, member: usize) -> bool {
        let Some(task) = member
            .checked_sub(MOST_OWNERS)
            .and_then(|task| self.paths.tasks.get(task))
        else {
            return false;
        };
        if let Some(set) = lock(&task.held).set.as_ref() {
            set.wake();
        }
        true
    }

    /// End the waits of every path task of the session: what ends their turns (a stop, the close)
    /// is read by each once its wait ends.
    pub(super) fn wake_path_tasks(&self) {
        for task in &self.paths.tasks {
            if let Some(set) = lock(&task.held).set.as_ref() {
                set.wake();
            }
        }
    }

    /// Make the library's threads of the path tasks of the run `run` that no thread of the
    /// program's is armed for: `false` where the host gave no thread to one, the threads made
    /// already left to the stop the caller makes.
    pub(super) fn start_path_tasks(&self, run: usize) -> bool {
        for index in 0..self.path_task_count() {
            let Some(task) = self.paths.tasks.get(index) else {
                continue;
            };
            let mut held = lock(&task.held);
            if held.run.is_some() {
                continue;
            }
            if self.path_set(&mut held).is_none() {
                return false;
            }
            let Some(engine) = self.hold() else {
                return true;
            };
            // The task runs in the tracing span current where the read task is started, as the
            // read task's threads do.
            let caller = wz_platform::caller_span::CallerSpan::current();
            let Some((thread, _)) =
                os::spawn(move || caller.in_scope(|| engine.run_path(index, run)))
            else {
                return false;
            };
            held.run = Some(PathRun::Own(thread));
        }
        true
    }

    /// Stop the path tasks of the run `stopped`, which the caller ended, of every run with
    /// `None` (the close): the library's threads are joined, and a run of the program's is waited
    /// for until it returns or is withdrawn. The task whose turn the caller is in (a close from
    /// its callback) is waited for by none: its faces are let go of here, the turn that holds
    /// them below on this stack, and the task ends as that turn returns to it.
    pub(super) fn stop_path_tasks(&self, stopped: Option<usize>) {
        self.wake_path_tasks();
        let here = os::current_word();
        for (index, task) in self.paths.tasks.iter().enumerate() {
            if task.on.load(Ordering::Acquire) == here {
                self.let_go_here(index, task);
                continue;
            }
            let mut held = lock(&task.held);
            match held.run.take() {
                Some(PathRun::Own(thread)) => {
                    drop(held);
                    thread.join();
                }
                program => {
                    held.run = program;
                    while held
                        .run
                        .as_ref()
                        .and_then(PathRun::program_run)
                        .is_some_and(|run| stopped.is_none_or(|stopped| stopped == run))
                    {
                        held = task.ended.wait(held);
                    }
                }
            }
        }
    }

    /// Let go of every face the path task `task`, whose turn the calling thread is in, holds or
    /// was given, and give them back to the seat: its turn finds none of them its own from here.
    fn let_go_here(&self, index: usize, task: &PathTask) {
        let member = member_of(index);
        let mut back = LentSet::new();
        {
            let mut held = lock(&task.held);
            held.live = false;
            let PathHeld {
                given,
                faces,
                set,
                body_run,
                ..
            } = &mut *held;
            faces.append(given);
            for owned in faces.drain(..) {
                if let Some(set) = set.as_ref() {
                    set.let_go(owned.on);
                }
                if self.owners.release(owned.at, member, *body_run) {
                    back.lend(owned.at);
                }
            }
        }
        self.back_owned(back);
    }

    /// Arm the path task `task` for a thread the program makes ([`Self::run_path_task`]): from
    /// here a stop and a close wait for its run to return, or for it to be withdrawn
    /// ([`Self::cancel_path_task`]). [`ProgramTaskRefused::TaskRuns`] while the task runs on a
    /// thread of the library's or is armed; [`ProgramTaskRefused::Closed`] for a closed session.
    pub(crate) fn arm_path_task(&self, task: usize) -> Result<(), ProgramTaskRefused> {
        if Session::is_closed(self) {
            return Err(ProgramTaskRefused::Closed);
        }
        let Some(path) = self
            .paths
            .tasks
            .get(task)
            .filter(|_| task < self.path_task_count())
        else {
            return Err(ProgramTaskRefused::NotArmed);
        };
        // Read under the reader's lock, which every stop moves the run under too.
        let reader = lock(&self.reader);
        let run = self.reader_run.load(Ordering::Acquire);
        let mut held = lock(&path.held);
        drop(reader);
        if held.run.is_some() {
            return Err(ProgramTaskRefused::TaskRuns);
        }
        held.run = Some(PathRun::Armed { run });
        Ok(())
    }

    /// Run the armed path task `task` on the calling thread until it is told to stop or the
    /// session ends. [`ProgramTaskRefused::NotArmed`] for a task not armed, or whose run began;
    /// [`ProgramTaskRefused::NotStarted`] for a session prepared and not started, the task still
    /// armed; [`ProgramTaskRefused::Stopped`] for one stopped, or a session that ended, before its
    /// run began, which runs nothing.
    pub(crate) fn run_path_task(&self, task: usize) -> Result<(), ProgramTaskRefused> {
        let Some(path) = self
            .paths
            .tasks
            .get(task)
            .filter(|_| task < self.path_task_count())
        else {
            return Err(ProgramTaskRefused::NotArmed);
        };
        let run = {
            let mut held = lock(&path.held);
            let Some(PathRun::Armed { run }) = held.run.as_ref() else {
                return Err(ProgramTaskRefused::NotArmed);
            };
            // A prepared session runs no reader before its start: the task stays armed.
            if self.waits_for_start() {
                return Err(ProgramTaskRefused::NotStarted);
            }
            let run = *run;
            if self.path_set(&mut held).is_none() {
                held.run = None;
                path.ended.notify_all();
                return Err(ProgramTaskRefused::Stopped);
            }
            held.run = Some(PathRun::Running { run });
            run
        };
        let ran = match self.hold() {
            Some(engine) if self.reader_run.load(Ordering::Acquire) == run => {
                engine.run_path(task, run);
                Ok(())
            }
            _ => Err(ProgramTaskRefused::Stopped),
        };
        let mut held = lock(&path.held);
        if held.run.as_ref().and_then(PathRun::program_run) == Some(run) {
            held.run = None;
        }
        path.ended.notify_all();
        ran
    }

    /// Withdraw the armed path task `task`, which no thread of the program's will run: a stop
    /// waiting for it returns. [`ProgramTaskRefused::Begun`] once its run has begun;
    /// [`ProgramTaskRefused::NotArmed`] for none armed.
    pub(crate) fn cancel_path_task(&self, task: usize) -> Result<(), ProgramTaskRefused> {
        let Some(path) = self.paths.tasks.get(task) else {
            return Err(ProgramTaskRefused::NotArmed);
        };
        let mut held = lock(&path.held);
        match held.run.as_ref() {
            Some(PathRun::Armed { .. }) => {
                held.run = None;
                path.ended.notify_all();
                Ok(())
            }
            Some(PathRun::Running { .. }) => Err(ProgramTaskRefused::Begun),
            _ => Err(ProgramTaskRefused::NotArmed),
        }
    }

    /// The body of the path task `task` in the run `run`: its faces' turns
    /// ([`Self::own_pass`]), each followed by one wait on its set bounded as the turn asked, until
    /// the run is over or the session ended. Every face it holds then goes back to the seat.
    fn run_path(&self, task: usize, run: usize) {
        let Some(path) = self.paths.tasks.get(task) else {
            return;
        };
        let member = member_of(task);
        let set = {
            let mut held = lock(&path.held);
            if self.reader_run.load(Ordering::Acquire) != run {
                return;
            }
            held.live = true;
            held.body_run = run;
            held.set.clone()
        };
        let Some(set) = set else {
            lock(&path.held).live = false;
            return;
        };
        path.on.store(os::current_word(), Ordering::Release);
        let mut mine = OwnedRun::default();
        let mut keys = [0usize; PATH_KEYS];
        let mut found = 0usize;
        loop {
            {
                let mut held = lock(&path.held);
                let PathHeld { given, faces, .. } = &mut *held;
                faces.extend_from_slice(given);
                mine.faces.append(given);
            }
            let came = keys.get(..found).unwrap_or_default();
            let pass = self.own_pass(member, run, 0, &mut mine, came, &*set);
            if !pass.gone.none() {
                self.leave_path(path, &*set, member, run, |at| pass.gone.holds(at));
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
            held.live = false;
            let PathHeld { given, faces, .. } = &mut *held;
            faces.append(given);
        }
        self.leave_path(path, &*set, member, run, |_| true);
        path.on.store(0, Ordering::Release);
        wz_session_core::diag::flush();
    }

    /// The faces of the path task `path` that `which` names are the task's no longer: each let
    /// go of by its set and its row's owner released, then given back to the session's seat. A
    /// face a close on the task's own thread let go of already (`Self::stop_path_tasks`) is no
    /// longer among them.
    fn leave_path(
        &self,
        path: &PathTask,
        set: &dyn ReadySet,
        member: usize,
        run: usize,
        which: impl Fn(usize) -> bool,
    ) {
        let mut back = LentSet::new();
        lock(&path.held).faces.retain(|owned| {
            if !which(owned.at) {
                return true;
            }
            set.let_go(owned.on);
            if self.owners.release(owned.at, member, run) {
                back.lend(owned.at);
            }
            false
        });
        self.back_owned(back);
    }
}

// Read by the listening host's tests alone (`tests::listen_host`), built where they are.
#[cfg(all(test, feature = "listen", feature = "query", feature = "queryable"))]
impl<L: CoopLinks + 'static, C: ClockSource + Clone + 'static, Abi: EngineCallbacks>
    Session<L, C, Abi>
{
    /// The word of the thread the path task `task`'s body runs on, `0` while none does.
    pub(crate) fn path_task_thread(&self, task: usize) -> usize {
        self.paths
            .tasks
            .get(task)
            .map_or(0, |task| task.on.load(Ordering::Acquire))
    }

    /// How many rows of the session the path task `task` owns now.
    pub(crate) fn rows_of_path_task(&self, task: usize) -> usize {
        (0..MAX_FACE_SETS)
            .filter(|&at| self.owners.owner_of(at) == Some(member_of(task)))
            .count()
    }
}

// A row's mark holds the place of its owner in a byte, the pool's and the paths' tasks alike.
const _: () = assert!(MOST_OWNERS + MOST_PATH_TASKS < u8::MAX as usize);
// The task a row names is held in a byte, past which none is.
const _: () = assert!(MOST_PATH_TASKS < NO_PATH as usize);
