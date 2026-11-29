// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! R311ky — deferred callback firing (the F-6 structural fix).
//!
//! ## The problem this solves
//!
//! The AP session wraps the whole [`crate::observer::ApplicationLayerObserver`]
//! in one `Arc<R::Mutex<…>>`, and the drive-loop dispatch fires
//! application callbacks while that mutex is held. Any callback that
//! calls back into an observer-locking session API —
//! `get_matching_status`, a declare, a registry consult —
//! self-deadlocks (std `Mutex`) or RefCell-panics (MCU). R311kj
//! documented the constraint on every decl/matching sink; this module
//! removes it structurally for listeners registered through the
//! deferred seam: the registry-installed sink only RECORDS the fire,
//! and the user callback runs AFTER the observer lock is released.
//!
//! (zenoh-pico fires matching callbacks under its own write-filter ctx
//! mutex, never the session lock — `_z_write_filter_ctx_update_state`,
//! src/net/filtering.c:69-84 — so its callbacks may use the session
//! freely. The deferred queue is wz's equivalent decoupling, one tier
//! up: callbacks here run under NO framework lock at all.)
//!
//! ## Shape
//!
//! Two pieces, both Model B sinks' building blocks rather than a
//! registry redesign (the registries and the observer bundle are
//! UNCHANGED — a deferred listener is just another sink impl):
//!
//! - [`DeferredFireQueue`] — the per-session staging queue. The sink
//!   installed in a registry captures a queue handle and pushes one
//!   [`FireJob`] per fire (still under the observer lock — the push
//!   takes only the queue's own lock, strictly INSIDE the observer
//!   hold, never the reverse, so the lock order `observer > queue` is
//!   acyclic). The dispatch SSOT drains the queue after the observer
//!   lock drops and runs each job lock-free.
//! - [`DeferredListenerCell`] — the per-listener callback slot a job
//!   fires through. Take-call-restore: the job takes the callback OUT
//!   of the cell, runs it with the cell unlocked, and restores it
//!   afterwards — so a callback may undeclare ITSELF (the undeclare
//!   marks the cell dead; the restore then drops the callback instead
//!   of resurrecting it) without deadlocking on its own cell. R311lg —
//!   an invoke that finds the callback mid-fire on another drainer
//!   BACKLOGS its call instead of skipping it (lossless overlap): the
//!   active drainer runs the backlog FIFO before restoring, so every
//!   accepted fire is delivered exactly once even when two drain
//!   sites overlap on one cell (drive loop + a query-tail or
//!   sweep-task drain — the data-plane shape).
//!
//! ## Contracts
//!
//! - **Drain discipline.** Whoever dispatches the observer must drain
//!   the queue after releasing the observer lock (the session-tier
//!   dispatch SSOT does this); an undrained queue delays fires until
//!   the next drain, it never drops them.
//! - **Batch atomicity (R311lj behaviour, R311lm structure).** The
//!   ONLY way to empty the queue is [`DeferredFireQueue::drain`], which
//!   takes each batch while holding a caller-supplied *serializer* lock
//!   (the AP session passes its observer mutex). Since every `stage`
//!   runs inside that same lock's window, the take cannot interleave a
//!   half-staged window: it observes a whole number of complete windows.
//!   This guarantees a queryable handler job and its trailing
//!   ResponseFinal job (both staged in one dispatch window) land in one
//!   batch on one drainer, so Reply precedes Final on the wire even when
//!   an auxiliary drainer (a query-tail / publish / sweep drain) races
//!   the drive loop. R311li's session review surfaced the Finding-A
//!   hazard — an auxiliary drainer `mem::take`-ing the queue mid-window
//!   without the serializer and splitting that pair. R311lj closed it by
//!   making the production drain take under the observer lock; R311lm
//!   makes that the *only representable* drain: `take_batch` is
//!   `pub(crate)` and `drain` is the sole public emptier, so a bypassing
//!   take is a compile-time impossibility, not a convention to uphold.
//!   A drain that finds nothing staged takes no lock at all: it reads the
//!   count kept beside the jobs, and with nothing to take there is no
//!   window to split.
//! - **Ordering.** Jobs run in stage order — wire order across planes
//!   (a matching flip staged before a decl fire runs before it). With
//!   the observer-lock take, every batch is a whole number of complete
//!   staging windows in stage order; a single drainer runs each batch
//!   FIFO. Auxiliary drainers take disjoint batches (the take is
//!   serialized by the observer lock), and per-cell delivery stays
//!   FIFO + lossless via the cell backlog when two batches touch one
//!   cell.
//! - **Late fires.** A fire staged before an undeclare but drained
//!   after it is suppressed by the dead-marked cell — the callback
//!   never observes a post-undeclare event.
//! - **Origins.** A queue made [`DeferredFireQueue::with_origin`] keeps
//!   apart the jobs a call staged while its host named it the origin:
//!   only [`DeferredFireQueue::drain_origin`] runs those, on the thread
//!   of that call, and no other drain takes them. A registration on an
//!   application half the faces of a node share runs its own fires so,
//!   and never a batch a face's drive staged beside them.
//!
//! ## Gating
//!
//! `alloc::sync::Arc` needs `target_has_atomic = "ptr"` (absent on
//! ARMv6-M), so this module is gated on the `deferred-fire` feature
//! ALONE (R311me; the feature implies `alloc`). Its sole consumer is the
//! AP Session tier (wz-runtime-tokio), which enables `deferred-fire`
//! unconditionally; every other profile keeps the inline-fire path. The
//! single-task MCU profile drives registries directly (no outer observer
//! mutex) and stages its multicast liveliness / queryable replies through
//! the Rc-backed `MulticastReplyQueue`, so it never enables
//! `deferred-fire` and stays Arc-free on thumbv6m. (Before R311me the gate
//! also fired on the decl-sink / data-plane features — a pre-R311lh
//! artifact, grown by R311lb/lc/lg, that compiled this module *unused*
//! wherever `liveliness-token` et al. were on; that is what dragged `Arc`
//! onto the M0 multicast profile. See the lib.rs module-decl comment for
//! the full history.)

