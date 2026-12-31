// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The tasks of a session past its read task: those of its paths (`link-tasks`, `docs/design/link-paths.md` section 4): each
//! a thread of its own, named after its path, run as the session's read task is: on a thread the
//! library makes at the read task's start, or armed for a thread the program makes and run there
//! ([`Session::arm_path_task`], [`Session::run_path_task`]), ended by the read task's stop and
//! by the close. The session's task doors list them after the read task: the receive tasks, then
//! the lease tasks, then the dispatch tasks (`dispatch`).
//!
//! A path's receive task (`reads`) reads every link standing at an endpoint the path bundles,
//! while no other reader of the session reads them: a link that floods, or a callback that blocks
//! on one, delays no link outside the path, and a link outside the path delays none of the path's,
//! as upstream gives each link a receive task of its own
//! (`io/zenoh-transport/src/unicast/universal/link.rs` @
//! `.spawn_with_rt(zenoh_runtime::ZRuntime::RX, task);`).
//!
//! A path's lease task (`<path>/lease`) sends the keep-alives of the path's links apart from
//! whatever reads them, as upstream writes a link's KeepAlive from the link's transmit task, a
//! task apart from its receive (`io/zenoh-transport/src/unicast/universal/link.rs` @
//! `let message: TransportMessage = KeepAlive.into();`): a callback that blocks a read of the
//! path leaves its links' keep-alives going, so their peers keep the session. It judges each link
//! under the link's send place (`keep_alive_judge`), and takes nothing a read holds; where each face
//! has a place of its own it waits for none of them, so a link that is held or full delays the
//! keep-alives of no other. The peers' leases stay the read's to
//! judge, as upstream judges them in the receive task (`read_loop` @
//! `_ = lease_tracker.wait_if(`): what a peer sent while a callback blocked waits in the link
//! until the read reads it, and a lease judged apart from the read would end a link whose peer
//! spoke.
//!
//! The session's own lease task (`lease-beside-read`, named `lease`) is the same task over every link of
//! the session, in a session whose `lease-beside-read` policy is on and beside any path's: one
//! thread a session however many links it has, started with the read task
//! ([`Session::start_path_tasks`]), ended by the read task's stop, by the close and by a stop of
//! its own ([`Session::stop_own_lease`]). It calls nothing of the program's and ends no get, so the
//! program's callbacks stay those of its read alone.

use alloc::boxed::Box;
use alloc::ffi::CString;
use alloc::vec::Vec;
use core::ffi::CStr;
use core::mem::MaybeUninit;
use core::ptr::{addr_of_mut, NonNull};
#[cfg(any(
    feature = "time-base",
    all(wz_group_rings, feature = "lease-beside-read")
))]
use core::task::{RawWaker, RawWakerVTable, Waker};

#[cfg(feature = "link-dispatch")]
use wz_heap::Block;
use wz_platform::os::{self, JoinHandle, ThreadId};
#[cfg(feature = "link-dispatch")]
use wz_session_core::limits::SessionLimits;
#[cfg(feature = "link-tasks")]
use wz_session_core::link_settings::{RowPath, RowStatements};
#[cfg(feature = "link-tasks")]
use wz_session_core::transport_refusal::EndpointAt;

use super::keep_alive_judge::OnLease;
#[cfg(not(wz_plans))]
use super::own_msg::OwnMsg;
use super::start_refusal;
#[cfg(feature = "task-deadlines")]
use super::wait_by;
#[cfg(not(wz_plans))]
use super::FaceWires;
#[cfg(feature = "task-attributes")]
use super::TaskAttributesRefused;
use super::{
    lock, roles, ClockSource, CoopLinks, EngineCallbacks, ProgramTaskRefused, Session, StopEnded,
    Timing,
};
#[cfg(feature = "link-tasks")]
use crate::arena::MAX_FACE_SETS;
#[cfg(feature = "link-tasks")]
use crate::atomic::AtomicU8;
use crate::atomic::{AtomicUsize, Ordering};
use wz_capi_port::ReadTaskStartRefused;

// A path's receive task owns the faces of its links, which only a build whose threads own faces
// gives.
#[cfg(wz_path_reads)]
mod reads;
#[cfg(wz_path_reads)]
use reads::ReadHeld;

// A path's dispatch task holds back its receive task's read, so it runs where that runs.
#[cfg(feature = "link-dispatch")]
mod dispatch;
#[cfg(feature = "link-dispatch")]
use dispatch::{DispatchHeld, DISPATCH_TASK};

/// The most paths of one session that ask tasks of their own: a row names its path in a byte, and
/// each path's receive task owns rows under a mark of its own past the pool's places (`owners`),
/// which a row's mark holds in a byte.
#[cfg(feature = "link-tasks")]
pub(crate) const MOST_PATH_TASKS: usize = 8;

/// A row whose link stands at no endpoint of a path that asks a task.
#[cfg(feature = "link-tasks")]
const NO_PATH: u8 = u8::MAX;

/// The path of the session's own lease task (`lease-beside-read`): every link of the session, whichever
/// path its endpoint belongs to.
#[cfg(feature = "lease-beside-read")]
const EVERY_LINK: u8 = u8::MAX - 1;

/// The name of a path's lease task below the path's own, and of the session's own lease task.
const LEASE_TASK: &str = "lease";

/// The stack of the thread of the session's own lease task, where the program states no other: the host reserves these bytes and
/// gives a page as the thread first touches it. The task calls no callback of a subscriber, a
/// queryable or a get, so its deepest calls are a link's send and what a program puts under one
/// (its transport, its time base, its log sink).
#[cfg(feature = "lease-beside-read")]
const LEASE_STACK_BYTES: usize = 256 << 10;

/// How many kinds of tasks a path may ask in this build, in the order a session's lie in
/// ([`PathTaskTable::tasks`]): receive, lease and dispatch.
#[cfg(feature = "link-tasks")]
const KINDS: usize = if cfg!(feature = "link-dispatch") {
    3
} else {
    2
};

/// Whether `path` asks the task of each of the [`KINDS`], in a build whose threads own the faces
/// a receive task reads or own none.
#[cfg(feature = "link-tasks")]
fn asks(path: &RowPath) -> [bool; KINDS] {
    let tasks = path.tasks();
    [
        tasks.receive && cfg!(wz_path_reads),
        tasks.lease_apart,
        #[cfg(feature = "link-dispatch")]
        tasks.dispatch_bytes.is_some(),
    ]
}

/// The paths of `statements` that ask tasks of their own, of which a session runs the first
/// [`MOST_PATH_TASKS`], in the order the statements bundle them.
#[cfg(feature = "link-tasks")]
fn asking(statements: &RowStatements) -> impl Iterator<Item = &RowPath> {
    statements
        .paths()
        .filter(|path| path.tasks().any())
        .take(MOST_PATH_TASKS)
}

/// The tasks of a session's paths and the path each row's link stands at.
pub(super) struct PathTaskTable {
    /// The receive tasks, in the order the statements bundle their paths, then the session's own
    /// lease task where its policy asks one, then the paths' lease tasks in the same order, then the
    /// dispatch tasks. Each lies where it was made ([`PathTask::init_at`]).
    tasks: Box<[PathTask]>,
    /// How many of [`Self::tasks`] are receive tasks: none in a build whose threads own no faces.
    reads: usize,
    /// How many of [`Self::tasks`] are dispatch tasks, the last ones.
    #[cfg(feature = "link-dispatch")]
    dispatches: usize,
    /// The endpoints each path that asks a task bundles, as the config writes them, in the order
    /// the statements bundle the paths: what a link's path is found by.
    #[cfg(feature = "link-tasks")]
    members: Vec<Vec<EndpointAt>>,
    /// The path the link in each row stands at, its place in [`Self::members`], [`NO_PATH`] for
    /// none: written as a link is placed in the row, read as the row's face is given and as a
    /// lease task chooses its links.
    #[cfg(feature = "link-tasks")]
    of_row: [AtomicU8; MAX_FACE_SETS],
}

