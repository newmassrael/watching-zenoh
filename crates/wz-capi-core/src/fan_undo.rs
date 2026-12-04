// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! How this crate's engines cancel the legs of a cancellable get: one undo per leg, kept by the
//! key these engines name the leg's fan by ([`wz_capi_port::cancellation::FanKey`], a serial,
//! since they keep no row of the get) in one table of the process's.
//!
//! The port's fan holds no undo of its own: it names its legs by its key and cancels them through
//! the one canceller its engine attaches ([`wz_capi_port::cancellation::FanCanceller`]). The
//! registry's and the node's legs are ended through the face that issued each (a pending query's
//! request id, a liveliness interest, a node's numbered get), which these engines keep no table
//! of by fan; this one keeps that undo for them, on the heap these engines already allocate on.
//! An entry goes when its fan is cancelled (its undos run) or dropped uncancelled (they are
//! forgotten), and a serial is never named twice, so a key is never found standing for a later fan.

use std::collections::BTreeMap;
use std::sync::{Arc, Condvar, Mutex, PoisonError, Weak};

use wz_capi_port::cancellation::{CancellableFan, Canceller, FanCanceller, FanKey};
use wz_capi_port::{EngineDeliveries, ReplyCallback};

/// A one-shot undo of one issued leg.
pub type Undo = Box<dyn FnOnce() + Send>;

/// The undos of the legs issued so far, by fan.
struct Undos(Mutex<BTreeMap<FanKey, Vec<Undo>>>);

impl Undos {
    fn take(&self, key: FanKey) -> Option<Vec<Undo>> {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .remove(&key)
    }
}

impl FanCanceller for Undos {
    fn cancel_fan(&self, key: FanKey) {
        // Run after the table's lock: an undo ends a pending leg, whose callback's drop may
        // re-enter the session.
        for undo in self.take(key).into_iter().flatten() {
            undo();
        }
    }

    fn fan_over(&self, key: FanKey) {
        drop(self.take(key));
    }
}

/// The process's table, the canceller every fan of these engines is attached to.
static UNDOS: Undos = Undos(Mutex::new(BTreeMap::new()));

/// The key the undos of `fan`'s legs are kept under: the one it was attached with, or a serial
/// named now for a fan these engines did not attach yet.
fn key_of(fan: &CancellableFan) -> FanKey {
    fan.attached_key().unwrap_or_else(FanKey::serial)
}

/// Record the undo of one leg issued under `fan`, or report that the fan was cancelled while it
/// was being issued: then every undo recorded under it, `undo` among them, runs HERE, since the
/// cancel that already ran could not have seen them, and the caller issues nothing further.
pub fn record(fan: &CancellableFan, undo: Undo) -> bool {
    let key = key_of(fan);
    UNDOS
        .0
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .entry(key)
        .or_default()
        .push(undo);
    if fan.attach(Canceller::Static(&UNDOS), key) {
        true
    } else {
        UNDOS.cancel_fan(key);
        false
    }
}

/// The fans of the gets each owner asked ([`ReplyCallback::owner`]), by the owner's address,
/// each held weakly: what [`cancel_owned`] cancels, an entry going with its get ([`HeldFan`]).
static OWNED: Mutex<Vec<(usize, Weak<CancellableFan>)>> = Mutex::new(Vec::new());

/// Told, under [`OWNED`]'s lock, each time an owner's get lets its fan go: what a cancellation
/// that waits ([`cancel_owned`]) waits on.
static FAN_GONE: Condvar = Condvar::new();

/// An owner's get's fan, as its callback holds it: its drop, the get's end, takes the get's
/// entry out of [`OWNED`] and tells a cancellation waiting for it.
struct HeldFan(Option<Arc<CancellableFan>>);

impl Drop for HeldFan {
    fn drop(&mut self) {
        // The fan goes before the table is read, so the entry reads gone under the lock.
        drop(self.0.take());
        let mut owned = OWNED.lock().unwrap_or_else(PoisonError::into_inner);
        owned.retain(|(_, fan)| fan.strong_count() != 0);
        FAN_GONE.notify_all();
    }
}

