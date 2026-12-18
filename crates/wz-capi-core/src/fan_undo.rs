// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! How this crate's engines cancel the legs of a cancellable get: one undo per leg, kept by the
//! key these engines name the get's token link by ([`wz_capi_port::cancellation::FanKey`], a
//! serial, since they keep no row of the get) in one table of the process's.
//!
//! The port's link holds no undo of its own: it names its get by its key and cancels it through
//! the one canceller named as it was made ([`wz_capi_port::cancellation::FanCanceller`]). The
//! registry's and the node's legs are ended through the face that issued each (a pending query's
//! request id, a liveliness interest, a node's numbered get), which these engines keep no table
//! of by link; this one keeps that undo for them, on the heap these engines already allocate on.
//! A cancel may come before any leg is recorded, or between two: the key is then marked
//! cancelled, its undos run, and a leg recorded after runs its undo at once. An entry goes when
//! its link is dropped, which the port tells after any cancel of it, and a serial is never named
//! twice, so a key is never found standing for a later link.

use std::collections::BTreeMap;
use std::sync::{Arc, Condvar, Mutex, PoisonError, Weak};

use wz_capi_port::cancellation::{Canceller, FanCanceller, FanKey, TokenLink};
use wz_capi_port::{EngineDeliveries, GetsOwner, ReplyCallback};

/// A one-shot undo of one issued leg.
pub type Undo = Box<dyn FnOnce() + Send>;

/// What the table keeps of one link's get: the undos of the legs issued so far, or that the get
/// was cancelled, which every leg issued after is undone for at once.
enum Kept {
    Undos(Vec<Undo>),
    Cancelled,
}

/// What the table keeps, by link.
struct Undos(Mutex<BTreeMap<FanKey, Kept>>);

impl Undos {
    fn kept(&self) -> std::sync::MutexGuard<'_, BTreeMap<FanKey, Kept>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl FanCanceller for Undos {
    fn cancel_fan(&self, key: FanKey) {
        let kept = self.kept().insert(key, Kept::Cancelled);
        // Run after the table's lock: an undo ends a pending leg, whose callback's drop may
        // re-enter the session, and let the link go, which forgets the key.
        if let Some(Kept::Undos(undos)) = kept {
            for undo in undos {
                undo();
            }
        }
    }

    fn fan_over(&self, key: FanKey) {
        drop(self.kept().remove(&key));
    }
}

/// The process's table, the canceller every link of these engines names.
static UNDOS: Undos = Undos(Mutex::new(BTreeMap::new()));

/// What a link of these engines names as what ends its get: the process's table.
pub fn canceller() -> Canceller {
    Canceller::Static(&UNDOS)
}

/// Record the undo of one leg issued under `link`, or report that its get was cancelled already:
/// then `undo` runs HERE, since the cancel that already ran could not have seen it, and the caller
/// issues nothing further. A link that names no get of these engines cancels nothing, and keeps no
/// undo.
pub fn record(link: &TokenLink, undo: Undo) -> bool {
    let Some(key) = link.key() else {
        return true;
    };
    let late = {
        let mut kept = UNDOS.kept();
        match kept.entry(key).or_insert_with(|| Kept::Undos(Vec::new())) {
            Kept::Undos(undos) => {
                undos.push(undo);
                None
            }
            Kept::Cancelled => Some(undo),
        }
    };
    match late {
        None => true,
        Some(undo) => {
            undo();
            false
        }
    }
}

/// The links of the gets each owner asked ([`ReplyCallback::owner`]), by the owner's name, each
/// held weakly: what [`cancel_owned`] cancels, an entry going with its get ([`HeldLink`]).
static OWNED: Mutex<Vec<(GetsOwner, Weak<TokenLink>)>> = Mutex::new(Vec::new());

/// Told, under [`OWNED`]'s lock, each time an owner's get lets its link go: what a cancellation
/// that waits ([`cancel_owned`]) waits on.
static LINK_GONE: Condvar = Condvar::new();