use alloc::boxed::Box;
use alloc::collections::BTreeMap;
use alloc::sync::Arc;
use alloc::vec::Vec;
use core::sync::atomic::{AtomicUsize, Ordering};

use wz_runtime_core::Runtime;

/// One staged callback invocation: the listener cell handle + the fire
/// arguments, pre-bound into an invocable. `Send` because the AP queue
/// handle crosses worker threads (the `R::Mutex` GAT requires its
/// payload `Send` anyway).
pub type FireJob = Box<dyn FnOnce() + Send + 'static>;

/// The lock every staging window of a queue is held under, inside which a drain takes each batch
/// ([`DeferredFireQueue::drain_under`]): a session's observer, or the application half the faces
/// of one node share, whose one queue every face stages on.
pub trait Serializer {
    /// Run `f` with the lock held.
    fn serialized<T>(&self, f: impl FnOnce() -> T) -> T;
}

/// A runtime mutex as the [`Serializer`] of a queue: what [`DeferredFireQueue::drain`] takes.
struct ByMutex<'a, R: Runtime, G: Send + 'static>(&'a <R as Runtime>::Mutex<G>);

impl<R: Runtime, G: Send + 'static> Serializer for ByMutex<'_, R, G> {
    fn serialized<T>(&self, f: impl FnOnce() -> T) -> T {
        R::with_mutex_mut(self.0, |_serialized| f())
    }
}

/// The call a job was staged for, on a queue that tells calls apart
/// ([`DeferredFireQueue::with_origin`]): that call runs it, and no other drain does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Origin(u64);

impl Origin {
    /// The origin numbered `number`. The host keeps the numbers of the calls staging at one time
    /// apart.
    pub const fn new(number: u64) -> Self {
        Self(number)
    }
}

/// Per-session staging queue for deferred callback fires. Cheap-`Clone`
/// handle (an `Arc` over the queue's state); the session keeps one end,
/// every deferred sink installed in a registry keeps another.
pub struct DeferredFireQueue<R: Runtime> {
    state: Arc<QueueState<R>>,
}

/// What every handle on one queue shares.
struct QueueState<R: Runtime> {
    jobs: R::Mutex<Jobs>,
    /// How many jobs `jobs` holds: written with its lock held, at every change of it, and read
    /// with no lock. A dispatch that makes its subscribers' calls itself stages nothing for most
    /// frames, and its drain, and a sink asking whether anything waits, read this one word.
    staged: AtomicUsize,
    batches: R::Mutex<Batches>,
    /// Which call a stage made now is for, read at each stage; none for a queue whose host does
    /// not tell calls apart, where every job is any drainer's.
    origin: Option<fn() -> Option<Origin>>,
}

/// The staged jobs: those any drainer takes, in the order staged, and those a call staged for
/// itself, each under its origin.
struct Jobs {
    any: Vec<FireJob>,
    owned: Vec<(Origin, FireJob)>,
}

impl Jobs {
    fn len(&self) -> usize {
        self.any.len().saturating_add(self.owned.len())
    }
}

/// The batches the drainers have taken: how many, and which are still running.
///
/// A drainer that finds the queue empty has not thereby seen its own fires run, because another
/// drainer may have taken them and be running them still. This is what lets a caller that must
/// not return before its fires have run ask for that ([`DeferredFireQueue::drain_marked`] and
/// [`DeferredFireQueue::is_settled`]).
#[derive(Default)]
struct Batches {
    /// How many batches have been taken, which numbers the next.
    taken: u64,
    /// The numbers of the batches whose jobs are running, one per drainer running one: a list
    /// that keeps its room, where an ordered set made and freed a node for every batch.
    running: Vec<u64>,
}

/// A point in the order the drainers take batches: every batch taken before it is a batch that
/// [`DeferredFireQueue::is_settled`] waits for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Mark(u64);

/// What one take of the staged jobs came to.
enum Taken {
    /// A batch was taken and this many of its jobs ran.
    Ran(usize),
    /// Nothing was staged: the mark of the take that found so.
    Empty(Mark),
}

/// A batch that is being run, which stops running when it is dropped, a job that panics included.
struct RunningBatch<'a, R: Runtime> {
    queue: &'a DeferredFireQueue<R>,
    number: u64,
}

