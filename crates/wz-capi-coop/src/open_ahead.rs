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
//!
//! What the open holds beside the two while it assembles the session, a value of its caller's (the
//! room, `R`), lies in the block too, where the session's first link will read its handshake into,
//! or its group write its Join: nothing reads or writes those bytes before the session opens a link
//! or joins a group, which its assembly does not, and they are zero again before it does. So an
//! open's frame holds none of it, and the block is no longer for it. A build whose links take their
//! buffers elsewhere keeps it in a frame.

use core::marker::PhantomData;
use core::mem::MaybeUninit;
use core::ptr::NonNull;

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
    /// What of the ABI's places the open leaves waiting.
    #[cfg(all(wz_open_ahead, wz_rows_late))]
    pub(crate) places: crate::arena::PlacesWait,
    /// A build that takes no block ahead has no value of this.
    #[cfg(not(wz_open_ahead))]
    _none: core::convert::Infallible,
}

/// The places of an open's limits and of its config, apart and each aligned for its type: addresses, for
/// [`ReadPlaces`]'s reason.
#[derive(Clone, Copy)]
pub(crate) struct SettingsAt {
    pub(crate) limits: NonNull<MaybeUninit<SessionLimits>>,
    pub(crate) config: NonNull<MaybeUninit<CoopConfig>>,
}

/// The session's block taken before its config is read (`Session::take_ahead`): it stands until the
/// open is over, whether the session lies in it or not, so it is held by a frame under which the
/// whole open runs.
pub struct OpenAhead<R> {
    #[cfg(wz_open_ahead)]
    pub(crate) block: AheadBlock,
    /// The places of the engine's limits and config in the block, each valid for writes of one and
    /// reached by nothing else before the session is assembled in it.
    #[cfg(wz_open_ahead)]
    pub(crate) settings: SettingsAt,
    /// The room, in the session's first buffer (`ArenaPlan::first_buffer`), valid and lent as the
    /// places above are.
    #[cfg(all(wz_open_ahead, wz_links_lent))]
    pub(crate) room: core::ptr::NonNull<R>,
    #[cfg(not(all(wz_open_ahead, wz_links_lent)))]
    pub(crate) room: core::marker::PhantomData<R>,
    /// A build that takes no block ahead has no value of this.
    #[cfg(not(wz_open_ahead))]
    _none: core::convert::Infallible,
}