/// An owner's get's link, as its callback holds it: its drop, the get's end, takes the get's
/// entry out of [`OWNED`] and tells a cancellation waiting for it.
struct HeldLink(Option<Arc<TokenLink>>);

impl Drop for HeldLink {
    fn drop(&mut self) {
        // The link goes before the table is read, so the entry reads gone under the lock.
        drop(self.0.take());
        let mut owned = OWNED.lock().unwrap_or_else(PoisonError::into_inner);
        owned.retain(|(_, link)| link.strong_count() != 0);
        LINK_GONE.notify_all();
    }
}

/// The get `callback` is asked under `link`, for `owner` as its query states (`QueryAsk::owner`):
/// an owner's get is given a link of its own, on no token, kept under its owner ([`cancel_owned`])
/// and held by the get's callback, so it goes with
/// the get, its undos forgotten; a link the program asked it under as well cancels that one, so
/// either ends the get; and an owner's get a subscriber's column owns holds that column until its
/// callback is let go of (`crate::column::held_by`). The owner's link, which the legs are recorded
/// under and the caller holds for the issue, and the callback to hand them; no link, and the
/// callback as it was, for a get of no owner.
pub fn owned_get(
    link: Option<&TokenLink>,
    owner: Option<GetsOwner>,
    callback: ReplyCallback,
) -> (Option<Arc<TokenLink>>, ReplyCallback) {
    let Some(owner) = owner else {
        return (None, callback);
    };
    // The subscriber's column that owns the get, if one stands where the get's own callback is
    // called: held until the get's callback is let go of, after its end, so the end reaches a
    // standing place.
    #[cfg(feature = "advanced")]
    let column = callback.owned_context().and_then(crate::column::held_by);
    #[cfg(not(feature = "advanced"))]
    let column: Option<Arc<dyn Send + Sync>> = None;
    let own = Arc::new(TokenLink::to(canceller(), FanKey::serial()));
    OWNED
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .push((owner, Arc::downgrade(&own)));
    if let Some(link) = link {
        // A link cancelled already cancels the owner's here, and the issue under it asks nobody.
        let chained = Arc::downgrade(&own);
        let _ = record(
            link,
            Box::new(move || {
                if let Some(own) = chained.upgrade() {
                    own.cancel();
                }
            }),
        );
    }
    let held = OwnedGet {
        callback,
        _link: HeldLink(Some(Arc::clone(&own))),
        _column: column,
    };
    // The whole of `held` is moved into the callback, and goes with it: a closure that named the
    // field alone would capture the field alone, and the link and the column would go here.
    let callback = ReplyCallback::shared(move |reply| {
        let held = &held;
        held.callback.call(reply);
    });
    (Some(own), callback)
}

/// `callback` holding `link`, the get's registration on the token it was asked under
/// (`wz_capi_port::cancellation::fan_on`), for an engine that keeps no record of the get but its
/// callback: the link is let go of after the callback, so a cancel waiting on it returns once the
/// callback was dropped. The callback as it is for a get of no token.
pub fn holding_fan(
    link: Option<wz_capi_port::lodge::Strong<TokenLink>>,
    callback: ReplyCallback,
) -> ReplyCallback {
    let Some(link) = link else {
        return callback;
    };
    let held = LinkedGet {
        callback,
        _link: link,
    };
    // The whole of `held` is moved into the callback, as `owned_get`'s is.
    ReplyCallback::shared(move |reply| {
        let held = &held;
        held.callback.call(reply);
    })
}

/// A get as its callback holds it with its link, let go of in its fields' order: the callback,
/// whose drop is the get's end, then the link.
struct LinkedGet {
    callback: ReplyCallback,
    _link: wz_capi_port::lodge::Strong<TokenLink>,
}

/// An owner's get as its callback holds it, let go of in its fields' order: the callback, whose
/// drop is the get's end, then its link, which tells a cancellation waiting for it, then the
/// column that owns it.
struct OwnedGet {
    callback: ReplyCallback,
    _link: HeldLink,
    _column: Option<Arc<dyn Send + Sync>>,
}