/// The get `callback` is asked under `fan`: an owner's get is given a fan of its own, kept under
/// its owner ([`cancel_owned`]) and held by the get's callback, so it goes with the get, its undos
/// forgotten; a fan the program asked it under as well cancels that one, so either ends the get;
/// and an owner's get a subscriber's column owns holds that column until its callback is let go of
/// (`crate::column::held_by`). The owner's fan, which the legs are recorded under and the caller
/// holds for the issue, and the callback to hand them; no fan, and the callback as it was, for a
/// get of no owner.
pub fn owned_get(
    fan: Option<&CancellableFan>,
    callback: ReplyCallback,
) -> (Option<Arc<CancellableFan>>, ReplyCallback) {
    let Some(owner) = callback.owner() else {
        return (None, callback);
    };
    // The subscriber's column that owns the get, if one stands at the owner: held until the get's
    // callback is let go of, after its end, so the end reaches a standing place.
    #[cfg(feature = "advanced")]
    let column = crate::column::held_by(owner);
    #[cfg(not(feature = "advanced"))]
    let column: Option<Arc<dyn Send + Sync>> = None;
    let own = Arc::new(CancellableFan::new());
    OWNED
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .push((owner as usize, Arc::downgrade(&own)));
    if let Some(fan) = fan {
        // A fan cancelled already cancels the owner's here, and the issue under it asks nobody.
        let chained = Arc::downgrade(&own);
        let _ = record(
            fan,
            Box::new(move || {
                if let Some(own) = chained.upgrade() {
                    own.cancel();
                }
            }),
        );
    }
    let held = OwnedGet {
        callback,
        _fan: HeldFan(Some(Arc::clone(&own))),
        _column: column,
    };
    // The whole of `held` is moved into the callback, and goes with it: a closure that named the
    // field alone would capture the field alone, and the fan and the column would go here.
    let callback = ReplyCallback::shared(move |reply| {
        let held = &held;
        held.callback.call(reply);
    });
    (Some(own), callback)
}

/// `callback` holding `fan`, the get's registration on the token it was asked under
/// (`wz_capi_port::cancellation::fan_on`), for an engine that keeps no record of the get but its
/// callback: the fan is let go of after the callback, so a cancel waiting on it returns once the
/// callback was dropped. The callback as it is for a get of no token.
pub fn holding_fan(
    fan: Option<wz_capi_port::lodge::Strong<CancellableFan>>,
    callback: ReplyCallback,
) -> ReplyCallback {
    let Some(fan) = fan else {
        return callback;
    };
    let held = FannedGet {
        callback,
        _fan: fan,
    };
    // The whole of `held` is moved into the callback, as `owned_get`'s is.
    ReplyCallback::shared(move |reply| {
        let held = &held;
        held.callback.call(reply);
    })
}

/// A get as its callback holds it with its fan, let go of in its fields' order: the callback,
/// whose drop is the get's end, then the fan.
struct FannedGet {
    callback: ReplyCallback,
    _fan: wz_capi_port::lodge::Strong<CancellableFan>,
}

/// An owner's get as its callback holds it, let go of in its fields' order: the callback, whose
/// drop is the get's end, then its fan, which tells a cancellation waiting for it, then the column
/// that owns it.
struct OwnedGet {
    callback: ReplyCallback,
    _fan: HeldFan,
    _column: Option<Arc<dyn Send + Sync>>,
}

