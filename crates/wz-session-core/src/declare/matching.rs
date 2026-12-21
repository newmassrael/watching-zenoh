// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! R311kh — matching-listener watch machinery (zenoh-pico
//! `Z_FEATURE_MATCHING` parity).
//!
//! pico's write-filter context fires registered matching-status callbacks
//! whenever its remote-target set transitions between empty and non-empty
//! (`_z_write_filter_ctx_update_state`, src/net/filtering.c:69-84 — the
//! targets are learned from interest-driven peer declarations). wz's
//! equivalent remote-target state is the `declared` membership table the
//! [`RemoteSubscriberRegistry`](crate::declare::subscriber::RemoteSubscriberRegistry)
//! / [`RemoteQueryableRegistry`](crate::declare::queryable::RemoteQueryableRegistry)
//! already maintain from inbound `Declare(Decl*/Undecl*)` records (the
//! backbone of the polling `get_matching_status`), so the listener form is
//! a [`MatchingWatchList`] layered on those registries: each watch holds a
//! keyexpr and the last verdict, and every membership mutation re-evaluates
//! the watches, firing a watch's [`MatchingSink`] only on a VERDICT FLIP (no
//! fire on a same-verdict mutation).
//!
//! Registration is NOT silent when the watch is already matching — see
//! [`MatchingWatchList::register`], which reproduces pico's fire-before-insert
//! at `src/net/filtering.c:341-357`. Earlier rounds of this module described
//! wz's silence there as "pico transition-only semantics"; that reading of
//! pico was wrong, and the doc on `register` carries the corrected one.
//!
//! Model B sink shape, the matching sibling of [`crate::decl_sink`]: the
//! [`MatchingSink`] trait is the DIP seam, [`BoxedMatchingSink`] the AP
//! heap-closure adapter. The whole module is `alloc`-gated — the watch list
//! and the boxed sink are heap-held, and the membership table it re-evaluates
//! against is itself the `alloc`-gated half of the registries — and rides the
//! `session-matching` feature (the wz atom mirroring pico's
//! `Z_FEATURE_MATCHING`, default-on in pico's CMake cache).

use alloc::boxed::Box;
use alloc::vec::Vec;

/// Matching-status sink: the DIP seam a [`MatchingWatchList`] fires on a
/// verdict flip. The AP profile wraps closures via [`BoxedMatchingSink`];
/// a no-heap profile would supply a closed `enum` exactly as it does for
/// [`crate::decl_sink::DeclSink`].
pub trait MatchingSink {
    /// Observe one matching-status transition. `matching` is the NEW
    /// verdict (`true` = at least one remote declaration now intersects
    /// the watched keyexpr).
    ///
    /// R311kj — RE-ENTRANCY: the production dispatch invokes this
    /// while the owning registry (and on the AP profile the WHOLE
    /// `ApplicationLayerObserver` mutex) is held, so a DIRECT sink
    /// install must NOT call back into any observer-locking session
    /// API — e.g. `get_matching_status`, a declare, a registry
    /// consult — or it self-deadlocks (std Mutex) / RefCell-panics
    /// (MCU). (zenoh-pico fires under its own write-filter ctx mutex,
    /// not the session lock, so its callbacks do not carry this
    /// constraint — a wz-specific consequence of the one-observer-mutex
    /// shape, shared with the `DeclSink` / `UndeclSink` callbacks.)
    ///
    /// R311kz — the Session-tier listener surface
    /// (`Publisher::declare_matching_listener` /
    /// `Querier::declare_matching_listener`) installs a DEFERRED sink
    /// (see [`crate::deferred_fire`]) whose `on_matching_changed` only
    /// stages the transition; the user callback then runs outside the
    /// observer lock and carries NO re-entrancy constraint. The inline
    /// contract above remains exactly for hand-installed sinks on the
    /// raw registries.
    fn on_matching_changed(&mut self, matching: bool);

    /// Whether a value of this sink can be made. A sink type of none (an uninhabited enum) never
    /// holds a watch, so a list of it is never walked, and the consult a re-evaluation would ask
    /// of the session's own tables is left out of the build ([`crate::declare::holds_watches`]).
    const WATCHES: bool = true;
}