impl<R: Runtime> Drop for RunningBatch<'_, R> {
    fn drop(&mut self) {
        R::with_mutex_mut(&self.queue.state.batches, |batches| {
            batches.running.retain(|&running| running != self.number);
        });
    }
}

// Manual Clone: a derive would add the unwanted `R: Clone` bound
// (the PublisherAliased / Querier R267 convention).
impl<R: Runtime> Clone for DeferredFireQueue<R> {
    fn clone(&self) -> Self {
        Self {
            state: Arc::clone(&self.state),
        }
    }
}

impl<R: Runtime> Default for DeferredFireQueue<R> {
    fn default() -> Self {
        Self::new()
    }
}

impl<R: Runtime> DeferredFireQueue<R> {
    /// New empty queue.
    pub fn new() -> Self {
        Self::made(None)
    }

    /// New empty queue whose host tells its calls apart: a job staged while `origin` names a
    /// call is that call's, run by its [`Self::drain_origin`] alone; a job staged while it names
    /// none is any drainer's, as on a queue made [`Self::new`].
    pub fn with_origin(origin: fn() -> Option<Origin>) -> Self {
        Self::made(Some(origin))
    }

    fn made(origin: Option<fn() -> Option<Origin>>) -> Self {
        Self {
            state: Arc::new(QueueState {
                jobs: R::new_mutex(Jobs {
                    any: Vec::new(),
                    owned: Vec::new(),
                }),
                staged: AtomicUsize::new(0),
                batches: R::new_mutex(Batches::default()),
                origin,
            }),
        }
    }

    /// Stage one fire. Called by a deferred sink while the OBSERVER
    /// lock is held — this takes only the queue's own lock for the
    /// push (lock order `observer > queue`, never reversed: the drain
    /// swaps the batch out under the queue lock and runs it after
    /// release, so no path holds the queue lock and then wants the
    /// observer).
    ///
    /// On a queue made [`Self::with_origin`], a job staged while the host names a call is kept
    /// for that call ([`Self::drain_origin`]).
    pub fn stage(&self, job: FireJob) {
        let origin = self.state.origin.and_then(|origin| origin());
        R::with_mutex_mut(&self.state.jobs, |jobs| {
            match origin {
                None => jobs.any.push(job),
                Some(origin) => jobs.owned.push((origin, job)),
            }
            self.state.staged.store(jobs.len(), Ordering::Relaxed);
        });
    }