/// End every get `owner` asked that still stands, by the fan it was given: each leg
/// ended through the face that issued it, and the get's callback let go of with its last. With
/// `wait`, returns once every such get's callback was let go of, so no call of one runs, unless
/// the calling thread delivers for the owner's engine, which `session` answers for: a call
/// of the owner's get may be below on its stack, or wait for a column whose hand-out is, and ends
/// the get as it ends.
pub fn cancel_owned(
    owner: *const core::ffi::c_void,
    wait: bool,
    session: &(impl EngineDeliveries + ?Sized),
) {
    // Taken out of the table first: a cancel runs the legs' undos, whose drops may re-enter.
    let fans: Vec<Arc<CancellableFan>> = OWNED
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .iter()
        .filter(|(of, _)| *of == owner as usize)
        .filter_map(|(_, fan)| fan.upgrade())
        .collect();
    for fan in fans {
        fan.cancel();
    }
    if !wait || session.delivers_here() {
        return;
    }
    let mut owned = OWNED.lock().unwrap_or_else(PoisonError::into_inner);
    while owned
        .iter()
        .any(|(of, fan)| *of == owner as usize && fan.strong_count() != 0)
    {
        owned = FAN_GONE.wait(owned).unwrap_or_else(PoisonError::into_inner);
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

    fn kept(key: FanKey) -> Option<usize> {
        let kept = UNDOS.0.lock().unwrap();
        kept.get(&key).map(Vec::len)
    }

    /// A cancelled fan runs every undo its legs recorded, once; one recorded after it was
    /// cancelled runs at once and stops the issuing. Turned red by a cancel that does not reach
    /// the table, or by a late leg left running.
    #[test]
    fn a_cancelled_fan_runs_each_undo_once_and_a_late_one_at_once() {
        let undone = Arc::new(AtomicUsize::new(0));
        let fan = CancellableFan::new();
        assert!(record(&fan, counting(&undone)));
        let key = fan.attached_key().expect("the first leg attached the fan");
        assert!(record(&fan, counting(&undone)));
        assert_eq!(kept(key), Some(2), "both legs under the one key");
        fan.cancel();
        assert_eq!(undone.load(Ordering::SeqCst), 2);
        assert_eq!(kept(key), None, "the cancel took the fan's entry");
        assert!(!record(&fan, counting(&undone)), "the fan is cancelled");
        assert_eq!(undone.load(Ordering::SeqCst), 3, "the late leg is undone");
        assert_eq!(kept(key), None);
    }

    /// A fan dropped uncancelled takes its entry with it and runs none of its undos. Turned red
    /// by an entry left behind, which a later fan at the same address would cancel.
    #[test]
    fn a_fan_over_forgets_its_undos() {
        let undone = Arc::new(AtomicUsize::new(0));
        let fan = Box::new(CancellableFan::new());
        assert!(record(&fan, counting(&undone)));
        let key = fan.attached_key().expect("the leg attached the fan");
        drop(fan);
        assert_eq!(undone.load(Ordering::SeqCst), 0);
        assert_eq!(kept(key), None);
    }

    /// The ends the owners' gets of the tests below ran, by owner and tag: an owner is an address
    /// on a test's stack, which a later test may reuse, so each test reads its own tags alone.
    static ENDED: Mutex<Vec<(usize, u64)>> = Mutex::new(Vec::new());

    fn ended(owner: usize, tag: u64) -> bool {
        ENDED.lock().unwrap().contains(&(owner, tag))
    }

    /// An owner's get with no fan of its own, its one leg pending: the leg holds the get's callback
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
        let (own, callback) = owned_get(None, callback);
        let own = own.expect("an owner's get with no fan is given one");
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
        cancel_owned(first, true, &crate::deliveries::Deliveries::new());
        assert!(
            ended(first as usize, 7),
            "the owner's get ended with its tag"
        );
        assert!(!ended(second as usize, 9), "another owner's get stands");
        cancel_owned(second, true, &crate::deliveries::Deliveries::new());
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

    /// An owner's get asked under a program's fan too, as a querier's get with a token is, is ended
    /// by its owner's cancellation, and another by its fan's: either ends it, once. Turned red by
    /// an owner's get asked under a fan that is given none of its owner's (`cancel_owned` ends
    /// nothing, as zenoh-pico's querier undeclaration would end it), or by the program's fan
    /// left unchained (its cancel ends nothing).
    #[test]
    fn an_owners_get_under_a_programs_fan_ends_by_either() {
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
        let asked = |tag: u64, fan: &CancellableFan| {
            // SAFETY: neither function reads the owner, which is only compared.
            let callback = unsafe { ReplyCallback::of_owner(call, owner, tag, end) };
            let (own, callback) = owned_get(Some(fan), callback);
            let own = own.expect("an owner's get is given a fan of its owner's");
            assert!(record(&own, Box::new(move || drop(callback))));
        };
        let (by_owner, by_fan) = (CancellableFan::new(), CancellableFan::new());
        asked(21, &by_owner);
        asked(22, &by_fan);
        assert!(
            !ended(owner as usize, 21) && !ended(owner as usize, 22),
            "CONTROL: both stand"
        );
        by_fan.cancel();
        assert!(ended(owner as usize, 22), "the program's fan ended its get");
        assert!(!ended(owner as usize, 21), "and no other");
        cancel_owned(owner, true, &crate::deliveries::Deliveries::new());
        assert!(ended(owner as usize, 21), "the owner ended the other");
        let ends = ENDED
            .lock()
            .unwrap()
            .iter()
            .filter(|(of, tag)| *of == owner as usize && [21, 22].contains(tag))
            .count();
        assert_eq!(ends, 2, "each once");
    }

    /// A get asked with a fan of its own keeps it, and its callback as it was: it is cancelled
    /// through that fan, not by its owner.
    #[test]
    fn a_get_with_a_fan_of_its_own_is_given_none() {
        let fan = CancellableFan::new();
        let (own, _callback) = owned_get(Some(&fan), ReplyCallback::shared(|_| {}));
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
        let (own, callback) = owned_get(None, callback);
        drop(own.expect("an owner's get with no fan is given one"));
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
        mine.within(|| cancel_owned(owner, true, &mine));
        assert!(
            !ended(owner as usize, 31),
            "inside its own engine's delivery the cancellation returned with the call standing"
        );
        let at = owner as usize;
        let (cancelled, returned) = channel::<()>();
        let cancelling = std::thread::spawn(move || {
            other.within(|| cancel_owned(at as *const core::ffi::c_void, true, &mine));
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
