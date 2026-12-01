// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What the holder of a group session and the session share, made as one value where the group is
//! joined.
//!
//! A join makes several cells the holder and the session's step both reach: the JOIN the holder
//! asks for between two beacons, when the session is next due with nothing arriving on it, the
//! spacing of the transport messages it receives (`resource-snapshot`), and the holder's own (its
//! members' rows, its flags, its end). They are one value ([`JoinCells`]), the holder's cells `X`
//! its last field, which the holder places where it keeps the group's row: no allocation is made
//! for a join. The session reaches the value through a handle ([`GroupShared`]) with the holder's
//! cells unnamed (`GroupShared<dyn Any>`), so the session's types do not name the holder's.

use core::any::Any;
use core::cell::Cell;
use core::marker::PhantomData;
use core::ops::Deref;
use core::ptr::NonNull;

#[cfg(feature = "resource-snapshot")]
use wz_session_core::interval_meter::BuildIntervalMeter;

/// The cells a group's join shares between its holder and its session, the holder's own `X`
/// among them ([`Self::host`]): one value, placed by the holder where it keeps the group's row.
pub struct JoinCells<X: ?Sized = dyn Any> {
    /// A JOIN asked for since the session last looked.
    join_asked: Cell<bool>,
    /// When the session is next due, as of its last step.
    due_us: Cell<Option<u64>>,
    /// The spacing of the transport messages the session receives.
    #[cfg(feature = "resource-snapshot")]
    meter: BuildIntervalMeter,
    host: X,
}

impl<X> JoinCells<X> {
    /// The cells of a group joined now, beside the holder's `host`: no JOIN asked, the session
    /// due at once until it has stepped, nothing received.
    pub fn new(host: X) -> Self {
        Self {
            join_asked: Cell::new(false),
            due_us: Cell::new(None),
            #[cfg(feature = "resource-snapshot")]
            meter: BuildIntervalMeter::new(),
            host,
        }
    }
}

impl<X: ?Sized> JoinCells<X> {
    /// Ask the session for its JOIN at its next step, beside its cadence, as the AP group loop
    /// sends one asked of it (zenoh-pico's `zp_send_join`); asks made before the session steps
    /// are one JOIN.
    pub fn ask_join(&self) {
        self.join_asked.set(true);
    }

    /// Whether a JOIN was asked since the last look; the ask is answered by the look. Whatever
    /// steps the session looks before each of its steps: this crate's pump, and a host that steps
    /// the session's dispatcher itself.
    pub fn take_join_ask(&self) -> bool {
        self.join_asked.replace(false)
    }

    /// When the session is next due with nothing arriving on it
    /// ([`super::MulticastPump::next_due_us`]), as a reading of its runtime's clock in
    /// microseconds, as of its last step: what the holder waits for the group's input no longer
    /// than, beside that input. `None` until it has stepped, which makes it due at once. Whether
    /// its socket holds a datagram back is the stage's to say, live (`GroupTxStage::holds`), since
    /// the holder sends through it too.
    pub fn due_us(&self) -> Option<u64> {
        self.due_us.get()
    }

    /// The session's step published when it is next due: what whatever steps the session says
    /// after each step that leaves it running.
    pub fn publish_due(&self, due_us: u64) {
        self.due_us.set(Some(due_us));
    }

    /// The meter the transport messages the session receives are spaced on
    /// (`MulticastPump::attach_meter`, a build without `session-slot`).
    #[cfg(feature = "resource-snapshot")]
    pub fn meter(&self) -> &BuildIntervalMeter {
        &self.meter
    }

    /// The holder's own cells.
    pub fn host(&self) -> &X {
        &self.host
    }
}

/// A handle on the [`JoinCells`] of a join, as the session and its pump hold it: the cells a
/// holder placed, reached for `'t`. Copied, it is the same cells. The holder keeps the cells
/// typed; the session holds a handle with the holder's cells unnamed ([`Self::unnamed`]).
pub struct GroupShared<'t, X: ?Sized = dyn Any> {
    at: NonNull<JoinCells<X>>,
    held: PhantomData<&'t JoinCells<X>>,
}

impl<X: ?Sized> Clone for GroupShared<'_, X> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<X: ?Sized> Copy for GroupShared<'_, X> {}

impl<'t, X: ?Sized> GroupShared<'t, X> {
    /// The handle of cells borrowed for `'t`.
    pub fn of(cells: &'t JoinCells<X>) -> Self {
        Self {
            at: NonNull::from(cells),
            held: PhantomData,
        }
    }

    /// The handle of the cells at `cells`, which a holder placed where it keeps the group's row and
    /// lends to a session whose task outlives any borrow it could name.
    ///
    /// # Safety
    ///
    /// The cells lie whole at `cells` and do not move for as long as the handle, or any copy of
    /// it, is used; every other reference to them is a shared one, as the cells are written
    /// through shared references alone.
    pub unsafe fn at(cells: NonNull<JoinCells<X>>) -> Self {
        Self {
            at: cells,
            held: PhantomData,
        }
    }
}

impl<'t, X: Any> GroupShared<'t, X> {
    /// The same cells as the session holds them, the holder's cells unnamed: what the session is
    /// handed (`MulticastSessionSeed::with_shared`, an `alloc` build without `session-slot`).
    pub fn unnamed(self) -> GroupShared<'t> {
        let at: NonNull<JoinCells<dyn Any>> = self.at;
        GroupShared {
            at,
            held: PhantomData,
        }
    }
}

impl<X: ?Sized> Deref for GroupShared<'_, X> {
    type Target = JoinCells<X>;

    fn deref(&self) -> &JoinCells<X> {
        // SAFETY: the cells lie whole at `at` while the handle is used (`Self::of`, `Self::at`),
        // and are reached through shared references alone.
        unsafe { self.at.as_ref() }
    }
}

#[cfg(test)]
mod tests {
    use core::cell::Cell;

    use super::{GroupShared, JoinCells};

    /// The session's unnamed handle reaches the holder's cells: a JOIN the holder asks is the
    /// session's to take, once; the due the session publishes is the holder's to read; and the
    /// holder's cells are one with them. The CONTROL is the look before any ask, which takes none.
    /// Turned red by an unnamed handle that copies the cells, or a look that leaves the ask
    /// standing.
    #[test]
    fn the_sessions_handle_reaches_the_holders_cells() {
        let cells = JoinCells::new(Cell::new(7_u8));
        let held = GroupShared::of(&cells);
        let session = held.unnamed();
        assert!(!session.take_join_ask(), "CONTROL: nothing asked yet");
        held.ask_join();
        held.ask_join();
        assert!(
            session.take_join_ask(),
            "the holder's ask reaches the session"
        );
        assert!(
            !session.take_join_ask(),
            "two asks before a look are one JOIN"
        );

        assert_eq!(
            held.due_us(),
            None,
            "due at once until the session has stepped"
        );
        session.publish_due(1_000);
        assert_eq!(cells.due_us(), Some(1_000));

        held.host().set(9);
        assert_eq!(cells.host().get(), 9);
    }

    /// What the session receives is spaced on the one meter the holder reads.
    #[cfg(feature = "resource-snapshot")]
    #[test]
    fn the_meter_the_session_spaces_on_is_the_one_the_holder_reads() {
        let cells = JoinCells::new(());
        let session = GroupShared::of(&cells).unnamed();
        assert!(core::ptr::eq(cells.meter(), session.meter()));
    }
}