    /// Swap the staged jobs out as one batch and return them, leaving
    /// the queue empty. Takes ONLY the queue lock.
    ///
    /// R311lm — `pub(crate)`: the ONLY caller is [`Self::drain`], which
    /// performs the take while holding the serializer lock. There is no
    /// public path that takes a batch without that lock, so a batch can
    /// never be taken mid-staging-window — the Finding-A half-window
    /// split (R311li session review) is *unrepresentable*, not merely
    /// guarded by convention. R311lj established the take-under-the-lock
    /// discipline by documentation; R311lm makes it structural by
    /// removing every public take that bypasses the serializer.
    pub(crate) fn take_batch(&self) -> Vec<FireJob> {
        // An empty list is left where it is: taking it would take the room the next stage
        // pushes into.
        // The jobs a call staged for itself stay for that call.
        R::with_mutex_mut(&self.state.jobs, |jobs| {
            if jobs.any.is_empty() {
                Vec::new()
            } else {
                self.state.staged.store(jobs.owned.len(), Ordering::Relaxed);
                core::mem::take(&mut jobs.any)
            }
        })
    }

    /// Take the jobs staged for `origin`, in the order staged, leaving every other job where it
    /// is.
    fn take_owned(&self, origin: Origin) -> Vec<FireJob> {
        R::with_mutex_mut(&self.state.jobs, |jobs| {
            let mut batch = Vec::new();
            if !jobs
                .owned
                .iter()
                .any(|(staged_for, _)| *staged_for == origin)
            {
                return batch;
            }
            for (staged_for, job) in core::mem::take(&mut jobs.owned) {
                if staged_for == origin {
                    batch.push(job);
                } else {
                    jobs.owned.push((staged_for, job));
                }
            }
            self.state.staged.store(jobs.len(), Ordering::Relaxed);
            batch
        })
    }

    /// Hand back the storage of a batch that has been run, so the next stage pushes into it
    /// instead of growing a list of its own: a fire is staged and drained for every frame a
    /// subscriber receives. Kept only when nothing was staged meanwhile, which grew a list
    /// already.
    fn restore_storage(&self, mut ran: Vec<FireJob>) {
        R::with_mutex_mut(&self.state.jobs, |jobs| {
            if jobs.any.capacity() == 0 {
                core::mem::swap(&mut jobs.any, &mut ran);
            }
        });
    }

    /// Take the staged jobs as one batch while holding `serializer`, and run them with every lock
    /// let go: how many ran, or the [`Mark`] of a take that found nothing staged.
    ///
    /// The mark is read in the same window of the serializer as the take, so a batch is either
    /// before it (and was numbered when it was taken) or taken after this take found nothing.
    fn run_batch<S: Serializer + ?Sized>(&self, serializer: &S) -> Taken {
        let (mut batch, number, mark) = serializer.serialized(|| {
            let batch = self.take_batch();
            R::with_mutex_mut(&self.state.batches, |batches| {
                let mark = Mark(batches.taken);
                if batch.is_empty() {
                    return (batch, None, mark);
                }
                let number = batches.taken;
                batches.taken = batches.taken.saturating_add(1);
                batches.running.push(number);
                (batch, Some(number), mark)
            })
        });
        let Some(number) = number else {
            return Taken::Empty(mark);
        };
        let _running = RunningBatch {
            queue: self,
            number,
        };
        let mut ran = 0usize;
        for job in batch.drain(..) {
            job();
            ran = ran.saturating_add(1);
        }
        self.restore_storage(batch);
        Taken::Ran(ran)
    }

