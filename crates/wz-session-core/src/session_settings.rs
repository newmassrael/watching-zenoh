// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! Where a session's settings lie, the policies and the limits its creator resolved for it, and
//! how what reads them holds them ([`SettingsHold`]): the session has one of each. A runtime whose
//! links may outlive every other part of their session keeps them with the link ([`OwnSettings`]); one
//! whose links lie in their session's own place reads the session's where they lie
//! ([`SettingsRoom`], [`LentSettings`]).

use core::borrow::Borrow;
use core::fmt::Debug;
use core::mem::size_of;
use core::ops::Deref;
use core::ptr::{addr_of_mut, NonNull};

use crate::limits::SessionLimits;
use crate::placed::PlacedRef;
use crate::policy::SessionPolicy;

/// How a link's kernel holds the settings of its session, each read through its hold.
pub trait SettingsHold: 'static {
    /// The hold of the policies.
    type Policy: Deref<Target = SessionPolicy>
        + Borrow<SessionPolicy>
        + Clone
        + Debug
        + Send
        + Sync
        + 'static;

    /// The hold of the limits.
    type Limits: Deref<Target = SessionLimits> + Clone + Debug + Send + Sync + 'static;
}

/// A hold a value of the settings can be handed to: the kernel's own.
pub trait SettingsOwned: SettingsHold {
    /// `policy`, held.
    fn policy(policy: SessionPolicy) -> Self::Policy;

    /// `limits`, held.
    fn limits(limits: SessionLimits) -> Self::Limits;
}

/// The settings are the kernel's own, a value of each.
#[derive(Debug, Clone, Copy)]
pub enum OwnSettings {}

/// A value of the settings a kernel owns ([`OwnSettings`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(transparent)]
pub struct Own<T>(pub T);

impl<T> Deref for Own<T> {
    type Target = T;

    fn deref(&self) -> &T {
        &self.0
    }
}

impl<T> Borrow<T> for Own<T> {
    fn borrow(&self) -> &T {
        &self.0
    }
}

impl SettingsHold for OwnSettings {
    type Policy = Own<SessionPolicy>;
    type Limits = Own<SessionLimits>;
}

impl SettingsOwned for OwnSettings {
    fn policy(policy: SessionPolicy) -> Self::Policy {
        Own(policy)
    }

    fn limits(limits: SessionLimits) -> Self::Limits {
        Own(limits)
    }
}

/// The settings are the session's, read where they lie ([`SettingsRoom`]).
#[derive(Debug, Clone, Copy)]
pub enum LentSettings {}

impl SettingsHold for LentSettings {
    type Policy = LentPolicy;
    type Limits = LentLimits;
}

/// The rooms a value of `T` takes where it is lent: one, or none where the value is no larger than
/// the two handles a session of one link takes on it, the engine's and the link's, which then hold
/// the value instead: a build whose settings are the build's takes no byte more for the lend.
const fn rooms_of<T>() -> usize {
    (size_of::<T>() > size_of::<[usize; 2]>()) as usize
}

const POLICY_ROOMS: usize = rooms_of::<SessionPolicy>();
const LIMITS_ROOMS: usize = rooms_of::<SessionLimits>();

/// Whether a lent hold of the policies is a handle on the session's one place, and not a value.
pub const POLICY_LENT: bool = POLICY_ROOMS == 1;
/// Whether a lent hold of the limits is a handle on the session's one place, and not a value.
pub const LIMITS_LENT: bool = LIMITS_ROOMS == 1;

/// The room of one setting in its session, of as many values as it takes: one, or none.
pub enum RoomOf<const N: usize> {}

/// How a setting of the type `T` is held where its session has a room of this form for it.
pub trait RoomHold<T> {
    /// The hold: a handle on the value in its room, or the value where there is no room.
    type Hold;

    /// The hold of the value at `at`.
    ///
    /// # Safety
    /// A whole value lies at `at`, which nothing writes, moves or drops while a hold that is a
    /// handle is read.
    unsafe fn of_place(at: NonNull<T>) -> Self::Hold;
}

impl<T: Copy> RoomHold<T> for RoomOf<0> {
    type Hold = Own<T>;

    unsafe fn of_place(at: NonNull<T>) -> Own<T> {
        // SAFETY: the caller's: a whole value lies there.
        Own(unsafe { at.read() })
    }
}

impl<T> RoomHold<T> for RoomOf<1> {
    type Hold = PlacedRef<T>;

    unsafe fn of_place(at: NonNull<T>) -> PlacedRef<T> {
        // SAFETY: the caller's.
        unsafe { PlacedRef::of_place(at) }
    }
}

/// A link's or an engine's hold of its session's policies.
pub type LentPolicy = <RoomOf<POLICY_ROOMS> as RoomHold<SessionPolicy>>::Hold;
/// A link's or an engine's hold of its session's limits.
pub type LentLimits = <RoomOf<LIMITS_ROOMS> as RoomHold<SessionLimits>>::Hold;

/// The session's one place of its settings: written by its open, before anything reads them, and
/// never after. It has room only for a setting that is lent; one its holds keep as a value takes
/// none.
pub struct SettingsRoom {
    policy: [SessionPolicy; POLICY_ROOMS],
    limits: [SessionLimits; LIMITS_ROOMS],
}