/// One task of a path: named by the hand of a Push for a dispatch task's lane (`dispatch`).
pub(super) struct PathTask {
    /// The task's name: its path's for a receive task, `<path>/lease` for a lease task.
    name: CString,
    /// The path the task is of: its place in [`PathTaskTable::members`].
    path: u8,
    /// The word of the thread the task's body runs on while it runs, `0` while none does: what
    /// tells a stop or a start from a callback of the task's turn, with no lock taken.
    on: AtomicUsize,
    held: os::Mutex<PathHeld>,
    /// Notified, under `held`, when a run of the task on the program's thread returns or its arm
    /// is withdrawn: what a stop waits on, as it joins the library's thread.
    ended: os::Condvar,
    /// Notified, under `held`, when a lease task is rung ([`PathHeld::rung`]), and when a sample
    /// comes into a dispatch task's lane.
    woken: os::Condvar,
    /// Notified, under `held`, when a dispatch task took a sample out of its lane, or ended: what
    /// the path's receive task waits on while samples wait outside the lane.
    #[cfg(feature = "link-dispatch")]
    drained: os::Condvar,
}

impl PathTask {
    /// The task of the path `path`, named `name` ([`task_name`]). Run by nobody yet, made in `at`, its lock and condition variables made where
    /// they stay: a kernel's objects are not moved once made, so none is built by value.
    ///
    /// # Safety
    /// `at` is valid for writes of a `Self` and aligned for it, and what it held is overwritten
    /// without being dropped. The task is not moved from `at` until it is dropped there.
    unsafe fn init_at(at: NonNull<Self>, path: u8, name: CString) {
        let at = at.as_ptr();
        // SAFETY: `at` is valid for writes of a `Self` that stays there (the caller's contract),
        // so each field is too, and each is written once.
        unsafe {
            addr_of_mut!((*at).name).write(name);
            addr_of_mut!((*at).path).write(path);
            addr_of_mut!((*at).on).write(AtomicUsize::new(0));
            os::mutex_in(NonNull::new_unchecked(addr_of_mut!((*at).held)), |held| {
                held.write(PathHeld {
                    #[cfg(all(feature = "lease-beside-read", feature = "task-attributes"))]
                    attributes: os::ThreadAttributes {
                        stack_bytes: if path == EVERY_LINK {
                            LEASE_STACK_BYTES
                        } else {
                            0
                        },
                        ..os::ThreadAttributes::HOST
                    },
                    ..PathHeld::default()
                })
            });
            os::condvar_in(NonNull::new_unchecked(addr_of_mut!((*at).ended)));
            os::condvar_in(NonNull::new_unchecked(addr_of_mut!((*at).woken)));
            #[cfg(feature = "link-dispatch")]
            os::condvar_in(NonNull::new_unchecked(addr_of_mut!((*at).drained)));
        }
    }
}

#[cfg(any(
    feature = "time-base",
    all(wz_group_rings, feature = "lease-beside-read")
))]
impl PathTask {
    /// What a lease task's waker does with its one word, the task's place: a wake owes the task a
    /// turn, a clone is the same word, and a drop lets go of nothing.
    const RINGS: RawWakerVTable = RawWakerVTable::new(
        |task| RawWaker::new(task, &Self::RINGS),
        Self::ring_raw,
        Self::ring_raw,
        |_| {},
    );

    /// A waker that owes this lease task a turn before its wait's bound ([`PathHeld::rung`]).
    ///
    /// # Safety
    /// The task outlives the waker and every clone of it.
    unsafe fn ringer(&self) -> Waker {
        let raw = RawWaker::new(core::ptr::from_ref(self).cast(), &Self::RINGS);
        // SAFETY: the word is the task's place, which stands while a waker of it does (the
        // caller's contract), and a task is shared across threads.
        unsafe { Waker::from_raw(raw) }
    }

    /// # Safety
    /// `task` is the place of a task a waker was made of ([`Self::ringer`]).
    unsafe fn ring_raw(task: *const ()) {
        // SAFETY: the caller's contract, and `Self::ringer`'s that the task stands.
        let task = unsafe { &*task.cast::<Self>() };
        lock(&task.held).rung = true;
        task.woken.notify_all();
    }
}

/// The name of a task of the path named `path`: `below` it, or the path's own with `None`. `None`
/// when the heap has no room for it: a path's name holds no NUL (`LinkStatements::state_path`), nor
/// does a name below it.
fn task_name(path: &str, below: Option<&str>) -> Option<CString> {
    let parts = [
        path,
        if below.is_some() { "/" } else { "" },
        below.unwrap_or(""),
    ];
    let mut name = Vec::new();
    name.try_reserve_exact(
        parts
            .iter()
            .fold(1usize, |sum, part| sum.saturating_add(part.len())),
    )
    .ok()?;
    for part in parts {
        name.extend_from_slice(part.as_bytes());
    }
    name.push(0);
    CString::from_vec_with_nul(name).ok()
}

/// The tasks of a session as they are made, one after another where each stays: what was made goes
/// with this where the heap refuses a later one its name.
struct TasksMade {
    places: Box<[MaybeUninit<PathTask>]>,
    /// How many of the first places hold a task.
    made: usize,
}

impl TasksMade {
    /// Places for `count` tasks, `None` when the heap has no room for them.
    fn of(count: usize) -> Option<Self> {
        let mut places = Vec::new();
        places.try_reserve_exact(count).ok()?;
        places.resize_with(count, MaybeUninit::uninit);
        Some(Self {
            places: places.into_boxed_slice(),
            made: 0,
        })
    }

    /// Make the task of the path `path` named `name` in the next place, where there is one.
    fn add(&mut self, path: u8, name: CString) {
        if let Some(place) = self.places.get_mut(self.made) {
            // SAFETY: the place is the slice's own, valid and aligned for a task, and the slice
            // stays where the box holds it until it drops.
            unsafe { PathTask::init_at(NonNull::from(place).cast(), path, name) };
            self.made = self.made.saturating_add(1);
        }
    }

    /// The tasks, `None` where a place holds none.
    fn whole(mut self) -> Option<Box<[PathTask]>> {
        if self.made != self.places.len() {
            return None;
        }
        self.made = 0;
        // SAFETY: every place holds a task ([`Self::add`]), handed on once: this drops none.
        Some(unsafe { core::mem::take(&mut self.places).assume_init() })
    }
}

impl Drop for TasksMade {
    fn drop(&mut self) {
        for place in self.places.iter_mut().take(self.made) {
            // SAFETY: the place holds a task ([`Self::add`]), dropped once, here.
            unsafe { place.assume_init_drop() };
        }
    }
}

