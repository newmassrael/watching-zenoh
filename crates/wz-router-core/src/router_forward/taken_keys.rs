// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The keys a node takes a message on, by its `key-set` policy: every key under `open`, and under
//! `closed` the keys of the set its session holds, over none until it is handed one.
//!
//! The rule is a session's (`wz_session_core::key_gate`), asked where a message of a face or a
//! group reaches the routes, by the one lookup both ask
//! (`wz_session_core::key_catalogue::KeyCatalogue::key_of_message`), so the node neither hands its own session nor passes on to another
//! node a sample or a reply on a key outside the set. What a face asks with, a query or an
//! interest, names a pattern and is not judged, and neither is what the node's own session sends,
//! whose declarations its own gate admits. What a face declares takes a row where it meets a key of
//! the set (`KeyCatalogue::is_met_by`), as it does in a session's tables.

#[cfg(feature = "key-set-closed")]
use wz_session_core::counter::Counter;
#[cfg(feature = "key-set-closed")]
use wz_session_core::key_catalogue::KeyCatalogue;
use wz_session_core::policy::{KeySet, SessionPolicy};

/// See the module note. A build without the closed key set takes every key, and holds nothing.
pub(super) struct TakenKeys {
    /// The set a closed node takes its messages on, `None` for an open one.
    #[cfg(feature = "key-set-closed")]
    set: Option<KeyCatalogue<'static>>,
    /// The messages dropped by it.
    #[cfg(feature = "key-set-closed")]
    dropped: Counter,
}

impl TakenKeys {
    /// Of a node of `policy` that was handed no set.
    pub(super) fn of(policy: &SessionPolicy) -> Self {
        let closed = matches!(policy.key_set(), KeySet::Closed);
        debug_assert!(
            !closed || cfg!(feature = "key-set-closed"),
            "a build without the closed key set opens no closed session"
        );
        Self {
            #[cfg(feature = "key-set-closed")]
            set: closed.then_some(KeyCatalogue::EMPTY),
            #[cfg(feature = "key-set-closed")]
            dropped: Counter::new(),
        }
    }

    /// Take a closed node's messages on the keys of `set`.
    #[cfg(feature = "key-set-closed")]
    pub(super) fn hold(&mut self, set: KeyCatalogue<'static>) {
        if self.set.is_some() {
            self.set = Some(set);
        }
    }

    /// Whether a message on `key` is taken, its drop counted where it is not.
    #[cfg(feature = "key-set-closed")]
    pub(super) fn takes(&self, key: &str) -> bool {
        let taken = self
            .set
            .as_ref()
            .is_none_or(|set| set.key_of_message(key).is_some());
        if !taken {
            self.dropped.bump();
        }
        taken
    }

    /// [`Self::takes`] of a build without the closed key set: every key.
    #[cfg(not(feature = "key-set-closed"))]
    pub(super) fn takes(&self, _key: &str) -> bool {
        true
    }

    /// Whether a subscriber, a queryable or a token a face declares on `key` may be reached by a
    /// message the node takes. One that may not is no refusal, and is counted nowhere.
    #[cfg(feature = "key-set-closed")]
    pub(super) fn admits_declared(&self, key: &str) -> bool {
        self.set.as_ref().is_none_or(|set| set.is_met_by(key))
    }

    /// [`Self::admits_declared`] of a build without the closed key set: every key.
    #[cfg(not(feature = "key-set-closed"))]
    pub(super) fn admits_declared(&self, _key: &str) -> bool {
        true
    }

    /// How many messages were dropped on a key outside the set.
    #[cfg(feature = "key-set-closed")]
    pub(super) fn dropped(&self) -> usize {
        self.dropped.get()
    }
}