/// Heap matching-closure type backing [`BoxedMatchingSink`].
type BoxedMatchingFn = Box<dyn FnMut(bool) + Send + 'static>;

/// AP / `alloc`-profile adapter wrapping a matching-status closure on the
/// heap (the dynamic-opt-in side of the Model B split).
pub struct BoxedMatchingSink {
    inner: BoxedMatchingFn,
}

impl BoxedMatchingSink {
    /// Wrap a capturing matching-status observer as a heap-stored sink.
    pub fn new(callback: impl FnMut(bool) + Send + 'static) -> Self {
        Self {
            inner: Box::new(callback),
        }
    }
}

impl MatchingSink for BoxedMatchingSink {
    fn on_matching_changed(&mut self, matching: bool) {
        (self.inner)(matching)
    }
}

/// The peer half a matching watch counts a vote of: one face's peer, whose declarations the
/// watch is re-evaluated against when that face's dispatch changes them. A watch of an application
/// half that several faces share matches while ANY of their peers declares what it watches, and
/// each face can re-judge only its own peer under its own lock, so the watch keeps who votes
/// `true` and its verdict is the union of the votes and the session's own entities.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MatchingVoter(u64);

impl MatchingVoter {
    /// The voter of a peer half that is the only one its watches meet: a half of the static
    /// policy, or one laid out in zeroed bytes.
    pub const SOLE: Self = Self(0);

    /// A voter no other peer half made by this call has. A target without 64-bit atomics serves
    /// one peer a session and shares [`Self::SOLE`].
    pub fn next() -> Self {
        #[cfg(target_has_atomic = "64")]
        {
            static NEXT: core::sync::atomic::AtomicU64 = core::sync::atomic::AtomicU64::new(1);
            Self(NEXT.fetch_add(1, core::sync::atomic::Ordering::Relaxed))
        }
        #[cfg(not(target_has_atomic = "64"))]
        {
            Self::SOLE
        }
    }
}

/// The voters whose peers match a watch. One peer is the common case and takes no allocation;
/// `more` is empty whenever `first` is `None`. Kept only where a half is shared by several faces:
/// a half one face uses has one peer, whose last judgement is the verdict.
#[cfg(feature = "shared-application-half")]
struct Voters {
    first: Option<MatchingVoter>,
    more: Vec<MatchingVoter>,
}

#[cfg(feature = "shared-application-half")]
impl Voters {
    const fn none() -> Self {
        Self {
            first: None,
            more: Vec::new(),
        }
    }

    fn is_empty(&self) -> bool {
        self.first.is_none()
    }

    /// Record whether `voter`'s peer matches.
    fn set(&mut self, voter: MatchingVoter, matches: bool) {
        let held = self.first == Some(voter) || self.more.contains(&voter);
        if matches == held {
            return;
        }
        if matches {
            match self.first {
                None => self.first = Some(voter),
                Some(_) => self.more.push(voter),
            }
        } else if self.first == Some(voter) {
            self.first = self.more.pop();
        } else if let Some(index) = self.more.iter().position(|known| *known == voter) {
            self.more.swap_remove(index);
        }
    }
}

/// One registered watch: the watched CRITERION, the last delivered
/// verdict, the peers whose declarations match it, and the sink to fire on a
/// flip.
struct MatchingWatch<C, K> {
    id: u64,
    criterion: K,
    last: bool,
    #[cfg(feature = "shared-application-half")]
    voters: Voters,
    sink: C,
}

/// Flip-fire watch list — the registry-side state behind
/// `declare_matching_listener`. IDs are list-local monotonic (the
/// registry's listener-handle currency, not a wire id).
///
/// R311y797 — `K` is the WATCHED CRITERION, i.e. everything the verdict
/// predicate needs from the watcher, and each registry names its own: the
/// subscriber-side one a publisher's keyexpr and allowed destination, the
/// queryable-side one also a querier's `AllComplete` target, which changes
/// which peer queryables can answer it at all. There is no default: no
/// registry watches a bare keyexpr, so one would only let a new registry
/// leave out the half of its criterion the verdict reads.
/// This is pico's own shape: the write-filter ctx stores `key` AND
/// `is_complete` side by side and both are read on every re-evaluation
/// (`vendor/zenoh-pico/include/zenoh-pico/net/filtering.h:56-66`), so the
/// watch key is a criterion rather than a keyexpr in upstream too.
pub struct MatchingWatchList<C, K> {
    /// None until the first watch: a list of all zero bytes is an empty one, as a region that holds
    /// the list is handed zeroed.
    watches: crate::bounded::ZeroOption<Vec<MatchingWatch<C, K>>>,
    next_id: u64,
}

