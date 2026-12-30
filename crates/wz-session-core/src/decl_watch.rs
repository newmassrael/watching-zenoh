// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What a declaration watch is told: what the peers of a session declare and retract.
//!
//! A peer's subscriber, queryable or liveliness token reaches the session as a declaration on
//! the link to that peer, and its retraction as an undeclaration naming the same id. A watch is
//! told each of them for one kind of entity ([`DeclPlane`]), and, in a build with the
//! `declarations-synced-event` capability, once per establishment of a link that the peer has
//! sent everything it held when the link came up ([`DeclWatchEvent::Synced`]). With the
//! `remote-declaration-watch` capability every event names the peer it came from, as the zenoh
//! id the link's handshake gave.
//!
//! A watch of subscribers or queryables is told first what each peer holds when the watch is
//! declared, as [`DeclWatchEvent::Declared`] events ahead of every live event of that link but one
//! of a declaration it was told already, whose retraction may come among them, then what the peers
//! declare from then on, on every link the session holds and every link that comes
//! up later. Each declaration is told once, or, when the engine had no room to hold the events a
//! watch is owed, or none for a declaration in its tables, the watch is told how many it lost
//! ([`DeclWatchEvent::Lost`]) ahead of its next event. A watch whose catch-up is over is told so once
//! too where the tables miss what a peer declared before. A watch declared after a peer finished its initial declarations is not told
//! [`DeclWatchEvent::Synced`] for that link. A link that is lost tells no undeclaration for what
//! its peer held: the declarations went with the link, and the next establishment is told from its
//! start. The members of a multicast group are not watched: a group carries no declaration of a
//! peer that the session's links hold.
//!
//! An engine hands a watch's sink an event as `round::DeclEvent` (in a build with `alloc` on a
//! target with pointer-wide atomics); this is the event as a watch's callback is handed it, and the
//! key a watch is narrowed to.

use crate::session_zid::SessionZid;

pub mod heard;

/// The id of one declaration watch on one session, which its row carries
/// (an ABI's entity row).
pub type DeclWatchId = u64;

// An ABI's row word carries the id under its two tag bits, so the id keeps its 64 bits on every
// target. Its alignment is the target's for a 64-bit integer, 4 on i386's System V ABI, and the
// places the open lays out take it from the type.
const _: () = assert!(core::mem::size_of::<DeclWatchId>() == 8);

/// Which kind of a peer's declarations a watch is told of.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DeclPlane {
    /// The peers' subscribers.
    Subscribers,
    /// The peers' queryables.
    Queryables,
    /// The peers' liveliness tokens.
    Tokens,
}

/// When a declaration a watch is told was made, against the watch.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DeclPhase {
    /// The peer held it when the watch was declared: told in the watch's catch-up, ahead of every
    /// live event.
    Initial,
    /// Declared or retracted after.
    Live,
}

/// One event a declaration watch is told. What it borrows lives for the call it is handed to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DeclWatchEvent<'a> {
    /// The peer declared an entity under `id`, on `keyexpr`.
    Declared {
        /// The id the peer declared it under, which its undeclaration names again.
        id: u64,
        /// The key expression it was declared on, resolved against the peer's own key
        /// expression declarations.
        keyexpr: &'a str,
        /// The zenoh id of the peer, as its link's handshake gave it; `None` in a build without
        /// `remote-declaration-watch`, and when the link no longer held an identity.
        peer: Option<&'a [u8]>,
        /// Whether the peer held it when the watch was declared, or declared it after.
        phase: DeclPhase,
    },
    /// The peer retracted the entity it had declared under `id`.
    Undeclared {
        /// The id of the declaration retracted.
        id: u64,
        /// The key expression the retracted declaration was declared on, as the peer's table of
        /// what it declared held it; empty where the engine keeps no such table (a peer's tokens),
        /// since the wire's retraction names no key.
        keyexpr: &'a str,
        /// As [`DeclWatchEvent::Declared`]'s.
        peer: Option<&'a [u8]>,
    },
    /// The peer has sent every declaration it held when the link came up; what follows is live.
    /// Told once for each establishment of a link, and only in a build with
    /// `declarations-synced-event`.
    Synced {
        /// As [`DeclWatchEvent::Declared`]'s.
        peer: Option<&'a [u8]>,
    },
    /// The watch does not know all the peers hold: told ahead of the watch's next event, so a
    /// program that keeps a picture of it knows it is not whole. Names no peer, as what is missing
    /// may be of more than one.
    Lost {
        /// How many events the watch lost since it was last told; with `initial`, at least how many
        /// declarations the peers hold that the engine does not.
        count: u64,
        /// Whether the watch's catch-up ended and the engine's tables miss declarations of the
        /// peers', on whatever key: a watch declared again is told the same. Else the engine had no
        /// room to hold events the watch was owed, whose declarations a watch declared again is told
        /// where the tables hold them, or none in its tables for a declaration the watch would have
        /// been told.
        initial: bool,
    },
}

