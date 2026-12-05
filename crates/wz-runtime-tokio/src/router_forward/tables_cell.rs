// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The cell a router's tables are shared through, in the form the `routing-table-sharing` policy
//! chooses (`docs/router-table-snapshots.md`, section 4).
//!
//! `rwlock`, upstream's: one reader-writer lock round the tables. A reader holds its guard for one
//! message; a writer waits for every reader under way, and the readers that come after it wait
//! for the writer.
//!
//! `snapshot`: the tables are published versions. A reader loads the version published last and
//! holds it by its count for as long as it reads, with no lock. A writer takes the writers' lock,
//! copies the published version into a draft (a path copy: every part the write does not reach
//! stays shared with the version before), writes the draft and publishes it with one store
//! ([`TablesWrite::publish`]). A version it replaces is kept among the retired ones, and freed by
//! a writer, at a later publish or a grace period, once no reader holds it: a reader lets its
//! version go and never frees one, as read-copy-update defers reclamation to the updater
//! (`call_rcu`). A writer that must know a version is gone from every reader (a face that left
//! must be sent nothing more) waits for it with [`TablesCell::synchronize`], read-copy-update's
//! grace period.
//!
//! The router's code is one for both forms: it reads through [`TablesCell::read`] and
//! [`TablesCell::read_behind_a_writer_waiting`], and writes through [`TablesCell::write`], each of
//! which answers a value that derefs to [`Tables`]. A step that must come between two writes and
//! never inside one holds [`TablesCell::between_writes`], which keeps the writers out and lets
//! the readers in.

use super::Locks;
use super::Tables;
use crate::counter::Counter;
use arc_swap::ArcSwap;
use std::any::Any;
use std::cell::RefCell;
use std::marker::PhantomData;
use std::sync::{Arc, Weak};
use std::time::Duration;
use wz_router_core::face_io::FaceIo;
use wz_router_core::router_locks::RouterLocks;
use wz_router_core::tables_hold::{Publish, TablesHold};
use wz_session_core::policy::RoutingTableSharing;

/// The first pause of a grace period that did not end when the waiter yielded once. A reader
/// holds a version for one message, which is microseconds, so a yield usually finds it gone.
const FIRST_PAUSE: Duration = Duration::from_micros(10);

/// The longest pause of a grace period: the pauses double up to it, so that a reader held up for
/// longer (a send that waits for room) costs the waiter no core and delays it by at most this.
const LONGEST_PAUSE: Duration = Duration::from_millis(1);

/// The router's tables, shared between the faces' threads that route by them and the writers
/// that change them, as the `routing-table-sharing` policy says.
///
/// `pub` in a crate-private module: it is the default holder a public forwarder's type names,
/// and nothing outside the crate can name it.
pub struct TablesCell<F: FaceIo, L: RouterLocks = Locks> {
    form: Form<F, L>,
    /// How many writes were published: under `snapshot` the versions the readers have been given
    /// after the first. What an instrument paces a writer by, since one message can be one write
    /// or several.
    published: Counter,
}

/// The lock holds the tables in place, which makes `Locked` the larger variant by the size of the
/// tables. A router has one cell, so the bytes the smaller variant leaves unused are counted once,
/// while boxing the tables would add a pointer to follow on every read under `rwlock`, the
/// upstream form every preset builds.
#[allow(clippy::large_enum_variant)]
enum Form<F: FaceIo, L: RouterLocks = Locks> {
    /// `rwlock`: the tables behind one reader-writer lock, written in place.
    Locked(L::RwLock<Tables<F, L>>),
    /// `snapshot`: the tables as published versions.
    Snapshot(Snapshot<F, L>),
}

