// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The handles of the entities the implementation makes on the upper tester's command.
//!
//! The confirm of a request that makes an entity (a session, a publisher, a subscriber, ...)
//! carries the handle the upper tester gives it, and the lower tester names the entity by it
//! afterwards. A wire identifier is never a handle. The first entity after a `hello-reply` has the
//! handle 1 and each one after it the next number, `reset` included: the lower tester knows which
//! handle a confirm carries, and a command that names an entity a reset returned is answered
//! `unknown-handle` and never reaches another entity.

use alloc::collections::BTreeMap;
use alloc::vec::Vec;

/// No handle is left to give: every number up to `u64::MAX` was given since the last
/// `hello-reply`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Exhausted;

/// The entities alive, by handle.
#[derive(Debug)]
pub struct Handles<E> {
    next: Option<u64>,
    live: BTreeMap<u64, E>,
}

impl<E> Default for Handles<E> {
    fn default() -> Self {
        Self::new()
    }
}

impl<E> Handles<E> {
    /// No entity, and the first handle given is 1.
    pub const fn new() -> Self {
        Handles {
            next: Some(1),
            live: BTreeMap::new(),
        }
    }

    /// The handle [`Self::give`] gives next, which a request names to the implementation before
    /// the entity it makes exists.
    pub fn next(&self) -> Result<u64, Exhausted> {
        self.next.ok_or(Exhausted)
    }

    /// Gives `entity` a handle no entity had since the last `hello-reply`.
    pub fn give(&mut self, entity: E) -> Result<u64, Exhausted> {
        let handle = self.next.ok_or(Exhausted)?;
        self.next = handle.checked_add(1);
        self.live.insert(handle, entity);
        Ok(handle)
    }

    /// The entity of `handle`, while it is alive.
    pub fn get(&self, handle: u64) -> Option<&E> {
        self.live.get(&handle)
    }

    /// The entity of `handle`, while it is alive, to act on.
    pub fn get_mut(&mut self, handle: u64) -> Option<&mut E> {
        self.live.get_mut(&handle)
    }

    /// Takes the entity of `handle` out, as its undeclaration or its close does; its handle is
    /// not given again.
    pub fn take(&mut self, handle: u64) -> Option<E> {
        self.live.remove(&handle)
    }

    /// Hands the entity of `handle` to `end`, which either ends it, or says why not. An entity it
    /// hands back stays under its handle; the handle of one that is over is gone, ended well or
    /// not. None when no entity has `handle`.
    pub fn end_with<T, F>(
        &mut self,
        handle: u64,
        end: impl FnOnce(E) -> Result<T, (Option<E>, F)>,
    ) -> Option<Result<T, F>> {
        let entity = self.live.remove(&handle)?;
        Some(end(entity).map_err(|(kept, why)| {
            if let Some(entity) = kept {
                self.live.insert(handle, entity);
            }
            why
        }))
    }

    /// Takes every entity out, the newest first, as a `reset` returns them: an entity made on
    /// another (a publisher on a session) is made after it, so it is returned before it.
    /// The handles are not given again.
    pub fn take_all(&mut self) -> Vec<(u64, E)> {
        let mut all: Vec<(u64, E)> = core::mem::take(&mut self.live).into_iter().collect();
        all.reverse();
        all
    }

    /// The number of entities alive.
    pub fn len(&self) -> usize {
        self.live.len()
    }

    /// Whether no entity is alive.
    pub fn is_empty(&self) -> bool {
        self.live.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::vec;

    #[test]
    fn handles_start_at_one_and_name_their_entity() {
        let mut h = Handles::new();
        assert_eq!(h.give("session"), Ok(1));
        assert_eq!(h.give("publisher"), Ok(2));
        assert_eq!(h.get(1), Some(&"session"));
        assert_eq!(h.get(2), Some(&"publisher"));
        assert_eq!(h.get(3), None);
        assert_eq!(h.len(), 2);
    }

    #[test]
    fn a_taken_handle_is_not_given_again() {
        let mut h = Handles::new();
        let a = h.give("a").unwrap();
        assert_eq!(h.take(a), Some("a"));
        assert_eq!(h.take(a), None, "an entity is taken once");
        assert_eq!(h.get(a), None);
        assert_eq!(h.give("b"), Ok(2));
    }

    #[test]
    fn a_reset_returns_the_newest_first_and_keeps_counting() {
        let mut h = Handles::new();
        h.give("session").unwrap();
        h.give("publisher").unwrap();
        h.give("subscriber").unwrap();
        assert_eq!(
            h.take_all(),
            vec![(3, "subscriber"), (2, "publisher"), (1, "session")]
        );
        assert!(h.is_empty());
        assert_eq!(
            h.next(),
            Ok(4),
            "the next handle is named before it is given"
        );
        assert_eq!(h.give("again"), Ok(4), "no handle is given twice");
    }

    #[test]
    fn no_handle_is_left_after_the_largest() {
        let mut h = Handles {
            next: Some(u64::MAX),
            live: BTreeMap::new(),
        };
        assert_eq!(h.give("last"), Ok(u64::MAX));
        assert_eq!(h.give("more"), Err(Exhausted));
        assert_eq!(h.next(), Err(Exhausted));
        assert_eq!(h.get(u64::MAX), Some(&"last"));
    }

    #[test]
    fn an_entity_is_acted_on_by_its_handle() {
        let mut h = Handles::new();
        let n = h.give(0u32).unwrap();
        *h.get_mut(n).unwrap() += 5;
        assert_eq!(h.get(n), Some(&5));
        assert_eq!(h.get_mut(n + 1), None);
    }

    #[test]
    fn an_entity_handed_back_keeps_its_handle() {
        let mut h = Handles::new();
        let n = h.give("publisher").unwrap();
        assert_eq!(
            h.end_with(n, |e| Err::<(), _>((Some(e), "refused"))),
            Some(Err("refused"))
        );
        assert_eq!(h.get(n), Some(&"publisher"));
        assert_eq!(
            h.end_with(n, |_| Ok::<_, (Option<&str>, ())>(7)),
            Some(Ok(7))
        );
        assert_eq!(h.get(n), None);
        assert_eq!(h.end_with(n, |_| Ok::<_, (Option<&str>, ())>(7)), None);
    }

    #[test]
    fn an_entity_that_is_over_though_its_ending_failed_has_no_handle() {
        let mut h = Handles::new();
        let n = h.give("subscriber").unwrap();
        assert_eq!(
            h.end_with(n, |_| Err::<(), _>((None, "link down"))),
            Some(Err("link down"))
        );
        assert_eq!(h.get(n), None);
        assert_eq!(h.give("next"), Ok(2), "its handle is not given again");
    }
}
