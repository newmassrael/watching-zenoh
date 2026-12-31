// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What the program lets go of from inside a call one of its session's links makes into it
//! ([`Shut::InCall`]): a door that lets go can neither wait for the session's locks there, which the
//! frame below holds, nor refuse, as its caller's handle is gone either way. It is left here, and the
//! session's next read does it before it waits ([`Session::do_left`]), as a delivery of its own, so
//! what it waits for and what it calls are what a callback's own let-go would.
//!
//! What is left lies in memory taken when the first of it is, so a session whose program lets go of
//! nothing there holds none. Where that memory is refused, what was to be left stays the session's
//! until its close, which lets go of everything it holds.

use core::ffi::c_void;
use core::ptr::NonNull;
use core::sync::atomic::{AtomicPtr, Ordering};

use wz_capi_port::EngineCallbacks;
use wz_runtime_coop::session_drive::LinkWaits;
use wz_runtime_coop::ClockSource;

use super::{lock, CoopLinks, DeclaredRow, Session, StandingWord};
#[allow(unused_imports)]
use crate::prelude::*;

/// A place of the ABI's own a door gives back ([`Session::give_back_place`]): the two addresses its
/// giving back reads.
pub type LeftPlace = (NonNull<c_void>, NonNull<c_void>);

/// One thing the program let go of, named as the door that lets it go was handed it.
pub(super) enum LetGoLater<Abi: EngineCallbacks> {
    /// A row of the tables, and the word it was named by where one was.
    Row(DeclaredRow, Option<u64>),
    /// A declaration watch.
    #[cfg(any(
        feature = "remote-declaration-watch",
        feature = "declarations-synced-event"
    ))]
    DeclWatch(wz_session_core::decl_watch::DeclWatchId),
    /// A watcher of the faces.
    #[cfg(feature = "connectivity")]
    Faces(u64),
    /// One get.
    #[cfg(feature = "query")]
    Get(wz_session_core::session_tables::PendingGetHandle),
    /// Every get of one owner.
    #[cfg(feature = "query")]
    Gets(wz_capi_port::GetsOwner),
    /// What holds a query the router handed: the end of its answer is the router's to send.
    #[cfg(all(feature = "router", feature = "queryable"))]
    Routed(wz_session_core::wire_id::RequestId, super::query::Release),
    /// A periodic job.
    #[cfg(feature = "ticker")]
    Ticker(wz_capi_port::TickerId),
    /// A place of the ABI's own, by its two addresses, and what gives it back.
    // Atomic pointers alone cross threads by their type: each is written once, here, and read once,
    // by the thread that steps the session.
    Place(
        AtomicPtr<c_void>,
        AtomicPtr<c_void>,
        fn(&mut Abi::Places, LeftPlace),
    ),
}

impl<Abi: EngineCallbacks> LetGoLater<Abi> {
    /// `place`, given back by `give_back`.
    pub(super) fn place((at, by): LeftPlace, give_back: fn(&mut Abi::Places, LeftPlace)) -> Self {
        Self::Place(
            AtomicPtr::new(at.as_ptr()),
            AtomicPtr::new(by.as_ptr()),
            give_back,
        )
    }
}

impl<L: CoopLinks + 'static, C: ClockSource + Clone + 'static, Abi: EngineCallbacks>
    Session<L, C, Abi>
{
    /// Leave `left` to the session's next read where the calling thread is inside a call its links
    /// make into the program, and answer whether it is.
    #[inline(always)]
    pub(super) fn leaves(&self, left: LetGoLater<Abi>) -> bool {
        let inside = self.is_in_program_call();
        if inside {
            self.leave(left);
        }
        inside
    }

    /// [`Self::leaves`] of a thread inside such a call.
    #[cold]
    #[inline(never)]
    fn leave(&self, left: LetGoLater<Abi>) {
        {
            // Refused memory: what was to be left stays the session's until its close.
            if !lock(&self.let_go_later).leave(left) {
                return;
            }
        }
        self.rooms
            .waits()
            .between_calls(&mut |still| self.standing.0.leave(still));
        #[cfg(any(feature = "listen", feature = "group"))]
        self.look_moved();
        #[cfg(feature = "threads")]
        if let Some(waker) = &self.reader_wake {
            waker.wake_by_ref();
        }
    }

    /// Whether something was left ([`Self::leaves`]) that no read did yet.
    #[inline(always)]
    pub(super) fn has_left(&self) -> bool {
        StandingWord::left(self.standing.0.load(Ordering::Acquire))
    }

    /// Do what was left ([`Self::leaves`]), in the order it was, by the reader before it waits. Each
    /// is let go of as from a callback: no call of it on another thread is waited for.
    #[cold]
    #[inline(never)]
    pub(super) fn do_left(&self) {
        self.rooms
            .waits()
            .between_calls(&mut |still| self.standing.0.take_left(still));
        let left = lock(&self.let_go_later).take();
        self.deliveries.within_apart(|| {
            for one in left {
                match one {
                    LetGoLater::Row(row, word) => {
                        let _ = self.undeclare_row_as::<false>(
                            row,
                            word,
                            #[cfg(feature = "liveliness-to-self")]
                            None,
                        );
                    }
                    #[cfg(any(
                        feature = "remote-declaration-watch",
                        feature = "declarations-synced-event"
                    ))]
                    LetGoLater::DeclWatch(id) => {
                        let _ = self.undeclare_decl_watch::<false>(id);
                    }
                    #[cfg(feature = "connectivity")]
                    LetGoLater::Faces(id) => {
                        let _ = self.unwatch_faces(id);
                    }
                    #[cfg(feature = "query")]
                    LetGoLater::Get(get) => self.cancel_get(get),
                    #[cfg(feature = "query")]
                    LetGoLater::Gets(owner) => self.cancel_gets_of(owner, false),
                    #[cfg(all(feature = "router", feature = "queryable"))]
                    LetGoLater::Routed(rid, release) => self.end_routed(rid, release),
                    #[cfg(feature = "ticker")]
                    LetGoLater::Ticker(id) => self.stop_ticker(id),
                    LetGoLater::Place(at, by, give_back) => {
                        let place =
                            NonNull::new(at.into_inner()).zip(NonNull::new(by.into_inner()));
                        if let Some(place) = place {
                            give_back(&mut self.lock_called().0.holds.places, place);
                        }
                    }
                }
            }
        });
    }
}