impl SettingsRoom {
    /// The place of the limits in the room at `at`, which the open may read its config's into
    /// before it keeps them ([`Self::keep_limits`]); `None` in a build whose holds keep them.
    ///
    /// # Safety
    /// `at` is the place of a room, whose bytes need not be written.
    pub unsafe fn limits_place(at: NonNull<Self>) -> Option<NonNull<SessionLimits>> {
        // SAFETY: a field's place, taken as an address, of a room there is.
        LIMITS_LENT
            .then(|| unsafe { NonNull::new_unchecked(addr_of_mut!((*at.as_ptr()).limits).cast()) })
    }

    /// Keep `limits` in the room at `at`, or as they lie in it already, and answer the hold of
    /// them.
    ///
    /// # Safety
    /// `at` is the place of a room valid for writes, which nothing moves, and whose limits nothing
    /// writes again while a copy of the hold is read.
    pub unsafe fn keep_limits(at: NonNull<Self>, limits: &SessionLimits) -> LentLimits {
        // SAFETY: the caller's.
        unsafe {
            RoomOf::<LIMITS_ROOMS>::of_place(match Self::limits_place(at) {
                Some(place) => {
                    if !core::ptr::eq(place.as_ptr(), limits) {
                        place.write(*limits);
                    }
                    place
                }
                None => NonNull::from(limits),
            })
        }
    }

    /// Keep `policy` in the room at `at` and answer the hold of it.
    ///
    /// # Safety
    /// As [`Self::keep_limits`], for the policies.
    pub unsafe fn keep_policy(at: NonNull<Self>, policy: &SessionPolicy) -> LentPolicy {
        // SAFETY: a field's place of the room, written before it is read; the rest is the caller's.
        unsafe {
            RoomOf::<POLICY_ROOMS>::of_place(if POLICY_LENT {
                let place = NonNull::new_unchecked(addr_of_mut!((*at.as_ptr()).policy))
                    .cast::<SessionPolicy>();
                place.write(*policy);
                place
            } else {
                NonNull::from(policy)
            })
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A room of no value yet.
    fn room() -> core::mem::MaybeUninit<SettingsRoom> {
        core::mem::MaybeUninit::uninit()
    }

    /// Two holds of one room read one value, the room's: turned red by a hold that copies what it
    /// is lent.
    #[test]
    fn every_hold_reads_the_sessions_one_place() {
        let mut room = room();
        let at = NonNull::from(&mut room).cast::<SettingsRoom>();
        let (policy, limits) = (SessionPolicy::defaults(), SessionLimits::defaults());
        // SAFETY: the room is this frame's, kept where it is and written here alone.
        let (held_policy, held_limits) = unsafe {
            (
                SettingsRoom::keep_policy(at, &policy),
                SettingsRoom::keep_limits(at, &limits),
            )
        };
        let (other_policy, other_limits) = (held_policy, held_limits);
        assert_eq!(*held_policy, policy);
        assert_eq!(*held_limits, limits);
        if POLICY_LENT {
            assert!(core::ptr::eq(&*held_policy, &*other_policy));
            assert!(!core::ptr::eq(&*held_policy, &policy));
        }
        if LIMITS_LENT {
            assert!(core::ptr::eq(&*held_limits, &*other_limits));
            assert!(!core::ptr::eq(&*held_limits, &limits));
        }
    }

    /// Limits read into the room's own place are kept as they lie: turned red by a place that is
    /// not the one the hold reads.
    #[test]
    fn limits_read_into_the_room_are_kept_where_they_lie() {
        let mut room = room();
        let at = NonNull::from(&mut room).cast::<SettingsRoom>();
        // SAFETY: as above.
        unsafe {
            let place = SettingsRoom::limits_place(at);
            assert_eq!(place.is_some(), LIMITS_LENT);
            if let Some(place) = place {
                place.write(SessionLimits::defaults());
                let held = SettingsRoom::keep_limits(at, place.as_ref());
                assert!(core::ptr::eq(&*held, place.as_ptr()));
            }
        }
    }

    /// A session of one link takes no more for its settings than two values of each, whatever the
    /// build's widths: turned red by a hold that keeps the value beside its handle, or by a lend of
    /// a value its handles are no smaller than.
    #[test]
    fn a_session_of_one_link_takes_no_more_than_the_values_it_kept() {
        let lent =
            size_of::<SettingsRoom>() + 2 * size_of::<LentPolicy>() + 2 * size_of::<LentLimits>();
        let kept = 2 * size_of::<SessionPolicy>() + 2 * size_of::<SessionLimits>();
        assert!(
            lent <= kept.next_multiple_of(size_of::<usize>()),
            "{lent} > {kept}"
        );
        let hold = |lent, value| if lent { size_of::<usize>() } else { value };
        assert_eq!(
            size_of::<LentPolicy>(),
            hold(POLICY_LENT, size_of::<SessionPolicy>())
        );
        assert_eq!(
            size_of::<LentLimits>(),
            hold(LIMITS_LENT, size_of::<SessionLimits>())
        );
    }

    /// The kernel's own settings are the values handed.
    #[test]
    fn owned_settings_are_the_values_handed() {
        assert_eq!(
            *OwnSettings::policy(SessionPolicy::defaults()),
            SessionPolicy::defaults()
        );
        assert_eq!(
            *OwnSettings::limits(SessionLimits::defaults()),
            SessionLimits::defaults()
        );
    }
}
