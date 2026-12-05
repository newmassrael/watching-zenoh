// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The declaration watch: a C program told what the peers of its session declare and retract.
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
//! declared, as [`DeclWatchEvent::Declared`] events ahead of every live event of that link, then
//! what the peers declare from then on, on every link the session holds and every link that comes
//! up later. Each declaration is told once, or, when the engine had no room to hold the events a
//! watch is owed, the watch is told how many it lost ([`DeclWatchEvent::Lost`]) ahead of its next
//! event. A watch of tokens hears only what comes after it: the
//! tokio engine keeps no table of the tokens a peer holds. A watch declared after a peer finished
//! its initial declarations is not told [`DeclWatchEvent::Synced`] for that link. A link that is
//! lost tells no undeclaration for what its peer
//! held: the declarations went with the link, and the next establishment is told from its start.
//! The members of a multicast group are not watched: a group carries no declaration of a peer
//! that the session's links hold.
//!
//! The port holds the vocabulary both sides name: the event an engine hands a watch and the sink
//! an ABI hands the engine. Whether an engine watches at all is the engine's
//! ([`crate::SessionEngine::declare_decl_watch`]); one that does not refuses as every declaration
//! of the port does ([`crate::Refusal`]).

use alloc::sync::Arc;

use wz_session_core::session_zid::SessionZid;

