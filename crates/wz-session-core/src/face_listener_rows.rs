// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A program's listeners of the session's faces, each a row of the session's face plane
//! ([`ListenerRows`], the plane's [`FaceListeners`]): the rows of the transport listeners, then
//! those of the link listeners, each holding its listener's closure behind the row's gate.
//!
//! The rows are the session's, as every local entity's callback is kept in the entity's row of the
//! session (`docs/c-abi-architecture.md`, L3 and P11): which listener a row holds, the change it is
//! owed from and the transport it is narrowed to decide what it hears, and its id and when its
//! closure may be let go of. An ABI names only what its listener was declared with, the closure a
//! row calls and the event it hands it ([`FaceListener`]).
//!
//! An arrival is told the transport listeners and then the link listeners, a departure the link
//! listeners and then the transport listeners, and the listeners of one plane always in the order
//! of their rows, as zenoh-pico's dispatch has it: it dispatches the two planes in that order
//! (`vendor/zenoh-pico/src/api/connectivity.c` @
//! `void _z_connectivity_peer_disconnected(_z_session_t *session, const _z_connectivity_peer_event_data_t *peer,`),
//! each by one walk of its listeners by their ids
//! (`vendor/zenoh-pico/src/api/connectivity.c` @
//! `while (_z_connectivity_link_listener_intmap_iterator_next(&it)) {`).
//!
//! An undeclaration returns once no call of the listener runs and its closure was let go of, as
//! zenoh-pico's waits on its listener's sync group: every call holds the row's gate, under which
//! the undeclaring thread takes the closure out. One made from inside the listener's own call does
//! not wait for itself: it marks the row retired, nothing calls it after, and the call lets the
//! closure go as it returns.
//!
//! [`ListenerRows`]: crate::face_listener_rows::ListenerRows
//! [`FaceListener`]: crate::face_listener_rows::FaceListener
//! [`FaceListeners`]: crate::face_plane::FaceListeners

use core::cell::UnsafeCell;
use core::mem::MaybeUninit;
use core::ptr::{addr_of_mut, NonNull};
use core::sync::atomic::{AtomicUsize, Ordering};

use wz_platform::os::{mutex_in, CalledGuard, Mutex};

use crate::bounded::{room, rows_of, rows_of_mut};
use crate::caps::{MAX_LINK_EVENTS_LISTENERS, MAX_TRANSPORT_EVENTS_LISTENERS};
use crate::face::{FaceEventKind, FaceLinkRow, NumberedRow};
use crate::face_plane::FaceListeners;
use crate::limit_binding::Quota;
use crate::limits::SessionLimits;

/// The two planes of a session's listeners, each a share of their rows ([`ListenerRows`]): the
/// transport events listeners (`MAX_TRANSPORT_EVENTS_LISTENERS`) and the link events listeners
/// (`MAX_LINK_EVENTS_LISTENERS`).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ListenerPlane {
    Transports,
    Links,
}

/// A program's listener of the faces as its row holds it: what it was declared to hear, which the
/// row reads, and its closure, which the row calls.
pub trait FaceListener: Send + 'static {
    /// How many changes were taken out as the listener was written
    /// ([`FacePlane::begin_history`]): it is owed each numbered at it and past.
    ///
    /// [`FacePlane::begin_history`]: crate::face_plane::FacePlane::begin_history
    fn since(&self) -> u64;

    /// The transport a link listener is narrowed to, by `(zid, is_multicast)`, which is what
    /// zenoh-pico's transport filter matches on (`vendor/zenoh-pico/src/api/api.c` @
    /// `bool _z_info_transport_filter_match(`). `None` for every transport.
    fn transport(&self) -> Option<([u8; 16], bool)>;

    /// Tell the closure, a listener of `plane` that hears the change, that the face of `told` came
    /// or went, as `kind` says. Called with the row's gate held, so its undeclaration waits for it,
    /// and with no lock of the session held, so the closure may reach the session.
    fn call(&self, plane: ListenerPlane, kind: FaceEventKind, told: &NumberedRow);
}