/// What a path's task holds under its lock.
#[derive(Default)]
struct PathHeld {
    run: Option<PathRun>,
    /// The task's run is stopped ahead of the read task's (`Session::halt_own_lease`), which waits
    /// for it to end: raised with [`Self::rung`] and lowered once it has.
    #[cfg(feature = "lease-beside-read")]
    halted: bool,
    /// A lease task's turn is owed before its wait's bound: a link of its path came up, or a stop
    /// or the close has it read its run over. Lowered by the task before its next turn.
    rung: bool,
    /// What a receive task holds of the faces it reads.
    #[cfg(wz_path_reads)]
    read: ReadHeld,
    /// A dispatch task's lane, in a block of its own: it is most of what a task holds, and only a
    /// dispatch task has one.
    #[cfg(feature = "link-dispatch")]
    dispatch: Option<Block<DispatchHeld>>,
    /// What the program stated of the thread the library starts the task on
    /// (`Session::set_path_task_attributes`), read at each start of it.
    #[cfg(feature = "task-attributes")]
    attributes: os::ThreadAttributes,
}

/// Who runs a path's task, in which run of read tasks.
enum PathRun {
    /// A thread the library made, joined by a stop, and which thread it is.
    Own(JoinHandle, ThreadId),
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
            Self::Own(..) => None,
        }
    }
}

impl PathTaskTable {
    /// The tasks the paths of `statements` ask, of at most [`MOST_PATH_TASKS`] paths, which the
    /// open judged (`admit_path_tasks`): a receive task for each that asks its links read apart
    /// (`receive`) where the build's threads own faces, a lease task for each that asks its
    /// keep-alives sent apart (`lease_apart`), and a dispatch task over a lane held to `limits` for
    /// each that asks its callbacks run apart (`dispatch_bytes`). Each is made where it stays, in
    /// one block. A lane's area is as long as its path's statement names, which no build bounds:
    /// `None`, every task and lane made before it let go of, when the heap has no room for the
    /// block or for a lane. A session whose `lease-beside-read` policy is on has a lease task of its
    /// own, for every link (`own_lease`).
    // Inlined, the making apart: most opens state no path, and theirs is the empty value written
    // in place.
    #[inline(always)]
    pub(super) fn of(
        #[cfg(feature = "link-tasks")] statements: &RowStatements,
        #[cfg(feature = "lease-beside-read")] own_lease: bool,
        #[cfg(feature = "link-dispatch")] limits: &SessionLimits,
    ) -> Option<Self> {
        #[cfg(feature = "link-tasks")]
        let asked = asking(statements).next().is_some();
        #[cfg(not(feature = "link-tasks"))]
        let asked = false;
        #[cfg(feature = "lease-beside-read")]
        let asked = asked || own_lease;
        if !asked {
            return Some(Self {
                tasks: Box::default(),
                reads: 0,
                #[cfg(feature = "link-dispatch")]
                dispatches: 0,
                #[cfg(feature = "link-tasks")]
                members: Vec::new(),
                #[cfg(feature = "link-tasks")]
                of_row: core::array::from_fn(|_| AtomicU8::new(NO_PATH)),
            });
        }
        Self::made(
            #[cfg(feature = "link-tasks")]
            statements,
            #[cfg(feature = "lease-beside-read")]
            own_lease,
            #[cfg(feature = "link-dispatch")]
            limits,
        )
    }

    /// [`Self::of`] of a session with no path of its own: its own lease task alone.
    #[cfg(not(feature = "link-tasks"))]
    #[inline(never)]
    fn made(own_lease: bool) -> Option<Self> {
        let mut tasks = TasksMade::of(usize::from(own_lease))?;
        if own_lease {
            tasks.add(EVERY_LINK, task_name(LEASE_TASK, None)?);
        }
        Some(Self {
            tasks: tasks.whole()?,
            reads: 0,
        })
    }

    /// [`Self::of`] of statements a path of which asks a task, or of a session with a lease task
    /// of its own.
    #[cfg(feature = "link-tasks")]
    #[inline(never)]
    fn made(
        statements: &RowStatements,
        #[cfg(feature = "lease-beside-read")] own_lease: bool,
        #[cfg(feature = "link-dispatch")] limits: &SessionLimits,
    ) -> Option<Self> {
        let mut counts = [0; KINDS];
        for path in asking(statements) {
            for (count, asked) in counts.iter_mut().zip(asks(path)) {
                *count = usize::from(asked).saturating_add(*count);
            }
        }
        let count = counts.iter().sum();
        #[cfg(feature = "lease-beside-read")]
        let count = usize::from(own_lease).saturating_add(count);
        let mut tasks = TasksMade::of(count)?;
        // Each kind's name is handed where its tasks are made: a table of the names would be a
        // constant of addresses.
        let make = |tasks: &mut TasksMade, kind: usize, below: Option<&'static str>| {
            for (at, path) in (0..).zip(asking(statements)) {
                if asks(path).get(kind) == Some(&true) {
                    tasks.add(at, task_name(path.name(), below)?);
                }
            }
            Some(())
        };
        make(&mut tasks, 0, None)?;
        // The session's own lease task lies before the paths', whose first the receive tasks are.
        #[cfg(feature = "lease-beside-read")]
        if own_lease {
            tasks.add(EVERY_LINK, task_name(LEASE_TASK, None)?);
        }
        make(&mut tasks, 1, Some(LEASE_TASK))?;
        #[cfg(feature = "link-dispatch")]
        make(&mut tasks, 2, Some(DISPATCH_TASK))?;
        let tasks = tasks.whole()?;
        let [reads, ..] = counts;
        #[cfg(feature = "link-dispatch")]
        let [.., dispatches] = counts;
        let this = Self {
            tasks,
            reads,
            #[cfg(feature = "link-dispatch")]
            dispatches,
            members: Self::members_of(statements)?,
            of_row: core::array::from_fn(|_| AtomicU8::new(NO_PATH)),
        };
        #[cfg(feature = "link-dispatch")]
        for (task, path) in this
            .tasks
            .iter()
            .skip(this.leases_end())
            .zip(asking(statements).filter(|path| path.tasks().dispatch_bytes.is_some()))
        {
            lock(&task.held).dispatch = Some(DispatchHeld::of(path, limits)?);
        }
        Some(this)
    }

    /// The endpoints each path of `statements` that asks a task bundles ([`Self::members`]), `None`
    /// when the heap has no room for them.
    #[cfg(feature = "link-tasks")]
    fn members_of(statements: &RowStatements) -> Option<Vec<Vec<EndpointAt>>> {
        let mut members = Vec::new();
        members.try_reserve_exact(asking(statements).count()).ok()?;
        for path in asking(statements) {
            let mut bundled = Vec::new();
            bundled.try_reserve_exact(path.members().len()).ok()?;
            bundled.extend_from_slice(path.members());
            members.push(bundled);
        }
        Some(members)
    }

    /// The path that bundles the endpoint the config lists at `endpoint`, where it asks a task.
    #[cfg(feature = "link-tasks")]
    fn path_of(&self, endpoint: EndpointAt) -> Option<u8> {
        let path = self
            .members
            .iter()
            .position(|members| members.contains(&endpoint))?;
        u8::try_from(path).ok()
    }

    /// The link placed in row `at` stands at the endpoint the config lists at `endpoint`, none
    /// known with `None`: its face goes to the tasks of the path that bundles it, where one asks
    /// them.
    #[cfg(feature = "link-tasks")]
    pub(super) fn place(&self, at: usize, endpoint: Option<EndpointAt>) {
        let path = endpoint
            .and_then(|endpoint| self.path_of(endpoint))
            .unwrap_or(NO_PATH);
        if let Some(row) = self.of_row.get(at) {
            row.store(path, Ordering::Release);
        }
    }

    /// The path the link in row `at` stands at, where it asks a task.
    #[cfg(feature = "link-tasks")]
    pub(super) fn of_row(&self, at: usize) -> Option<u8> {
        let path = self.of_row.get(at)?.load(Ordering::Acquire);
        (path != NO_PATH).then_some(path)
    }

    /// Whether the lease task of the path `path` sends the keep-alives of the link in row `at`.
    fn leases_row(&self, path: u8, at: usize) -> bool {
        #[cfg(feature = "lease-beside-read")]
        if path == EVERY_LINK {
            return true;
        }
        #[cfg(feature = "link-tasks")]
        {
            self.of_row(at) == Some(path)
        }
        #[cfg(not(feature = "link-tasks"))]
        {
            let _ = at;
            false
        }
    }

    /// Where in [`Self::tasks`] the lease tasks end, and the dispatch tasks begin.
    fn leases_end(&self) -> usize {
        #[cfg(feature = "link-dispatch")]
        let dispatches = self.dispatches;
        #[cfg(not(feature = "link-dispatch"))]
        let dispatches = 0;
        self.tasks.len().saturating_sub(dispatches)
    }

    /// What the task `index` is for, which names the library's thread of it.
    fn role_of(&self, index: usize) -> &'static os::ThreadRole {
        if index < self.reads {
            return &roles::READ;
        }
        #[cfg(feature = "link-dispatch")]
        if index >= self.leases_end() {
            return &roles::DISPATCH;
        }
        &roles::LEASE
    }
}