impl<'a> DeclWatchEvent<'a> {
    /// The bytes of the peer's zenoh id, when the event names one.
    pub fn peer(&self) -> Option<&'a [u8]> {
        match *self {
            Self::Declared { peer, .. } | Self::Undeclared { peer, .. } | Self::Synced { peer } => {
                peer
            }
            Self::Lost { .. } => None,
        }
    }

    /// The peer's zenoh id as a value that is one: `None` when the event names no peer, and when
    /// the bytes it names are not a zenoh id (none, more than sixteen, or all zero), which a
    /// handshake that completed never gave.
    pub fn peer_zid(&self) -> Option<SessionZid> {
        self.peer().and_then(|bytes| SessionZid::new(bytes).ok())
    }

    /// The id of the declaration the event is about; `None` for [`DeclWatchEvent::Synced`] and
    /// [`DeclWatchEvent::Lost`], which are about none.
    pub fn declaration_id(&self) -> Option<u64> {
        match *self {
            Self::Declared { id, .. } | Self::Undeclared { id, .. } => Some(id),
            Self::Synced { .. } | Self::Lost { .. } => None,
        }
    }

    /// What a [`DeclWatchEvent::Lost`] counts; `None` for the others.
    pub fn lost(&self) -> Option<u64> {
        match *self {
            Self::Lost { count, .. } => Some(count),
            Self::Declared { .. } | Self::Undeclared { .. } | Self::Synced { .. } => None,
        }
    }

    /// The key expression of a [`DeclWatchEvent::Declared`], and of the declaration a
    /// [`DeclWatchEvent::Undeclared`] retracts where the engine knows it; `None` for the others.
    pub fn keyexpr(&self) -> Option<&'a str> {
        match *self {
            Self::Declared { keyexpr, .. } => Some(keyexpr),
            Self::Undeclared { keyexpr, .. } => (!keyexpr.is_empty()).then_some(keyexpr),
            Self::Synced { .. } | Self::Lost { .. } => None,
        }
    }

    /// When the event's declaration was made against the watch: a declaration's phase, every
    /// retraction and sync live, and what the tables missed as the catch-up ended initial; `None`
    /// for any other loss, which may span both.
    pub fn phase(&self) -> Option<DeclPhase> {
        match *self {
            Self::Declared { phase, .. } => Some(phase),
            Self::Undeclared { .. } | Self::Synced { .. } => Some(DeclPhase::Live),
            Self::Lost { initial, .. } => initial.then_some(DeclPhase::Initial),
        }
    }
}

/// What a watch is narrowed to beyond its kind of entity: the key a declaration must intersect to
/// be told, `None` for every key. A retraction is
/// judged by the key its declaration was made on, so a watch is told the retraction of every
/// declaration it was told.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct DeclWatchKey<'k> {
    /// The key expression, or `None` for every key.
    pub keyexpr: Option<&'k str>,
}