/// Whether `listener`, of `plane`, is told of `row` as `kind` says its face came or went: a
/// transport listener at its face's first row as it comes and at its last as it goes, and not of a
/// link that joined a face that stands or left it, whose transport neither came nor went; a link
/// listener by each link, unless it is narrowed to another transport.
fn hears(
    listener: &impl FaceListener,
    plane: ListenerPlane,
    kind: FaceEventKind,
    row: &FaceLinkRow,
) -> bool {
    match plane {
        ListenerPlane::Transports => {
            kind.of_face()
                && if kind.is_arrival() {
                    row.link == 0
                } else {
                    row.is_last_of_face()
                }
        }
        ListenerPlane::Links => {
            row.links > 0
                && listener
                    .transport()
                    .is_none_or(|(zid, multicast)| zid == row.zid && multicast == row.is_multicast)
        }
    }
}

/// The word of a row whose gate is not made ([`ListenerRows::ids`]).
const UNMADE: usize = 0;
/// The word of a row no listener holds, its gate made.
const FREE: usize = 1;
/// The word of a row whose gate a declare makes now, which then holds it. An id is past it.
const MAKING: usize = 2;
/// The word of a row whose listener was undeclared from inside its own call, which lets go of it
/// as it returns.
const RETIRED: usize = usize::MAX;

/// The rows of a session's listeners: the transport listeners', then the link listeners'.
pub const ROWS: usize = MAX_TRANSPORT_EVENTS_LISTENERS.saturating_add(MAX_LINK_EVENTS_LISTENERS);

/// The row a departure is told first: the link listeners' first, or the first of all in a build whose
/// link listeners have no row.
const FIRST_LINK_ROW: usize = if MAX_LINK_EVENTS_LISTENERS == 0 {
    0
} else {
    MAX_TRANSPORT_EVENTS_LISTENERS
};

/// The plane whose listeners the row at `at` is of.
fn plane_of(at: usize) -> ListenerPlane {
    if at < room::<MAX_TRANSPORT_EVENTS_LISTENERS>() {
        ListenerPlane::Transports
    } else {
        ListenerPlane::Links
    }
}

/// The id of the first listener of row `at`: past every word that names none.
fn first_id(at: usize) -> usize {
    ROWS.saturating_mul(MAKING.saturating_add(1))
        .saturating_add(at)
}

/// What a row keeps behind its gate.
struct Slot<P> {
    /// The id the next listener of the row is given: each is the one before it and [`ROWS`], so an
    /// id names its row and no later listener.
    next: usize,
    listening: Option<P>,
}

/// The gate of a row of the session's listeners. `gate` holds the listener and is held for the
/// length of every call of it, so the thread that undeclares takes it out under it and knows
/// nothing is running.
struct ListenerGate<P> {
    /// The word of the thread calling the closure now (`wz_platform::os::current_word`), `0`
    /// while none does: written by the caller under `gate`, read by an undeclare, which must not
    /// wait on `gate` when the call that holds it is its own thread's.
    calling: AtomicUsize,
    gate: Mutex<Slot<P>>,
}

/// `mutex`, held until the guard drops, the take and the release each a call of the host lock's
/// one body: a row's gate is taken at a face's event, a declare and an undeclaration, never at a
/// sample, and at many sites.
fn lock<T>(mutex: &Mutex<T>) -> CalledGuard<'_, T> {
    mutex.lock_called()
}

impl<P> ListenerGate<P> {
    /// The gate of row `row` of the listeners, held by none, made in `place`, where it stays: its
    /// lock is made there ([`mutex_in`]).
    ///
    /// # Safety
    /// `place` is valid for writes of a `Self`, aligned for it and holds none; the gate is not
    /// moved from it until it is dropped there.
    unsafe fn init_at(place: NonNull<Self>, row: usize) {
        let at = place.as_ptr();
        // SAFETY: the caller's: each field is written once through a pointer to it, not null as
        // it is inside the place, and the lock is made there.
        unsafe {
            addr_of_mut!((*at).calling).write(AtomicUsize::new(0));
            mutex_in(NonNull::new_unchecked(addr_of_mut!((*at).gate)), |gate| {
                gate.write(Slot {
                    next: first_id(row),
                    listening: None,
                })
            });
        }
    }
}