    /// THE single drain entry point: take the staged batch while holding
    /// `serializer`, then run the batch with every lock RELEASED, looping
    /// until the queue is empty. The drain-until-empty loop catches fires
    /// staged by the running callbacks themselves (a callback's own
    /// declare can flip another watch synchronously via a loopback
    /// dispatch). Returns the number of jobs run.
    ///
    /// `serializer` is the SAME lock every [`stage`](Self::stage) site
    /// holds for the duration of its staging window (the AP session
    /// passes its observer mutex). Because the take and the stages share
    /// that lock, the take observes only WHOLE staging windows: a
    /// queryable handler job and its trailing ResponseFinal job (staged
    /// in one window) always land in one batch, run on one drainer, in
    /// order (Reply-before-Final) — even when an auxiliary drainer (a
    /// query/publish tail, the sweep task) races the drive loop. R311lm —
    /// because `take_batch` is `pub(crate)`, this
    /// serialized form is the ONLY way to empty the queue, so the
    /// Finding-A split (R311li) is structurally impossible rather than
    /// convention-enforced. The serializer type `G` is opaque: the queue
    /// does not know it is an observer, only that some lock serializes
    /// staging against draining (the honest contract, zero coupling to
    /// the observer type).
    ///
    /// A queue with nothing staged is read without taking any lock: the count beside the jobs is
    /// zero, and there is nothing to take. Every site that stages drains after it, and that
    /// drain's read of the count follows the store its own stage made, so it sees the job, or the
    /// zero of a take by a drainer that runs it. A read with no lock is all the count needs: the
    /// jobs themselves are only ever reached under their lock.
    ///
    /// MUST be called with `serializer` RELEASED (the jobs run between
    /// re-takes may re-enter any serializer-locking API); calling it
    /// while holding `serializer` self-deadlocks on the first take.
    pub fn drain<G>(&self, serializer: &<R as Runtime>::Mutex<G>) -> usize
    where
        G: Send + 'static,
    {
        self.drain_under(&ByMutex::<R, G>(serializer))
    }

    /// [`Self::drain`] under any [`Serializer`]: the lock every staging window of this queue is
    /// held under, whatever it is (the application half the faces of one node share, for the
    /// queue that half owns).
    pub fn drain_under<S: Serializer + ?Sized>(&self, serializer: &S) -> usize {
        let mut fired = 0usize;
        while !self.is_empty() {
            match self.run_batch(serializer) {
                Taken::Ran(ran) => fired = fired.saturating_add(ran),
                // Another drainer took what was counted.
                Taken::Empty(_) => break,
            }
        }
        fired
    }

    /// [`Self::drain`], and the [`Mark`] of the take that found the queue empty: every batch
    /// another drainer took before it is one whose jobs may still be running when this returns,
    /// and [`Self::is_settled`] says when they are not.
    ///
    /// Every call takes the serializer at least once, a queue with nothing staged included: the
    /// mark is read in the serializer's window, which is what orders it against every take.
    pub fn drain_marked<G>(&self, serializer: &<R as Runtime>::Mutex<G>) -> (usize, Mark)
    where
        G: Send + 'static,
    {
        self.drain_marked_under(&ByMutex::<R, G>(serializer))
    }

    /// [`Self::drain_marked`] under any [`Serializer`] ([`Self::drain_under`]).
    pub fn drain_marked_under<S: Serializer + ?Sized>(&self, serializer: &S) -> (usize, Mark) {
        let mut fired = 0usize;
        loop {
            match self.run_batch(serializer) {
                Taken::Ran(ran) => fired = fired.saturating_add(ran),
                Taken::Empty(mark) => return (fired, mark),
            }
        }
    }

    /// Run the jobs staged for `origin` on this thread, in the order staged, until none is left
    /// (a job may stage more for it): how many ran. No other job is taken, so a call runs what
    /// it staged and never a batch another drainer's dispatch staged beside it.
    ///
    /// Taken under no serializer and counted in no batch: only the call `origin` names stages
    /// for it, on this thread, and it drains once its staging windows are closed, so there is no
    /// window to split, and no other drainer's [`Self::is_settled`] waits on this call's jobs.
    pub fn drain_origin(&self, origin: Origin) -> usize {
        let mut fired = 0usize;
        loop {
            let batch = self.take_owned(origin);
            if batch.is_empty() {
                return fired;
            }
            for job in batch {
                job();
                fired = fired.saturating_add(1);
            }
        }
    }

    /// Whether every batch taken before `mark` has finished running: the fires a caller staged
    /// are all run once its own [`Self::drain_marked`] has returned and this is true.
    ///
    /// A caller that waits on it must not be running a job itself: a job is part of a batch, and
    /// it would wait for itself.
    pub fn is_settled(&self, mark: Mark) -> bool {
        R::with_mutex_mut(&self.state.batches, |batches| {
            batches.running.iter().all(|&running| running >= mark.0)
        })
    }

    /// Number of currently staged (not yet drained) jobs, read with no lock: how many were staged
    /// when it was read.
    pub fn len(&self) -> usize {
        self.state.staged.load(Ordering::Relaxed)
    }

