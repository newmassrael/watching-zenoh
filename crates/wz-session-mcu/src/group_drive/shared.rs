// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What the holder of a group session and the session share, made as one value where the group is
//! joined.
//!
//! A join makes several cells the holder and the session's step both reach: the JOIN the holder
//! asks for between two beacons, when the session is next due with nothing arriving on it, the
//! spacing of the transport messages it receives (`resource-snapshot`), and the holder's own (its
//! members' rows, its flags, its end). Made one beside another, each was an allocation of its own
//! and an instance of the reference count's code for its type; here they are one value, the
//! holder's cells `X` its last field, so one allocation holds them and one count lets them go.
//!
//! The session reads only what it shares, and holds the value with the holder's cells unnamed
//! (`GroupShared<dyn Any>`), so the session's types do not name the holder's.

use alloc::rc::Rc;
use core::any::Any;
use core::cell::Cell;
use core::ptr::NonNull;

#[cfg(feature = "resource-snapshot")]
use wz_session_core::interval_meter::BuildIntervalMeter;

/// The cells a group's join shares between its holder and its session, the holder's own `X`
/// among them ([`GroupShared::host`]). Cloned, it is the same value. The holder keeps it typed;
/// the session holds it with `X` unnamed ([`GroupShared::unnamed`]).
pub struct GroupShared<X: ?Sized = dyn Any>(Rc<SharedCells<X>>);

/// The one allocation of a [`GroupShared`]: what the session reads first, the holder's cells
/// last, where a value whose type is unnamed may lie.
struct SharedCells<X: ?Sized> {
    /// A JOIN asked for since the session last looked.
    join_asked: Cell<bool>,
    /// When the session is next due, as of its last step.
    due_us: Cell<Option<u64>>,
    /// The spacing of the transport messages the session receives.
    #[cfg(feature = "resource-snapshot")]
    meter: BuildIntervalMeter,
    /// The member table whatever steps the session lends the holder ([`GroupShared::members`]).
    members: Cell<Option<NonNull<dyn Any>>>,
    host: X,
}

impl<X: ?Sized> Clone for GroupShared<X> {
    fn clone(&self) -> Self {
        Self(Rc::clone(&self.0))
    }
}

impl<X> GroupShared<X> {
    /// The cells of a group joined now, beside the holder's `host`: no JOIN asked, the session
    /// due at once until it has stepped, nothing received.
    pub fn new(host: X) -> Self {
        Self(Rc::new(SharedCells {
            join_asked: Cell::new(false),
            due_us: Cell::new(None),
            #[cfg(feature = "resource-snapshot")]
            meter: BuildIntervalMeter::new(),
            members: Cell::new(None),
            host,
        }))
    }
}

impl<X: 'static> GroupShared<X> {
    /// The same value as the session holds it, the holder's cells unnamed: what the session is
    /// handed ([`super::MulticastSessionSeed::with_shared`]).
    pub fn unnamed(&self) -> GroupShared {
        // Cloned as its own type, then unsized: `Rc::clone` asked for the unnamed type would
        // infer its argument as that type too, which the typed handle is not.
        let cells: Rc<SharedCells<dyn Any>> = self.0.clone();
        GroupShared(cells)
    }
}

impl<X: ?Sized> GroupShared<X> {
    /// Ask the session for its JOIN at its next step, beside its cadence, as the AP group loop
    /// sends one asked of it (zenoh-pico's `zp_send_join`); asks made before the session steps
    /// are one JOIN.
    pub fn ask_join(&self) {
        self.0.join_asked.set(true);
    }

    /// Whether a JOIN was asked since the last look; the ask is answered by the look. Whatever
    /// steps the session looks before each of its steps: this crate's pump, and a host that steps
    /// the session's dispatcher itself.
    pub fn take_join_ask(&self) -> bool {
        self.0.join_asked.replace(false)
    }

    /// When the session is next due with nothing arriving on it
    /// ([`super::MulticastPump::next_due_us`]), as a reading of its runtime's clock in
    /// microseconds, as of its last step: what the holder waits for the group's input no longer
    /// than, beside that input. `None` until it has
    /// stepped, which makes it due at once. Whether its socket holds a datagram back is the
    /// stage's to say, live (`GroupTxStage::holds`), since the holder sends through it too.
    pub fn due_us(&self) -> Option<u64> {
        self.0.due_us.get()
    }