/// A row whose gate is made: the word of the listener it holds and the gate.
struct Row<'a, P> {
    /// The word of [`ListenerRows::ids`].
    id: &'a AtomicUsize,
    gate: &'a ListenerGate<P>,
}

impl<P: FaceListener> Row<'_, P> {
    /// Tell the row's listener, of `plane`, that the face of `told` came or went, as `kind` says,
    /// when it hears it: the listener `only` names, its history, or the one owed the change by its
    /// number. A listener undeclared from inside the call is let go of as it returns, with the gate
    /// no longer held, so its closure's end may reach the session.
    // Out of line: the hand-out tells every row of the listeners, and a declare tells its own row
    // the history; one body of the row's call serves both rather than one in each and in each row.
    #[inline(never)]
    fn tell(
        &self,
        plane: ListenerPlane,
        only: Option<usize>,
        kind: FaceEventKind,
        told: &NumberedRow,
    ) {
        let slot = lock(&self.gate.gate);
        let id = self.id.load(Ordering::Relaxed);
        let heard = slot.listening.as_ref().filter(|listener| {
            only.map_or(listener.since() <= told.at, |only| only == id)
                && hears(*listener, plane, kind, &told.row)
        });
        if let Some(listener) = heard {
            let calling = &self.gate.calling;
            calling.store(wz_platform::os::current_word(), Ordering::Relaxed);
            listener.call(plane, kind, told);
            calling.store(0, Ordering::Relaxed);
        }
        if self.id.load(Ordering::Relaxed) == RETIRED {
            self.free(slot);
        }
    }

    /// Let go of the row's listener, the one `only` names or whichever it holds, once nothing is
    /// running its closure, whose end runs here. Asked from inside the closure's own call, which
    /// holds the gate on this thread, it marks the row retired instead, and that call lets the
    /// listener go as it returns: waiting for it here would wait on this thread itself. Only this
    /// thread writes its own word into `calling`, so reading it there means the call is this
    /// thread's.
    // Out of line: each undeclaration and the close inlined the check of the caller.
    #[inline(never)]
    fn retire(&self, only: Option<usize>) {
        // A closure's end may reach the session, whose lock is then taken again.
        debug_assert!(
            !wz_platform::sync::SessionHeld::any_here(),
            "a listener of the faces is let go of under a session's lock"
        );
        let names = |id: usize| only.is_none_or(|only| only == id);
        if self.gate.calling.load(Ordering::Relaxed) == wz_platform::os::current_word() {
            if names(self.id.load(Ordering::Relaxed)) {
                self.id.store(RETIRED, Ordering::Relaxed);
            }
            return;
        }
        let slot = lock(&self.gate.gate);
        if names(self.id.load(Ordering::Relaxed)) {
            self.free(slot);
        }
    }

    /// Free the row whose gate `slot` holds and let go of its listener past the gate, so the
    /// listener's end may reach the session.
    // Out of line: a call that finds its listener retired and an undeclaration each inlined the
    // take and the listener's end.
    #[inline(never)]
    fn free(&self, mut slot: CalledGuard<'_, Slot<P>>) {
        self.id.store(FREE, Ordering::Relaxed);
        let let_go = slot.listening.take();
        drop(slot);
        drop(let_go);
    }
}

/// A program's listeners of the faces, kept in the session's face plane where the session placed
/// it: each in a row of its own plane's share, the listener `P` behind the row's gate, which is the
/// one record of whether it stands, is called or was let go of.
pub struct ListenerRows<P> {
    /// The most transport listeners and link listeners the session's limits admit.
    quotas: [Quota; 2],
    /// The word of each row: the id of the listener it holds, else [`UNMADE`], [`FREE`],
    /// [`MAKING`] or [`RETIRED`]. Written under the row's gate, but for a declare's [`MAKING`] and
    /// for the mark of a listener undeclared from inside its own call, whose call holds the gate.
    /// The words lie together, so a session no listener watches is read in them alone.
    ids: [AtomicUsize; ROWS],
    /// The gate of each row, made by the declare that first takes the row: an open whose program
    /// declares no listener makes none.
    gates: [GatePlace<P>; ROWS],
}

