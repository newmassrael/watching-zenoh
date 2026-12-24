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

use core::ptr::{addr_of_mut, NonNull};
use core::sync::atomic::{AtomicUsize, Ordering};

use wz_platform::os::{mutex_in, CalledGuard, Mutex};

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

/// The word of a row no listener holds ([`ListenerGate::id`]).
const FREE: usize = 0;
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
    if at < MAX_TRANSPORT_EVENTS_LISTENERS {
        ListenerPlane::Transports
    } else {
        ListenerPlane::Links
    }
}

/// What a row keeps behind its gate.
struct Slot<P> {
    /// The id of the last listener the row was given, and the row's own place before the first:
    /// each is the one before it and [`ROWS`], so an id names its row and no later listener.
    last: usize,
    listening: Option<P>,
}

/// A row of the session's listeners. `gate` holds the listener and is held for the length of
/// every call of it, so the thread that undeclares takes it out under it and knows nothing is
/// running.
struct ListenerGate<P> {
    /// The id of the listener the row holds, [`FREE`] or [`RETIRED`]: written under `gate`, but
    /// for the mark of a listener undeclared from inside its own call, whose call holds it.
    id: AtomicUsize,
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

impl<P: FaceListener> ListenerGate<P> {
    /// Row `row` of the listeners, held by none, made in `place`, where it stays: its lock is made
    /// there ([`mutex_in`]).
    ///
    /// # Safety
    /// `place` is valid for writes of a `Self`, aligned for it and holds none; the row is not
    /// moved from it until it is dropped there.
    unsafe fn init_at(place: NonNull<Self>, row: usize) {
        let at = place.as_ptr();
        // SAFETY: the caller's: each field is written once through a pointer to it, not null as
        // it is inside the place, and the lock is made there.
        unsafe {
            addr_of_mut!((*at).id).write(AtomicUsize::new(FREE));
            addr_of_mut!((*at).calling).write(AtomicUsize::new(0));
            mutex_in(NonNull::new_unchecked(addr_of_mut!((*at).gate)), |gate| {
                gate.write(Slot {
                    last: row,
                    listening: None,
                })
            });
        }
    }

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
        if self.id.load(Ordering::Relaxed) == FREE {
            return;
        }
        let slot = lock(&self.gate);
        let id = self.id.load(Ordering::Relaxed);
        let heard = slot.listening.as_ref().filter(|listener| {
            only.map_or(listener.since() <= told.at, |only| only == id)
                && hears(*listener, plane, kind, &told.row)
        });
        if let Some(listener) = heard {
            self.calling
                .store(wz_platform::os::current_word(), Ordering::Relaxed);
            listener.call(plane, kind, told);
            self.calling.store(0, Ordering::Relaxed);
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
        if self.calling.load(Ordering::Relaxed) == wz_platform::os::current_word() {
            if names(self.id.load(Ordering::Relaxed)) {
                self.id.store(RETIRED, Ordering::Relaxed);
            }
            return;
        }
        let slot = lock(&self.gate);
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
    rows: [ListenerGate<P>; ROWS],
}

impl<P: FaceListener> ListenerRows<P> {
    /// Write `listener`, of `plane`, in a free row of that plane's share: its id, which
    /// [`Self::undeclare`] lets go of. Handed back when the plane's rows the session's limits admit
    /// are held, for the caller to let go of past the engine's span; a listener undeclared from
    /// inside its own call holds its row until that call returns.
    pub fn declare(&self, plane: ListenerPlane, listener: P) -> Result<usize, P> {
        let [transports, links] = self.quotas;
        let quota = match plane {
            ListenerPlane::Transports => transports,
            ListenerPlane::Links => links,
        };
        let mut within = 0_usize;
        for (at, row) in self.rows.iter().enumerate() {
            if plane_of(at) != plane {
                continue;
            }
            within = within.saturating_add(1);
            if !quota.admits(within) {
                break;
            }
            // A row's gate is taken only while it is free, when no call holds it for longer than a
            // look: a call of this thread's own under way holds another.
            if row.id.load(Ordering::Relaxed) != FREE {
                continue;
            }
            let mut slot = lock(&row.gate);
            if row.id.load(Ordering::Relaxed) != FREE {
                continue;
            }
            let id = match slot.last.checked_add(ROWS) {
                Some(id) if id != RETIRED => id,
                _ => ROWS.saturating_add(at),
            };
            slot.last = id;
            slot.listening = Some(listener);
            row.id.store(id, Ordering::Relaxed);
            return Ok(id);
        }
        Err(listener)
    }

    /// Tell listener `id` the face of `told` as its history reads it.
    pub fn tell_announced(&self, id: usize, told: &NumberedRow) {
        if let Some((at, row)) = self.row_of(id) {
            row.tell(plane_of(at), Some(id), FaceEventKind::Up, told);
        }
    }

    /// Undeclare listener `id`: let go of, as `ListenerGate::retire` says, when its row still
    /// holds it.
    pub fn undeclare(&self, id: usize) {
        if let Some((_, row)) = self.row_of(id) {
            row.retire(Some(id));
        }
    }

    /// The row listener `id` was given ([`Slot::last`]).
    fn row_of(&self, id: usize) -> Option<(usize, &ListenerGate<P>)> {
        let at = id.checked_rem(ROWS)?;
        self.rows.get(at).map(|row| (at, row))
    }
}

impl<P: FaceListener> FaceListeners for ListenerRows<P> {
    unsafe fn init_at(at: NonNull<Self>, limits: &SessionLimits) {
        let at = at.as_ptr();
        // SAFETY: the caller's: `at` is valid for writes of the listeners, which stay there; each
        // field, and each row of the rows' array, is written once where it lies.
        unsafe {
            addr_of_mut!((*at).quotas).write([
                limits.max_transport_events_listeners(),
                limits.max_link_events_listeners(),
            ]);
            let rows = addr_of_mut!((*at).rows).cast::<ListenerGate<P>>();
            for row in 0..ROWS {
                ListenerGate::init_at(NonNull::new_unchecked(rows.add(row)), row);
            }
        }
    }

    fn listening(&self) -> bool {
        self.rows
            .iter()
            .any(|row| row.id.load(Ordering::Relaxed) != FREE)
    }

    fn tell(&self, kind: FaceEventKind, told: &NumberedRow) {
        // The rows from the first of the plane told first, round to the row before it.
        let first = if kind.is_arrival() { 0 } else { FIRST_LINK_ROW };
        // Ended by the row it began at, not by a count of the rows, which the compiler lays out as
        // one call for each row.
        let mut at = first;
        while let Some(row) = self.rows.get(at) {
            row.tell(plane_of(at), None, kind, told);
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
        for row in &self.rows {
            row.retire(None);
        }
    }
}

#[cfg(test)]
mod tests;