    /// Whether no jobs are staged, read with no lock ([`Self::len`]).
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

/// One call that reached its cell before its turn, or while the callback
/// was mid-fire on another drainer (R311lg), parked for whichever drainer
/// is, or becomes, the cell's runner.
type ParkedCall<F> = Box<dyn FnOnce(&mut F) + Send + 'static>;

/// Slot state behind a [`DeferredListenerCell`]: the callback (absent
/// while a call is mid-fire — taken out so the user code runs with the
/// cell unlocked), the dead marker an undeclare sets, and the TURN
/// bookkeeping that makes the cell's calls run in the order they were
/// accepted (R3137).
///
/// `issued` hands out the next ticket; `next` is the ticket whose turn it
/// is. A call whose ticket is not `next` waits in `parked` however many
/// drainers are running and in whatever order they arrive.
struct CellState<F> {
    callback: Option<F>,
    dead: bool,
    issued: u64,
    next: u64,
    parked: BTreeMap<u64, ParkedCall<F>>,
}

/// Per-listener callback slot fired through by a deferred [`FireJob`].
/// Cheap-`Clone` handle: the session-tier listener handle keeps one end
/// (for [`kill`](Self::kill) on undeclare), each staged job captures
/// another.
pub struct DeferredListenerCell<R: Runtime, F: Send + 'static> {
    state: Arc<R::Mutex<CellState<F>>>,
}

impl<R: Runtime, F: Send + 'static> Clone for DeferredListenerCell<R, F> {
    fn clone(&self) -> Self {
        Self {
            state: Arc::clone(&self.state),
        }
    }
}