/// The place of a row's gate, which holds one once the row's word is past [`UNMADE`] and is not
/// [`MAKING`].
struct GatePlace<P>(UnsafeCell<MaybeUninit<ListenerGate<P>>>);

// SAFETY: a gate is written in its place once, by the one declare that turned the row's word from
// `UNMADE` to `MAKING`, and read only by one that then read a later word, stored after the write
// (`Release`, read by `Acquire`); the gate itself is shared as a `ListenerGate` is.
unsafe impl<P> Sync for GatePlace<P> where ListenerGate<P>: Sync {}

impl<P> GatePlace<P> {
    /// The gate of the place.
    ///
    /// # Safety
    /// The gate was made here, as the row's word says.
    unsafe fn gate(&self) -> &ListenerGate<P> {
        // SAFETY: the caller's; the gate is never written whole again.
        unsafe { (*self.0.get()).assume_init_ref() }
    }
}

impl<P> GatePlace<P> {
    /// Hold the gate of the place, row `at`'s, whose word `id` is, where the row is free: made first
    /// where no declare made it yet, `beside` handed each word of it another declare may come
    /// beside. `None` where a listener holds the row, or another declare takes it.
    // Out of line: a declare's look at the rows had it laid out once for each.
    #[inline(never)]
    fn free(
        &self,
        id: &AtomicUsize,
        at: usize,
        beside: &impl Fn(usize),
    ) -> Option<CalledGuard<'_, Slot<P>>> {
        // A row's gate is taken only while it is free, when no call holds it for longer than a
        // look: a call of this thread's own under way holds another.
        match id.load(Ordering::Acquire) {
            FREE => {}
            // One declare makes the gate, and holds the row it made it for; another beside it
            // finds the row held.
            UNMADE => {
                beside(UNMADE);
                id.compare_exchange(UNMADE, MAKING, Ordering::Relaxed, Ordering::Relaxed)
                    .ok()?;
                beside(MAKING);
                // SAFETY: the word is this declare's, turned from unmade to making, so no gate
                // was made here and none reads the place until the declare stores the word; the
                // listeners stay where they are until they drop (`FaceListeners::init_at`).
                unsafe {
                    let gate = self.0.get().cast::<ListenerGate<P>>();
                    ListenerGate::init_at(NonNull::new_unchecked(gate), at);
                }
            }
            _ => return None,
        }
        // SAFETY: made just above, or before the word read as free.
        let slot = lock(&unsafe { self.gate() }.gate);
        // Taken by a declare beside this one since the word was read.
        slot.listening.is_none().then_some(slot)
    }
}

impl<P> Drop for ListenerRows<P> {
    /// The gates made go, each with the listener it holds; a place none was made in holds nothing.
    fn drop(&mut self) {
        for (id, place) in rows_of_mut(&mut self.ids)
            .iter_mut()
            .zip(rows_of_mut(&mut self.gates))
        {
            if !matches!(*id.get_mut(), UNMADE | MAKING) {
                // SAFETY: the word says the gate was made here, and it goes here alone.
                unsafe { place.0.get_mut().assume_init_drop() };
            }
        }
    }
}

impl<P: FaceListener> ListenerRows<P> {
    /// Write `listener`, of `plane`, in a free row of that plane's share: its id, which
    /// [`Self::undeclare`] lets go of. Handed back when the plane's rows the session's limits admit
    /// are held, for the caller to let go of past the engine's span; a listener undeclared from
    /// inside its own call holds its row until that call returns.
    pub fn declare(&self, plane: ListenerPlane, listener: P) -> Result<usize, P> {
        self.declare_beside(plane, listener, |_| {})
    }