#[cfg(wz_open_ahead)]
impl<R> OpenAhead<R> {
    /// What `place` answers of the places in the block.
    #[inline(always)]
    fn read_in<T>(&mut self, place: &mut impl FnMut(ReadPlaces<'_, R>) -> T) -> T {
        // The two places lie apart in the block, aligned for their types, and the borrow of the
        // block hands them out once for as long as they are used; the block stands past it.
        let settings = self.settings;
        let ahead = Some(AheadRef(&self.block));
        #[cfg(not(wz_links_lent))]
        return read_beside(settings, ahead, place);
        #[cfg(wz_links_lent)]
        {
            let placed = place(ReadPlaces {
                settings,
                // As the two above, apart from both.
                room: self.room.cast(),
                ahead,
                _lent: PhantomData,
            });
            // The buffer's bytes are read as the zeros the block's memory gave them: nothing of
            // what the open held stays in them.
            // SAFETY: as above; what `place` wrote there it has let go of.
            unsafe { self.room.as_ptr().write_bytes(0, 1) };
            placed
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
///
/// The limits and the config lie where the session keeps them, and the engine reaches them there by
/// its own pointer while the function these are an argument of still assembles the session. So this
/// holds addresses and no reference: a reference an argument holds is the only way to its value
/// until the call returns, whether the call still uses it or not. The function takes the
/// references inside itself ([`Self::lent`]).
pub struct ReadPlaces<'a, R> {
    settings: SettingsAt,
    room: NonNull<MaybeUninit<R>>,
    /// The block both lie in, which the open's input names; none where they lie apart from it.
    pub ahead: Option<AheadRef<'a>>,
    _lent: PhantomData<(
        &'a mut MaybeUninit<SessionLimits>,
        &'a mut MaybeUninit<CoopConfig>,
        &'a mut MaybeUninit<R>,
    )>,
}

/// The places of a [`ReadPlaces`], each borrowed for as long as they were lent.
pub struct LentPlaces<'a, R> {
    /// The limits the session runs under.
    pub limits: &'a mut MaybeUninit<SessionLimits>,
    /// The engine's config.
    pub config: &'a mut MaybeUninit<CoopConfig>,
    /// What the caller holds beside them while it assembles the session, let go of by the time it
    /// answers.
    pub room: &'a mut MaybeUninit<R>,
}

impl<'a, R> ReadPlaces<'a, R> {
    /// Places of the caller's own, whose values the assembly moves into the session.
    #[inline(always)]
    pub fn apart(
        limits: &'a mut MaybeUninit<SessionLimits>,
        config: &'a mut MaybeUninit<CoopConfig>,
        room: &'a mut MaybeUninit<R>,
    ) -> Self {
        Self {
            settings: SettingsAt {
                limits: NonNull::from(limits),
                config: NonNull::from(config),
            },
            room: NonNull::from(room),
            ahead: None,
            _lent: PhantomData,
        }
    }

    /// The places, for the body that writes them.
    #[inline(always)]
    pub fn lent(self) -> LentPlaces<'a, R> {
        // SAFETY: each address is of a place borrowed for `'a` as this was made, apart from the
        // others and aligned for its type, and it is handed out once, this being taken whole.
        unsafe {
            LentPlaces {
                limits: &mut *self.settings.limits.as_ptr(),
                config: &mut *self.settings.config.as_ptr(),
                room: &mut *self.room.as_ptr(),
            }
        }
    }
}

/// What `place` answers of a config it reads to the places it is handed and assembles a session of:
/// those of `ahead`, or places of a frame apart where no block was taken. A session that asks another
/// block than `ahead` is refused by its assembly, having taken nothing; `ahead` then goes back, and
/// `place` is called again with the places apart, so it may act on nothing an open refused for want of
/// memory would leave.
#[inline(always)]
pub fn read_into<R, T>(
    ahead: &mut Option<OpenAhead<R>>,
    mut place: impl FnMut(ReadPlaces<'_, R>) -> T,
) -> T {
    #[cfg(wz_open_ahead)]
    if let Some(taken) = ahead {
        let placed = taken.read_in(&mut place);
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
fn read_apart<R, T>(place: &mut impl FnMut(ReadPlaces<'_, R>) -> T) -> T {
    let mut limits = MaybeUninit::uninit();
    let mut config = MaybeUninit::uninit();
    let settings = SettingsAt {
        limits: NonNull::from(&mut limits),
        config: NonNull::from(&mut config),
    };
    read_beside(settings, None, place)
}

/// What `place` answers with its room in this frame, beside places of no such room: a config read
/// apart, or in a block that has none. Out of line where the block has none, whose reading's caller
/// would hold the room otherwise.
#[cfg_attr(all(wz_open_ahead, not(wz_links_lent)), inline(never))]
#[cfg_attr(not(all(wz_open_ahead, not(wz_links_lent))), inline(always))]
fn read_beside<R, T>(
    settings: SettingsAt,
    ahead: Option<AheadRef<'_>>,
    place: &mut impl FnMut(ReadPlaces<'_, R>) -> T,
) -> T {
    let mut room = MaybeUninit::uninit();
    place(ReadPlaces {
        settings,
        room: NonNull::from(&mut room),
        ahead,
        _lent: PhantomData,
    })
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
        let mut ahead = Some(taken_ahead::<()>(
            &client_config(),
            crate::arena::AnyMemory::of(&PAGES),
        ));
        let written = read_into(&mut ahead, |places| {
            assert!(places.ahead.is_some());
            let at = (
                places.settings.limits.as_ptr(),
                places.settings.config.as_ptr(),
            );
            client_config().open_read_to(places, |_| ());
            at
        });
        let read = read_into(&mut ahead, |places| {
            let at = (
                places.settings.limits.as_ptr(),
                places.settings.config.as_ptr(),
            );
            let lent = places.lent();
            // SAFETY: both were written by the read above, in a block that stands.
            let (limits, config) =
                unsafe { (lent.limits.assume_init_ref(), lent.config.assume_init_ref()) };
            assert!(*limits == client_config().limits);
            assert_eq!((config.batch_size, config.lease_ms), (1024, 10_000));
            at
        });
        assert_eq!(written, read);
        drop(ahead);
        assert_eq!(PAGES.counts(), (1, 1), "one block, given back once");
        assert!(read_into(&mut None::<OpenAhead<()>>, |places| places
            .ahead
            .is_none()));
    }
}