/// The `snapshot` form.
struct Snapshot<F: FaceIo, L: RouterLocks = Locks> {
    /// The version the readers load: the last a writer published.
    published: ArcSwap<Tables<F, L>>,
    /// Held by the one writer that drafts the next version, from its copy of the published one to
    /// its publishing, so that no two writers draft from the same version and one's write is lost.
    writer: L::Lock<()>,
    /// The versions replaced by a publish, held here so that no reader is the last to let one go:
    /// a reader that was, freed what the version alone held (the path copies of the write after
    /// it), on the thread that routes the faces' messages. A version here that no reader holds
    /// (this list's count is its only one) is freed by the writer at the next publish and at each
    /// grace period, which also waits for the ones readers hold.
    retired: L::Lock<Vec<Arc<Tables<F, L>>>>,
}

/// The retired versions no reader holds, taken out of `retired` to be freed once the caller has
/// let its locks go: freeing a version runs the drops of what it held, which may read the tables
/// again, or write them.
fn unread<F: FaceIo, L: RouterLocks>(
    retired: &mut Vec<Arc<Tables<F, L>>>,
) -> Vec<Arc<Tables<F, L>>> {
    let mut free = Vec::new();
    let mut at = 0;
    while at < retired.len() {
        // A retired version can no longer be loaded, and a nested read clones the version its
        // thread already holds, so a count of one cannot rise again: no reader holds it, and none
        // will.
        if Arc::strong_count(&retired[at]) == 1 {
            free.push(retired.swap_remove(at));
        } else {
            at += 1;
        }
    }
    free
}

thread_local! {
    /// The version each `snapshot` cell is read by on this thread, while a read of it is held.
    static PINS: RefCell<Vec<Pin>> = const { RefCell::new(Vec::new()) };
}

/// The version a thread reads a cell by, and how many reads of the cell it holds.
///
/// Under `rwlock` a thread's nested reads see one state, since no writer can enter while the
/// thread holds a read; a method that reads calls another that reads and relies on it. Under
/// `snapshot` a writer can publish between the two reads, so the outermost read loads the version
/// and pins it here, a nested read routes by the pinned one, and the pin goes with the last read.
struct Pin {
    /// The cell, by its address: the pin lives no longer than a read that borrows the cell, so the
    /// address names one cell for as long as it is here.
    cell: usize,
    depth: usize,
    /// The cell's `Arc<Tables<F, L>>`. A thread-local cannot be generic over the face type, and the
    /// cell's address names one cell, so the version is always of that cell's type.
    version: Arc<dyn Any + Send + Sync>,
}

impl<F: FaceIo, L: RouterLocks> TablesCell<F, L> {
    /// The cell over `tables`, in the form `sharing` names.
    pub(crate) fn new(mut tables: Tables<F, L>, sharing: RoutingTableSharing) -> Self {
        tables.bring_route_memos();
        let form = match sharing {
            RoutingTableSharing::Rwlock => Form::Locked(L::rw_lock(tables)),
            RoutingTableSharing::Snapshot => Form::Snapshot(Snapshot {
                published: ArcSwap::from_pointee(tables),
                writer: L::mutex(()),
                retired: L::mutex(Vec::new()),
            }),
        };
        Self {
            form,
            published: Counter::new(),
        }
    }

    /// How many writes were published ([`TablesWrite::publish`]); a write abandoned unpublished
    /// is not counted. Read by the instruments only.
    #[cfg(test)]
    pub(crate) fn writes_published(&self) -> usize {
        self.published.get()
    }

    /// The retired versions a `snapshot` cell keeps, and how many of them no reader holds. Read by
    /// the tests only.
    #[cfg(test)]
    pub(crate) fn retired(&self) -> (usize, usize) {
        match &self.form {
            Form::Locked(_) => (0, 0),
            Form::Snapshot(snapshot) => {
                let retired = L::guard(&snapshot.retired);
                let unread = retired
                    .iter()
                    .filter(|version| Arc::strong_count(version) == 1)
                    .count();
                (retired.len(), unread)
            }
        }
    }