// SAFETY: at all zero bytes the watches are a `ZeroOption` of none and the id source zero: a list
// of no watch, which drops nothing.
unsafe impl<C, K> crate::bounded::ZeroEmpty for MatchingWatchList<C, K> {}

impl<C: MatchingSink, K> Default for MatchingWatchList<C, K> {
    fn default() -> Self {
        Self::new()
    }
}

impl<C: MatchingSink, K> MatchingWatchList<C, K> {
    /// Empty watch list.
    pub const fn new() -> Self {
        Self {
            watches: crate::bounded::ZeroOption::NONE,
            next_id: 0,
        }
    }

    /// Register a watch over `keyexpr`, seeded with the CURRENT verdict: the
    /// vote of `matching_peer`, the peer that matches it now if one does, or
    /// `local`, whether the session's own entities do. Returns the watch id for
    /// [`unregister`](Self::unregister).
    ///
    /// ## Registration FIRES when already matching (pico parity)
    ///
    /// An `initial == true` registration fires the sink once, immediately,
    /// carrying `true` — and only then records the watch. This is pico's
    /// literal shape: `_z_write_filter_ctx_add_callback` tests
    /// `!_z_write_filter_ctx_active(ctx)` and, when the write filter is NOT
    /// active (i.e. remote targets exist, `WRITE_FILTER_ACTIVE == 0` meaning
    /// "suppress writes"), calls `ptr->call(&{.matching = true}, ..)` BEFORE
    /// `_z_closure_matching_status_intmap_insert`
    /// (`vendor/zenoh-pico/src/net/filtering.c:341-357`,
    /// `include/zenoh-pico/net/filtering.h:99-101`). The fire-then-insert
    /// order is reproduced rather than reordered: it costs nothing and it is
    /// the order pico's own callbacks observe.
    ///
    /// An `initial == false` registration stays silent, which is also pico —
    /// it fires the `true` arm only, never a `false` one, so "no matching
    /// subscribers yet" is reported by the absence of a call and by
    /// `get_matching_status`.
    ///
    /// This CORRECTS a divergence, and the correction is against a direct
    /// read: earlier rounds documented wz's silence as "pico transition-only
    /// semantics", but pico is not transition-only at registration (nor is
    /// zenoh, `api/session.rs`). A C program following upstream's
    /// `z_pub.c -a` idiom — declare the publisher, attach the listener, then
    /// publish — was never told about subscribers that had ALREADY declared,
    /// which is the ordinary case when the publisher joins an established
    /// session. Only a subsequent flip would inform it.
    ///
    /// The fire runs while the owning registry (and, on the AP profile, the
    /// whole observer mutex) is held, so it carries the same re-entrancy
    /// contract as [`MatchingSink::on_matching_changed`] itself: the Session
    /// tier installs a DEFERRED sink that merely stages, so a user callback
    /// registered through `Publisher::declare_matching_listener` runs outside
    /// the lock and is unconstrained.
    pub fn register(
        &mut self,
        criterion: K,
        matching_peer: Option<MatchingVoter>,
        local: bool,
        sink: C,
    ) -> u64 {
        let id = self.next_id;
        // A u64 counted up by one a registration does not come back round in any session's life.
        self.next_id = self.next_id.wrapping_add(1);
        #[cfg(feature = "shared-application-half")]
        let mut voters = Voters::none();
        #[cfg(feature = "shared-application-half")]
        if let Some(voter) = matching_peer {
            voters.set(voter, true);
        }
        #[cfg(feature = "shared-application-half")]
        let initial = !voters.is_empty() || local;
        #[cfg(not(feature = "shared-application-half"))]
        let initial = matching_peer.is_some() || local;
        let mut sink = sink;
        if initial {
            sink.on_matching_changed(true);
        }
        let watch = MatchingWatch {
            id,
            criterion,
            last: initial,
            #[cfg(feature = "shared-application-half")]
            voters,
            sink,
        };
        match self.watches.as_mut() {
            Some(watches) => watches.push(watch),
            None => self.watches.set(Some(alloc::vec![watch])),
        }
        id
    }