impl<L: CoopLinks + 'static, C: ClockSource + Clone + 'static, Abi: EngineCallbacks>
    Session<L, C, Abi>
{
    /// How many receive tasks of its paths the session runs: none where its stack makes no
    /// readiness sets, whose read reads every link, or where it has one reader (its
    /// `concurrent-reads` policy off, which the open refused for a path that asks one).
    fn reads_run(&self) -> usize {
        #[cfg(wz_path_reads)]
        if !self.sole_reader && self.makes_owner_sets() {
            return self.paths.reads;
        }
        0
    }

    /// The place in the session's tasks of the path task its task doors count as `door`: the
    /// receive tasks it runs, then the lease tasks, then the dispatch tasks it runs.
    fn task_at(&self, door: usize) -> Option<usize> {
        let (reads, leases_end) = (self.reads_run(), self.paths.leases_end());
        let index = match door.checked_sub(reads) {
            None => door,
            Some(past) => past.checked_add(self.paths.reads)?,
        };
        let runs = leases_end.saturating_add(self.dispatches_counted());
        (index < runs.min(self.paths.tasks.len())).then_some(index)
    }

    /// How many dispatch tasks of its paths the session runs, none in a build without them.
    fn dispatches_counted(&self) -> usize {
        #[cfg(feature = "link-dispatch")]
        {
            self.dispatches_run()
        }
        #[cfg(not(feature = "link-dispatch"))]
        {
            0
        }
    }

    /// How many tasks of its paths the session runs: the receive tasks it runs, every lease
    /// task, and the dispatch tasks it runs.
    pub(crate) fn path_task_count(&self) -> usize {
        let leases = self.paths.leases_end().saturating_sub(self.paths.reads);
        self.reads_run()
            .saturating_add(leases)
            .saturating_add(self.dispatches_counted())
    }

    /// The name of the session's path task `door`.
    pub(crate) fn path_task_name(&self, door: usize) -> Option<&CStr> {
        self.task_at(door)
            .and_then(|index| self.paths.tasks.get(index))
            .map(|task| task.name.as_c_str())
    }

    /// End the wait of the session's path task `index`: what ends its turns (a stop, the close)
    /// is read by it once its wait ends.
    fn wake_task(&self, index: usize) {
        let Some(task) = self.paths.tasks.get(index) else {
            return;
        };
        let mut held = lock(&task.held);
        #[cfg(wz_path_reads)]
        if index < self.paths.reads {
            if let Some(set) = held.read.set.as_ref() {
                set.wake();
            }
            return;
        }
        held.rung = true;
        task.woken.notify_all();
        #[cfg(feature = "link-dispatch")]
        task.drained.notify_all();
    }

    /// End the waits of every path task of the session.
    pub(super) fn wake_path_tasks(&self) {
        for index in 0..self.paths.tasks.len() {
            self.wake_task(index);
        }
    }

    /// The link in row `at` came up: the lease task of its path and the session's own, where one
    /// runs, owe it a turn before its first tick ends, which may be shorter than the wait the task
    /// is in.
    pub(super) fn ring_path_leases(&self, at: usize) {
        for index in self.paths.reads..self.paths.leases_end() {
            if self
                .paths
                .tasks
                .get(index)
                .is_some_and(|task| self.paths.leases_row(task.path, at))
            {
                self.wake_task(index);
            }
        }
    }

    /// Make the library's threads of the path tasks of the run `run` that no thread of the
    /// program's is armed for, each with the attributes stated of it: the refusal of the first the
    /// host gave no thread to, or did not start as stated, the threads made already left to
    /// [`Self::join_refused_paths`]. None runs its task before the start stands
    /// (`Session::start_stands`).
    pub(super) fn start_path_tasks(
        &self,
        run: usize,
        #[cfg(feature = "task-deadlines")] start_by: Option<os::Deadline>,
    ) -> Result<(), ReadTaskStartRefused> {
        for index in (0..self.path_task_count()).filter_map(|door| self.task_at(door)) {
            self.start_task(
                index,
                run,
                #[cfg(feature = "task-deadlines")]
                start_by,
            )?;
        }
        Ok(())
    }

    /// Make the library's thread of the session's path task `index` in the run `run`, where no
    /// thread runs it or is armed for it ([`Self::start_path_tasks`]).
    fn start_task(
        &self,
        index: usize,
        run: usize,
        #[cfg(feature = "task-deadlines")] start_by: Option<os::Deadline>,
    ) -> Result<(), ReadTaskStartRefused> {
        let Some(task) = self.paths.tasks.get(index) else {
            return Ok(());
        };
        let mut held = lock(&task.held);
        if held.run.is_some() {
            return Ok(());
        }
        #[cfg(wz_path_reads)]
        if index < self.paths.reads {
            self.path_set(&mut held.read)
                .map_err(super::owner_refusal)?;
        }
        let Some(engine) = self.hold() else {
            return Err(ReadTaskStartRefused::Closed);
        };
        // The task runs in the tracing span current where the read task is started, as the
        // read task's threads do.
        let caller = wz_platform::caller_span::CallerSpan::current();
        let body = move || {
            caller.in_scope(|| {
                #[cfg(feature = "read-team")]
                if !engine.start_stands() {
                    return;
                }
                engine.run_task(index, run);
            })
        };
        let role = self.paths.role_of(index);
        #[cfg(all(feature = "task-attributes", not(feature = "task-deadlines")))]
        let started = os::spawn_attributed(role, &held.attributes, body).map_err(start_refusal);
        #[cfg(feature = "task-deadlines")]
        let started =
            os::spawn_attributed_by(role, &held.attributes, start_by, body).map_err(start_refusal);
        #[cfg(all(not(feature = "task-attributes"), feature = "lease-beside-read"))]
        let started = {
            let stack_bytes = if task.path == EVERY_LINK {
                LEASE_STACK_BYTES
            } else {
                0
            };
            os::spawn_sized_as(role, stack_bytes, body).map_err(start_refusal)
        };
        #[cfg(not(any(feature = "task-attributes", feature = "lease-beside-read")))]
        let started = os::spawn_as(role, body).map_err(start_refusal);
        let (thread, id) = started?;
        held.run = Some(PathRun::Own(thread, id));
        Ok(())
    }

    /// Wait for the library's threads of the path tasks a start that is refused made, each of which
    /// ends with nothing run (`Session::start_stands`), the caller holding the reader's lock: a run
    /// of the program's is left as it was.
    #[cfg(feature = "read-team")]
    pub(super) fn join_refused_paths(&self) {
        for task in (0..self.paths.tasks.len()).filter_map(|index| self.paths.tasks.get(index)) {
            let mut held = lock(&task.held);
            match held.run.take() {
                Some(PathRun::Own(thread, _)) => {
                    drop(held);
                    thread.join();
                }
                program => held.run = program,
            }
        }
    }

    /// Start the session's own lease task beside a read task that runs, where its policy asks one
    /// and a stop of it alone ended it ([`Self::stop_own_lease`]); it is started with the read task
    /// otherwise, so a start with no read task running starts nothing, and one that finds it
    /// running is nothing.
    #[cfg(feature = "lease-beside-read")]
    pub(crate) fn start_own_lease(&self) -> Result<(), ReadTaskStartRefused> {
        #[cfg(not(feature = "task-deadlines"))]
        let reader = self
            .past_a_stop()
            .map_err(|_| ReadTaskStartRefused::CalledFromReadTask)?;
        #[cfg(feature = "task-deadlines")]
        let reader = lock(&self.reader);
        if Session::is_closed(self) {
            return Err(ReadTaskStartRefused::Closed);
        }
        #[cfg(feature = "task-deadlines")]
        if self.stop_under_way() {
            return Err(ReadTaskStartRefused::Stopping);
        }
        let (Some(index), true) = (self.own_lease(), reader.is_some()) else {
            return Ok(());
        };
        // Held to the thread's making, so no stop of the read task goes past it unseen.
        self.start_task(
            index,
            self.run_now(),
            #[cfg(feature = "task-deadlines")]
            None,
        )
    }

    /// Stop the session's own lease task and leave the read task running: no keep-alive is sent
    /// apart from the read once this returns. Made as a stop of the read task is, one at a time
    /// (`Session::past_a_stop`), and nothing where no lease task runs. Called from a callback of the
    /// session it stops the task as from anywhere, as the task waits for no callback; from one that
    /// a stop of the read task waits for it leaves the task to that stop, which ends it.
    #[cfg(feature = "lease-beside-read")]
    pub(crate) fn stop_own_lease(&self) {
        {
            #[cfg(not(feature = "task-deadlines"))]
            let reader = self.past_a_stop();
            #[cfg(feature = "task-deadlines")]
            let reader = self.past_a_stop(None);
            if reader.is_err() {
                return;
            }
            self.reader_run.fetch_or(super::STOPS, Ordering::AcqRel);
        }
        self.halt_own_lease(true);
        let reader = lock(&self.reader);
        self.stop_told();
        drop(reader);
    }

    /// The place of the session's own lease task in its tasks, where its policy asks one.
    #[cfg(feature = "lease-beside-read")]
    fn own_lease(&self) -> Option<usize> {
        self.paths
            .tasks
            .iter()
            .position(|task| task.path == EVERY_LINK)
    }

    /// What rings the session's own lease task ([`PathTask::ringer`]), `None` where its policy asks
    /// none: held by the parts of the session's rows, which go before its tasks do.
    #[cfg(all(wz_group_rings, feature = "lease-beside-read"))]
    pub(super) fn own_lease_ringer(&self) -> Option<Waker> {
        let task = self.paths.tasks.get(self.own_lease()?)?;
        // SAFETY: the tasks are the session's from its open to its drop, which no send runs beside,
        // and only a holder of a row's send place wakes what the row's parts hold.
        Some(unsafe { task.ringer() })
    }

    /// Whether the session's own lease task runs; `None` where its policy asks none.
    #[cfg(feature = "lease-beside-read")]
    pub(crate) fn own_lease_runs(&self) -> Option<bool> {
        let task = self.paths.tasks.get(self.own_lease()?)?;
        Some(match lock(&task.held).run.as_ref() {
            Some(PathRun::Own(thread, _)) => !thread.is_finished(),
            Some(PathRun::Running { .. }) => true,
            _ => false,
        })
    }

    /// End the run of the session's own lease task and wait for it, whichever thread runs it. Its
    /// caller keeps every start and stop of the session's tasks out meanwhile. A thread of the
    /// program's is waited for where `programs`, and goes on where not.
    #[cfg(feature = "lease-beside-read")]
    pub(super) fn halt_own_lease(&self, programs: bool) {
        let Some(task) = self
            .own_lease()
            .and_then(|index| self.paths.tasks.get(index))
        else {
            return;
        };
        let mut held = lock(&task.held);
        if !programs && !matches!(held.run, Some(PathRun::Own(..))) {
            return;
        }
        held.halted = true;
        held.rung = true;
        task.woken.notify_all();
        match held.run.take() {
            Some(PathRun::Own(thread, _)) => {
                drop(held);
                thread.join();
                held = lock(&task.held);
            }
            program => {
                held.run = program;
                while held.run.is_some() {
                    held = task.ended.wait(held);
                }
            }
        }
        held.halted = false;
    }

    /// State the attributes of the thread the library starts the session's path task `door` on,
    /// from its next start, as the read task's are stated (`Session::set_read_task_attributes`):
    /// [`TaskAttributesRefused::NoTask`] for a door past the tasks the session runs.
    #[cfg(feature = "task-attributes")]
    pub(crate) fn set_path_task_attributes(
        &self,
        door: usize,
        attributes: os::ThreadAttributes,
    ) -> Result<(), TaskAttributesRefused> {
        let task = self
            .task_at(door)
            .and_then(|index| self.paths.tasks.get(index))
            .ok_or(TaskAttributesRefused::NoTask)?;
        attributes.check().map_err(TaskAttributesRefused::Refused)?;
        // A program that states no stack leaves the task the one the library sizes for it.
        #[cfg(feature = "lease-beside-read")]
        let attributes = os::ThreadAttributes {
            stack_bytes: match attributes.stack_bytes {
                0 if task.path == EVERY_LINK => LEASE_STACK_BYTES,
                stated => stated,
            },
            ..attributes
        };
        lock(&task.held).attributes = attributes;
        Ok(())
    }

    /// Stop the path tasks of the runs a stop of `stopped` ends (`stop_ends`), of every run with
    /// `None` (the close): the library's threads are joined, and a run of the program's is waited
    /// for until it returns or is withdrawn. The task whose turn the caller is in (a close from its
    /// callback) is waited for by none: its faces are let go of here, the turn that holds them
    /// below on this stack, and the task ends as that turn returns to it. Where not `waits` (a
    /// close from inside a call of the session's) no task is waited for: each ends as it reads the
    /// session closed, and its thread is joined by the next stop or close that waits. With
    /// `task-deadlines` each wait is given up at `by`, a thread not joined kept for the next stop,
    /// and the answer is whether every task waited for ended.
    pub(super) fn stop_path_tasks(
        &self,
        stopped: Option<usize>,
        waits: bool,
        #[cfg(feature = "task-deadlines")] by: Option<os::Deadline>,
    ) -> StopEnded {
        #[cfg(feature = "task-deadlines")]
        let mut ended = true;
        self.wake_path_tasks();
        #[cfg(feature = "link-tasks")]
        let here = os::current_word();
        for index in 0..self.paths.tasks.len() {
            let Some(task) = self.paths.tasks.get(index) else {
                continue;
            };
            #[cfg(feature = "link-tasks")]
            if task.on.load(Ordering::Acquire) == here {
                // A lease task calls nothing of the program's, so the caller is in a receive
                // task's turn or a dispatch task's, which holds no face and ends as its callback
                // returns, reading the session ended.
                #[cfg(wz_path_reads)]
                self.let_go_here(task);
                continue;
            }
            if !waits {
                continue;
            }
            let mut held = lock(&task.held);
            match held.run.take() {
                // The task's own thread let go of the session last, and closes it: it ends as this
                // returns to it, and is waited for by nobody. Its handle is let go of behind the
                // task's lock, as the arm ends.
                Some(PathRun::Own(_thread, id)) if id == os::current() => drop(held),
                Some(PathRun::Own(thread, id)) => {
                    drop(held);
                    #[cfg(not(feature = "task-deadlines"))]
                    let _ = id;
                    #[cfg(not(feature = "task-deadlines"))]
                    thread.join();
                    // No start or arm begins while the stop is under way, so the place is the
                    // stop's to put the thread back in.
                    #[cfg(feature = "task-deadlines")]
                    if let Err(thread) = thread.join_by(by) {
                        lock(&task.held).run = Some(PathRun::Own(thread, id));
                        ended = false;
                    }
                }
                program => {
                    held.run = program;
                    while held
                        .run
                        .as_ref()
                        .and_then(PathRun::program_run)
                        .is_some_and(|run| {
                            stopped.is_none_or(|stopped| super::stop_ends(run, stopped))
                        })
                    {
                        #[cfg(not(feature = "task-deadlines"))]
                        {
                            held = task.ended.wait(held);
                        }
                        #[cfg(feature = "task-deadlines")]
                        {
                            if by.is_some_and(|by| by.passed()) {
                                ended = false;
                                break;
                            }
                            held = wait_by(&task.ended, held, by);
                        }
                    }
                }
            }
        }
        #[cfg(feature = "task-deadlines")]
        {
            ended
        }
    }

    /// Wake the path tasks, and whether none runs or is armed any more: each thread of the
    /// library's ended, left to be joined by the stop, and each of the program's returned or
    /// withdrawn.
    #[cfg(feature = "held-close")]
    pub(super) fn path_tasks_ended(&self) -> bool {
        self.wake_path_tasks();
        (0..self.paths.tasks.len())
            .filter_map(|index| self.paths.tasks.get(index))
            .all(|task| match lock(&task.held).run.as_ref() {
                None => true,
                Some(PathRun::Own(thread, _)) => thread.is_finished(),
                Some(_) => false,
            })
    }

    /// Arm the path task `door` for a thread the program makes ([`Self::run_path_task`]): from
    /// here a stop and a close wait for its run to return, or for it to be withdrawn
    /// ([`Self::cancel_path_task`]). [`ProgramTaskRefused::TaskRuns`] while the task runs on a
    /// thread of the library's or is armed; [`ProgramTaskRefused::Closed`] for a closed session.
    pub(crate) fn arm_path_task(&self, door: usize) -> Result<(), ProgramTaskRefused> {
        if Session::is_closed(self) {
            return Err(ProgramTaskRefused::Closed);
        }
        let Some(task) = self
            .task_at(door)
            .and_then(|index| self.paths.tasks.get(index))
        else {
            return Err(ProgramTaskRefused::NotArmed);
        };
        // Read under the reader's lock, which every stop moves the run under too.
        let reader = lock(&self.reader);
        // A stop that gave up at its deadline left threads of the run it ended running.
        #[cfg(feature = "task-deadlines")]
        if self.stop_under_way() {
            return Err(ProgramTaskRefused::TaskRuns);
        }
        // And under which a close that waits for the session's threads ends the run.
        #[cfg(feature = "held-close")]
        if self.close_held() {
            return Err(ProgramTaskRefused::Closed);
        }
        let run = self.run_now();
        let mut held = lock(&task.held);
        drop(reader);
        if held.run.is_some() {
            return Err(ProgramTaskRefused::TaskRuns);
        }
        held.run = Some(PathRun::Armed { run });
        Ok(())
    }

    /// Run the armed path task `door` on the calling thread until it is told to stop or the
    /// session ends. [`ProgramTaskRefused::NotArmed`] for a task not armed, or whose run began;
    /// [`ProgramTaskRefused::NotStarted`] for a session prepared and not started, the task still
    /// armed; [`ProgramTaskRefused::Stopped`] for one stopped, or a session that ended, before its
    /// run began, which runs nothing.
    pub(crate) fn run_path_task(&self, door: usize) -> Result<(), ProgramTaskRefused> {
        let Some((index, task)) = self
            .task_at(door)
            .and_then(|index| Some((index, self.paths.tasks.get(index)?)))
        else {
            return Err(ProgramTaskRefused::NotArmed);
        };
        let run = {
            let mut held = lock(&task.held);
            let Some(PathRun::Armed { run }) = held.run.as_ref() else {
                return Err(ProgramTaskRefused::NotArmed);
            };
            // A prepared session runs no reader before its start: the task stays armed.
            if self.waits_for_start() {
                return Err(ProgramTaskRefused::NotStarted);
            }
            let run = *run;
            #[cfg(wz_path_reads)]
            if index < self.paths.reads && self.path_set(&mut held.read).is_err() {
                held.run = None;
                task.ended.notify_all();
                return Err(ProgramTaskRefused::Stopped);
            }
            held.run = Some(PathRun::Running { run });
            run
        };
        let ran = match self.hold() {
            Some(engine) if self.runs_in(run) => {
                engine.run_task(index, run);
                Ok(())
            }
            _ => Err(ProgramTaskRefused::Stopped),
        };
        let mut held = lock(&task.held);
        if held.run.as_ref().and_then(PathRun::program_run) == Some(run) {
            held.run = None;
        }
        task.ended.notify_all();
        ran
    }

    /// Withdraw the armed path task `door`, which no thread of the program's will run: a stop
    /// waiting for it returns. [`ProgramTaskRefused::Begun`] once its run has begun;
    /// [`ProgramTaskRefused::NotArmed`] for none armed.
    pub(crate) fn cancel_path_task(&self, door: usize) -> Result<(), ProgramTaskRefused> {
        let Some(task) = self
            .task_at(door)
            .and_then(|index| self.paths.tasks.get(index))
        else {
            return Err(ProgramTaskRefused::NotArmed);
        };
        let mut held = lock(&task.held);
        match held.run.as_ref() {
            Some(PathRun::Armed { .. }) => {
                held.run = None;
                task.ended.notify_all();
                Ok(())
            }
            Some(PathRun::Running { .. }) => Err(ProgramTaskRefused::Begun),
            _ => Err(ProgramTaskRefused::NotArmed),
        }
    }

    /// The body of the session's path task `index` in the run `run`.
    fn run_task(&self, index: usize, run: usize) {
        #[cfg(wz_path_reads)]
        if index < self.paths.reads {
            self.run_path(index, run);
            return;
        }
        #[cfg(feature = "link-dispatch")]
        if index >= self.paths.leases_end() {
            self.run_dispatch(index, run);
            return;
        }
        self.run_lease(index, run);
    }

    /// The body of the lease task `index` in the run `run`: a turn of its path's keep-alives
    /// ([`Self::path_lease_turn`]), then a wait until the next is owed or the task is rung, until
    /// the run is over or the session ended.
    fn run_lease(&self, index: usize, run: usize) {
        let Some(task) = self.paths.tasks.get(index) else {
            return;
        };
        task.on.store(os::current_word(), Ordering::Release);
        // A program's time passes at no pace of the host's: each word that it moved owes a turn,
        // and the wait's bound, which is the host's, at most makes one early.
        #[cfg(feature = "time-base")]
        let moves = core::pin::pin!(self
            .program_time()
            .map(|(time_base, _)| wz_node_time::time_base::TimeBaseWatch::new(&time_base)));
        #[cfg(feature = "time-base")]
        if let Some(moves) = moves.as_ref().as_pin_ref() {
            // SAFETY: the watch lets go of the waker as this returns, and the session, borrowed
            // for that long, keeps its tasks.
            moves.watch(unsafe { task.ringer() });
        }
        #[cfg(all(wz_keeps_between, feature = "lease-beside-read"))]
        let own = task.path == EVERY_LINK;
        while let Some(next_in_ms) = self
            .runs_in(run)
            .then(|| {
                #[cfg(all(wz_keeps_between, feature = "lease-beside-read"))]
                if own {
                    self.due.keep_beside(true);
                }
                self.path_lease_turn(task.path)
            })
            .flatten()
        {
            let mut held = lock(&task.held);
            // Read under the lock a ring is raised under, so one raised since the turn is not
            // lost to the wait.
            if !held.rung && self.runs_in(run) {
                held = task.woken.wait_timeout_ms(held, next_in_ms).0;
            }
            held.rung = false;
            #[cfg(feature = "lease-beside-read")]
            if held.halted {
                break;
            }
        }
        #[cfg(all(wz_keeps_between, feature = "lease-beside-read"))]
        if own {
            self.due.keep_beside(false);
        }
        task.on.store(0, Ordering::Release);
    }

    /// Whether the read sends the KeepAlives due between two of its callbacks: no lease task of the
    /// session's own runs beside it.
    #[cfg(all(
        test,
        feature = "std",
        feature = "push",
        feature = "listen",
        feature = "model",
        wz_keeps_between,
        feature = "lease-beside-read"
    ))]
    pub(crate) fn keeps_between_callbacks(&self) -> bool {
        self.due.keeps_in_read()
    }

    /// Judge the keep-alive of every link of the path `path` that is established, apart from
    /// the read, each link its own: a KeepAlive on each whose tick ended silent, through the
    /// link's send place. Answers how long until the next tick of one of them ends, at most one
    /// tick of the session's lease; `None` once the session is closed.
    ///
    /// It waits for nothing but the session's lock, so a link another thread writes on, or one with no
    /// room, delays the keep-alive of no other. A link whose send place another thread holds is
    /// passed over until the next turn: what that thread writes speaks for it meanwhile.
    pub(crate) fn path_lease_turn(&self, path: u8) -> Option<u64> {
        let lease = OnLease::new();
        #[cfg(wz_plans)]
        let tick_ms = {
            let live = self.live()?;
            let core = &live.0;
            let config = &core.engine.config;
            let tick_ms = config.keep_alive.interval_ms(config.lease_ms);
            lease.judge_at(core.engine.session_time.ms_at(core.now_us()));
            tick_ms
        };
        #[cfg(wz_plans)]
        for at in 0..self.direct.slots().len() {
            if self.paths.leases_row(path, at) {
                self.keep_alive_at(at, &lease);
            }
        }
        #[cfg(not(wz_plans))]
        let tick_ms = self.planned_with(Some(&OwnMsg::Lease(&lease)), |core, legs| {
            let config = &core.engine.config;
            let tick_ms = config.keep_alive.interval_ms(config.lease_ms);
            lease.judge_at(core.engine.session_time.ms_at(core.now_us()));
            let mut entry = None;
            for (at, wire) in core.established_wires_at() {
                if self.paths.leases_row(path, at) {
                    let _ = legs.own(at, &wire, &mut entry);
                }
            }
            tick_ms
        })?;
        // The wait is counted from the end of the turn: a program's transport may take its time over
        // a send.
        {
            let live = self.live()?;
            let core = &live.0;
            lease.judge_at(core.engine.session_time.ms_at(core.now_us()));
        }
        #[cfg(all(test, wz_group_rings, feature = "lease-beside-read"))]
        self.takes.lease_turns.fetch_add(1, Ordering::Relaxed);
        #[cfg(all(wz_group_beside, feature = "lease-beside-read"))]
        if path == EVERY_LINK {
            lease.groups_due(self.keep_groups_beside(lease.now_ms()));
        }
        #[cfg(test)]
        self.takes
            .keep_alives
            .fetch_add(lease.sent(), Ordering::Relaxed);
        Some(lease.next_in_ms(tick_ms))
    }
}

