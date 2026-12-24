// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The SHARED accepted-peer-key set every pubkey handshake reads.
//!
//! # Why a store at all (the same shape R2567 found for usrpwd)
//!
//! [`PubKeyMethod`](super::PubKeyMethod) OWNED its accepted-key
//! set by value, so every handshake got a private copy. Runtime mutation could
//! not be expressed against that shape at all: adding a key to one handshake's
//! copy says nothing about the next one. That is why the atom's residual read
//! "no runtime `add_pubkey`/`del_pubkey`" — not because two methods were missing,
//! but because there was no object for them to mutate.
//!
//! zenoh holds ONE `AuthPubKey` per transport manager behind a lock and hands the
//! per-handshake FSM a reference to it, which is exactly what makes its own
//! `add_pubkey` observable to a later handshake:
//!
//! `io/zenoh-transport/src/unicast/establishment/ext/auth/mod.rs` @ `pubkey: AuthPubKey::from_config(auth.pubkey())?.map(RwLock::new)`
//!
//! Upstream drives that path through the handle its manager exposes:
//!
//! `io/zenoh-transport/tests/unicast_authenticator.rs` @ `.add_pubkey(client02_pub_key.into())`
//!
//! [`PubKeyLookup`] is that object.
//!
//! ⚠ This is NOT the `key_size` / `known_keys_file` case R2336 disposed of. Those
//! are declared upstream and read by nothing — one occurrence each, on their own
//! declaration line. `add_pubkey`, `del_pubkey` and `disable_lookup` are reachable
//! API with callers, and `AuthPubKey::from_config` is called in production by the
//! line quoted above. The discriminator this register keeps arriving at is whether
//! upstream HONOURS a surface, and here it does.
//!
//! # Why the node's own key is not read here
//!
//! Reading the node's identity from its configuration binds the document's
//! reader (`wz-open-plan`, which checks the PKCS#1 encoding and holds no
//! cryptography) to this key type. That is the engine's to do, so this crate
//! holds no document reader.

use alloc::vec::Vec;
use std::sync::{Arc, Mutex};

use rsa::RsaPublicKey;

/// A SHARED, mutable accepted-peer-key policy — the wz analogue of zenoh's
/// `RwLock<AuthPubKey>` lookup field.
///
/// Cloning shares the set rather than copying it, which is the entire point:
/// every handshake's [`PubKeyMethod`](super::PubKeyMethod) holds
/// a clone, so a later [`add_pubkey`](Self::add_pubkey) is visible to the NEXT
/// handshake without anyone re-installing a dispatch.
///
/// The inner `Option` is upstream's, and its two states are not "empty or not":
/// `None` is lookup DISABLED (admit any peer key, zenoh `disable_lookup`), while
/// `Some(set)` gates — and `Some(empty)` means different things on the two sides
/// of the handshake. That asymmetry is documented where it is read, on
/// [`admits_initiator`](Self::admits_initiator) and
/// [`admits_responder`](Self::admits_responder).
#[derive(Clone)]
pub struct PubKeyLookup {
    inner: Arc<Mutex<Option<Vec<RsaPublicKey>>>>,
}

impl PubKeyLookup {
    /// A DISABLED lookup: admits any peer key on either side. zenoh's
    /// `disable_lookup` state, and what `PubKeyMethod::initiator` has always
    /// meant.
    pub fn disabled() -> Self {
        Self::from_option(None)
    }

    /// A GATING lookup seeded with `keys`.
    ///
    /// ⚠ `gated(vec![])` is not "no policy" — on the responder side it rejects
    /// every initiator, which is precisely the state a stock pubkey zenohd is in
    /// (`AuthPubKey::new` seeds `Some(HashSet::new())`).
    pub fn gated(keys: Vec<RsaPublicKey>) -> Self {
        Self::from_option(Some(keys))
    }

    /// Build from the `Option` the existing constructors take, so the shared
    /// store is an addition to this module's surface rather than a change to it.
    pub fn from_option(keys: Option<Vec<RsaPublicKey>>) -> Self {
        Self {
            inner: Arc::new(Mutex::new(keys)),
        }
    }

