// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! Where an open reads its config to: the session's limits and its engine's config are written once,
//! where the session keeps them, and are never values of a frame the open runs under.
//!
//! That place is in the session's block, whose size the open knows only once the config is read. So
//! a build that lays its regions out when it is compiled takes the block first
//! ([`Session::take_ahead`](crate::Session::take_ahead)), of the size the region of the kind of
//! session the config seems to open asks, and reads the config into it. The guess decides nothing:
//! the assembly counts the session's block from the config as ever, and lies in the one taken where
//! it is the same. Where it is not, the assembly takes its own, the values are moved there, and the
//! first goes back. An open refused at any step gives it back as it ends.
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
    pub(crate) none: core::convert::Infallible,
}

#[cfg(wz_open_ahead)]
impl OpenAhead {
    /// Where the open reads its config to: in the block.
    pub fn places(&mut self) -> ReadPlaces<'_> {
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

    /// Whether a session was assembled in the block: the size its caller guessed was the
    /// session's.
    pub fn holds_session(&self) -> bool {
        self.block.holds_image()
    }
}

#[cfg(not(wz_open_ahead))]
impl OpenAhead {
    /// Where the open reads its config to.
    pub fn places(&mut self) -> ReadPlaces<'_> {
        match self.none {}
    }

    /// Whether a session was assembled in the block.
    pub fn holds_session(&self) -> bool {
        match self.none {}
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