    /// Remove the watch with `id`. Returns whether one was removed.
    pub fn unregister(&mut self, id: u64) -> bool {
        let Some(watches) = self.watches.as_mut() else {
            return false;
        };
        let before = watches.len();
        watches.retain(|w| w.id != id);
        watches.len() != before
    }

    /// Number of registered watches.
    pub fn len(&self) -> usize {
        self.watches.as_ref().map_or(0, Vec::len)
    }

    /// Whether no watches are registered.
    pub fn is_empty(&self) -> bool {
        self.watches
            .as_ref()
            .is_none_or(|watches| watches.is_empty())
    }

    /// Re-evaluate every watch after a change to what `voter`'s peer declares:
    /// `remote` is that peer's membership consult, which records its vote, and
    /// `local` the session's own, asked only of a watch no peer votes for. Fire
    /// each sink whose verdict FLIPPED, recording the new verdict. Returns the
    /// count fired — a same-verdict sweep fires nothing (pico transition-only).
    #[inline]
    pub fn reevaluate(
        &mut self,
        voter: MatchingVoter,
        remote: impl Fn(&K) -> bool,
        local: impl Fn(&K) -> bool,
    ) -> usize {
        if !C::WATCHES {
            return 0;
        }
        self.reevaluate_by(
            voter,
            crate::thin_call::Consult::new(&remote),
            crate::thin_call::Consult::new(&local),
        )
    }

