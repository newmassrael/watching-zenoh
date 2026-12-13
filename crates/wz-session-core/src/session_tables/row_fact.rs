// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The facts of an entity's row that a change rewrites while the row stands
//! (`SessionTables::change_entity`): its origin, a queryable's completeness and, under
//! an aggregate, whether it is told as itself.
//!
//! A row is reached by shared references alone once it is written: a call of its callback reads
//! it in place, and where the tables publish their subscribers' rows a reader that does not hold
//! the tables walks a message's fan over them (`PinnedFanOut::pin_published`), reading the origin
//! as it goes. So a build that changes them keeps each as a byte of its own written atomically
//! through the shared row, which every such reader reads whole; a build that does not keeps the
//! value as it was declared, and reads it as a field.

#[cfg(feature = "entity-change")]
use crate::locality::Locality;

/// A fact of a row ([`RowFact`]) as the byte a change writes.
#[cfg(feature = "entity-change")]
pub(crate) trait FactByte: Copy {
    /// The fact as a byte.
    fn to_byte(self) -> u8;
    /// The fact a byte [`Self::to_byte`] wrote holds.
    fn of_byte(byte: u8) -> Self;
}

#[cfg(feature = "entity-change")]
impl FactByte for bool {
    fn to_byte(self) -> u8 {
        u8::from(self)
    }

    fn of_byte(byte: u8) -> Self {
        byte != 0
    }
}

#[cfg(feature = "entity-change")]
impl FactByte for Locality {
    fn to_byte(self) -> u8 {
        self as u8
    }

    fn of_byte(byte: u8) -> Self {
        match byte {
            1 => Locality::SessionLocal,
            2 => Locality::Remote,
            _ => Locality::Any,
        }
    }
}

/// A fact of a standing row a change may rewrite.
#[cfg(feature = "entity-change")]
pub(crate) struct RowFact<T> {
    byte: crate::atomic::AtomicU8,
    fact: core::marker::PhantomData<T>,
}

#[cfg(feature = "entity-change")]
impl<T: FactByte> RowFact<T> {
    /// The fact the row is written with.
    pub(crate) fn new(fact: T) -> Self {
        Self {
            byte: crate::atomic::AtomicU8::new(fact.to_byte()),
            fact: core::marker::PhantomData,
        }
    }

    /// The fact as it stands.
    // Relaxed: each fact is read alone and nothing else is handed through it, so a reader that
    // reads either value reads a row that stands; what caches an answer read off the rows is
    // ordered by the epochs the change moves under the tables' hold.
    pub(crate) fn get(&self) -> T {
        T::of_byte(self.byte.load(crate::atomic::Ordering::Relaxed))
    }

    /// Rewrite the fact, through the shared row.
    pub(crate) fn set(&self, fact: T) {
        self.byte
            .store(fact.to_byte(), crate::atomic::Ordering::Relaxed);
    }
}

#[cfg(feature = "entity-change")]
impl<T: FactByte + core::fmt::Debug> core::fmt::Debug for RowFact<T> {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        self.get().fmt(f)
    }
}

/// A fact of a row, as it was declared.
#[cfg(not(feature = "entity-change"))]
#[derive(Clone, Copy, Debug)]
#[repr(transparent)]
pub(crate) struct RowFact<T> {
    fact: T,
}

#[cfg(not(feature = "entity-change"))]
impl<T: Copy> RowFact<T> {
    /// The fact the row is written with.
    pub(crate) const fn new(fact: T) -> Self {
        Self { fact }
    }

    /// The fact.
    #[inline(always)]
    pub(crate) fn get(&self) -> T {
        self.fact
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A fact reads back as it was written. Turned red by `get` reading another fact than `new`
    /// wrote.
    #[test]
    fn a_fact_reads_as_written() {
        assert!(RowFact::new(true).get());
        assert!(!RowFact::new(false).get());
        assert_eq!(
            RowFact::new(crate::locality::Locality::SessionLocal).get(),
            crate::locality::Locality::SessionLocal
        );
    }

    /// Each locality and each truth outlives its byte, and a change reads back as changed.
    /// Turned red by a byte read as another locality than the one it was written from, or by a
    /// `set` that writes nothing.
    #[cfg(feature = "entity-change")]
    #[test]
    fn a_changed_fact_reads_as_changed() {
        for locality in [Locality::Any, Locality::SessionLocal, Locality::Remote] {
            assert_eq!(Locality::of_byte(locality.to_byte()), locality);
        }
        let origin = RowFact::new(Locality::Any);
        origin.set(Locality::Remote);
        assert_eq!(origin.get(), Locality::Remote);
        let complete = RowFact::new(false);
        complete.set(true);
        assert!(complete.get());
    }
}