/// End every get `owner` asked that still stands, by the link it was given: each leg
/// ended through the face that issued it, and the get's callback let go of with its last. With
/// `wait`, returns once every such get's callback was let go of, so no call of one runs, unless
/// the calling thread delivers for the owner's engine, which `session` answers for: a call
/// of the owner's get may be below on its stack, or wait for a column whose hand-out is, and ends
/// the get as it ends.
pub fn cancel_owned(owner: GetsOwner, wait: bool, session: &(impl EngineDeliveries + ?Sized)) {
    // Taken out of the table first: a cancel runs the legs' undos, whose drops may re-enter.
    let links: Vec<Arc<TokenLink>> = OWNED
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .iter()
        .filter(|(of, _)| *of == owner)
        .filter_map(|(_, link)| link.upgrade())
        .collect();
    for link in links {
        link.cancel();
    }
    if !wait || session.delivers_here() {
        return;
    }
    let mut owned = OWNED.lock().unwrap_or_else(PoisonError::into_inner);
    while owned
        .iter()
        .any(|(of, link)| *of == owner && link.strong_count() != 0)
    {
        owned = LINK_GONE
            .wait(owned)
            .unwrap_or_else(PoisonError::into_inner);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;

    fn counting(undone: &Arc<AtomicUsize>) -> Undo {
        let undone = Arc::clone(undone);
        Box::new(move || {
            undone.fetch_add(1, Ordering::SeqCst);
        })
    }

    /// What the table keeps of `key`: the count of undos, `Some(None)` once cancelled.
    fn kept(key: FanKey) -> Option<Option<usize>> {
        UNDOS.kept().get(&key).map(|kept| match kept {
            Kept::Undos(undos) => Some(undos.len()),
            Kept::Cancelled => None,
        })
    }

    /// A link of these engines, on no token, as a program's token link names them.
    fn link() -> TokenLink {
        TokenLink::to(canceller(), FanKey::serial())
    }

    /// A cancelled link's get runs every undo its legs recorded, once; one recorded after the
    /// cancel runs at once and stops the issuing, and the link's drop forgets the key. Turned red
    /// by a cancel that does not reach the table, by a late leg left running, or by a cancelled
    /// key the drop leaves behind.
    #[test]
    fn a_cancelled_link_runs_each_undo_once_and_a_late_one_at_once() {
        let undone = Arc::new(AtomicUsize::new(0));
        let link = link();
        let key = link.key().expect("named as it was made");
        assert!(record(&link, counting(&undone)));
        assert!(record(&link, counting(&undone)));
        assert_eq!(kept(key), Some(Some(2)), "both legs under the one key");
        link.cancel();
        assert_eq!(undone.load(Ordering::SeqCst), 2);
        link.cancel();
        assert_eq!(
            undone.load(Ordering::SeqCst),
            2,
            "a second cancel undoes nothing more"
        );
        assert_eq!(kept(key), Some(None), "the key is marked cancelled");
        assert!(!record(&link, counting(&undone)), "the get is cancelled");
        assert_eq!(undone.load(Ordering::SeqCst), 3, "the late leg is undone");
        drop(link);
        assert_eq!(kept(key), None, "the link's drop forgot the key");
    }

    /// A get cancelled before any leg of it was recorded undoes its first leg as it is recorded:
    /// the cancel may come while the get is being issued, before its first leg. Turned red by a
    /// cancel of a key with no undos that keeps nothing (the first leg stands past the cancel).
    #[test]
    fn a_link_cancelled_before_its_first_leg_undoes_that_leg_at_once() {
        let undone = Arc::new(AtomicUsize::new(0));
        let link = link();
        link.cancel();
        assert!(!record(&link, counting(&undone)), "the get is cancelled");
        assert_eq!(undone.load(Ordering::SeqCst), 1);
    }

    /// A link dropped uncancelled takes its entry with it and runs none of its undos. Turned red
    /// by an entry left behind.
    #[test]
    fn a_link_over_forgets_its_undos() {
        let undone = Arc::new(AtomicUsize::new(0));
        let link = link();
        let key = link.key().expect("named as it was made");
        assert!(record(&link, counting(&undone)));
        drop(link);
        assert_eq!(undone.load(Ordering::SeqCst), 0);
        assert_eq!(kept(key), None);
    }

    /// The ends the owners' gets of the tests below ran, by owner and tag: an owner is an address
    /// on a test's stack, which a later test may reuse, so each test reads its own tags alone.
    static ENDED: Mutex<Vec<(usize, u64)>> = Mutex::new(Vec::new());

    fn ended(owner: usize, tag: u64) -> bool {
        ENDED.lock().unwrap().contains(&(owner, tag))
    }

    /// An owner's get with no link of its own, its one leg pending: the leg holds the get's callback
    /// until it is undone, as a face's pending query does.
    fn owned_leg(owner: *mut core::ffi::c_void, tag: u64) {
        unsafe fn call(
            _owner: *mut core::ffi::c_void,
            _reply: &wz_session_core::reply_sink::ReplyRef<'_>,
        ) {
        }
        unsafe fn end(owner: *mut core::ffi::c_void, tag: u64) {
            ENDED.lock().unwrap().push((owner as usize, tag));
        }
        // SAFETY: neither function reads the owner, which is only compared.
        let callback = unsafe { ReplyCallback::of_owner(call, owner, tag, end) };
        let (own, callback) = owned_get(None, Some(GetsOwner::of_place(owner)), callback);
        let own = own.expect("an owner's get with no link is given one");
        assert!(record(&own, Box::new(move || drop(callback))));
    }

    /// The cancellation of one owner's gets ends each of them, once, with the tag it kept, and
    /// leaves another owner's get standing until its own. Turned red by `cancel_owned` reading
    /// no owner (the control's get ends with the first), or by `owned_get` keeping no entry
    /// (the first owner's get is never ended).
    #[test]
    fn cancel_owned_ends_only_that_owners_gets() {
        let (mut first, mut second) = (0u8, 0u8);
        let first = core::ptr::from_mut(&mut first).cast::<core::ffi::c_void>();
        let second = core::ptr::from_mut(&mut second).cast::<core::ffi::c_void>();
        owned_leg(first, 7);
        owned_leg(second, 9);
        cancel_owned(
            GetsOwner::of_place(first),
            true,
            &crate::deliveries::Deliveries::new(),
        );
        assert!(
            ended(first as usize, 7),
            "the owner's get ended with its tag"
        );
        assert!(!ended(second as usize, 9), "another owner's get stands");
        cancel_owned(
            GetsOwner::of_place(second),
            true,
            &crate::deliveries::Deliveries::new(),
        );
        assert!(ended(second as usize, 9), "it ends with its own owner's");
        // The table is every test's: only this test's owners and tags are its own ends.
        let own = [(first as usize, 7), (second as usize, 9)];
        let ends = ENDED
            .lock()
            .unwrap()
            .iter()
            .filter(|end| own.contains(end))
            .count();
        assert_eq!(ends, 2, "each get ended once");
    }

    /// An owner's get asked under a program's link too, as a querier's get with a token is, is
    /// ended by its owner's cancellation, and another by its link's: either ends it, once. Turned
    /// red by an owner's get asked under a link that is given none of its owner's (`cancel_owned`
    /// ends nothing, as zenoh-pico's querier undeclaration would end it), or by the program's link
    /// left unchained (its cancel ends nothing).
    #[test]
    fn an_owners_get_under_a_programs_link_ends_by_either() {
        unsafe fn call(
            _owner: *mut core::ffi::c_void,
            _reply: &wz_session_core::reply_sink::ReplyRef<'_>,
        ) {
        }
        unsafe fn end(owner: *mut core::ffi::c_void, tag: u64) {
            ENDED.lock().unwrap().push((owner as usize, tag));
        }
        let mut owner = 0u8;
        let owner = core::ptr::from_mut(&mut owner).cast::<core::ffi::c_void>();
        let asked = |tag: u64, link: &TokenLink| {
            // SAFETY: neither function reads the owner, which is only compared.
            let callback = unsafe { ReplyCallback::of_owner(call, owner, tag, end) };
            let (own, callback) = owned_get(Some(link), Some(GetsOwner::of_place(owner)), callback);
            let own = own.expect("an owner's get is given a link of its owner's");
            assert!(record(&own, Box::new(move || drop(callback))));
        };
        let (by_owner, by_link) = (link(), link());
        asked(21, &by_owner);
        asked(22, &by_link);
        assert!(
            !ended(owner as usize, 21) && !ended(owner as usize, 22),
            "CONTROL: both stand"
        );
        by_link.cancel();
        assert!(
            ended(owner as usize, 22),
            "the program's link ended its get"
        );
        assert!(!ended(owner as usize, 21), "and no other");
        cancel_owned(
            GetsOwner::of_place(owner),
            true,
            &crate::deliveries::Deliveries::new(),
        );
        assert!(ended(owner as usize, 21), "the owner ended the other");
        let ends = ENDED
            .lock()
            .unwrap()
            .iter()
            .filter(|(of, tag)| *of == owner as usize && [21, 22].contains(tag))
            .count();
        assert_eq!(ends, 2, "each once");
    }

    /// A get of no owner asked with a link keeps it, and its callback as it was: it is cancelled
    /// through that link, not by an owner.
    #[test]
    fn a_get_of_no_owner_is_given_no_link() {
        let link = link();
        let (own, _callback) = owned_get(Some(&link), None, ReplyCallback::shared(|_| {}));
        assert!(own.is_none());
    }

    /// An owner's get, its callback handed back for the test to hold as a call of it under way
    /// holds it: a cancellation that waits waits until it goes.
    fn owned_and_called(owner: *mut core::ffi::c_void, tag: u64) -> ReplyCallback {
        unsafe fn call(
            _owner: *mut core::ffi::c_void,
            _reply: &wz_session_core::reply_sink::ReplyRef<'_>,
        ) {
        }
        unsafe fn end(owner: *mut core::ffi::c_void, tag: u64) {
            ENDED.lock().unwrap().push((owner as usize, tag));
        }
        // SAFETY: neither function reads the owner, which is only compared.
        let callback = unsafe { ReplyCallback::of_owner(call, owner, tag, end) };
        let (own, callback) = owned_get(None, Some(GetsOwner::of_place(owner)), callback);
        drop(own.expect("an owner's get with no link is given one"));
        callback
    }

    /// A cancellation of an owner's gets made inside a delivery of another engine waits for the
    /// call of one still under way, and one made inside a delivery of the owner's engine returns
    /// with it standing: what it would wait for may be below on its stack. Turned red by a wait
    /// read from any engine's delivery, or from none.
    #[test]
    fn a_cancellation_waits_for_a_call_unless_it_delivers_for_the_owners_engine() {
        use crate::deliveries::Deliveries;
        use std::sync::mpsc::{channel, RecvTimeoutError};
        use std::time::Duration;

        let (mine, other) = (Deliveries::new(), Deliveries::new());
        let mut owner = 0u8;
        let owner = core::ptr::from_mut(&mut owner).cast::<core::ffi::c_void>();
        let callback = owned_and_called(owner, 31);
        mine.within(|| cancel_owned(GetsOwner::of_place(owner), true, &mine));
        assert!(
            !ended(owner as usize, 31),
            "inside its own engine's delivery the cancellation returned with the call standing"
        );
        let at = owner as usize;
        let (cancelled, returned) = channel::<()>();
        let cancelling = std::thread::spawn(move || {
            other.within(|| cancel_owned(GetsOwner::of_place(at as *const u8), true, &mine));
            let _ = cancelled.send(());
        });
        assert_eq!(
            returned.recv_timeout(Duration::from_millis(100)),
            Err(RecvTimeoutError::Timeout),
            "inside another engine's delivery it waits for the call"
        );
        drop(callback);
        returned
            .recv_timeout(Duration::from_secs(5))
            .expect("the cancellation returns once the call let the get go");
        cancelling.join().expect("the cancelling thread");
        assert!(ended(owner as usize, 31), "the get ended with its call");
    }
}