// Read by the tests of a full group beside the session's own lease task (`tests::group_congested`),
// built where they are.
#[cfg(all(
    test,
    feature = "std",
    feature = "lease-beside-read",
    feature = "multicast-beside-unicast",
    feature = "push",
    feature = "query",
    feature = "queryable",
    feature = "threads",
    wz_group_beside,
    any(
        all(
            feature = "app-transport",
            feature = "interest-answer",
            feature = "liveliness"
        ),
        all(
            feature = "link-facts",
            feature = "listen",
            feature = "udp-listen",
            wz_face_places,
            wz_peer_progress,
            not(feature = "multicast-send-hold")
        )
    )
))]
impl<L: CoopLinks + 'static, C: ClockSource + Clone + 'static, Abi: EngineCallbacks>
    Session<L, C, Abi>
{
    /// [`Self::path_lease_turn`] of the session's own lease task, which keeps its groups too.
    pub(crate) fn own_lease_turn(&self) -> Option<u64> {
        self.path_lease_turn(EVERY_LINK)
    }
}

// Read by the tests of the paths' lease tasks (`tests::path_lease`), built where they are.
#[cfg(all(test, feature = "std", feature = "link-tasks"))]
impl<L: CoopLinks + 'static, C: ClockSource + Clone + 'static, Abi: EngineCallbacks>
    Session<L, C, Abi>
{
    /// [`Self::path_lease_turn`] of the path of the session's path task `door`.
    pub(crate) fn path_lease_turn_on(&self, door: usize) -> Option<u64> {
        let task = self.paths.tasks.get(self.task_at(door)?)?;
        self.path_lease_turn(task.path)
    }

    /// The body of the session's lease task `door` ([`Self::run_lease`]) in the run under way, on
    /// the calling thread, until the session is closed.
    #[cfg(all(feature = "time-base", feature = "model"))]
    pub(crate) fn run_lease_on(&self, door: usize) {
        let index = self.task_at(door).expect("a path task of the session");
        self.run_lease(index, self.run_now());
    }
}