    /// What the cell's lock is doing now, for the report of a loop that stopped
    /// ([`crate::liveness`]): who holds the lock and how long its oldest writer has waited under
    /// `rwlock`, whether a writer drafts under `snapshot`. Read without taking a lock.
    pub(crate) fn contention_text(&self) -> String {
        match &self.form {
            Form::Locked(lock) => format!(
                "routing tables ({}): {}",
                self.sharing().id(),
                L::contention(lock)
            ),
            Form::Snapshot(snapshot) => format!(
                "routing tables ({}): the writers' lock is {}",
                self.sharing().id(),
                if L::is_held(&snapshot.writer) {
                    "held"
                } else {
                    "free"
                }
            ),
        }
    }

    /// The value of the policy this cell was made with.
    pub(crate) fn sharing(&self) -> RoutingTableSharing {
        match self.form {
            Form::Locked(_) => RoutingTableSharing::Rwlock,
            Form::Snapshot(_) => RoutingTableSharing::Snapshot,
        }
    }

    /// The tables for reading, until the result is dropped.
    ///
    /// Under `rwlock` the recursive read of [`RouterLocks::read_guard`]: a thread that holds a read may
    /// take another. Under `snapshot` the version this thread already reads the cell by, or, for
    /// its outermost read, the version published last. Loading it costs one increment of the
    /// version's count, and the pin of the outermost read one more. Measured in phase 6 of the
    /// design (`docs/router-table-snapshots.md`, section 6.3): with no writer the readers route
    /// within 2.6 % of what they route under `rwlock`, inside the spread of either, so the counts
    /// stay rather than a nested read borrowing a guard of the load that its thread must keep.
    #[cfg_attr(debug_assertions, track_caller)]
    pub(crate) fn read(&self) -> TablesRead<'_, F, L>
    where
        Tables<F, L>: Send + Sync,
    {
        TablesRead(match &self.form {
            Form::Locked(lock) => Read::Locked(L::read_guard(lock)),
            Form::Snapshot(snapshot) => Read::Pinned(snapshot.pin()),
        })
    }

    /// [`Self::read`] for a thread that holds no read of this cell and takes one per message.
    ///
    /// Under `rwlock` [`RouterLocks::read_behind_a_writer_waiting`]: the reader queues behind a
    /// writer that has waited `longer_than`, so that the faces' reads cannot keep a writer out for
    /// as long as they route. Under `snapshot` no reader keeps a writer out, and this is
    /// [`Self::read`].
    #[cfg_attr(debug_assertions, track_caller)]
    pub(crate) fn read_behind_a_writer_waiting(&self, longer_than: Duration) -> TablesRead<'_, F, L>
    where
        Tables<F, L>: Send + Sync,
    {
        TablesRead(match &self.form {
            Form::Locked(lock) => Read::Locked(L::read_behind_a_writer_waiting(lock, longer_than)),
            Form::Snapshot(snapshot) => Read::Pinned(snapshot.pin()),
        })
    }