impl<R: Runtime, F: Send + 'static> DeferredListenerCell<R, F> {
    /// New live cell holding `callback`.
    pub fn new(callback: F) -> Self {
        Self {
            state: Arc::new(R::new_mutex(CellState {
                callback: Some(callback),
                dead: false,
                issued: 0,
                next: 0,
                parked: BTreeMap::new(),
            })),
        }
    }

    /// Mark the listener dead, drop the callback if it is at rest, and
    /// discard any backlogged calls. The undeclare path: a
    /// staged-but-undrained job for this cell becomes a no-op, a
    /// backlogged call is dropped, and a job CURRENTLY mid-fire
    /// (callback taken out) drops the callback at restore instead of
    /// resurrecting it — which is what makes self-undeclare from
    /// inside the callback safe.
    pub fn kill(&self) {
        R::with_mutex_mut(&self.state, |s| {
            s.dead = true;
            s.callback = None;
            s.parked.clear();
        });
    }

    /// Whether [`kill`](Self::kill) has run.
    pub fn is_dead(&self) -> bool {
        R::with_mutex_mut(&self.state, |s| s.dead)
    }

    /// Take a place in the cell's order. The call made through the returned
    /// [`Ticket`] runs after every call that took an earlier ticket and
    /// before every call that takes a later one, whichever drainers carry
    /// them and in whatever order those drainers arrive (R3137).
    ///
    /// Taken where the call is ACCEPTED, which is where its place in the
    /// order is decided; [`stage`](Self::stage) does exactly that for a
    /// deferred fire. A ticket that is never used must be dropped, which
    /// gives its place up; one that is leaked would hold up every call
    /// behind it.
    pub fn ticket(&self) -> Ticket<R, F> {
        let number = R::with_mutex_mut(&self.state, |s| {
            let number = s.issued;
            s.issued = s.issued.saturating_add(1);
            number
        });
        Ticket {
            cell: self.clone(),
            number,
            spent: false,
        }
    }

    /// Stage a call for this cell on `queue`, in the order staged.
    ///
    /// The place in the cell's order is taken HERE, inside the staging
    /// window, not when the job is eventually run: two drainers can hold
    /// consecutive batches at the same time and reach the cell in either
    /// order, and the order the calls were staged in is the one that must
    /// survive that.
    pub fn stage(&self, queue: &DeferredFireQueue<R>, f: impl FnOnce(&mut F) + Send + 'static) {
        let ticket = self.ticket();
        queue.stage(Box::new(move || ticket.invoke(f)));
    }

    /// [`stage`](Self::stage) for the cell's LAST call; see
    /// [`invoke_last`](Self::invoke_last).
    pub fn stage_last(
        &self,
        queue: &DeferredFireQueue<R>,
        f: impl FnOnce(&mut F) + Send + 'static,
    ) {
        let ticket = self.ticket();
        queue.stage(Box::new(move || ticket.invoke_last(f)));
    }

    /// Take-call-restore: run `f` over the callback with the cell
    /// UNLOCKED (the callback may re-enter any session API, including
    /// [`kill`](Self::kill) on this very cell). Silently drops the call
    /// when the cell is dead.
    ///
    /// The call takes its place in the order when it is made. A caller that
    /// must fix its place EARLIER than that, because it will be made later
    /// from a job some other drainer may reach first, takes a
    /// [`ticket`](Self::ticket) (or uses [`stage`](Self::stage)).
    ///
    /// R311lg — lossless overlap: when the callback is mid-fire on
    /// another drainer (drive loop vs a query-tail / sweep-task drain —
    /// the data-plane multi-drainer shape), the call is PARKED instead of
    /// skipped; the active drainer runs what is parked, in order, before
    /// restoring the callback, so every call accepted by a live cell runs
    /// exactly once, serialized, still outside every framework lock. A
    /// re-entrant invoke from INSIDE this cell's own callback parks the
    /// same way and runs before the restore.
    pub fn invoke(&self, f: impl FnOnce(&mut F) + Send + 'static) {
        self.ticket().invoke(f);
    }

    /// Run the call with ticket `number`, in its turn.
    ///
    /// The call is parked under its number. If the callback is at rest and
    /// it is that number's turn, this drainer becomes the cell's runner: it
    /// takes the callback and runs the parked calls in order, the one it
    /// arrived with and every later number that has arrived, until the next
    /// number is still missing; then it restores the callback. If the
    /// callback is out, its runner picks the call up. If it is at rest but
    /// the turn is an earlier number's, whoever holds that number runs this
    /// call after its own.
    fn run_ticket(&self, number: u64, call: ParkedCall<F>) {
        let mut pending = Some(call);
        let taken = R::with_mutex_mut(&self.state, |s| {
            if s.dead {
                // Drop the call; `pending` falls out of scope at fn
                // exit, outside the cell lock.
                return None;
            }
            let call = pending.take()?;
            s.parked.insert(number, call);
            if s.parked.contains_key(&s.next) {
                s.callback.take()
            } else {
                None
            }
        });
        let Some(callback) = taken else {
            return;
        };
        self.run_parked(callback);
    }

    /// Run the call with ticket `number`, in its turn, taking the shortest way there.
    ///
    /// The common turn is the uncontended one: the callback is at rest, it is this number's
    /// turn, nothing is behind it. Then there is nobody to hand the call to and nothing to
    /// wait for, so it is not boxed, parked under its number and taken out again: the
    /// callback is taken, the call runs over it with the cell unlocked, and the loop that
    /// serves whatever arrived meanwhile takes over (`run_parked`). A call that is not in
    /// that position goes the way `run_ticket` always took it.
    ///
    /// The cell's guarantees are the slow path's: the number stays `next` for as long as the
    /// call runs, so a drainer holding a later number, or a call made from inside this one,
    /// finds the callback out and parks, and is run before the callback is restored; a kill
    /// that lands meanwhile drops the callback at the restore instead of resurrecting it.
    fn run_call<G: FnOnce(&mut F) + Send + 'static>(&self, number: u64, call: G) {
        enum Turn<F> {
            Dead,
            Elsewhere,
            Mine(F),
        }
        let turn = R::with_mutex_mut(&self.state, |s| {
            if s.dead {
                Turn::Dead
            } else if s.next == number {
                match s.callback.take() {
                    Some(callback) => Turn::Mine(callback),
                    None => Turn::Elsewhere,
                }
            } else {
                Turn::Elsewhere
            }
        });
        match turn {
            // The call is dropped here, outside the cell lock.
            Turn::Dead => drop(call),
            Turn::Elsewhere => self.run_ticket(number, Box::new(call)),
            Turn::Mine(mut callback) => {
                call(&mut callback);
                // This number's turn is over. A kill that ran meanwhile leaves the
                // number alone: `run_parked` sees the cell dead and drops everything.
                R::with_mutex_mut(&self.state, |s| {
                    if !s.dead {
                        s.next = s.next.saturating_add(1);
                    }
                });
                self.run_parked(callback);
            }
        }
    }

    /// The cell's runner: with the callback in hand, run the parked calls in their order until
    /// the next number is missing, then restore the callback, unless a kill arrived, in which
    /// case the callback and whatever is still parked are dropped. The callback goes into the
    /// cell's lock and comes back out of it with each call, so a dead cell's callback drops
    /// outside the lock.
    fn run_parked(&self, callback: F) {
        enum Step<C, F> {
            Run(C, F),
            Restored,
            Dead(F),
        }
        let mut callback = callback;
        loop {
            let step = R::with_mutex_mut(&self.state, move |s| {
                if s.dead {
                    s.parked.clear();
                    return Step::Dead(callback);
                }
                let turn = s.next;
                match s.parked.remove(&turn) {
                    Some(call) => {
                        s.next = s.next.saturating_add(1);
                        Step::Run(call, callback)
                    }
                    None => {
                        s.callback = Some(callback);
                        Step::Restored
                    }
                }
            });
            match step {
                Step::Run(call, mut held) => {
                    call(&mut held);
                    callback = held;
                }
                Step::Restored => return,
                Step::Dead(held) => {
                    drop(held);
                    return;
                }
            }
        }
    }

    /// Run `f` as the cell's LAST call, then retire the cell: the terminal
    /// fire of a stream (a GET's Final), which no later call may follow.
    ///
    /// This is NOT [`invoke`](Self::invoke) followed by [`kill`](Self::kill),
    /// and the difference is the reason it exists. `invoke` returns before
    /// `f` has run whenever the callback is mid-fire on another drainer: the
    /// call is only parked, for that drainer to run. A `kill` issued right
    /// after it clears what is parked, so it discards `f` together with
    /// every earlier call still waiting behind the active one, and a stream
    /// whose replies and Final were handed over in that window ends having
    /// delivered neither the last replies nor its Final. Measured on a local
    /// GET with a second drainer: three of four replies heard, the Final
    /// never, nothing staged anywhere.
    ///
    /// Here the retirement runs INSIDE the call, after `f`, on whichever
    /// drainer runs it. Calls run in ticket order, so every call accepted
    /// before this one has already run by then; the runner's loop sees the
    /// cell dead, drops what is left and does not restore the callback. A
    /// call that finds the cell already dead is dropped, as for `invoke`.
    pub fn invoke_last(&self, f: impl FnOnce(&mut F) + Send + 'static) {
        self.ticket().invoke_last(f);
    }
}