    /// [`Self::reevaluate`] over the consults as one type: every caller writes closures of its
    /// own, and the sweep is one body whatever the closures, not a copy for each.
    #[inline(never)]
    fn reevaluate_by(
        &mut self,
        voter: MatchingVoter,
        remote: crate::thin_call::Consult<'_, K>,
        local: crate::thin_call::Consult<'_, K>,
    ) -> usize {
        let mut fired = 0usize;
        let Some(watches) = self.watches.as_mut() else {
            return 0;
        };
        #[cfg(not(feature = "shared-application-half"))]
        let _ = voter;
        for watch in watches.iter_mut() {
            #[cfg(feature = "shared-application-half")]
            let now = {
                watch.voters.set(voter, remote.call(&watch.criterion));
                !watch.voters.is_empty() || local.call(&watch.criterion)
            };
            #[cfg(not(feature = "shared-application-half"))]
            let now = remote.call(&watch.criterion) || local.call(&watch.criterion);
            if now != watch.last {
                watch.last = now;
                watch.sink.on_matching_changed(now);
                fired = fired.saturating_add(1);
            }
        }
        fired
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::string::String;
    use alloc::vec;
    use std::sync::{Arc, Mutex};

    fn recording_sink(log: &Arc<Mutex<Vec<bool>>>) -> BoxedMatchingSink {
        let log = Arc::clone(log);
        BoxedMatchingSink::new(move |m| log.lock().unwrap().push(m))
    }

    /// A watch fires only on a verdict FLIP: registration is silent, a
    /// same-verdict sweep is silent, and each transition fires exactly
    /// once with the new verdict.
    #[test]
    fn watch_fires_on_flip_only() {
        let log = Arc::new(Mutex::new(Vec::new()));
        let mut list: MatchingWatchList<BoxedMatchingSink, String> = MatchingWatchList::new();
        let id = list.register("home/temp".into(), None, false, recording_sink(&log));
        assert_eq!(list.len(), 1);

        // Same verdict: silent.
        assert_eq!(
            list.reevaluate(MatchingVoter::SOLE, |_| false, |_| false),
            0
        );
        assert!(log.lock().unwrap().is_empty(), "no fire without a flip");

        // false -> true: one fire carrying `true`.
        assert_eq!(list.reevaluate(MatchingVoter::SOLE, |_| true, |_| false), 1);
        // true again: silent.
        assert_eq!(list.reevaluate(MatchingVoter::SOLE, |_| true, |_| false), 0);
        // true -> false: one fire carrying `false`.
        assert_eq!(
            list.reevaluate(MatchingVoter::SOLE, |_| false, |_| false),
            1
        );
        assert_eq!(*log.lock().unwrap(), vec![true, false]);

        assert!(list.unregister(id));
        assert_eq!(
            list.reevaluate(MatchingVoter::SOLE, |_| true, |_| false),
            0,
            "unregistered watch is gone"
        );
        assert!(!list.unregister(id), "double unregister reports false");
    }

    /// Registering an ALREADY-MATCHING watch fires once with `true` and does
    /// not re-fire on the next same-verdict sweep — pico's
    /// `_z_write_filter_ctx_add_callback` arm (filtering.c:350-353).
    ///
    /// The second half is what makes this more than a doubled fire: the watch
    /// is seeded to `true`, so the subsequent `reevaluate(|_| true)` must be
    /// SILENT. An implementation that fired at registration without seeding
    /// would emit `true` twice, and one that seeded without firing is the
    /// divergence being corrected. Only asserting the fire AND the following
    /// silence separates the three.
    #[test]
    fn registering_an_already_matching_watch_fires_true_once() {
        let log = Arc::new(Mutex::new(Vec::new()));
        let mut list: MatchingWatchList<BoxedMatchingSink, String> = MatchingWatchList::new();
        list.register(
            "home/temp".into(),
            Some(MatchingVoter::SOLE),
            false,
            recording_sink(&log),
        );
        assert_eq!(
            *log.lock().unwrap(),
            vec![true],
            "an already-matching registration must fire true immediately"
        );

        assert_eq!(
            list.reevaluate(MatchingVoter::SOLE, |_| true, |_| false),
            0,
            "seeded: no re-fire"
        );
        assert_eq!(*log.lock().unwrap(), vec![true]);

        // And the flip DOWN still works from the seeded state.
        assert_eq!(
            list.reevaluate(MatchingVoter::SOLE, |_| false, |_| false),
            1
        );
        assert_eq!(*log.lock().unwrap(), vec![true, false]);
    }

    /// A NON-matching registration stays silent: pico fires the `true` arm
    /// only. Without this, "fire on registration" could be read as "always
    /// fire", which would report `false` to a publisher that has simply not
    /// met a subscriber yet.
    #[test]
    fn registering_a_non_matching_watch_stays_silent() {
        let log = Arc::new(Mutex::new(Vec::new()));
        let mut list: MatchingWatchList<BoxedMatchingSink, String> = MatchingWatchList::new();
        list.register("home/temp".into(), None, false, recording_sink(&log));
        assert!(log.lock().unwrap().is_empty());
    }

    /// Watches re-evaluate per their own keyexpr — one sweep can flip
    /// one watch and leave another untouched.
    #[test]
    fn watches_evaluate_independently() {
        let log_a = Arc::new(Mutex::new(Vec::new()));
        let log_b = Arc::new(Mutex::new(Vec::new()));
        let mut list: MatchingWatchList<BoxedMatchingSink, String> = MatchingWatchList::new();
        list.register("home/a".into(), None, false, recording_sink(&log_a));
        list.register("home/b".into(), None, false, recording_sink(&log_b));

        assert_eq!(
            list.reevaluate(MatchingVoter::SOLE, |k| k == "home/a", |_| false),
            1
        );
        assert_eq!(*log_a.lock().unwrap(), vec![true]);
        assert!(log_b.lock().unwrap().is_empty());
    }

    /// A watch two peers vote for matches while either does: the second peer's vote and the first
    /// one's withdrawal flip nothing, and the last withdrawal flips it to `false`. Red on a watch
    /// that keeps one verdict, which the first peer's withdrawal would flip while the second
    /// peer still matches.
    #[cfg(feature = "shared-application-half")]
    #[test]
    fn a_watch_matches_while_any_peer_votes_for_it() {
        let log = Arc::new(Mutex::new(Vec::new()));
        let mut list: MatchingWatchList<BoxedMatchingSink, String> = MatchingWatchList::new();
        list.register("home/temp".into(), None, false, recording_sink(&log));
        let (first, second) = (MatchingVoter::next(), MatchingVoter::next());
        assert_ne!(first, second);
        assert_eq!(list.reevaluate(first, |_| true, |_| false), 1);
        assert_eq!(list.reevaluate(second, |_| true, |_| false), 0);
        assert_eq!(
            list.reevaluate(first, |_| false, |_| false),
            0,
            "the second still votes"
        );
        assert_eq!(*log.lock().unwrap(), vec![true]);
        assert_eq!(list.reevaluate(second, |_| false, |_| false), 1);
        assert_eq!(*log.lock().unwrap(), vec![true, false]);
    }

    /// The session's own entities hold a watch no peer votes for, and a peer's vote seeded at
    /// registration is withdrawn by that peer alone. Red on a registration that seeds the verdict
    /// and records no vote, which another peer's sweep would flip to `false`.
    #[cfg(feature = "shared-application-half")]
    #[test]
    fn a_vote_seeded_at_registration_is_the_matching_peers() {
        let log = Arc::new(Mutex::new(Vec::new()));
        let mut list: MatchingWatchList<BoxedMatchingSink, String> = MatchingWatchList::new();
        let (seeded, other) = (MatchingVoter::next(), MatchingVoter::next());
        list.register(
            "home/temp".into(),
            Some(seeded),
            false,
            recording_sink(&log),
        );
        assert_eq!(list.reevaluate(other, |_| false, |_| false), 0);
        assert_eq!(
            list.reevaluate(seeded, |_| false, |_| true),
            0,
            "held by the session's own"
        );
        assert_eq!(list.reevaluate(other, |_| false, |_| false), 1);
        assert_eq!(*log.lock().unwrap(), vec![true, false]);
    }

    /// Where no half is shared a watch keeps no vote: its verdict is the peer re-evaluated last
    /// or the session's own entities, as a half one face uses needs, so a withdrawal flips it
    /// whatever another voter judged before. Red on a build that keeps votes without the
    /// feature, whose second voter would still hold the watch `true`.
    #[cfg(not(feature = "shared-application-half"))]
    #[test]
    fn without_a_shared_half_a_watch_is_judged_by_the_peer_re_evaluated_last() {
        let log = Arc::new(Mutex::new(Vec::new()));
        let mut list: MatchingWatchList<BoxedMatchingSink, String> = MatchingWatchList::new();
        list.register("home/temp".into(), None, false, recording_sink(&log));
        let (first, second) = (MatchingVoter::next(), MatchingVoter::next());
        assert_eq!(list.reevaluate(first, |_| true, |_| false), 1);
        assert_eq!(list.reevaluate(second, |_| true, |_| false), 0);
        assert_eq!(list.reevaluate(first, |_| false, |_| false), 1);
        assert_eq!(*log.lock().unwrap(), vec![true, false]);
    }

    /// A sink type of no value holds no watch: its re-evaluation asks no consult, and its tables
    /// are handed none ([`crate::declare::holds_watches`]), while a sink that makes values is
    /// re-evaluated. Turned red by a sink of no value that keeps the default.
    #[test]
    fn a_sink_of_no_value_holds_no_watch() {
        enum Never {}
        impl MatchingSink for Never {
            fn on_matching_changed(&mut self, _matching: bool) {
                match *self {}
            }

            const WATCHES: bool = false;
        }
        let mut never: MatchingWatchList<Never, String> = MatchingWatchList::new();
        assert_eq!(
            never.reevaluate(
                MatchingVoter::SOLE,
                |_| unreachable!("no consult is asked"),
                |_| unreachable!("no consult is asked"),
            ),
            0
        );
        assert!(!crate::declare::holds_watches::<Never>());
        assert!(
            crate::declare::holds_watches::<BoxedMatchingSink>(),
            "CONTROL: a boxed sink watches"
        );
    }
}