impl DeclWatchKey<'_> {
    /// Whether a declaration or a retraction on `keyexpr` is told under this key: every one
    /// with no key; else one whose key intersects it, never one whose key is unknown (empty).
    pub fn admits(&self, keyexpr: &str) -> bool {
        self.admits_by(keyexpr, crate::keyexpr_match::keyexpr_intersects)
    }

    /// [`Self::admits`] for a watch that keeps what its key's text is, `facts`: a declaration on the
    /// very key is told with neither text walked.
    pub fn admits_known(&self, facts: crate::keyexpr_match::KeyFacts, keyexpr: &str) -> bool {
        self.admits_by(keyexpr, |watched, keyexpr| {
            crate::keyexpr_match::keyexpr_intersects_known(watched, facts, keyexpr)
        })
    }

    /// Whether `keyexpr` is told under this key, `meets` telling whether two keys intersect.
    fn admits_by(&self, keyexpr: &str, meets: impl FnOnce(&str, &str) -> bool) -> bool {
        self.keyexpr
            .is_none_or(|watched| !keyexpr.is_empty() && meets(watched, keyexpr))
    }

    /// Whether `event` is told under this key: a declaration or a retraction as its key is
    /// admitted ([`Self::admits`]); a sync and a loss, which name no declaration, always.
    pub fn tells(&self, event: &DeclWatchEvent<'_>) -> bool {
        match *event {
            DeclWatchEvent::Declared { keyexpr, .. }
            | DeclWatchEvent::Undeclared { keyexpr, .. } => self.admits(keyexpr),
            DeclWatchEvent::Synced { .. } | DeclWatchEvent::Lost { .. } => true,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PEER: [u8; 3] = [0xa1, 0x00, 0x7f];

    /// A watch that keeps its key's facts admits what the key alone admits, a declaration on the
    /// very key without a walk of either text, and no declaration of an unknown key. Turned red by
    /// the two entries of a watch's judge told apart, or a walk of a key equal to the watch's.
    #[test]
    fn a_watch_that_keeps_its_keys_facts_admits_what_its_key_admits() {
        use crate::keyexpr_match::{intersect_walks, KeyFacts};
        for watched in [None, Some("demo/a"), Some("demo/*"), Some("")] {
            let key = DeclWatchKey { keyexpr: watched };
            let facts = KeyFacts::of(watched.unwrap_or_default());
            for told in ["demo/a", "demo/b", "demo/*", "other/a", ""] {
                assert_eq!(
                    key.admits_known(facts, told),
                    key.admits(told),
                    "{watched:?} of {told:?}"
                );
            }
        }
        for own in ["demo/a", "demo/*"] {
            let key = DeclWatchKey { keyexpr: Some(own) };
            let facts = KeyFacts::of(own);
            let start = intersect_walks();
            assert!(key.admits_known(facts, own));
            assert_eq!(intersect_walks(), start, "{own} told of itself");
        }
    }

    #[test]
    fn each_event_answers_its_own_parts_and_none_of_the_others() {
        let declared = DeclWatchEvent::Declared {
            id: 9,
            keyexpr: "demo/watch/a",
            peer: Some(&PEER),
            phase: DeclPhase::Initial,
        };
        assert_eq!(declared.declaration_id(), Some(9));
        assert_eq!(declared.keyexpr(), Some("demo/watch/a"));
        assert_eq!(declared.peer(), Some(&PEER[..]));
        assert_eq!(declared.phase(), Some(DeclPhase::Initial));

        let undeclared = DeclWatchEvent::Undeclared {
            id: 9,
            keyexpr: "demo/watch/a",
            peer: None,
        };
        assert_eq!(undeclared.declaration_id(), Some(9));
        assert_eq!(undeclared.keyexpr(), Some("demo/watch/a"));
        assert_eq!(undeclared.peer(), None);
        assert_eq!(undeclared.phase(), Some(DeclPhase::Live));
        let unkeyed = DeclWatchEvent::Undeclared {
            id: 9,
            keyexpr: "",
            peer: None,
        };
        assert_eq!(unkeyed.keyexpr(), None, "a key the engine does not know");

        let synced = DeclWatchEvent::Synced { peer: Some(&PEER) };
        assert_eq!(
            synced.declaration_id(),
            None,
            "the sync is about no one declaration"
        );
        assert_eq!(synced.keyexpr(), None);
        assert_eq!(synced.peer(), Some(&PEER[..]));
        assert_eq!(synced.lost(), None);

        let lost = DeclWatchEvent::Lost {
            count: 3,
            initial: false,
        };
        assert_eq!(lost.lost(), Some(3));
        assert_eq!(
            lost.declaration_id(),
            None,
            "a loss is about no one declaration"
        );
        assert_eq!(lost.keyexpr(), None);
        assert_eq!(lost.peer(), None, "a loss names no peer");
        assert_eq!(lost.phase(), None, "a loss may span both phases");
        let missed = DeclWatchEvent::Lost {
            count: 2,
            initial: true,
        };
        assert_eq!(
            (missed.lost(), missed.phase()),
            (Some(2), Some(DeclPhase::Initial)),
            "what the tables missed as the catch-up ended"
        );
        assert_eq!(synced.phase(), Some(DeclPhase::Live));
        assert_eq!(declared.lost(), None);
    }

    /// A watch with no key admits every key; one with a key admits a key that intersects it and
    /// no other, and never a key the engine does not know. What intersects is the build's
    /// matcher's answer: `*` and `**` are wildcards only where their features are on and literal
    /// chunks elsewhere, as zenoh-pico built without them reads them. Turned red by a key
    /// compared for equality (`demo/*` admits `demo/a` where `*` is a wildcard), a wildcard
    /// read where the build has none, or an unknown key admitted.
    #[test]
    fn a_watch_key_admits_what_intersects_it() {
        let every = DeclWatchKey::default();
        assert!(every.admits("demo/a"));
        assert!(every.admits(""), "no key, nothing judged");
        let narrowed = DeclWatchKey {
            keyexpr: Some("demo/*"),
        };
        assert_eq!(
            narrowed.admits("demo/a"),
            cfg!(feature = "keyexpr-wildcard-single"),
            "`*` takes a chunk only where it is a wildcard"
        );
        assert!(
            narrowed.admits("demo/*"),
            "the watch's own key, in every build"
        );
        if cfg!(all(
            feature = "keyexpr-wildcard-single",
            feature = "keyexpr-wildcard-double"
        )) {
            assert!(narrowed.admits("demo/**"), "a pattern that intersects");
        }
        if cfg!(not(any(
            feature = "keyexpr-wildcard-single",
            feature = "keyexpr-wildcard-double"
        ))) {
            assert!(
                !narrowed.admits("demo/**"),
                "two literal chunks that differ"
            );
        }
        assert!(!narrowed.admits("other/a"));
        assert!(!narrowed.admits(""), "an unknown key is not admitted");
        let unkeyed = DeclWatchEvent::Undeclared {
            id: 1,
            keyexpr: "",
            peer: None,
        };
        assert!(every.tells(&unkeyed));
        assert!(!narrowed.tells(&unkeyed), "a retraction it cannot judge");
        assert!(narrowed.tells(&DeclWatchEvent::Synced { peer: None }));
        assert!(narrowed.tells(&DeclWatchEvent::Lost {
            count: 2,
            initial: true,
        }));
        assert!(!narrowed.tells(&DeclWatchEvent::Declared {
            id: 1,
            keyexpr: "other/a",
            peer: None,
            phase: DeclPhase::Live,
        }));
    }

    #[test]
    fn a_peer_is_a_zid_only_when_its_bytes_are_one() {
        let named = DeclWatchEvent::Synced { peer: Some(&PEER) };
        let zid = named
            .peer_zid()
            .expect("three bytes, not all zero, are a zid");
        assert_eq!(&*zid, &PEER[..]);
        assert_eq!(&zid.to_padded()[..3], &PEER[..]);
        assert!(zid.to_padded()[3..].iter().all(|b| *b == 0));

        assert_eq!(DeclWatchEvent::Synced { peer: None }.peer_zid(), None);
        let refused: [&[u8]; 3] = [&[], &[0, 0], &[1; 17]];
        for bytes in refused {
            assert_eq!(
                DeclWatchEvent::Synced { peer: Some(bytes) }.peer_zid(),
                None,
                "{bytes:?} is no zid"
            );
        }
    }
}