    /// Register a peer key — the wz analogue of zenoh `AuthPubKey::add_pubkey`.
    ///
    /// Returns whether the set actually changed, so a caller can tell "added"
    /// from "already present" without a second query.
    ///
    /// Two behaviours are upstream's rather than choices made here. A DISABLED
    /// lookup is a no-op (upstream's `if let Some(lookup) = self.lookup.as_mut()`
    /// falls through and returns `Ok(())`), because a disabled lookup admits
    /// everyone already and silently re-enabling it would tighten a policy the
    /// caller never asked to tighten. And a duplicate does not append: upstream's
    /// lookup is a `HashSet`, so `insert` of a present key is a no-op. Appending
    /// would not change who is admitted — every read is a membership test and
    /// [`del_pubkey`](Self::del_pubkey) removes every copy — but it would break
    /// this method's own contract: a re-add would report that the set changed,
    /// and `len()` would count the key twice.
    pub fn add_pubkey(&self, key: RsaPublicKey) -> bool {
        let mut guard = self.lock();
        let Some(set) = guard.as_mut() else {
            return false;
        };
        if set.contains(&key) {
            return false;
        }
        set.push(key);
        true
    }

    /// Remove a peer key — the wz analogue of zenoh `AuthPubKey::del_pubkey`.
    ///
    /// Returns whether anything was removed. A DISABLED lookup is a no-op, for
    /// the reason [`add_pubkey`](Self::add_pubkey) gives.
    pub fn del_pubkey(&self, key: &RsaPublicKey) -> bool {
        let mut guard = self.lock();
        let Some(set) = guard.as_mut() else {
            return false;
        };
        let before = set.len();
        set.retain(|k| k != key);
        set.len() != before
    }

    /// Disable the lookup — the wz analogue of zenoh `AuthPubKey::disable_lookup`,
    /// which a multilink join calls so it does not re-check a key the first link
    /// already gated:
    ///
    /// `io/zenoh-transport/src/unicast/establishment/ext/multilink.rs` @ `auth.disable_lookup()`
    ///
    /// ⚠ This DISCARDS the gated set. Upstream's is the same one-way move: its
    /// field becomes `None` and the `HashSet` is dropped. There is no re-enable,
    /// here or upstream, because restoring a policy from nothing is not a thing
    /// either side can do.
    pub fn disable(&self) {
        *self.lock() = None;
    }

    /// Whether the lookup is disabled (admits any peer key).
    pub fn is_disabled(&self) -> bool {
        self.lock().is_none()
    }

    /// How many keys are gated, or `None` when the lookup is disabled. For tests
    /// and operator introspection — note `Some(0)` and `None` are opposite
    /// policies, which is why this is not a bare `usize`.
    pub fn len(&self) -> Option<usize> {
        self.lock().as_ref().map(Vec::len)
    }

    /// Whether the lookup gates an empty set. `false` for a DISABLED lookup,
    /// which holds no set at all rather than an empty one.
    pub fn is_empty(&self) -> bool {
        self.len() == Some(0)
    }

    /// Whether a RESPONDER admits the initiator key `peer`. Mirrors zenoh
    /// `recv_init_syn`'s `if let Some(lookup) { contains }`: `None` accepts any
    /// key; `Some(set)` requires membership, so an empty `Some` rejects all.
    pub fn admits_initiator(&self, peer: &RsaPublicKey) -> bool {
        match self.lock().as_ref() {
            None => true,
            Some(set) => set.contains(peer),
        }
    }

    /// Whether an INITIATOR admits the responder key `peer`. The SAME field under
    /// a DIFFERENT rule: zenoh's `recv_init_ack` guards its membership test with
    /// `!lookup.is_empty()`, so an empty `Some` accepts every key here where on
    /// the responder side it rejects every key.
    ///
    /// The divergence is upstream's, not wz's, and it is why a stock zenohd
    /// (whose lookup is `Some(empty)`) can dial into an authenticated session
    /// while admitting nobody who dials it.
    pub fn admits_responder(&self, peer: &RsaPublicKey) -> bool {
        match self.lock().as_ref() {
            None => true,
            Some(set) => set.is_empty() || set.contains(peer),
        }
    }

    /// The lock, recovered from poisoning rather than propagating a panic.
    ///
    /// A poisoned key set is still a correct key set: the panic that poisoned it
    /// happened in another thread's critical section, and the data it guards has
    /// no invariant a panic could break half-way. Refusing every subsequent
    /// handshake because an unrelated thread panicked would turn one fault into a
    /// total authentication outage.
    fn lock(&self) -> std::sync::MutexGuard<'_, Option<Vec<RsaPublicKey>>> {
        self.inner.lock().unwrap_or_else(|e| e.into_inner())
    }
}