    /// The writers kept out, and only them, until the result is dropped: no write is under way
    /// while it is held, and the readers go on as they would. For a step that must come between
    /// two writes and never inside one: a face watch is made under it, so that a transition a
    /// write queues is told to the watches made before that write, and a watch made after the
    /// write reads tables that hold it.
    ///
    /// Under `rwlock` a read ([`Self::read`]), which a writer waits for. Under `snapshot` the
    /// writers' lock, with no draft copied. A thread that holds the tables for writing must not
    /// take it, as it would wait for itself.
    #[cfg_attr(debug_assertions, track_caller)]
    #[must_use = "the writers are kept out only while the result is held"]
    pub(crate) fn between_writes(&self) -> BetweenWrites<'_, F, L> {
        BetweenWrites {
            _held: match &self.form {
                Form::Locked(lock) => Between::Locked {
                    _read: L::read_guard(lock),
                },
                Form::Snapshot(snapshot) => Between::Snapshot {
                    _writer: L::guard(&snapshot.writer),
                },
            },
        }
    }

    /// The tables for writing, alone among the writers, until [`TablesWrite::publish`] or the drop.
    ///
    /// Under `rwlock` the write guard, which waits for every reader. Under `snapshot` the writers'
    /// lock and a draft copied from the published version; the readers go on routing by the
    /// published version, and see the write once it is published.
    #[cfg_attr(debug_assertions, track_caller)]
    pub(crate) fn write(&self) -> TablesWrite<'_, F, L> {
        let write = match &self.form {
            Form::Locked(lock) => Write::Locked(L::write_guard(lock)),
            Form::Snapshot(snapshot) => {
                let writer = L::guard(&snapshot.writer);
                // The writers' lock is held, so no publish can come between the copy and the
                // publishing of the draft.
                let tables = Arc::new(Tables::clone(&snapshot.published.load()));
                Write::Draft(Draft {
                    snapshot,
                    tables,
                    _writer: writer,
                })
            }
        };
        TablesWrite {
            write,
            published: &self.published,
        }
    }

    /// Wait until no reader holds a version of the tables that was replaced before this call: the
    /// grace period of read-copy-update (`docs/router-table-snapshots.md`, section 5 item 3).
    /// What a write took out of the tables is then out of every reader's sight, and a reader that
    /// loads from now on loads a version without it.
    ///
    /// Under `rwlock` there is nothing to wait for: the write guard already waited for every
    /// reader. A thread that holds a read of this cell must not call it under `snapshot`, as it
    /// would wait for itself; it panics instead of hanging.
    pub(crate) fn synchronize(&self) {
        let Form::Snapshot(snapshot) = &self.form else {
            return;
        };
        assert!(
            !snapshot.pinned_here(),
            "a thread that holds a version of the router's tables waited for the readers of the \
             versions before, and would have waited for itself"
        );
        // Waited for by a weak count, which the list's own count keeps at one or more until a
        // writer frees the version: a version is still read while any count beside the list's
        // holds it, and gone from every reader once it has none.
        let (free, waited) = {
            let mut retired = L::guard(&snapshot.retired);
            let free = unread(&mut retired);
            let waited: Vec<Weak<Tables<F, L>>> = retired.iter().map(Arc::downgrade).collect();
            (free, waited)
        };
        drop(free);
        let mut pause = None;
        while waited.iter().any(|version| version.strong_count() > 1) {
            match pause {
                None => {
                    std::thread::yield_now();
                    pause = Some(FIRST_PAUSE);
                }
                Some(now) => {
                    std::thread::sleep(now);
                    pause = Some((now * 2).min(LONGEST_PAUSE));
                }
            }
        }
        // The versions waited for are read by nobody now: free them here, where the caller
        // asked to wait, rather than leave them to the next publish.
        let free = unread(&mut L::guard(&snapshot.retired));
        drop(free);
    }
}

impl<F: FaceIo, L: RouterLocks> Snapshot<F, L> {
    /// What the pins of this thread name this cell by.
    fn key(&self) -> usize {
        self as *const Self as usize
    }

    /// A read of the version this thread reads the cell by, pinning the published one for an
    /// outermost read.
    fn pin(&self) -> Pinned<'_, F, L>
    where
        Tables<F, L>: Send + Sync,
    {
        let cell = self.key();
        let version = PINS.with(|pins| {
            let mut pins = pins.borrow_mut();
            if let Some(pin) = pins.iter_mut().find(|pin| pin.cell == cell) {
                if let Ok(version) = Arc::clone(&pin.version).downcast::<Tables<F, L>>() {
                    pin.depth += 1;
                    return version;
                }
            }
            let version = self.published.load_full();
            pins.push(Pin {
                cell,
                depth: 1,
                version: Arc::clone(&version) as Arc<dyn Any + Send + Sync>,
            });
            version
        });
        Pinned {
            snapshot: self,
            version,
            _thread: PhantomData,
        }
    }