// Called by the search of a path's receive task beside a stop (`tests::owned_faces`), built where it
// is.
#[cfg(all(
    test,
    feature = "std",
    wz_owners,
    feature = "driven-reader",
    feature = "listen",
    feature = "model",
    feature = "push",
    feature = "query",
    feature = "queryable"
))]
impl<L: CoopLinks + 'static, C: ClockSource + Clone + 'static, Abi: EngineCallbacks>
    Session<L, C, Abi>
{
    /// Start the library's threads of the path tasks in the run now, which is answered, as a start
    /// of the read task does, with no read task beside them: the test reads the seat.
    pub(crate) fn start_paths_alone(&self) -> usize {
        let run = self.run_now();
        self.start_path_tasks(
            run,
            #[cfg(feature = "task-deadlines")]
            None,
        )
        .expect("the run's threads are made");
        run
    }

    /// Wait for the path tasks of the run `run`, which is over (`Session::end_reader_run`), as the
    /// stop that ended it does.
    pub(crate) fn join_paths_of(&self, run: usize) {
        #[cfg(not(feature = "task-deadlines"))]
        self.stop_path_tasks(Some(run), true);
        #[cfg(feature = "task-deadlines")]
        assert!(self.stop_path_tasks(Some(run), true, None));
    }
}