impl Default for PubKeyLookup {
    /// A DISABLED lookup — the permissive default, matching
    /// `PubKeyMethod::initiator`.
    fn default() -> Self {
        Self::disabled()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::vec;
    use rand::{rngs::StdRng, SeedableRng};
    use rsa::RsaPrivateKey;

    /// The 512-bit RSA keypair of `seed`, small for test speed. The PEM format is
    /// key-size-agnostic; production keys are 2048+.
    fn keypair(seed: u64) -> RsaPrivateKey {
        RsaPrivateKey::new(&mut StdRng::seed_from_u64(seed), 512).expect("512-bit test RSA key")
    }

    #[test]
    fn a_clone_shares_the_set_rather_than_copying_it() {
        // The property the whole store exists for: a method built from one clone
        // must see a key added through another. A copy-on-clone set would pass
        // every other test in this module and fail exactly this one, which is the
        // shape the residual described.
        let lookup = PubKeyLookup::gated(vec![]);
        let held_by_a_handshake = lookup.clone();
        let key = RsaPublicKey::from(&keypair(1));

        assert!(!held_by_a_handshake.admits_initiator(&key));
        assert!(lookup.add_pubkey(key.clone()));
        assert!(
            held_by_a_handshake.admits_initiator(&key),
            "a key added through one clone must be visible through another"
        );
    }

    #[test]
    fn add_pubkey_does_not_duplicate_and_del_pubkey_actually_admits_nobody() {
        // Upstream's lookup is a HashSet, so a re-add is a no-op. Two assertions
        // below catch an appending `add_pubkey`, and it is worth being exact
        // about which, because the obvious story is wrong here: `del_pubkey` is
        // a `retain`, which removes EVERY copy, so an appending add would NOT
        // leave a deleted key admitted. What it breaks is the CONTRACT -- the
        // re-add would return `true` ("the set changed") and `len()` would read
        // 2. R2627's control confirmed it: with the duplicate check removed,
        // this test failed on those, not on the delete.
        // The delete half is pinned separately and for its own reason: a delete
        // must leave the key refused, and deleting twice must report nothing.
        let lookup = PubKeyLookup::gated(vec![]);
        let key = RsaPublicKey::from(&keypair(2));

        assert!(lookup.add_pubkey(key.clone()));
        assert!(!lookup.add_pubkey(key.clone()), "a re-add is a no-op");
        assert_eq!(lookup.len(), Some(1));

        assert!(lookup.del_pubkey(&key));
        assert!(!lookup.admits_initiator(&key));
        assert!(!lookup.del_pubkey(&key), "deleting twice removes nothing");
    }

    #[test]
    fn a_disabled_lookup_is_inert_to_mutation_rather_than_becoming_gated() {
        // Upstream's add/del fall through on `None` and return Ok. If wz instead
        // created a set on first add, one `add_pubkey` on a permissive method
        // would silently start REJECTING every other peer -- a policy the caller
        // never asked for, and the failure would look like an unrelated outage.
        let lookup = PubKeyLookup::disabled();
        let key = RsaPublicKey::from(&keypair(3));
        let stranger = RsaPublicKey::from(&keypair(4));

        assert!(!lookup.add_pubkey(key.clone()));
        assert!(lookup.is_disabled());
        assert_eq!(lookup.len(), None);
        assert!(!lookup.del_pubkey(&key));
        assert!(
            lookup.admits_initiator(&stranger),
            "a disabled lookup still admits any key after a no-op add"
        );
    }

    #[test]
    fn disable_drops_the_gate_for_both_sides() {
        // zenoh's multilink calls `disable_lookup()` on a live authenticator, so
        // the transition has to be observable on a store already gating.
        let stranger = RsaPublicKey::from(&keypair(5));
        let lookup = PubKeyLookup::gated(vec![RsaPublicKey::from(&keypair(6))]);

        assert!(!lookup.admits_initiator(&stranger));
        lookup.disable();
        assert!(lookup.is_disabled());
        assert!(lookup.admits_initiator(&stranger));
        assert!(lookup.admits_responder(&stranger));
    }

    #[test]
    fn an_empty_gate_means_opposite_things_to_the_two_sides() {
        // The asymmetry is upstream's and is the reason a stock pubkey zenohd
        // dials out successfully while admitting nobody who dials it. Collapsing
        // the two rules onto one would break that direction silently.
        let lookup = PubKeyLookup::gated(vec![]);
        let stranger = RsaPublicKey::from(&keypair(7));

        assert!(!lookup.admits_initiator(&stranger), "responder rejects all");
        assert!(lookup.admits_responder(&stranger), "initiator accepts any");
        assert!(!lookup.is_disabled(), "an empty gate is not a disabled one");
        assert!(lookup.is_empty());
    }
}