    /// Whether this thread holds a read of the cell.
    fn pinned_here(&self) -> bool {
        let cell = self.key();
        PINS.with(|pins| pins.borrow().iter().any(|pin| pin.cell == cell))
    }

    /// Make `tables` the version the readers load, and keep the one it replaces among the retired
    /// versions. Called with the writers' lock held; answers the retired versions no reader holds,
    /// for the caller to free once it has let that lock go.
    #[must_use = "the versions answered are freed by dropping them, after the writers' lock"]
    fn publish(&self, tables: Arc<Tables<F, L>>) -> Vec<Arc<Tables<F, L>>> {
        let replaced = self.published.swap(tables);
        let mut retired = L::guard(&self.retired);
        retired.push(replaced);
        unread(&mut retired)
    }
}

/// The tables held for reading: [`TablesCell::read`].
pub(crate) struct TablesRead<'a, F: FaceIo, L: RouterLocks = Locks>(Read<'a, F, L>);

enum Read<'a, F: FaceIo, L: RouterLocks = Locks> {
    Locked(L::ReadGuard<'a, Tables<F, L>>),
    Pinned(Pinned<'a, F, L>),
}

/// A read of a `snapshot` cell: the version it routes by, held by its count.
struct Pinned<'a, F: FaceIo, L: RouterLocks = Locks> {
    snapshot: &'a Snapshot<F, L>,
    version: Arc<Tables<F, L>>,
    /// The count of reads a pin keeps is the thread's own, so a read stays on the thread that
    /// took it (it is not `Send`), as a guard of the lock does.
    _thread: PhantomData<std::sync::MutexGuard<'static, ()>>,
}

impl<F: FaceIo, L: RouterLocks> Drop for Pinned<'_, F, L> {
    fn drop(&mut self) {
        let cell = self.snapshot.key();
        // The pin of the last read is taken out of the list and let go after the list is
        // released: freeing a version runs the drops of what it held, which may read again.
        let released = PINS.try_with(|pins| {
            let mut pins = pins.borrow_mut();
            let at = pins.iter().position(|pin| pin.cell == cell)?;
            pins[at].depth -= 1;
            if pins[at].depth == 0 {
                Some(pins.swap_remove(at))
            } else {
                None
            }
        });
        drop(released);
    }
}

impl<F: FaceIo, L: RouterLocks> std::ops::Deref for TablesRead<'_, F, L> {
    type Target = Tables<F, L>;

    fn deref(&self) -> &Tables<F, L> {
        match &self.0 {
            Read::Locked(guard) => guard,
            Read::Pinned(pinned) => &pinned.version,
        }
    }
}

/// The writers of a cell kept out: [`TablesCell::between_writes`].
pub(crate) struct BetweenWrites<'a, F: FaceIo, L: RouterLocks = Locks> {
    _held: Between<'a, F, L>,
}

/// What keeps the writers out, in each form of the cell.
enum Between<'a, F: FaceIo, L: RouterLocks = Locks> {
    /// `rwlock`: a read, which a writer waits for.
    Locked {
        _read: L::ReadGuard<'a, Tables<F, L>>,
    },
    /// `snapshot`: the writers' lock.
    Snapshot { _writer: L::Guard<'a, ()> },
}

/// The tables held for writing: [`TablesCell::write`]. [`Self::publish`] ends the write; a write
/// dropped without it is abandoned under `snapshot` (its draft is never seen by a reader), and
/// under `rwlock` its changes stay, as the lock's do.
pub(crate) struct TablesWrite<'a, F: FaceIo, L: RouterLocks = Locks> {
    write: Write<'a, F, L>,
    /// The cell's count of published writes.
    published: &'a Counter,
}

