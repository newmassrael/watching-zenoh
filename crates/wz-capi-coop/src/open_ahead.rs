// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! Where an open reads its config to: the session's limits and its engine's config are written once,
//! where the session keeps them, and are never values of a frame the open runs under.
//!
//! That place is in the session's block, whose size the open knows only once the config is read. So
//! a build that lays its regions out when it is compiled takes the block first
//! ([`Session::take_ahead`](crate::Session::take_ahead)), of the size the region of the kind of
//! session the config seems to open asks, and reads the config into it ([`read_into`]). The guess
//! decides nothing: the assembly counts the session's block from the config as ever, and lies in the
//! one taken where it is the same. Where it is not, the assembly takes none, the one taken goes back,
//! and the config is read again apart, so no open holds two blocks at once. An open refused at any
//! step gives its block back as it ends.
//!
//! Only a memory of pages is asked so (`ArenaMemory::takes_ahead`). An open over any other, or
//! handed no block, reads its config in its caller's frame ([`ReadPlaces::apart`]) and asks its
//! memory once.

use core::mem::MaybeUninit;

use wz_session_core::limits::SessionLimits;

use crate::engine::CoopConfig;
#[cfg(wz_open_ahead)]
use crate::image::AheadBlock;

/// What an open under the limits a region was laid out under takes past its arena
/// (`Session::ahead_rows`), counted when the build is compiled.
#[derive(Clone, Copy)]
pub struct AheadRows {
    /// The bytes of the rows and the keys' blocks after the arena.
    #[cfg(wz_open_ahead)]
    pub(crate) past: usize,
    /// Whether the open commits some of them later.
    #[cfg(all(wz_open_ahead, wz_rows_late))]
    pub(crate) late: bool,
    /// A build that takes no block ahead has no value of this.
    #[cfg(not(wz_open_ahead))]
    _none: core::convert::Infallible,
}

/// The session's block taken before its config is read (`Session::take_ahead`): it stands until the
/// open is over, whether the session lies in it or not, so it is held by a frame under which the
/// whole open runs.
pub struct OpenAhead {
    #[cfg(wz_open_ahead)]
    pub(crate) block: AheadBlock,
    /// The places of the engine's limits and config in the block, each valid for writes of one and
    /// reached by nothing else before the session is assembled in it.
    #[cfg(wz_open_ahead)]
    pub(crate) limits: core::ptr::NonNull<SessionLimits>,
    #[cfg(wz_open_ahead)]
    pub(crate) config: core::ptr::NonNull<CoopConfig>,
    /// A build that takes no block ahead has no value of this.
    #[cfg(not(wz_open_ahead))]
    _none: core::convert::Infallible,
}

#[cfg(wz_open_ahead)]
impl OpenAhead {
    /// Where the open reads its config to: in the block.
    pub(crate) fn places(&mut self) -> ReadPlaces<'_> {
        // SAFETY: the two places lie apart in the block, aligned for their types, and the borrow of
        // the block hands them out once for as long as they are used; the block stands past it.
        unsafe {
            ReadPlaces {
                limits: self.limits.cast().as_mut(),
                config: self.config.cast().as_mut(),
                ahead: Some(AheadRef(&self.block)),
            }
        }
    }

    /// Whether a session was refused the block for asking another: the size its caller guessed was
    /// not the session's.
    fn asked_another(&self) -> bool {
        self.block.asked_another()
    }
}

/// The block the config of an [`OpenInput`](crate::open_source::OpenInput) was read into, which the
/// session is assembled in where it is the one its config asks.
#[derive(Clone, Copy)]
pub struct AheadRef<'a>(
    #[cfg(wz_open_ahead)] pub(crate) &'a AheadBlock,
    #[cfg(not(wz_open_ahead))] core::convert::Infallible,
    #[cfg(not(wz_open_ahead))] core::marker::PhantomData<&'a ()>,
);

/// Where an open writes what it reads of its config, neither written yet.
pub struct ReadPlaces<'a> {
    /// The limits the session runs under.
    pub limits: &'a mut MaybeUninit<SessionLimits>,
    /// The engine's config.
    pub config: &'a mut MaybeUninit<CoopConfig>,
    /// The block both lie in, which the open's input names; none where they lie apart from it.
    pub ahead: Option<AheadRef<'a>>,
}

impl<'a> ReadPlaces<'a> {
    /// Places of the caller's own, whose values the assembly moves into the session.
    #[inline(always)]
    pub fn apart(
        limits: &'a mut MaybeUninit<SessionLimits>,
        config: &'a mut MaybeUninit<CoopConfig>,
    ) -> Self {
        Self {
            limits,
            config,
            ahead: None,
        }
    }
}

/// What `place` answers of a config it reads to the places it is handed and assembles a session of:
/// those of `ahead`, or places of a frame apart where no block was taken. A session that asks another
/// block than `ahead` is refused by its assembly, having taken nothing; `ahead` then goes back, and
/// `place` is called again with the places apart, so it may act on nothing an open refused for want of
/// memory would leave.
#[inline(always)]
pub fn read_into<T>(
    ahead: &mut Option<OpenAhead>,
    mut place: impl FnMut(ReadPlaces<'_>) -> T,
) -> T {
    #[cfg(wz_open_ahead)]
    if let Some(taken) = ahead {
        let placed = place(taken.places());
        if !taken.asked_another() {
            return placed;
        }
        *ahead = None;
    }
    #[cfg(not(wz_open_ahead))]
    let _ = ahead;
    read_apart(&mut place)
}

/// [`read_into`] of no block, whose places are this frame's: out of line beside the read into a block,
/// whose caller's frame would hold them otherwise.
#[cfg_attr(wz_open_ahead, inline(never))]
#[cfg_attr(not(wz_open_ahead), inline(always))]
fn read_apart<T>(place: &mut impl FnMut(ReadPlaces<'_>) -> T) -> T {
    let mut limits = MaybeUninit::uninit();
    let mut config = MaybeUninit::uninit();
    place(ReadPlaces::apart(&mut limits, &mut config))
}

#[cfg(all(test, feature = "std", wz_open_ahead))]
mod tests {
    use super::*;
    use crate::tests::client_config;
    use crate::tests::region::{taken_ahead, Paged};

    /// What is read into a block taken ahead stands there for the next that asks its places, and a
    /// read with no block has places of its own, which name none. Turned red by places that are
    /// another's at the second ask, or by a read of no block that names one.
    #[test]
    fn what_is_read_into_the_block_stands_there() {
        static PAGES: Paged = Paged::new();
        let mut ahead = Some(taken_ahead(&client_config(), &PAGES));
        let written = read_into(&mut ahead, |places| {
            assert!(places.ahead.is_some());
            let at = (places.limits.as_ptr(), places.config.as_ptr());
            client_config().open_read_to(places, |_| ());
            at
        });
        let read = read_into(&mut ahead, |places| {
            let at = (places.limits.as_ptr(), places.config.as_ptr());
            // SAFETY: both were written by the read above, in a block that stands.
            let (limits, config) = unsafe {
                (
                    places.limits.assume_init_ref(),
                    places.config.assume_init_ref(),
                )
            };
            assert!(*limits == client_config().limits);
            assert_eq!((config.batch_size, config.lease_ms), (1024, 10_000));
            at
        });
        assert_eq!(written, read);
        drop(ahead);
        assert_eq!(PAGES.counts(), (1, 1), "one block, given back once");
        assert!(read_into(&mut None, |places| places.ahead.is_none()));
    }
}