use crate::{CCall, CDrop, LetGo, PlainCallback};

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
    /// The engine had no room to hold events the watch was owed, and dropped them: told ahead of
    /// the watch's next event, so a program that keeps a picture of what the peers hold knows it
    /// is no longer whole. Names no peer, as the events lost may be of more than one.
    Lost {
        /// How many events the watch lost since it was last told.
        count: u64,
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

    /// How many events a [`DeclWatchEvent::Lost`] counts; `None` for the others.
    pub fn lost(&self) -> Option<u64> {
        match *self {
            Self::Lost { count } => Some(count),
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

    /// When the event's declaration was made against the watch: a declaration's phase, and every
    /// retraction and sync live; `None` for a loss, which may span both.
    pub fn phase(&self) -> Option<DeclPhase> {
        match *self {
            Self::Declared { phase, .. } => Some(phase),
            Self::Undeclared { .. } | Self::Synced { .. } => Some(DeclPhase::Live),
            Self::Lost { .. } => None,
        }
    }
}

/// What a watch is narrowed to beyond its kind of entity: the key a declaration must intersect to
/// be told, `None` for every key ([`crate::SessionEngine::declare_decl_watch`]). A retraction is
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
        match self.keyexpr {
            None => true,
            Some(watched) => {
                !keyexpr.is_empty()
                    && wz_session_core::keyexpr_match::keyexpr_intersects(watched, keyexpr)
            }
        }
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

/// What a watch is told through: one sink for the whole watch, which an engine hands every event
/// of every link to.
///
/// An engine calls it where it hands out the session's callbacks and never under a lock of its
/// own, so the sink may call back into the session. With more than one link the calls may come
/// from more than one thread; an ABI that hands the events to a program serialises them itself.
/// The engine lets go of it when the watch is undeclared or the session is closed, after any call
/// in flight has returned: its drop is the program's, and runs once.
pub enum DeclWatchSink {
    /// A closure given as plain functions over one context, held in the engine's row with no
    /// heap: a C program's as its ABI hands it over ([`Self::c`]), or a Rust function's
    /// ([`Self::raw`]), as a matching listener's ([`crate::MatchingSink::Plain`]).
    Plain(PlainCallback<DeclWatchMarshal>),
    /// A Rust program's closure, shared ([`Self::shared`]).
    Shared(Arc<dyn Fn(DeclWatchEvent<'_>) + Send + Sync>),
}

/// How a plain watch callback is called ([`PlainCallback`]), as a matching listener's
/// ([`crate::MatchingMarshal`]): with the function it holds, its context and the event, lent for
/// the call.
pub type DeclWatchMarshal =
    unsafe fn(call: CCall, context: *mut core::ffi::c_void, event: &DeclWatchEvent<'_>);

/// A watch callback given as a Rust function over its context ([`DeclWatchSink::raw`]).
type RawDeclWatchFn = unsafe fn(context: *mut core::ffi::c_void, event: &DeclWatchEvent<'_>);

/// The marshal of a watch closure given no function: it calls nothing.
fn no_decl_watch_call(_call: CCall, _context: *mut core::ffi::c_void, _event: &DeclWatchEvent<'_>) {
}

/// The marshal of a watch callback given as a Rust function ([`DeclWatchSink::raw`]).
///
/// # Safety
/// `call` is a `RawDeclWatchFn` `DeclWatchSink::raw` erased, and that constructor's contract
/// holds for this call.
unsafe fn raw_decl_watch_call(
    call: CCall,
    context: *mut core::ffi::c_void,
    event: &DeclWatchEvent<'_>,
) {
    // SAFETY: the caller's: `call` was erased from this type, and is called only as it.
    let call = unsafe { core::mem::transmute::<CCall, RawDeclWatchFn>(call) };
    // SAFETY: the caller's.
    unsafe { call(context, event) };
}

// SAFETY: a plain callback is made only by `DeclWatchSink::raw` and `DeclWatchSink::c`, whose
// callers promise what the marker traits ask of it; the shared one is `Send + Sync` itself.
unsafe impl Send for DeclWatchSink {}
// SAFETY: as `Send`.
unsafe impl Sync for DeclWatchSink {}

impl DeclWatchSink {
    /// A closure given as a Rust function: `call` with `context` for each event, and `drop` with
    /// `context` once, when the engine lets it go.
    ///
    /// # Safety
    /// `call` is safe to make with `context` from any thread the engine hands events on, through
    /// a shared borrow, for as long as the sink is held, and `drop` with `context` once, after
    /// the last call.
    pub unsafe fn raw(
        call: unsafe fn(context: *mut core::ffi::c_void, event: &DeclWatchEvent<'_>),
        context: *mut core::ffi::c_void,
        drop: Option<unsafe fn(context: *mut core::ffi::c_void)>,
    ) -> Self {
        // SAFETY: two function pointers of one size; `raw_decl_watch_call` alone calls it, as the
        // type it is erased from here.
        let call = unsafe { core::mem::transmute::<RawDeclWatchFn, CCall>(call) };
        Self::Plain(PlainCallback::<DeclWatchMarshal> {
            marshal: raw_decl_watch_call,
            call,
            context,
            drop: None,
            then: drop.map(|run| LetGo { run, at: context }),
        })
    }

    /// A C program's closure as its ABI holds it: `marshal(call, context, event)` for each event
    /// while `call` is given, `drop(context)` once when the engine lets it go, and `then` after
    /// that drop. The engine owns the closure's life: it lets it go once its last call has
    /// returned, and an undeclaration waits for that, as a matching listener's does.
    ///
    /// # Safety
    /// As [`crate::SubscriberSink::c`]'s.
    pub unsafe fn c(
        marshal: DeclWatchMarshal,
        call: Option<CCall>,
        context: *mut core::ffi::c_void,
        drop: Option<CDrop>,
        then: Option<LetGo>,
    ) -> Self {
        Self::Plain(PlainCallback::<DeclWatchMarshal>::new(
            marshal,
            no_decl_watch_call,
            call,
            context,
            drop,
            then,
        ))
    }

    /// A Rust program's closure, shared.
    pub fn shared(call: impl Fn(DeclWatchEvent<'_>) + Send + Sync + 'static) -> Self {
        Self::Shared(Arc::new(call))
    }

    /// Hand `event` to the callback.
    pub fn call(&self, event: DeclWatchEvent<'_>) {
        match self {
            // SAFETY: the constructor's contract: the call may be made from here, now.
            Self::Plain(plain) => unsafe { (plain.marshal)(plain.call, plain.context, &event) },
            Self::Shared(call) => call(event),
        }
    }
}

/// The id of one declaration watch on one session, which its row carries
/// ([`crate::EntityRow::of_decl_watch`]).
pub type DeclWatchId = u64;

#[cfg(test)]
mod tests {
    use super::*;
    use core::sync::atomic::{AtomicUsize, Ordering};

    /// Counts a call in the first counter of the context, which the test's event names.
    unsafe fn count_call(context: *mut core::ffi::c_void, event: &DeclWatchEvent<'_>) {
        // SAFETY: the test hands two counters as the context.
        let counts = unsafe { &*context.cast::<[AtomicUsize; 2]>() };
        if event.declaration_id() == Some(5) {
            counts[0].fetch_add(1, Ordering::SeqCst);
        }
    }

    /// Counts a drop in the second counter of the context.
    unsafe fn count_drop(context: *mut core::ffi::c_void) {
        // SAFETY: as `count_call`.
        let counts = unsafe { &*context.cast::<[AtomicUsize; 2]>() };
        counts[1].fetch_add(1, Ordering::SeqCst);
    }

    #[test]
    fn a_raw_sink_calls_its_function_and_drops_its_context_once() {
        let counts = [AtomicUsize::new(0), AtomicUsize::new(0)];
        let context = (&counts as *const [AtomicUsize; 2]).cast_mut().cast();
        // SAFETY: the counters outlive the sink, and both functions only count.
        let sink = unsafe { DeclWatchSink::raw(count_call, context, Some(count_drop)) };
        sink.call(DeclWatchEvent::Undeclared {
            id: 5,
            keyexpr: "",
            peer: None,
        });
        sink.call(DeclWatchEvent::Undeclared {
            id: 5,
            keyexpr: "",
            peer: None,
        });
        assert_eq!(counts[1].load(Ordering::SeqCst), 0, "held, not let go of");
        drop(sink);
        assert_eq!(counts[0].load(Ordering::SeqCst), 2, "each call reached it");
        assert_eq!(counts[1].load(Ordering::SeqCst), 1, "let go of once");
    }

    /// The ids each call of `marshal_into` saw, through the context the test hands.
    unsafe fn marshal_into(
        call: CCall,
        context: *mut core::ffi::c_void,
        event: &DeclWatchEvent<'_>,
    ) {
        // The id is handed as the argument's address, which the test's call reads as a number.
        let id = event.declaration_id().unwrap_or(0) as usize as *const core::ffi::c_void;
        // SAFETY: the test's call reads its argument as a number, never through it.
        unsafe { call(id, context) };
    }

    /// A C program's call: counts the id it is handed in the first counter of its context.
    unsafe extern "C" fn sum_ids(id: *const core::ffi::c_void, context: *mut core::ffi::c_void) {
        // SAFETY: as `count_call`.
        let counts = unsafe { &*context.cast::<[AtomicUsize; 2]>() };
        counts[0].fetch_add(id as usize, Ordering::SeqCst);
    }

    /// A C program's drop: counts in the second counter.
    unsafe extern "C" fn c_drop(context: *mut core::ffi::c_void) {
        // SAFETY: as `count_drop`.
        unsafe { count_drop(context) };
    }

    /// A C program's closure is called through the marshal it is held with, and let go of once,
    /// its drop and then what was held with it; one given no call is called never, its drop all
    /// the same. Turned red by a marshal skipped, a drop run twice or not at all, or a closure
    /// with no call that is called.
    #[test]
    fn a_c_sink_calls_through_its_marshal_and_lets_go_once() {
        let counts = [AtomicUsize::new(0), AtomicUsize::new(0)];
        let context = (&counts as *const [AtomicUsize; 2]).cast_mut().cast();
        let then = AtomicUsize::new(0);
        unsafe fn then_ran(at: *mut core::ffi::c_void) {
            // SAFETY: the test hands the counter.
            unsafe { &*at.cast::<AtomicUsize>() }.fetch_add(1, Ordering::SeqCst);
        }
        // SAFETY: the counters outlive the sinks, and every function only counts.
        let (sink, silent) = unsafe {
            (
                DeclWatchSink::c(
                    marshal_into,
                    Some(sum_ids),
                    context,
                    Some(c_drop),
                    Some(LetGo::new(
                        then_ran,
                        (&then as *const AtomicUsize).cast_mut().cast(),
                    )),
                ),
                DeclWatchSink::c(marshal_into, None, context, Some(c_drop), None),
            )
        };
        for id in [3, 4] {
            let event = DeclWatchEvent::Undeclared {
                id,
                keyexpr: "",
                peer: None,
            };
            sink.call(event);
            silent.call(event);
        }
        assert_eq!(counts[0].load(Ordering::SeqCst), 7, "each call, once each");
        assert_eq!(counts[1].load(Ordering::SeqCst), 0, "held, not let go of");
        drop(sink);
        assert_eq!(counts[1].load(Ordering::SeqCst), 1, "its drop, once");
        assert_eq!(then.load(Ordering::SeqCst), 1, "and what was held with it");
        drop(silent);
        assert_eq!(
            counts[1].load(Ordering::SeqCst),
            2,
            "a closure of no call drops"
        );
        assert_eq!(counts[0].load(Ordering::SeqCst), 7, "and was never called");
    }

    #[test]
    fn a_shared_sink_is_let_go_of_with_its_last_reference() {
        let token = Arc::new(());
        let held = Arc::clone(&token);
        let sink = DeclWatchSink::shared(move |_event: DeclWatchEvent<'_>| {
            let _ = &held;
        });
        sink.call(DeclWatchEvent::Synced { peer: None });
        assert_eq!(Arc::strong_count(&token), 2);
        drop(sink);
        assert_eq!(Arc::strong_count(&token), 1);
    }

    const PEER: [u8; 3] = [0xa1, 0x00, 0x7f];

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

        let lost = DeclWatchEvent::Lost { count: 3 };
        assert_eq!(lost.lost(), Some(3));
        assert_eq!(
            lost.declaration_id(),
            None,
            "a loss is about no one declaration"
        );
        assert_eq!(lost.keyexpr(), None);
        assert_eq!(lost.peer(), None, "a loss names no peer");
        assert_eq!(lost.phase(), None, "a loss may span both phases");
        assert_eq!(synced.phase(), Some(DeclPhase::Live));
        assert_eq!(declared.lost(), None);
    }

    /// A watch with no key admits every key; one with a key admits a key that intersects it and
    /// no other, and never a key the engine does not know. Turned red by a key compared for
    /// equality (`demo/*` admits `demo/a`) or an unknown key admitted.
    #[test]
    fn a_watch_key_admits_what_intersects_it() {
        let every = DeclWatchKey::default();
        assert!(every.admits("demo/a"));
        assert!(every.admits(""), "no key, nothing judged");
        let narrowed = DeclWatchKey {
            keyexpr: Some("demo/*"),
        };
        assert!(narrowed.admits("demo/a"));
        assert!(narrowed.admits("demo/**"), "a pattern that intersects");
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
        assert!(narrowed.tells(&DeclWatchEvent::Lost { count: 2 }));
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