/// A place in a [`DeferredListenerCell`]'s order of calls, taken with
/// [`DeferredListenerCell::ticket`].
///
/// Using it runs the call in its turn; dropping it unused gives the place up
/// so the calls behind it are not held for a call that will never be made
/// (a staged job discarded unrun, a panic unwinding past it).
pub struct Ticket<R: Runtime, F: Send + 'static> {
    cell: DeferredListenerCell<R, F>,
    number: u64,
    spent: bool,
}

impl<R: Runtime, F: Send + 'static> Ticket<R, F> {
    /// Run `f` over the cell's callback in this ticket's turn; see
    /// [`DeferredListenerCell::invoke`].
    pub fn invoke(mut self, f: impl FnOnce(&mut F) + Send + 'static) {
        self.spent = true;
        self.cell.run_call(self.number, f);
    }

    /// Run `f` as the cell's last call in this ticket's turn; see
    /// [`DeferredListenerCell::invoke_last`].
    pub fn invoke_last(mut self, f: impl FnOnce(&mut F) + Send + 'static) {
        self.spent = true;
        let state = Arc::clone(&self.cell.state);
        self.cell.run_ticket(
            self.number,
            Box::new(move |callback| {
                f(callback);
                R::with_mutex_mut(&state, |s| {
                    s.dead = true;
                    s.parked.clear();
                });
            }),
        );
    }
}

impl<R: Runtime, F: Send + 'static> Drop for Ticket<R, F> {
    fn drop(&mut self) {
        if !self.spent {
            // An empty call in this place: the calls behind it can run.
            self.cell.run_ticket(self.number, Box::new(|_| {}));
        }
    }
}