enum Write<'a, F: FaceIo, L: RouterLocks = Locks> {
    Locked(L::WriteGuard<'a, Tables<F, L>>),
    Draft(Draft<'a, F, L>),
}

/// The next version of a `snapshot` cell, while its writer writes it.
struct Draft<'a, F: FaceIo, L: RouterLocks = Locks> {
    snapshot: &'a Snapshot<F, L>,
    /// Allocated where it will be published, so that publishing stores it as it is. The draft is
    /// its only holder until then, so a write through it never copies it again.
    tables: Arc<Tables<F, L>>,
    /// The writers' lock, held until the draft is published or abandoned.
    _writer: L::Guard<'a, ()>,
}

impl<F: FaceIo, L: RouterLocks> TablesWrite<'_, F, L> {
    /// End the write and make it seen: the guard let go under `rwlock`; under `snapshot` the draft
    /// published with one store, and only then the writers' lock let go, so that the next writer
    /// copies the version this one published. Under either value the tables are first given the
    /// route memos of what the write left in them ([`Tables::bring_route_memos`]), while no reader
    /// can read them yet.
    pub(crate) fn publish(mut self) {
        self.bring_route_memos();
        self.published.bump();
        match self.write {
            Write::Locked(guard) => drop(guard),
            Write::Draft(Draft {
                snapshot,
                tables,
                _writer: writer,
            }) => {
                let free = snapshot.publish(tables);
                drop(writer);
                // On the writer's thread, after its lock: what the versions no reader holds were
                // alone in holding is freed here and not on a reader's thread.
                drop(free);
            }
        }
    }
}

impl<F: FaceIo, L: RouterLocks> std::ops::Deref for TablesWrite<'_, F, L> {
    type Target = Tables<F, L>;

    fn deref(&self) -> &Tables<F, L> {
        match &self.write {
            Write::Locked(guard) => guard,
            Write::Draft(draft) => &draft.tables,
        }
    }
}

impl<F: FaceIo, L: RouterLocks> std::ops::DerefMut for TablesWrite<'_, F, L> {
    fn deref_mut(&mut self) -> &mut Tables<F, L> {
        match &mut self.write {
            Write::Locked(guard) => guard,
            Write::Draft(draft) => Arc::make_mut(&mut draft.tables),
        }
    }
}

impl<F: FaceIo, L: RouterLocks> Publish for TablesWrite<'_, F, L> {
    fn publish(self) {
        TablesWrite::publish(self);
    }
}

impl<F: FaceIo, L: RouterLocks> TablesHold<Tables<F, L>> for TablesCell<F, L>
where
    Tables<F, L>: Send + Sync,
{
    type Read<'a> = TablesRead<'a, F, L>;
    type Write<'a> = TablesWrite<'a, F, L>;
    type BetweenWrites<'a> = BetweenWrites<'a, F, L>;

    fn new(tables: Tables<F, L>, sharing: RoutingTableSharing) -> Self {
        TablesCell::new(tables, sharing)
    }

    fn sharing(&self) -> RoutingTableSharing {
        TablesCell::sharing(self)
    }

    #[cfg_attr(debug_assertions, track_caller)]
    fn read(&self) -> TablesRead<'_, F, L> {
        TablesCell::read(self)
    }

    #[cfg_attr(debug_assertions, track_caller)]
    fn read_behind_a_writer_waiting(&self, longer_than: Duration) -> TablesRead<'_, F, L> {
        TablesCell::read_behind_a_writer_waiting(self, longer_than)
    }

    #[cfg_attr(debug_assertions, track_caller)]
    fn between_writes(&self) -> BetweenWrites<'_, F, L> {
        TablesCell::between_writes(self)
    }

    #[cfg_attr(debug_assertions, track_caller)]
    fn write(&self) -> TablesWrite<'_, F, L> {
        TablesCell::write(self)
    }

    fn synchronize(&self) {
        TablesCell::synchronize(self);
    }

    fn contention_text(&self) -> String {
        TablesCell::contention_text(self)
    }
}