    /// The session's step published when it is next due: what whatever steps the session says
    /// after each step that leaves it running.
    pub fn publish_due(&self, due_us: u64) {
        self.0.due_us.set(Some(due_us));
    }

    /// The meter the transport messages the session receives are spaced on
    /// ([`super::MulticastPump::attach_meter`]).
    #[cfg(feature = "resource-snapshot")]
    pub fn meter(&self) -> &BuildIntervalMeter {
        &self.0.meter
    }

    /// The holder's own cells.
    pub fn host(&self) -> &X {
        &self.0.host
    }

    /// Lend the holder `table`, the session's member table, in place of any lent before; `None`
    /// withdraws the lend. What steps the session lends it: its task between its steps, or the
    /// read slot that keeps the table across the group's joins.
    ///
    /// # Safety
    ///
    /// The table stays whole where it lies until the lend is withdrawn or replaced, and nothing
    /// changes it while a holder reads it: the lender changes it only under the lock the holder
    /// reads it under ([`Self::members`]).
    pub unsafe fn lend_members(&self, table: Option<NonNull<dyn Any>>) {
        self.0.members.set(table);
    }

    /// The member table lent ([`Self::lend_members`]), as a `T`; `None` while none is lent, or
    /// one of another type.
    ///
    /// # Safety
    ///
    /// Read under the lock the session is stepped under, and the borrow is let go of before that
    /// lock is, so no step changes the table while it is read.
    pub unsafe fn members<T: Any>(&self) -> Option<&T> {
        let table = self.0.members.get()?;
        // SAFETY: a lent table stays whole while it is lent and no step changes it under the
        // caller's lock (`Self::lend_members`, the caller's contract).
        unsafe { table.as_ref() }.downcast_ref::<T>()
    }
}

#[cfg(test)]
mod tests {
    use core::cell::Cell;

    use super::GroupShared;

    /// The session's unnamed clone is the holder's value: a JOIN the holder asks is the session's
    /// to take, once; the due the session publishes is the holder's to read; and the holder's
    /// cells are one with them. The CONTROL is the look before any ask, which takes none. Turned
    /// red by an unnamed clone that copies the cells, or a look that leaves the ask standing.
    #[test]
    fn the_sessions_clone_is_the_holders_value() {
        let held = GroupShared::new(Cell::new(7_u8));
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
        assert_eq!(held.due_us(), Some(1_000));

        held.host().set(9);
        assert_eq!(held.host().get(), 9);
        drop(held);
        assert_eq!(
            session.due_us(),
            Some(1_000),
            "the session's clone keeps the value"
        );
    }

    /// The member table the session lends is read by its holder through either handle, as its own
    /// type only, until the lend is withdrawn. The CONTROL is the read before any lend, which
    /// finds none. Turned red by a lend the holder's handle does not see, or a read that answers
    /// a table of another type.
    #[test]
    fn the_member_table_lent_is_read_as_its_own_type_until_it_is_withdrawn() {
        let held = GroupShared::new(());
        let session = held.unnamed();
        let table = 7_u32;
        // SAFETY: `table` outlives every read below, and nothing changes it.
        unsafe {
            assert!(held.members::<u32>().is_none(), "CONTROL: nothing lent");
            let lent: &(dyn core::any::Any + 'static) = &table;
            session.lend_members(Some(core::ptr::NonNull::from(lent)));
            assert!(core::ptr::eq(
                held.members::<u32>().expect("the lend is the holder's"),
                &table
            ));
            assert!(held.members::<u64>().is_none(), "a table of another type");
            session.lend_members(None);
            assert!(held.members::<u32>().is_none(), "withdrawn");
        }
    }

    /// What the session receives is spaced on the one meter the holder reads.
    #[cfg(feature = "resource-snapshot")]
    #[test]
    fn the_meter_the_session_spaces_on_is_the_one_the_holder_reads() {
        let held = GroupShared::new(());
        let session = held.unnamed();
        assert!(core::ptr::eq(held.meter(), session.meter()));
    }
}