// Read by the listening host's tests alone (`tests::listen_host`), built where they are.
#[cfg(all(
    test,
    feature = "std",
    wz_owners,
    feature = "link-tasks",
    feature = "listen",
    feature = "query",
    feature = "queryable"
))]
impl<L: CoopLinks + 'static, C: ClockSource + Clone + 'static, Abi: EngineCallbacks>
    Session<L, C, Abi>
{
    /// The word of the thread the path task `door`'s body runs on, `0` while none does.
    pub(crate) fn path_task_thread(&self, door: usize) -> usize {
        self.task_at(door)
            .and_then(|index| self.paths.tasks.get(index))
            .map_or(0, |task| task.on.load(Ordering::Acquire))
    }
}

/// The tasks of the paths are made where they stay, whole or not at all.
#[cfg(all(test, feature = "std", feature = "link-dispatch", wz_owners))]
mod tests {
    use super::*;
    use crate::tests::redial_heap::{held_after, refused_at};
    use core::num::NonZeroUsize;
    use std::format;
    use wz_session_core::link_settings::{LinkSettings, LinkStatements, PathTasks as Asked};

    /// The bytes of the first path's lane, the next one's one more.
    const LANE: usize = 4_099;

    /// The tasks of the paths `statements` states, of a session with no lease task of its own.
    fn of_paths(statements: &RowStatements, limits: &SessionLimits) -> Option<PathTaskTable> {
        PathTaskTable::of(
            statements,
            #[cfg(feature = "lease-beside-read")]
            false,
            limits,
        )
    }