    /// [`Self::declare`], `beside` run where another declare may come between this one's steps on a
    /// row whose gate is not made: once its word was read as [`UNMADE`], and once this declare turned
    /// it to [`MAKING`], the word it is handed.
    #[inline(always)]
    fn declare_beside(
        &self,
        plane: ListenerPlane,
        listener: P,
        beside: impl Fn(usize),
    ) -> Result<usize, P> {
        let [transports, links] = self.quotas;
        let quota = match plane {
            ListenerPlane::Transports => transports,
            ListenerPlane::Links => links,
        };
        let mut within = 0_usize;
        for (at, (id, place)) in rows_of(&self.ids)
            .iter()
            .zip(rows_of(&self.gates))
            .enumerate()
        {
            if plane_of(at) != plane {
                continue;
            }
            within = within.saturating_add(1);
            if !quota.admits(within) {
                break;
            }
            let Some(mut slot) = place.free(id, at, &beside) else {
                continue;
            };
            let given = slot.next;
            slot.next = match given.checked_add(ROWS) {
                Some(next) if next != RETIRED => next,
                _ => first_id(at),
            };
            slot.listening = Some(listener);
            id.store(given, Ordering::Release);
            return Ok(given);
        }
        Err(listener)
    }

    /// Tell listener `id` the face of `told`, or one link more of it, as `kind` says and as its
    /// history reads it.
    pub fn tell_announced(&self, id: usize, kind: FaceEventKind, told: &NumberedRow) {
        let at = row_of(id);
        if let Some(row) = self.held(at) {
            row.tell(plane_of(at), Some(id), kind, told);
        }
    }

    /// Undeclare listener `id`: let go of, as `Row::retire` says, when its row still holds it.
    pub fn undeclare(&self, id: usize) {
        if let Some(row) = self.held(row_of(id)) {
            row.retire(Some(id));
        }
    }

    /// Row `at`, where a listener holds it.
    fn held(&self, at: usize) -> Option<Row<'_, P>> {
        self.made(at)
            .filter(|row| row.id.load(Ordering::Relaxed) != FREE)
    }

    /// Row `at`, where its gate is made.
    fn made(&self, at: usize) -> Option<Row<'_, P>> {
        let (id, place) = self.ids.get(at).zip(self.gates.get(at))?;
        if matches!(id.load(Ordering::Acquire), UNMADE | MAKING) {
            return None;
        }
        // SAFETY: the word read says the gate is made, and was stored after it.
        let gate = unsafe { place.gate() };
        Some(Row { id, gate })
    }
}

/// The row listener `id` was given ([`Slot::next`]); past the rows in a build that holds none.
fn row_of(id: usize) -> usize {
    id.checked_rem(ROWS).unwrap_or(ROWS)
}

impl<P: FaceListener> FaceListeners for ListenerRows<P> {
    unsafe fn init_at(at: NonNull<Self>, limits: &SessionLimits) {
        let at = at.as_ptr();
        // SAFETY: the caller's: `at` is valid for writes of the listeners, which stay there; each
        // field is written once where it lies, but for the gates, which hold none yet. A word of
        // zero bytes is `UNMADE`.
        unsafe {
            addr_of_mut!((*at).quotas).write([
                limits.max_transport_events_listeners(),
                limits.max_link_events_listeners(),
            ]);
            addr_of_mut!((*at).ids).write_bytes(0, 1);
        }
    }

    fn listening(&self) -> bool {
        rows_of(&self.ids)
            .iter()
            .any(|id| id.load(Ordering::Relaxed) > MAKING)
    }

    fn tell(&self, kind: FaceEventKind, told: &NumberedRow) {
        // The rows from the first of the plane told first, round to the row before it.
        let first = if kind.is_arrival() { 0 } else { FIRST_LINK_ROW };
        // Ended by the row it began at, not by a count of the rows, which the compiler lays out as
        // one call for each row.
        let mut at = first;
        while at < ROWS {
            if let Some(row) = self.held(at) {
                row.tell(plane_of(at), None, kind, told);
            }
            at = at.wrapping_add(1);
            if at == ROWS {
                at = 0;
            }
            if at == first {
                break;
            }
        }
    }

    fn close(&self) {
        // A free row's gate too: a declare under way holds it until its listener is written.
        for row in (0..room::<ROWS>()).filter_map(|at| self.made(at)) {
            row.retire(None);
        }
    }
}

#[cfg(test)]
mod tests;
