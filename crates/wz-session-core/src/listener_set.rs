// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The set of C listeners declared on ONE C-level entity.
//!
//! A C program declares listeners on the handle it holds — a sample-miss
//! listener on an advanced subscriber is the first user, a transport listener on
//! a session the second — while the objects that detect the events belong to an
//! engine and come and go with connections. So each C ABI needs a fan-in that
//! belongs to the C handle: the engine's callbacks report into it, and the C side
//! adds and removes entries at will. It names no engine and no ABI: a row of the
//! session core's that every ABI holds alike.
//!
//! # Why a set and not the slot both ABIs had
//!
//! Each ABI used to hold `Mutex<Option<closure>>`, and a listener "installed
//! into" it. Upstream allows any number of listeners, each retracted on its own
//! (zenoh-c `ze_advanced_subscriber_declare_sample_miss_listener`, zenoh-pico
//! the same name). With one slot a second listener REPLACED the first, and
//! dropping the first then cleared the slot out from under the second — a C
//! program holding the second heard nothing more, with no error anywhere.
//!
//! Each entry is keyed by the id its listener handle holds, so a handle can
//! only ever remove itself.
//!
//! # Locking
//!
//! [`ListenerSet::for_each`] holds the lock while it finds the next listener and
//! never while it calls one, which it holds a count of for the call, and
//! [`ListenerSet::remove`] hands the removed entry back instead of dropping it
//! under the lock. Both for the reason the engines state at their roots: calling
//! into C, or releasing the last reference to a C closure (which runs its
//! `drop(context)`), may re-enter the session — and a listener that undeclares
//! itself from inside its own callback must not find the set locked.
//!
//! # Memory
//!
//! A listener takes its memory as it is declared, where a heap with no room
//! refuses it; telling the listeners takes none.

use wz_platform::sync::Lock;

use crate::bounded::CapacityFull;
use crate::kept::Shared;
use crate::sorted_vec::SortedVecMap;

/// The listeners declared on one C-level entity; see the module doc.
pub struct ListenerSet<C> {
    inner: Lock<Entries<C>>,
}

struct Entries<C> {
    next_id: u64,
    /// In the order they were declared, which is the order of their ids.
    by_id: SortedVecMap<u64, Shared<C>>,
}

impl<C> Default for ListenerSet<C> {
    fn default() -> Self {
        Self {
            inner: Lock::new(Entries {
                next_id: 0,
                by_id: SortedVecMap::default(),
            }),
        }
    }
}

impl<C> ListenerSet<C> {
    /// A new, empty set, which takes no memory.
    pub fn new() -> Self {
        Self::default()
    }

    /// Add `listener`; the returned id is the only way to remove it. Refused
    /// where the heap has no room for it: `listener` is then let go of here,
    /// with the set unlocked and as it was.
    pub fn insert(&self, listener: C) -> Result<u64, CapacityFull<()>> {
        let Ok(listener) = Shared::try_boxed(listener) else {
            return Err(CapacityFull(()));
        };
        // Held until the lock is let go of, so a refusal drops the listener after it.
        let mut listener = Some(listener);
        self.inner.with(|entries| {
            entries.by_id.make_room()?;
            let id = entries.next_id;
            // An id is named once in 2^64 insertions.
            entries.next_id = entries.next_id.wrapping_add(1);
            if let Some(listener) = listener.take() {
                entries.by_id.insert(id, listener);
            }
            Ok(id)
        })
    }

    /// Remove the listener `id`, handing it back so the caller releases it
    /// OUTSIDE the lock. `None` when it was already removed.
    #[must_use = "drop the returned listener after this call, not inside it"]
    pub fn remove(&self, id: u64) -> Option<Shared<C>> {
        self.inner.with(|entries| entries.by_id.remove(&id))
    }

    /// Call `tell` with each listener, in the order they were declared and with
    /// the set unlocked: one declared during the walk is not told by it, nor is
    /// one removed before the walk reaches it.
    pub fn for_each(&self, mut tell: impl FnMut(&C)) {
        let end = self.inner.with(|entries| entries.next_id);
        let mut from = 0u64;
        while let Some((id, listener)) = self.inner.with(|entries| {
            entries
                .by_id
                .iter()
                .find(|(id, _)| (from..end).contains(*id))
                .map(|(id, listener)| (*id, listener.clone()))
        }) {
            tell(&listener);
            from = id.wrapping_add(1);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::vec;
    use alloc::vec::Vec;

    /// The listeners a walk of `set` tells, in the order it tells them.
    fn told(set: &ListenerSet<&'static str>) -> Vec<&'static str> {
        let mut told = Vec::new();
        set.for_each(|listener| told.push(*listener));
        told
    }

    /// The two claims the slot this replaced got wrong: a second listener
    /// does not displace the first, and removing one leaves the other.
    #[test]
    fn listeners_coexist_and_leave_one_at_a_time() {
        let set = ListenerSet::new();
        let first = set.insert("first").expect("room for a listener");
        let _second = set.insert("second").expect("room for a listener");
        assert_eq!(
            told(&set),
            vec!["first", "second"],
            "a second listener joins the first rather than replacing it"
        );

        let removed = set.remove(first);
        assert_eq!(
            removed.as_deref(),
            Some(&"first"),
            "the handle removes its own entry"
        );
        assert_eq!(
            told(&set),
            vec!["second"],
            "removing one listener leaves the other in place"
        );
        assert!(
            set.remove(first).is_none(),
            "a second removal finds nothing"
        );
    }

    /// A call may change the set it is told from: the listener it removes is not told after it,
    /// the one it declares is told from the next walk on, and one that removes itself stands
    /// until its call returns.
    #[test]
    fn a_walk_tells_who_stood_at_its_start_and_stands_as_it_is_reached() {
        let set = ListenerSet::new();
        let ids: Vec<u64> = ["first", "second", "third"]
            .into_iter()
            .map(|name| set.insert(name).expect("room for a listener"))
            .collect();
        let mut told_first = Vec::new();
        set.for_each(|listener| {
            told_first.push(*listener);
            if *listener == "first" {
                drop(set.remove(ids[0]));
                drop(set.remove(ids[1]));
                set.insert("late").expect("room for a listener");
            }
        });
        assert_eq!(told_first, vec!["first", "third"]);
        assert_eq!(told(&set), vec!["third", "late"]);
    }
}