    /// Two paths of one endpoint each, the two the config dials, each asking every task.
    fn two_paths() -> RowStatements {
        let mut statements = LinkStatements::new();
        for n in 0..2 {
            let tasks = Asked {
                receive: true,
                lease_apart: true,
                dispatch_bytes: NonZeroUsize::new(LANE + n),
                ..Asked::NONE
            };
            let member = format!("tcp/127.0.0.1:{}", 7_000 + n);
            statements
                .state_path(
                    &format!("p{n}"),
                    &[member.as_str()],
                    LinkSettings::default(),
                    tasks,
                )
                .expect("a path of one endpoint");
        }
        let rows = [
            (EndpointAt::Dial(0), "tcp/127.0.0.1:7000"),
            (EndpointAt::Dial(1), "tcp/127.0.0.1:7001"),
        ];
        statements
            .bind(rows.into_iter())
            .expect("the heap has room")
    }

    /// The tasks lie by their kind and then by their path, each named after its path, and a lane
    /// lies in a dispatch task alone. Turned red by a kind left out of `PathTaskTable::of`'s count or
    /// put in another order, or by a lane made for a task that dispatches nothing.
    #[test]
    fn the_tasks_lie_by_kind_and_a_dispatch_task_alone_has_a_lane() {
        let made = of_paths(&two_paths(), &SessionLimits::defaults()).expect("room");
        assert_eq!((made.reads, made.leases_end(), made.dispatches), (2, 4, 2));
        let lies: Vec<_> = made
            .tasks
            .iter()
            .map(|task| {
                let lane = lock(&task.held).dispatch.is_some();
                (task.name.to_str().expect("a name"), task.path, lane)
            })
            .collect();
        assert_eq!(
            lies,
            [
                ("p0", 0, false),
                ("p1", 1, false),
                ("p0/lease", 0, false),
                ("p1/lease", 1, false),
                ("p0/dispatch", 0, true),
                ("p1/dispatch", 1, true),
            ]
        );
        assert_eq!(made.path_of(EndpointAt::Dial(1)), Some(1));
    }

    /// The session's own lease task lies once behind the receive tasks and before the paths' lease
    /// tasks, of every link and with no lane, and the lanes stay those of the dispatch tasks. Turned
    /// red by its place left out of the count of `PathTaskTable::made` or taken past the paths'.
    #[cfg(feature = "lease-beside-read")]
    #[test]
    fn the_sessions_own_lease_task_lies_before_the_paths_lease_tasks() {
        let limits = SessionLimits::defaults();
        let made = PathTaskTable::of(&two_paths(), true, &limits).expect("room");
        assert_eq!((made.reads, made.leases_end(), made.dispatches), (2, 5, 2));
        let lies: Vec<_> = made
            .tasks
            .iter()
            .map(|task| {
                let lane = lock(&task.held).dispatch.is_some();
                (task.name.to_str().expect("a name"), task.path, lane)
            })
            .collect();
        assert_eq!(
            lies,
            [
                ("p0", 0, false),
                ("p1", 1, false),
                ("lease", EVERY_LINK, false),
                ("p0/lease", 0, false),
                ("p1/lease", 1, false),
                ("p0/dispatch", 0, true),
                ("p1/dispatch", 1, true),
            ]
        );
    }

    /// Paths that ask no task are given none, and a link at one's endpoint stands at no path of a
    /// task. Turned red by a task counted for a path that asks none, or by such a path kept among
    /// the members.
    #[test]
    fn paths_that_ask_no_task_are_given_none() {
        let mut statements = LinkStatements::new();
        let member = "tcp/127.0.0.1:7000";
        statements
            .state_path("p", &[member], LinkSettings::default(), Asked::NONE)
            .expect("a path of one endpoint");
        let statements = statements
            .bind([(EndpointAt::Dial(0), member)].into_iter())
            .expect("the heap has room");
        let made = of_paths(&statements, &SessionLimits::defaults()).expect("room");
        assert!(made.tasks.is_empty());
        assert_eq!((made.reads, made.leases_end(), made.dispatches), (0, 0, 0));
        assert_eq!(made.path_of(EndpointAt::Dial(0)), None);
    }

    /// The heap refusing any one block of the tasks, a name or a lane among them, refuses the
    /// tasks with every block taken before it given back. The CONTROL is the tasks made and let go
    /// of. Turned red by a refusal of `PathTaskTable::of` that leaves the tasks or the lanes made
    /// before it taken, or by an allocation there the heap is not let refuse.
    #[test]
    fn a_refusal_at_any_of_the_tasks_blocks_leaves_nothing_taken() {
        let statements = two_paths();
        let limits = SessionLimits::defaults();
        assert_eq!(
            held_after(|| drop(of_paths(&statements, &limits).expect("room"))),
            0,
            "CONTROL: the tasks give back what they took"
        );
        let mut given = 0;
        loop {
            let mut refused = false;
            let (held, reached) = refused_at(given, || {
                refused = of_paths(&statements, &limits).is_none();
            });
            assert_eq!(held, 0, "allocation {given}: something stayed taken");
            assert_eq!(
                refused, reached,
                "allocation {given}: the tasks are refused"
            );
            if !reached {
                break;
            }
            given += 1;
        }
        // The tasks' block, each of the six tasks' names, and either lane's block and area.
        assert!(given >= 11, "{given} allocations asked");
    }
}

// A path's task names its path in a byte, past which none is.
#[cfg(feature = "link-tasks")]
const _: () = assert!(MOST_PATH_TASKS < NO_PATH as usize);
#[cfg(all(feature = "link-tasks", feature = "lease-beside-read"))]
const _: () = assert!(MOST_PATH_TASKS < EVERY_LINK as usize && EVERY_LINK != NO_PATH);
