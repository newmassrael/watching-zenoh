// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The place of an object a program holds through this ABI and no session holds for it: a session,
//! an owned sample, reply or query, a payload, an encoding, a config, a bytes writer or a
//! serializer, and a hello the program keeps. A subscriber, a queryable, a liveliness token, a liveliness subscriber, a matching
//! listener and a declaration watch have none: their handles are their engine and their row
//! (`crate::entity_handle`); nor have a publisher and a querier, whose handles are their engine
//! and their write filter's row (`crate::write_filter::FilterHandle`),
//! nor a transport or a link events listener, whose handle is its engine and its id on its
//! session's face plane (`crate::connectivity::ListenerHandle`).
//!
//! Each such object is placed with [`Slot::take`] and [`Slot::fill`] (or [`Slot::fill_in_place`]),
//! and let go with [`release`], or held by value as a [`Placed`]; a session of the cooperative
//! engine is placed in its own arena instead (`crate::session_place`). In a library without the
//! tokio engine, and in one that has the pools' doors (`object-pool`), a slot comes from the
//! process pool of the object's kind (`crate::process_pool`), the program's or, when it reserved
//! none, the build's, which the first object reserves; a pool with no room refuses the object, and
//! nothing falls back to the heap. The call that wanted it answers `_Z_ERR_SYSTEM_OUT_OF_MEMORY`
//! and has made, declared or opened nothing, because each caller takes its slot before it does
//! either. A library of the tokio engine without the doors places each object on the heap, as the
//! engine's sessions allocate theirs.
//!
//! An object let go is given back to where it lies: its pool, or the heap for one a constructor
//! still boxes. What decides is where the object lies, never which build placed it.

use core::mem::MaybeUninit;
use core::ptr::NonNull;

// `Box` places an object only where no pool does; the tests make their objects with it too.
#[cfg(test)]
use crate::prelude::*;

/// Which object a place is for. With the pools reserved each kind has a pool of its own, so the
/// count stated for one kind is never spent by another of the same size; a kind a build places
/// nowhere is not a variant of it, and each keeps its number in every build.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Kind {
    // 1 was a publisher's, whose handle is its engine and its write filter, whose row keeps the
    // rest of it (`crate::write_filter::FilterHandle`).
    // 2 to 5 were a subscriber's, a queryable's, a liveliness token's and a liveliness
    // subscriber's, whose handles are their rows (`crate::entity_handle::EntityHandle`).
    Sample = 6,
    #[cfg(feature = "query")]
    Reply = 7,
    #[cfg(feature = "queryable")]
    Query = 8,
    // 9 was an owned payload's, which its value holds now (`crate::bytes::ByteBuf`).
    Config = 10,
    // Without the pools a kept hello is the heap's copy (`crate::scout`).
    #[cfg(any(feature = "scout", feature = "scout-mcu"))]
    Hello = 11,
    // 12 was a querier's, whose handle is its engine and its write filter, whose row keeps the
    // rest of it (`crate::write_filter::FilterHandle`).
    // 13 was a declared key expression's, which is the six words of the program's own
    // `z_owned_keyexpr_t` (`crate::keyexpr::DeclaredKeyexpr`).
    /// An encoding the program holds (`z_owned_encoding_t`), its schema in the slot.
    Encoding = 14,
    /// A get the program issued. It lies in no place, the engine's row of it all of it: its number
    /// names a pool a report reads as kept by none (`crate::process_pool::pool_of_kind`).
    #[cfg(all(feature = "query", any(test, feature = "object-pool")))]
    Get = 15,
    /// A liveliness get the program issued, in no place as a get is.
    #[cfg(all(feature = "liveliness-get", any(test, feature = "object-pool")))]
    LivelinessGet = 16,
    // 17 was a matching listener's, whose handle is an entity's, its engine and its row
    // (`crate::entity_handle::EntityHandle`).
    // 18 was a declaration watch's, whose handle is an entity's, its engine and its row
    // (`crate::entity_handle::EntityHandle`).
    // 19 was a transport events listener's, whose handle is its engine and its id on its
    // session's face plane, whose row keeps the rest of it (`crate::connectivity::ListenerHandle`).
    /// An advanced publisher (`crate::advanced::AdvPubPlace`). Its number follows those the
    /// listeners and the watches took.
    #[cfg(feature = "advanced")]
    AdvancedPublisher = 20,
    /// An advanced subscriber, owned or background (`crate::advanced::AdvSubPlace`).
    #[cfg(feature = "advanced")]
    AdvancedSubscriber = 21,
    // 22 was a link events listener's, whose handle is a transport events listener's.
    // 23 was a bytes writer's and a serializer's, which are the five words of the program's own
    // struct (`crate::serde::WriterState`).
    // 24 is the payload arena's.
    /// The dictionary of key ids a document states, in the block its holders share
    /// (`wz_session_core::shared_key_ids`). Its pool is the last, and no door's number names it:
    /// the pools of its size class report it.
    #[cfg(all(
        feature = "config-document",
        feature = "shared-key-ids",
        feature = "os-host",
        any(unix, windows)
    ))]
    Dictionary = crate::process_pool::DICTIONARY_POOL as isize,
    /// A cancellation token the program holds (`crate::cancellation`), lodged with its counts.
    /// Its pool follows the payload arena's, and no door's number names it: the pools of its size
    /// class report it.
    #[cfg(all(feature = "object-pool", feature = "query"))]
    CancellationToken = 25,
}

/// The place of one `T`, taken and not yet filled. Dropped unfilled, it is given back.
pub(crate) struct Slot<T> {
    place: NonNull<MaybeUninit<T>>,
    /// Whether a session's arena lent the place for an entity's object on the cooperative engine
    /// ([`Self::take_entity`]), which wrote its lender in the place as it lent it; else the place
    /// is one of the process pools or the heap.
    lent: bool,
}

impl<T> Slot<T> {
    /// A place for one `T` of `kind`, or `None` when the pool of that kind is full.
    pub(crate) fn take(kind: Kind) -> Option<Self> {
        crate::process_pool::take::<T>(kind).map(|place| Self {
            place: place.cast(),
            lent: false,
        })
    }

    /// A place for the object of one of `engine`'s entities of `kind`, given back by the object's
    /// owner as it lets the object go: one of this ABI's places in the session
    /// (`crate::session_places`), as many as the limit the session opened under admits, so one
    /// session's entities never take another's: `None` when every one is held, or the kind or `T`
    /// is not one the session keeps places for.
    ///
    /// The object's bytes of the place are zeroed as it is lent and the lender written in it, so the slot is the
    /// place alone and its fill writes of the object only what is not empty.
    // The advanced entities take their places here; a test of the get plane's places asks it too.
    #[cfg(any(
        feature = "advanced",
        all(test, feature = "peer", feature = "query", feature = "link-tcp")
    ))]
    pub(crate) fn take_entity(engine: &crate::session::EngineHold, kind: Kind) -> Option<Self> {
        let place = Lender::lend_into(
            engine,
            kind,
            InSession::<T>::LAYOUT,
            InSession::<T>::LENDER_AT,
        )?;
        Some(Self {
            place: place.cast(),
            lent: true,
        })
    }

    /// The first byte of the place.
    #[cfg(feature = "advanced")]
    pub(crate) fn base(&self) -> NonNull<u8> {
        self.place.cast()
    }

    /// The place, the slot given up: what lies there is its holder's to let go of.
    fn into_place(self) -> NonNull<MaybeUninit<T>> {
        core::mem::ManuallyDrop::new(self).place
    }

    /// Put `value` in the place and hand back where it lies: the handle an owned struct holds,
    /// which [`release`] lets go, or its owner for one [`Self::take_entity`] placed. A door's
    /// object is written where it lies ([`Self::fill_in_place`]); the tests place theirs whole.
    #[cfg(test)]
    pub(crate) fn fill(self, value: T) -> *mut T {
        let place = self.into_place();
        // SAFETY: the place is a live allocation sized and aligned for `T`, which nothing else
        // holds, and it is not filled yet; a lent place's lender lies past the object.
        unsafe { place.as_ptr().write(MaybeUninit::new(value)) };
        place.as_ptr().cast::<T>()
    }

    /// Write the object where the slot lies with `write`, for an object too large to be made on
    /// the stack and moved into its place, and hand back where it lies.
    /// Should `write` unwind, the place is given back and nothing in it is dropped.
    ///
    /// # Safety
    /// `write` leaves a valid `T` at the place it is handed, which is sized and aligned for one and
    /// holds none.
    pub(crate) unsafe fn fill_in_place(self, write: impl FnOnce(*mut T)) -> *mut T {
        let at = self.place.as_ptr().cast::<T>();
        write(at);
        self.into_place();
        at
    }

    /// [`Self::fill_in_place`] with a `write` that can be refused: refused, the place is given
    /// back with nothing in it dropped, and the refusal handed back.
    ///
    /// # Safety
    /// `write` leaves a valid `T` at the place it is handed when it answers `Ok`, and nothing
    /// there to drop when it answers `Err`; the place is sized and aligned for one and holds none.
    pub(crate) unsafe fn try_fill_in_place<E>(
        self,
        write: impl FnOnce(*mut T) -> Result<(), E>,
    ) -> Result<*mut T, E> {
        write(self.place.as_ptr().cast::<T>())?;
        // SAFETY: the caller's: the place holds the `T` written above, which writing nothing keeps.
        Ok(unsafe { self.fill_in_place(|_| {}) })
    }
}

impl<T> Drop for Slot<T> {
    fn drop(&mut self) {
        if self.lent {
            // SAFETY: a place lent for an `InSession<T>`, its lender written at the take and its
            // object never written, given back once.
            unsafe {
                give_back_lent(
                    self.place.cast(),
                    InSession::<T>::LENDER_AT,
                    #[cfg(feature = "advanced")]
                    None,
                )
            };
            return;
        }
        // SAFETY: an unfilled place this slot took, given back once.
        unsafe { give_back(self.place) }
    }
}

/// The session that lent a place of its own for an entity's object, and the kind it lent it for:
/// kept beside the object, so the object's release gives the place back to the session that lent
/// it. It reaches the session's engine without counting it: the place is a child of the engine,
/// which its owner's release, or the engine's last holder before the engine goes, retires
/// ([`retire_orphan`]), so nothing in the place holds the engine that holds the place.
pub(crate) struct Lender {
    engine: crate::session::EngineUnder,
    kind: wz_session_core::session_tables::EntityKind,
    /// The lender of the next place the session's places hold standing, which the engine's last
    /// holder walks (`crate::session_places::PicoPlaces::take_orphan`); read and written under
    /// the session's lock alone.
    #[cfg(feature = "advanced")]
    pub(crate) next: Option<NonNull<Lender>>,
}

impl Lender {
    /// A place of `engine`'s session for an entity of `kind` whose object, with its lender, is
    /// laid out by `needed`, the lender written in it `lender_at` bytes past its start: `None`
    /// when every place of the kind is held, or the kind or the layout is not one the session keeps
    /// places for. The rest of the place is zero: the object's empty state, which its fill leaves
    /// where it lies. One body for every kind of entity, out of the line of each declare, so the layout
    /// and the lender's offset are values, and no declare carries a copy of the take or moves the
    /// lender to its object's fill.
    #[inline(never)]
    #[cfg(any(
        feature = "advanced",
        all(test, feature = "peer", feature = "query", feature = "link-tcp")
    ))]
    fn lend_into(
        engine: &crate::session::EngineHold,
        kind: Kind,
        needed: core::alloc::Layout,
        lender_at: usize,
    ) -> Option<NonNull<u8>> {
        let (entity, laid) = entity_place(kind)?;
        if needed.size() > laid.size() || needed.align() > laid.align() {
            return None;
        }
        let Some(base) = crate::session::EngineHold::as_ref(engine)
            .claim_place(entity, crate::session_places::PicoPlaces::claim_object)
        else {
            #[cfg(feature = "advanced")]
            if wz_session_core::diag::Doublings::TELLS {
                tell_unplaced(engine, entity);
            }
            return None;
        };
        // Told with the session's lock let go of: the caches' memory is held while an answer out of it
        // is sent, which takes that lock.
        #[cfg(feature = "advanced")]
        if entity == wz_session_core::session_tables::EntityKind::AdvancedSubscriber {
            let memory = crate::session::EngineHold::as_ref(engine)
                .claim_place((), crate::session_places::PicoPlaces::borrowing_memory);
            if memory.is_some_and(|memory| !memory.get().hold_place(base)) {
                crate::session::EngineHold::as_ref(engine).with_places(
                    (entity, base),
                    crate::session_places::PicoPlaces::give_back_object,
                );
                return None;
            }
        }
        let lender = Self {
            // SAFETY: the lender lies in a place of the engine's session's own, which its owner's
            // release gives back, or the engine's last holder retires before the engine goes.
            engine: unsafe { crate::session::under(engine) },
            kind: entity,
            #[cfg(feature = "advanced")]
            next: None,
        };
        // SAFETY: the place is at least as large and as aligned as `needed`, the layout of an
        // `InSession` whose lender lies `lender_at` bytes in, which nothing has written yet.
        let at = unsafe {
            base.as_ptr().write_bytes(0, needed.size());
            let at = base
                .as_ptr()
                .add(lender_at)
                .cast::<core::mem::ManuallyDrop<Self>>();
            at.write(core::mem::ManuallyDrop::new(lender));
            NonNull::new_unchecked(at.cast::<Self>())
        };
        // Standing from here until it goes back, so the engine's last holder finds it.
        #[cfg(feature = "advanced")]
        crate::session::EngineHold::as_ref(engine)
            .with_places(at, crate::session_places::PicoPlaces::stand);
        #[cfg(not(feature = "advanced"))]
        let _ = at;
        Some(base)
    }
}

/// Say in the log why `engine`'s session gave an entity of `entity` no place, by the limit that
/// bounds them where every one is held: the call answers the one code of a system out of memory for
/// either cause. A call made inside one of the session's own calls into the program is not told of,
/// as its refusal is of the call and of no place.
#[cfg(feature = "advanced")]
#[cold]
#[inline(never)]
fn tell_unplaced(
    engine: &crate::session::EngineHold,
    entity: wz_session_core::session_tables::EntityKind,
) {
    use wz_session_core::session_tables::EntityKind;
    let (limit, what) = match entity {
        EntityKind::AdvancedPublisher => ("MAX_ADVANCED_PUBLISHERS", "publisher"),
        _ => ("MAX_ADVANCED_SUBSCRIBERS", "subscriber"),
    };
    let held = crate::session::EngineHold::as_ref(engine)
        .with_places(entity, crate::session_places::PicoPlaces::all_held);
    match held {
        Some(Some(admitted)) => wz_session_core::diag_warn!(
            "an advanced {what} is refused: the session holds {admitted}, as many as {limit} admits"
        ),
        Some(None) => wz_session_core::diag_warn!(
            "an advanced {what} is refused: the system gave its place no memory"
        ),
        None => {}
    }
}

/// An entity's object in a place of its session's arena, and the session that lent the place: the
/// object first, so the handle of the object is the place itself.
#[repr(C)]
struct InSession<T> {
    value: MaybeUninit<T>,
    lender: core::mem::ManuallyDrop<Lender>,
}

impl<T> InSession<T> {
    /// The layout a place of the session's arena is laid out by for a `T`.
    #[cfg(any(feature = "advanced", test))]
    const LAYOUT: core::alloc::Layout = core::alloc::Layout::new::<Self>();
    /// How many bytes past the start of the place its lender lies.
    const LENDER_AT: usize = core::mem::offset_of!(InSession<T>, lender);
}

/// Give back the place at `place` to the session that lent it, its lender read `lender_at` bytes
/// in, and the count of holds at `open` dropped first where the place was filled with one: what
/// the place held let go of before, or never written. One body for every kind of entity and every
/// way a lent place goes back: an unfilled slot's drop, the owner's release and the last hold or
/// keep counted in it.
///
/// # Safety
/// `place` is a place [`Lender::lend_into`] lent with its lender at `lender_at`, which holds no
/// live object and is given back once; `open` is none, or the count the place was filled with,
/// live and read by nothing after.
#[inline(never)]
unsafe fn give_back_lent(
    place: NonNull<u8>,
    lender_at: usize,
    #[cfg(feature = "advanced")] open: Option<NonNull<crate::ffi::OpenClosures>>,
) {
    // SAFETY: the caller's: the lender was written there as the place was lent, and is read out
    // once, here.
    let at = unsafe { NonNull::new_unchecked(place.as_ptr().add(lender_at).cast::<Lender>()) };
    // SAFETY: as above.
    let lender = core::mem::ManuallyDrop::into_inner(unsafe {
        core::ptr::read(at.as_ptr().cast::<core::mem::ManuallyDrop<Lender>>())
    });
    #[cfg(feature = "advanced")]
    if let Some(open) = open {
        // SAFETY: the caller's: the count is live and nothing reads it after.
        unsafe { core::ptr::drop_in_place(open.as_ptr()) };
    }
    // Once the caches have the place they write over the lender too, so nothing reads it after. Inside a
    // call its links make into the program the session answers none, and the place stays its
    // subscribers' until it is lent again.
    #[cfg(feature = "advanced")]
    if lender.kind == wz_session_core::session_tables::EntityKind::AdvancedSubscriber {
        let memory = lender
            .engine
            .claim_place(at, crate::session_places::PicoPlaces::leave_to_caches);
        if let Some(memory) = memory {
            memory.get().give_place(place);
            let given = lender.engine.with_places(
                (lender.kind, place),
                crate::session_places::PicoPlaces::give_back_object,
            );
            debug_assert_eq!(given, Some(true), "a place goes back to its session");
            return;
        }
    }
    #[cfg(feature = "app-transport")]
    lender
        .engine
        .give_back_place((place.cast(), at.cast()), |places, (place, at)| {
            // SAFETY: the bytes the lender was read out of stand in the place until it goes back,
            // here, and its kind is plain data.
            let kind = unsafe { core::ptr::addr_of!((*at.cast::<Lender>().as_ptr()).kind).read() };
            give_back_to(places, (kind, place.cast(), at.cast()));
        });
    #[cfg(not(feature = "app-transport"))]
    let _ = lender
        .engine
        .with_places((lender.kind, place, at), give_back_to);
}

/// Give `place`, lent for an entity of `kind` with its lender at `at`, back to `places`.
fn give_back_to(
    places: &mut crate::session_places::PicoPlaces,
    (kind, place, at): (
        wz_session_core::session_tables::EntityKind,
        NonNull<u8>,
        NonNull<Lender>,
    ),
) {
    #[cfg(feature = "advanced")]
    let given = places.give_back_lent((kind, place, at));
    #[cfg(not(feature = "advanced"))]
    let given = {
        let _ = at;
        places.give_back_object((kind, place))
    };
    debug_assert!(given, "a place goes back to the session that lent it");
}

/// The engine of the session whose arena lent the place `object` lies in, as the place's lender
/// reaches it, counting nothing: the place stands no longer than the engine does.
///
/// # Safety
/// `object` is the object of a place [`Slot::take_entity`] lent for a `T` and filled, read through
/// the pointer the place was filled at, and the place stands for `'a`.
#[cfg(feature = "advanced")]
unsafe fn lent_engine<'a, T>(object: *const T) -> &'a crate::session::EngineUnder {
    // SAFETY: the caller's: the object is the start of an `InSession<T>` (`repr(C)`, its value
    // first), whose lender the take wrote `LENDER_AT` bytes in, where it stays until the place goes
    // back.
    let lender = unsafe {
        &*object
            .cast::<u8>()
            .add(InSession::<T>::LENDER_AT)
            .cast::<core::mem::ManuallyDrop<Lender>>()
    };
    &lender.engine
}

/// An entity's object that reaches the engine of the session it was declared on
/// ([`entity_engine`]) through its place's lender, which counts nothing.
#[cfg(feature = "advanced")]
pub(crate) trait SessionEntity {
    /// What the entity's place was taken for: the object itself, or the [`Answering`] the object
    /// begins.
    type Placed;
}

/// The engine of the session the entity whose object is at `object` was declared on: the one
/// every door of the entity reads, its undeclaration included.
///
/// # Safety
/// `object` is a live object [`Slot::take_entity`] placed and filled for a `T::Placed` (the
/// object first), read through the pointer the place was filled at, and the place stands for
/// `'a`.
#[cfg(feature = "advanced")]
pub(crate) unsafe fn entity_engine<'a, T: SessionEntity>(
    object: *const T,
) -> &'a crate::session::EngineUnder {
    // SAFETY: the caller's: the object begins a filled `T::Placed` its session's arena lent.
    unsafe { lent_engine(object.cast::<T::Placed>()) }
}

/// Retire the place whose lender lies at `lender` for an owner the engine's last holder found
/// still standing, by the body its owner's release runs, and give the place back whatever still
/// counts in it: the engine closed first, which let go of every hold and keep its rows held, and
/// what the program still holds (a miss listener's handle) finds the engine gone and reaches the
/// place no more. One body for every kind of entity, its kind read from the lender.
///
/// # Safety
/// `lender` is the lender of a place [`Lender::lend_into`] lent and filled, taken off its session's
/// standing places by the engine's last holder with no holder left, and retired once, here.
#[cfg(feature = "advanced")]
pub(crate) unsafe fn retire_orphan(lender: NonNull<u8>) {
    use wz_session_core::session_tables::EntityKind;
    // SAFETY: the caller's: the lender stands where the place was lent.
    let kind = unsafe { lender.cast::<Lender>().as_ref() }.kind;
    // SAFETY: the caller's: the place begins `LENDER_AT` bytes before its lender, of the kind the
    // lender names.
    unsafe {
        match kind {
            EntityKind::AdvancedPublisher => crate::advanced::retire_orphan_publisher(
                lender
                    .as_ptr()
                    .sub(InSession::<crate::advanced::AdvPubPlace>::LENDER_AT)
                    .cast(),
            ),
            EntityKind::AdvancedSubscriber => crate::advanced::retire_orphan_subscriber(
                lender
                    .as_ptr()
                    .sub(InSession::<crate::advanced::AdvSubPlace>::LENDER_AT)
                    .cast(),
            ),
            // No other kind is lent a place (`entity_place`).
            _ => {}
        }
    }
}

/// Give back the place of the entity whose object is at `object` whatever its owner and what
/// counts in it still hold, what it keeps ended first as `K` says: the engine's last holder's
/// retirement of an orphan, after the owner's body ran ([`retire_orphan`]).
///
/// # Safety
/// `object` begins an [`Answering<T, K>`] place whose object was dropped, given back once, here,
/// with nothing reaching it after.
#[cfg(feature = "advanced")]
pub(crate) unsafe fn give_back_orphan<T, K: KeptPast>(object: *mut T) {
    // SAFETY: the caller's.
    unsafe { give_back_answering::<T, K>(NonNull::new_unchecked(object.cast())) }
}

/// The place of an advanced subscriber's object, its lender with it, and the bytes it holds samples
/// back in past them.
#[cfg(feature = "advanced")]
pub(crate) const SUBSCRIBER_PLACE: wz_session_core::held_place::HoldBackPlace =
    wz_session_core::held_place::HoldBackPlace::past(
        InSession::<crate::advanced::AdvSubPlace>::LAYOUT,
    );

/// The layout of the place the object of an entity of `entity` takes, its lender with it: of no
/// bytes for a kind whose object keeps none, whose handle is its engine and its row, or one the
/// build leaves out. The one table both the rows of this ABI's places (`crate::session_places`)
/// and each place taken ([`Slot::take_entity`]) read.
#[cfg(any(feature = "advanced", test))]
pub(crate) const fn object_place(
    entity: wz_session_core::session_tables::EntityKind,
) -> core::alloc::Layout {
    #[cfg(feature = "advanced")]
    use wz_session_core::session_tables::EntityKind;
    match entity {
        #[cfg(feature = "advanced")]
        EntityKind::AdvancedPublisher => InSession::<crate::advanced::AdvPubPlace>::LAYOUT,
        #[cfg(feature = "advanced")]
        EntityKind::AdvancedSubscriber => SUBSCRIBER_PLACE.layout(),
        _ => core::alloc::Layout::new::<()>(),
    }
}

/// The entity kind an object of `kind` is placed as, and the layout of its place
/// ([`object_place`]). `None` for a kind that is no entity.
#[cfg(any(feature = "advanced", test))]
const fn entity_place(
    kind: Kind,
) -> Option<(
    wz_session_core::session_tables::EntityKind,
    core::alloc::Layout,
)> {
    #[cfg(feature = "advanced")]
    use wz_session_core::session_tables::EntityKind;
    let entity = match kind {
        #[cfg(feature = "advanced")]
        Kind::AdvancedPublisher => Some(EntityKind::AdvancedPublisher),
        #[cfg(feature = "advanced")]
        Kind::AdvancedSubscriber => Some(EntityKind::AdvancedSubscriber),
        _ => None,
    };
    match entity {
        Some(entity) => Some((entity, object_place(entity))),
        None => None,
    }
}

#[cfg(all(test, feature = "advanced"))]
const ADVANCED: [Option<Kind>; 2] = [
    Some(Kind::AdvancedPublisher),
    Some(Kind::AdvancedSubscriber),
];
#[cfg(all(test, not(feature = "advanced")))]
const ADVANCED: [Option<Kind>; 2] = [None, None];

/// Each kind of entity the build keeps a place of, `None` for one it keeps none of: what the rows
/// of this ABI's places (`crate::session_places`) are held to. A publisher, a subscriber, a
/// queryable, a liveliness token, a liveliness subscriber, a matching listener, a declaration
/// watch, a querier and the transport and link events listeners keep none: their handles are their
/// engine and their row. Nor does a pending get, a program's or an advanced subscriber's: the
/// engine's row of it holds its callback and how its end is told.
#[cfg(test)]
const BUILT_KINDS: [Option<Kind>; wz_session_core::session_tables::ENTITY_KINDS] = {
    let [advanced_publisher, advanced_subscriber] = ADVANCED;
    [
        None,
        None,
        None,
        None,
        None,
        None,
        None,
        None,
        None,
        None,
        advanced_publisher,
        advanced_subscriber,
        None,
    ]
};

/// An entity's object, the count of the program's closures it answers for (a listener's callback,
/// an advanced entity's), and what those closures keep in the place past the object (`K`: what a
/// listener's or an advanced entity's calls reach, ended as [`KeptPast`] says), inline in the
/// entity's place. The handle of the
/// object is the place itself, the object first, so a handle read as a `T` reads the object. The
/// owner's release lets go of the object and leaves the place, with the count and what is kept in
/// it, to the last closure still held ([`retire_entity`]), so a closure let go of after its owner
/// (an undeclare made from inside its own callback) finds both standing, and no closure takes
/// memory of its own.
#[repr(C)]
#[cfg(feature = "advanced")]
pub(crate) struct Answering<T, K = ()> {
    value: core::mem::ManuallyDrop<T>,
    open: crate::ffi::OpenClosures,
    pub(crate) kept: core::mem::ManuallyDrop<K>,
}

#[cfg(feature = "advanced")]
impl<T, K> Answering<T, K> {
    /// `value`, keeping `kept` for its closures, with none counted yet, made by value: a test's
    /// place, whose count's lock is the host's and is not taken before the place is filled.
    #[cfg(all(test, feature = "peer", feature = "advanced"))]
    pub(crate) fn keeping(value: T, kept: K) -> Self {
        Self {
            value: core::mem::ManuallyDrop::new(value),
            open: crate::ffi::OpenClosures::default(),
            kept: core::mem::ManuallyDrop::new(kept),
        }
    }

    /// `value` and `kept` written in the place at `at`, beside a count with none held made there
    /// (`OpenClosures::init_at`): a kernel's lock is made where it stays.
    ///
    /// # Safety
    /// `at` is valid for writes of a `Self`, aligned for it and holds none, and the place is not
    /// moved while it holds one.
    // Its one caller is `Slot::fill_answering`, which only the tests fill a place by.
    #[cfg(all(test, feature = "peer", feature = "advanced"))]
    unsafe fn write_parts(at: *mut Self, value: T, kept: K) {
        // SAFETY: the caller's: each field is written once through a pointer to it, not null as
        // `at` is valid.
        unsafe {
            core::ptr::addr_of_mut!((*at).value).write(core::mem::ManuallyDrop::new(value));
            crate::ffi::OpenClosures::init_at(NonNull::new_unchecked(core::ptr::addr_of_mut!(
                (*at).open
            )));
            core::ptr::addr_of_mut!((*at).kept).write(core::mem::ManuallyDrop::new(kept));
        }
    }

    /// As `Slot::fill_answering`, the value and what is kept written by `write` and `write_kept`
    /// in the places where they stay: what a value holding a lock is made in, its lock made there
    /// ([`wz_platform::os::mutex_in`]).
    ///
    /// # Safety
    /// `at` is valid for writes of a `Self`, aligned for it and holds none; `write` leaves a valid
    /// `T` and `write_kept` a valid `K` in the place each is handed.
    #[cfg(feature = "advanced")]
    pub(crate) unsafe fn write_at(
        at: *mut Self,
        write: impl FnOnce(NonNull<T>),
        write_kept: impl FnOnce(NonNull<K>),
    ) {
        // SAFETY: the caller's: each field is written once through a pointer to it, not null as
        // `at` is valid; a `ManuallyDrop` has the layout of what it holds.
        unsafe {
            write(NonNull::new_unchecked(
                core::ptr::addr_of_mut!((*at).value).cast::<T>(),
            ));
            crate::ffi::OpenClosures::init_at(NonNull::new_unchecked(core::ptr::addr_of_mut!(
                (*at).open
            )));
            write_kept(NonNull::new_unchecked(
                core::ptr::addr_of_mut!((*at).kept).cast::<K>(),
            ));
        }
    }
}

/// What an entity's place keeps past its object (an [`Answering`]'s `K`), and what of it the place
/// ends as it goes back, after its owner and every hold and keep counted in it let go. A part that
/// one holder takes out whole, or piece by piece, leaves the place nothing to end; a part several
/// holders reach apart (an advanced subscriber's miss listeners, which its owner, its host and
/// each listener's handle reach) is ended by the place, as none of them knows it goes last.
#[cfg(feature = "advanced")]
pub(crate) trait KeptPast {
    /// What ends what is left of the part where it lies, run once as its place goes back: none
    /// for a part its holders take out.
    const END: Option<unsafe fn(*mut Self)> = None;
}

#[cfg(feature = "advanced")]
impl KeptPast for () {}

// Filled whole by value only by the tests, whose state holds no lock.
#[cfg(all(test, feature = "peer", feature = "advanced"))]
impl<T, K> Slot<Answering<T, K>> {
    /// The place filled with `value`, keeping `kept` for its closures, with none counted yet:
    /// each part written where it stays, the count's lock made there.
    pub(crate) fn fill_answering(self, value: T, kept: K) -> *mut Answering<T, K> {
        // SAFETY: the slot's place is sized and aligned for an `Answering<T, K>` and holds none,
        // and `write_parts` leaves one there.
        unsafe { self.fill_in_place(|at| Answering::write_parts(at, value, kept)) }
    }
}

/// Where the entity whose object is at `object` keeps what its closures read past the object.
///
/// # Safety
/// `object` is a live handle [`Slot::take_entity`] placed and filled for an [`Answering<T, K>`];
/// what is kept there is read and taken out only as the entity's closures say. Read by the kinds
/// that keep something there: the advanced entities.
#[cfg(feature = "advanced")]
pub(crate) unsafe fn kept_at<T, K>(object: *const T) -> *mut K {
    let at = object.cast::<Answering<T, K>>().cast_mut();
    // SAFETY: the caller's: the place holds an `Answering<T, K>`; a `ManuallyDrop<K>` is a `K`.
    unsafe { core::ptr::addr_of_mut!((*at).kept).cast::<K>() }
}

/// Hold the place of the entity whose object is at `object` open: the place stands until the hold
/// is dropped, which gives it back if its owner and every other hold went first.
///
/// # Safety
/// As [`keep_entity`]. Taken by the tests.
#[cfg(all(test, feature = "peer", feature = "advanced"))]
pub(crate) unsafe fn hold_entity<T, K: KeptPast>(object: *const T) -> crate::ffi::HeldIn {
    // SAFETY: the caller's.
    unsafe { count_of::<T, K>(object) }.hold()
}

/// Keep the place of the entity whose object is at `object` for what lies in it past the object and
/// is reached apart from its owner: the place stands until the keep is dropped, which gives it back
/// if its owner and every closure went first, and the owner's wait does not wait for it
/// ([`crate::ffi::KeptIn`]).
///
/// # Safety
/// `object` is a live handle [`Slot::take_entity`] placed and filled for an [`Answering<T, K>`],
/// whose owner has not let go of it.
#[cfg(feature = "advanced")]
pub(crate) unsafe fn keep_entity<T, K: KeptPast>(object: *const T) -> crate::ffi::KeptIn {
    // SAFETY: the caller's.
    unsafe { count_of::<T, K>(object) }.keep()
}

/// A keep [`keep_entity`] made of the place of the entity whose object is at `object`, parted from
/// its value into the place's pointer ([`crate::ffi::KeptIn::into_place`]), taken back to be let
/// go of.
///
/// # Safety
/// `object` is where such a keep was parted, and that keep is taken back once, here.
#[cfg(feature = "advanced")]
pub(crate) unsafe fn adopt_keep<T, K: KeptPast>(object: *const T) -> crate::ffi::KeptIn {
    // SAFETY: the caller's: the keep holds the place, so its count stands, and it was counted
    // there by `keep_entity`.
    unsafe { crate::ffi::KeptIn::adopt(count_of::<T, K>(object)) }
}

/// Whether the owner of the entity whose object is at `object` still holds it: `false` once its
/// release let go of the place, which a keep still holds.
///
/// # Safety
/// `object` is the object of an [`Answering<T, K>`] place [`Slot::take_entity`] placed and filled,
/// which its owner, or a hold or a keep counted in it, holds.
#[cfg(feature = "advanced")]
pub(crate) unsafe fn owner_holds<T, K: KeptPast>(object: *const T) -> bool {
    // SAFETY: the caller's.
    unsafe { count_of::<T, K>(object) }.owner_holds()
}

/// The count of the entity whose object is at `object`, for a value lodged in the place's kept part
/// that the place counts (`crate::ffi::PART_COUNTS`): kept in the place, beside the value.
///
/// # Safety
/// As [`keep_entity`].
#[cfg(feature = "advanced")]
pub(crate) unsafe fn count_in_place<T, K: KeptPast>(object: *const T) -> crate::ffi::CountIn {
    // SAFETY: the caller's.
    unsafe { count_of::<T, K>(object) }
}

/// The count of the entity whose object is at `object`, and how its place is given back.
///
/// # Safety
/// As [`keep_entity`].
#[cfg(feature = "advanced")]
unsafe fn count_of<T, K: KeptPast>(object: *const T) -> crate::ffi::CountIn {
    let at = object.cast::<Answering<T, K>>();
    // SAFETY: the caller's: the place holds an `Answering<T, K>`, whose count stands until the
    // place goes back, which only `give_back_answering` does, called by whichever of the owner's
    // release and the last hold counted goes last.
    unsafe {
        crate::ffi::CountIn::new(
            &(*at).open,
            NonNull::new_unchecked(at.cast_mut().cast()),
            give_back_answering::<T, K>,
        )
    }
}

/// Let go of an entity's object for its owner: drop the object, and give its place back now when
/// no closure counted in it is held, or leave that to the last one let go of. Where the entity's
/// contract waits for those closures, the engine's undeclaration the owner made first waited for
/// them; one that does not (an owner inside a callback, a background declaration) leaves the place
/// to them.
///
/// # Safety
/// `object` is a live handle [`Slot::take_entity`] placed and filled for an [`Answering<T, K>`],
/// let go of once, here, and not used again.
#[cfg(feature = "advanced")]
pub(crate) unsafe fn retire_entity<T, K: KeptPast>(object: *mut T) {
    let at = object.cast::<Answering<T, K>>();
    // SAFETY: the caller's: the place holds an `Answering<T, K>` its owner lets go of once, here,
    // its object first (`repr(C)`, a `ManuallyDrop<T>` laid out as a `T`); the object alone is
    // dropped, as a closure may still read what is kept beside it.
    unsafe {
        drop_by(object.cast(), drop_of::<T>());
        retire_answering(at);
    }
}

/// The owner's letting go of an `Answering<T, K>` whose object is dropped: the place given back
/// now when nothing counted in it is held, else left to the last hold. A place with nothing kept to
/// end goes back through the one body every kind shares.
///
/// # Safety
/// As [`retire_entity`], its object dropped.
#[cfg(feature = "advanced")]
unsafe fn retire_answering<T, K: KeptPast>(at: *mut Answering<T, K>) {
    // SAFETY: the caller's.
    unsafe {
        if K::END.is_none() {
            retire_lent(
                NonNull::new_unchecked(at.cast()),
                InSession::<Answering<T, K>>::LENDER_AT,
                open_of(at),
            );
        } else if (*at).open.retire() {
            give_back_answering::<T, K>(NonNull::new_unchecked(at.cast()));
        }
    }
}

/// The count of closures in the `Answering<T, K>` at `at`.
///
/// # Safety
/// `at` is an `Answering<T, K>` [`Slot::take_entity`] placed and filled.
#[cfg(feature = "advanced")]
unsafe fn open_of<T, K>(at: *mut Answering<T, K>) -> NonNull<crate::ffi::OpenClosures> {
    // SAFETY: the caller's: the count is a field of the place, so not null.
    unsafe { NonNull::new_unchecked(core::ptr::addr_of_mut!((*at).open)) }
}

/// The owner's letting go of a lent place by its count: given back here when nothing counted in
/// it is held. One body for every kind of entity whose closures are counted, the place's lender
/// `lender_at` bytes in.
///
/// # Safety
/// As [`give_back_lent`], of a place whose object is dropped and whose count is `open`; called
/// once.
#[inline(never)]
#[cfg(feature = "advanced")]
unsafe fn retire_lent(
    place: NonNull<u8>,
    lender_at: usize,
    open: NonNull<crate::ffi::OpenClosures>,
) {
    // SAFETY: the caller's: the count stands until the place goes back.
    if unsafe { open.as_ref() }.retire() {
        // SAFETY: the caller's; nothing holds the place, so it goes back here, once.
        unsafe { give_back_lent(place, lender_at, Some(open)) };
    }
}

/// Give back the place of an entity whose owner and closures are all gone, what it keeps ended
/// first as `K` says ([`KeptPast::END`]).
///
/// # Safety
/// `place` is an [`Answering<T, K>`]'s place whose object was dropped by [`retire_entity`], what
/// it kept taken out by its closures but what `K` ends, and in which nothing is counted; called
/// once.
#[cfg(feature = "advanced")]
unsafe fn give_back_answering<T, K: KeptPast>(place: NonNull<core::ffi::c_void>) {
    let at = place.cast::<Answering<T, K>>().as_ptr();
    // SAFETY: the caller's: nothing reads what is kept any more, so what is left of it is ended
    // once, here; then its count is all that is left to drop, and the place goes back once.
    unsafe {
        if let Some(end) = K::END {
            end(core::ptr::addr_of_mut!((*at).kept).cast::<K>());
        }
        give_back_lent(
            place.cast(),
            InSession::<Answering<T, K>>::LENDER_AT,
            Some(open_of(at)),
        );
    }
}

/// Drop the object at `object` and give its place back.
///
/// # Safety
/// `object` is a live handle [`Slot::fill`], [`Slot::fill_in_place`] or `Box::into_raw` made for
/// a `T`, and is not used again.
pub(crate) unsafe fn release<T>(object: *mut T) {
    // SAFETY: the caller's: a live `T` in a place taken for one, a `Box`'s laid out as a `T`.
    unsafe {
        release_laid(
            object.cast(),
            drop_of::<T>(),
            core::alloc::Layout::new::<T>(),
        )
    }
}

/// The drop of an object's type, handed the place the object lies at: `drop_in_place` of that type
/// itself, so a release calls the type's own drop rather than carry a copy of it at each door.
type DropObject = unsafe fn(*mut u8);

/// The drop of a `T` as a release is handed it.
const fn drop_of<T>() -> DropObject {
    // SAFETY: `T` is `Sized`, so `*mut T` and `*mut u8` are pointers with no metadata, which the
    // Rust reference's rules of function pointer ABI compatibility pass alike: a call through the
    // `unsafe fn(*mut u8)` is a call of `drop_in_place::<T>` with the same address. A release hands
    // it the place of a `T` only.
    unsafe { core::mem::transmute::<unsafe fn(*mut T), DropObject>(core::ptr::drop_in_place::<T>) }
}

/// Drop the entity's object at `object`, its place left as it is: through the one drop of its type
/// that its owner's retirement ([`retire_entity`]) calls, so the engine's last holder, retiring an
/// orphan, carries no copy of it.
///
/// # Safety
/// `object` is a live object of an entity's place, dropped once, here.
#[cfg(feature = "advanced")]
pub(crate) unsafe fn drop_entity<T>(object: *mut T) {
    // SAFETY: the caller's.
    unsafe { drop_by(object.cast(), drop_of::<T>()) }
}

/// Drop the object at `object` with its type's `drop_value`. Out of line, so the drop is a call
/// through the pointer at every door that retires an entity.
///
/// # Safety
/// `object` is a live object of the type `drop_value` drops, dropped once, here.
#[inline(never)]
#[cfg(feature = "advanced")]
unsafe fn drop_by(object: *mut u8, drop_value: DropObject) {
    // SAFETY: the caller's.
    unsafe { drop_value(object) }
}

/// Drop the object at `object` with its type's `drop_value` and give its place, laid out by
/// `layout`, back to where it lies ([`give_back_laid`]). One body for every type a slot or a box
/// holds.
///
/// # Safety
/// As [`release`]'s, for an object of the type `drop_value` drops, laid out by `layout`.
#[inline(never)]
unsafe fn release_laid(object: *mut u8, drop_value: DropObject, layout: core::alloc::Layout) {
    // SAFETY: the caller's: the object is dropped once, then its place, which is not null, given
    // back once.
    unsafe {
        drop_value(object);
        give_back_laid(NonNull::new_unchecked(object), layout);
    }
}

/// Drop the object of an entity at `object` and give its place back to where it lies: the
/// session's arena that lent it on the cooperative engine, which the place says, and the kind's
/// pool on the tokio engine.
///
/// # Safety
/// `object` is a live handle [`Slot::take_entity`] placed and filled for a `T`, and is not used
/// again.
// Every kind's owner gives its place back itself (`give_back_lent`): the tests of a session's
// places let go of one they took bare.
#[cfg(all(test, feature = "peer", feature = "advanced"))]
pub(crate) unsafe fn release_entity<T>(object: *mut T) {
    // SAFETY: the caller's: a live `T` in an `InSession<T>` whose lender lies `LENDER_AT` in.
    unsafe { release_lent(object.cast(), drop_of::<T>(), InSession::<T>::LENDER_AT) }
}

/// Drop the object at `object` with its type's `drop_value` and give its place back to the
/// session that lent it, its lender read `lender_at` bytes in. One body for every kind of entity.
///
/// # Safety
/// `object` is a live object of the type `drop_value` drops, in a place [`Lender::lend_into`]
/// lent with its lender at `lender_at`; it is dropped and its place given back once, here.
#[cfg(all(test, feature = "peer", feature = "advanced"))]
#[inline(never)]
unsafe fn release_lent(object: *mut u8, drop_value: DropObject, lender_at: usize) {
    // SAFETY: the caller's: the object is dropped once, then its place, which is not null and
    // holds no live object, goes back once.
    unsafe {
        drop_value(object);
        give_back_lent(NonNull::new_unchecked(object), lender_at, None);
    }
}

/// An object of a slot held by value, as a `Box` holds one: it reads as the object, and dropped it
/// lets the object go ([`release`]).
pub(crate) struct Placed<T> {
    object: NonNull<T>,
}

impl<T> Placed<T> {
    /// Hold the object at `object`, or `None` for a null one.
    ///
    /// # Safety
    /// `object` is null, or a live handle [`Slot::fill`], [`Slot::fill_in_place`] or
    /// `Box::into_raw` made for a `T` that nothing else uses after.
    pub(crate) unsafe fn from_raw(object: *mut T) -> Option<Self> {
        NonNull::new(object).map(|object| Self { object })
    }
}

impl<T> core::ops::Deref for Placed<T> {
    type Target = T;

    fn deref(&self) -> &T {
        // SAFETY: the object is live and this holds it alone (`Self::from_raw`).
        unsafe { self.object.as_ref() }
    }
}

impl<T: core::fmt::Debug> core::fmt::Debug for Placed<T> {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        core::fmt::Debug::fmt(&**self, f)
    }
}

impl<T> Drop for Placed<T> {
    /// One body out of line for each kind of object: every door that lets go of a held encoding
    /// drops one, and the release inlined at each held its own copy of giving the place back.
    #[inline(never)]
    fn drop(&mut self) {
        // SAFETY: the object is live and let go once, here.
        unsafe { release(self.object.as_ptr()) }
    }
}

/// Give back a place whose value is gone: to its pool when it lies in one, else to the heap. The
/// typed face of [`give_back_laid`], which every type shares.
///
/// # Safety
/// `place` was taken for a `T` (by a [`Slot`] or a `Box`), holds no live value, and is given
/// back once.
unsafe fn give_back<T>(place: NonNull<MaybeUninit<T>>) {
    // SAFETY: the caller's; a `Box` of a `T` was allocated with the layout of a `T`.
    unsafe { give_back_laid(place.cast::<u8>(), core::alloc::Layout::new::<T>()) }
}

/// Give back the place at `place`, laid out by `layout`: to its pool when it lies in one, else
/// to the heap it was allocated from with `layout`, through the doors' one entry
/// (`crate::object::give`), which takes back a place of no bytes as nothing. Inlined into each
/// release: few types are released through it, and a body of its own cost more than the copies it
/// replaced.
///
/// # Safety
/// `place` holds no live value, is given back once, and lies in a pool or was allocated from the
/// global heap with `layout`.
#[inline]
unsafe fn give_back_laid(place: NonNull<u8>, layout: core::alloc::Layout) {
    if crate::process_pool::give_back(place) {
        return;
    }
    // SAFETY: the caller's: the heap allocated `place` with `layout`, or a `Box` of no bytes
    // allocated nothing, which the entry gives back as nothing.
    unsafe { crate::object::give(place, layout) };
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Counts its drops, to tell a value dropped once from one dropped twice or never.
    struct Counted<'a>(&'a core::cell::Cell<usize>);

    impl Drop for Counted<'_> {
        fn drop(&mut self) {
            self.0.set(self.0.get() + 1);
        }
    }

    /// A slot is there for a sample (the heap's, or one of the build's pools the first object
    /// reserves), a filled one holds its value, and a release drops the value once.
    #[test]
    fn a_filled_slot_holds_its_value_and_a_release_drops_it_once() {
        let drops = core::cell::Cell::new(0);
        let object = Slot::take(Kind::Sample)
            .expect("a sample has a place")
            .fill(Counted(&drops));
        assert_eq!(drops.get(), 0, "filling drops nothing");
        // SAFETY: `object` was filled just above and is released once.
        unsafe { release(object) };
        assert_eq!(drops.get(), 1);
    }

    /// With the pools, a slot lies in the pool of its kind, and a release gives it back to it:
    /// nothing is the heap's.
    #[test]
    fn a_slot_lies_in_the_pools_and_goes_back_to_them() {
        let drops = core::cell::Cell::new(0);
        let object = Slot::take(Kind::Sample)
            .expect("the build's pools hold samples")
            .fill(Counted(&drops));
        let place = NonNull::new(object.cast::<u8>()).expect("a place");
        assert!(
            crate::process_pool::lies_in_pools(place),
            "the place is a pool's, not the heap's"
        );
        // SAFETY: `object` was filled just above and is released once.
        unsafe { release(object) };
        assert_eq!(drops.get(), 1, "the value is dropped once");
    }

    /// An object written in place is read back where it was written, and a placed hold of it reads
    /// it and lets it go once when dropped.
    #[test]
    fn an_object_written_in_place_is_held_and_let_go_once() {
        let drops = core::cell::Cell::new(0);
        // SAFETY: the closure writes a whole `Counted` at the place it is handed.
        let object = unsafe {
            Slot::<Counted<'_>>::take(Kind::Sample)
                .expect("a sample has a place")
                .fill_in_place(|at| at.write(Counted(&drops)))
        };
        // SAFETY: `object` was filled just above, and only the hold uses it after.
        let held = unsafe { Placed::from_raw(object) }.expect("a live object");
        assert!(
            core::ptr::eq(held.0, &drops),
            "the hold reads the object written"
        );
        assert_eq!(drops.get(), 0);
        drop(held);
        assert_eq!(drops.get(), 1, "the hold lets it go once");
        // SAFETY: a null handle holds nothing.
        assert!(unsafe { Placed::<Counted<'_>>::from_raw(core::ptr::null_mut()) }.is_none());
    }

    /// An object a `Box` made is released as one a slot made: where it lies decides.
    #[test]
    fn an_object_a_box_made_is_released_like_one_a_slot_made() {
        let drops = core::cell::Cell::new(0);
        let object = Box::into_raw(Box::new(Counted(&drops)));
        // SAFETY: a live `Box::into_raw` handle, released once.
        unsafe { release(object) };
        assert_eq!(drops.get(), 1);
    }

    /// A release drops its object once, at the place the object lies, through the one body every
    /// type shares, whatever the type's alignment. Turned red by a release handed another place
    /// than the object's, or a drop of another type.
    #[test]
    fn a_release_drops_its_object_once_where_it_lies() {
        #[repr(align(64))]
        struct Placed64<'a>(&'a core::cell::Cell<(usize, usize)>);
        impl Drop for Placed64<'_> {
            fn drop(&mut self) {
                let (drops, _) = self.0.get();
                self.0.set((drops + 1, self as *const Self as usize));
            }
        }
        let seen = core::cell::Cell::new((0, 0));
        let object = Box::into_raw(Box::new(Placed64(&seen)));
        let at = object as usize;
        // SAFETY: a live `Box::into_raw` handle, released once.
        unsafe { release(object) };
        assert_eq!(seen.get(), (1, at), "dropped once, where it lies");
    }

    /// The shared give-back hands a heap place back with the layout its `Box` was allocated by,
    /// whatever the type: one over-aligned, and one of no bytes, which allocated nothing and so is
    /// given nothing back. Turned red (the test process aborts in the heap) by a give-back that
    /// frees the dangling place of a type of no bytes.
    #[test]
    fn a_heap_object_of_any_layout_goes_back_through_the_one_body() {
        #[repr(align(64))]
        struct Wide(u8);
        struct Nothing;
        let wide = Box::into_raw(Box::new(Wide(7)));
        let nothing = Box::into_raw(Box::new(Nothing));
        // SAFETY: two live `Box::into_raw` handles, each released once.
        unsafe {
            assert_eq!((*wide).0, 7);
            release(wide);
            release(nothing);
        }
    }

    /// An object that does not fit the place its kind is laid out with, by size or by alignment, is
    /// lent none. The CONTROL is a word, which fits. Turned red by a take that hands out a place
    /// for whatever object asks.
    #[cfg(all(feature = "peer", feature = "advanced"))]
    #[test]
    #[cfg_attr(
        miri,
        ignore = "the test opens a session on the host's network, a free port and its \
                  sockets, which the interpreter does not have"
    )]
    #[cfg(feature = "link-tcp")]
    fn an_object_larger_or_stricter_than_its_kinds_place_is_lent_none() {
        use crate::session::{
            engine_held, listening_on_loopback, session_handle, z_session_drop, z_session_loan,
            z_session_move,
        };

        const PAST_THE_PLACE: usize = match entity_place(Kind::AdvancedPublisher) {
            Some((_, laid)) => laid.size() + 1,
            None => 1,
        };
        #[repr(align(4096))]
        struct Strict;

        let mut session = listening_on_loopback();
        // SAFETY: the session is live and owned by this frame.
        let handle = unsafe { session_handle(z_session_loan(&session)) };
        let engine = engine_held(handle.expect("an open session has its handle")).clone();
        assert!(
            Slot::<[u8; PAST_THE_PLACE]>::take_entity(&engine, Kind::AdvancedPublisher).is_none(),
            "larger than the place"
        );
        assert!(
            Slot::take_entity(&engine, Kind::AdvancedPublisher)
                .map(|slot| slot.fill(Strict))
                .is_none(),
            "aligned past the place"
        );
        let word = Slot::<u64>::take_entity(&engine, Kind::AdvancedPublisher);
        assert!(word.is_some(), "CONTROL: a word fits");
        drop((word, engine));
        // SAFETY: the session is live and owned here, and given up by this call.
        unsafe { z_session_drop(z_session_move(&mut session)) };
    }

    /// A session lends the objects of its entities places of its own arena, one for each its limit
    /// admits: every one is lent, the one past them is refused, another session's are its own and
    /// untouched by it, a released object's place and an unfilled slot's go back to the session
    /// that lent them, and a kind that is no entity is lent none. Turned red by entities placed in
    /// a pool the sessions share, which a session at its limit spends for the other.
    #[cfg(all(feature = "peer", feature = "advanced"))]
    #[test]
    #[cfg_attr(
        miri,
        ignore = "the test opens a session on the host's network, a free port and its \
                  sockets, which the interpreter does not have"
    )]
    #[cfg(feature = "link-tcp")]
    fn a_session_lends_its_entities_places_and_spends_none_of_anothers() {
        use crate::session::{
            engine_held, listening_on_loopback, session_handle, z_session_drop, z_session_loan,
            z_session_move,
        };

        // How many advanced publisher places `engine` has free: each claimed, then all given back.
        let free = |engine: &crate::session::EngineHold| {
            let claimed: Vec<Slot<u64>> =
                core::iter::from_fn(|| Slot::<u64>::take_entity(engine, Kind::AdvancedPublisher))
                    .collect();
            claimed.len()
        };
        let open = || {
            let session = listening_on_loopback();
            // SAFETY: the session is live and owned by this frame.
            let handle = unsafe { session_handle(z_session_loan(&session)) };
            let engine = engine_held(handle.expect("an open session has its handle")).clone();
            (session, engine)
        };
        let (mut one, one_engine) = open();
        let (mut other, other_engine) = open();
        let places = free(&one_engine);
        assert!(places > 0, "the session's limit admits advanced publishers");
        assert_eq!(
            free(&one_engine),
            places,
            "a claim given back is free again"
        );

        let drops = core::cell::Cell::new(0);
        let held: Vec<*mut Counted<'_>> = (0..places)
            .map(|_| {
                Slot::take_entity(&one_engine, Kind::AdvancedPublisher)
                    .expect("a place for each the limit admits")
                    .fill(Counted(&drops))
            })
            .collect();
        assert!(
            Slot::<Counted<'_>>::take_entity(&one_engine, Kind::AdvancedPublisher).is_none(),
            "none past the session's limit"
        );
        let theirs = Slot::take_entity(&other_engine, Kind::AdvancedPublisher)
            .expect("another session's places are its own")
            .fill(Counted(&drops));
        assert_eq!(
            free(&other_engine),
            places - 1,
            "the other lent one of its own"
        );
        for object in held {
            // SAFETY: each object was filled above and is released once.
            unsafe { release_entity(object) };
        }
        // SAFETY: as above.
        unsafe { release_entity(theirs) };
        assert_eq!(drops.get(), places + 1, "each object is dropped once");
        assert_eq!(free(&one_engine), places);
        assert_eq!(free(&other_engine), places);

        let unfilled = Slot::<u64>::take_entity(&one_engine, Kind::AdvancedPublisher)
            .expect("a place given back");
        assert_eq!(free(&one_engine), places - 1);
        drop(unfilled);
        assert_eq!(free(&one_engine), places);
        assert!(
            Slot::<u64>::take_entity(&one_engine, Kind::Sample).is_none(),
            "a kind that is no entity has no place"
        );

        drop((one_engine, other_engine));
        // SAFETY: each session is live and owned here, and given up by this call.
        unsafe {
            z_session_drop(z_session_move(&mut one));
            z_session_drop(z_session_move(&mut other));
        }
    }

    /// An entity its owner lets go of while a hold counted in it stands, its count made where it
    /// lies, has its object dropped at once and its place left to that hold, whose drop gives it
    /// back; one let go of with nothing held gives its place back at once. Turned red by a release
    /// that gives the place back under a hold still counted in it, or never.
    #[cfg(all(feature = "peer", feature = "advanced"))]
    #[test]
    #[cfg_attr(
        miri,
        ignore = "the test opens a session on the host's network, a free port and its \
                  sockets, which the interpreter does not have"
    )]
    #[cfg(feature = "link-tcp")]
    fn an_entitys_place_goes_back_with_the_last_of_its_owner_and_holds() {
        use crate::session::{
            engine_held, listening_on_loopback, session_handle, z_session_drop, z_session_loan,
            z_session_move,
        };

        let mut session = listening_on_loopback();
        // SAFETY: the session is live and owned by this frame.
        let handle = unsafe { session_handle(z_session_loan(&session)) };
        let engine = engine_held(handle.expect("an open session has its handle")).clone();
        // How many advanced publisher places `engine` has free: each claimed, then all given back.
        let free = |engine: &crate::session::EngineHold| {
            let claimed: Vec<Slot<u64>> =
                core::iter::from_fn(|| Slot::<u64>::take_entity(engine, Kind::AdvancedPublisher))
                    .collect();
            claimed.len()
        };
        let places = free(&engine);
        assert!(places > 0, "the session's limit admits advanced publishers");

        let drops = core::cell::Cell::new(0);
        // Filled as a door fills an entity's place, its count made where it stays.
        let object = Slot::<Answering<Counted<'_>>>::take_entity(&engine, Kind::AdvancedPublisher)
            .expect("an advanced publisher's place")
            .fill_answering(Counted(&drops), ())
            .cast::<Counted<'_>>();
        // SAFETY: `object` was filled for an `Answering` just above, and its owner holds it.
        let held = unsafe { hold_entity::<_, ()>(object) };
        // SAFETY: as above; the owner lets go of `object` once, here, with the hold standing.
        unsafe { retire_entity::<_, ()>(object) };
        assert_eq!(drops.get(), 1, "the owner's release drops the object");
        assert_eq!(free(&engine), places - 1, "the hold keeps the place");
        drop(held);
        assert_eq!(free(&engine), places, "the hold's drop gave it back");

        let object = Slot::take_entity(&engine, Kind::AdvancedPublisher)
            .expect("an advanced publisher's place")
            .fill(Answering::keeping(Counted(&drops), ()))
            .cast::<Counted<'_>>();
        // SAFETY: as above, with no closure counted.
        unsafe { retire_entity::<_, ()>(object) };
        assert_eq!(drops.get(), 2);
        assert_eq!(free(&engine), places, "the owner gave it back itself");

        drop(engine);
        // SAFETY: the session is live and owned here, and given up by this call.
        unsafe { z_session_drop(z_session_move(&mut session)) };
    }

    /// A keep of an entity's place holds it past its owner's release; the keep's drop gives the
    /// place back. Turned red by a release that gives the place back under a keep.
    #[cfg(all(feature = "peer", feature = "advanced"))]
    #[test]
    #[cfg_attr(
        miri,
        ignore = "the test opens a session on the host's network, a free port and its \
                  sockets, which the interpreter does not have"
    )]
    #[cfg(feature = "link-tcp")]
    fn a_kept_place_outlives_its_owner() {
        use crate::session::{
            engine_held, listening_on_loopback, session_handle, z_session_drop, z_session_loan,
            z_session_move,
        };

        let mut session = listening_on_loopback();
        // SAFETY: the session is live and owned by this frame.
        let handle = unsafe { session_handle(z_session_loan(&session)) };
        let engine = engine_held(handle.expect("an open session has its handle")).clone();
        // How many advanced publisher places `engine` has free: each claimed, then all given back.
        let free = |engine: &crate::session::EngineHold| {
            let claimed: Vec<Slot<u64>> =
                core::iter::from_fn(|| Slot::<u64>::take_entity(engine, Kind::AdvancedPublisher))
                    .collect();
            claimed.len()
        };
        let places = free(&engine);

        let drops = core::cell::Cell::new(0);
        let object = Slot::take_entity(&engine, Kind::AdvancedPublisher)
            .expect("an advanced publisher's place")
            .fill(Answering::keeping(Counted(&drops), ()))
            .cast::<Counted<'_>>();
        // SAFETY: `object` was filled for an `Answering` just above, and its owner holds it.
        let kept = unsafe { keep_entity::<_, ()>(object) };
        // SAFETY: as above; the owner lets go of `object` once, here.
        unsafe { retire_entity::<_, ()>(object) };
        assert_eq!(drops.get(), 1, "the owner's release drops the object");
        assert_eq!(free(&engine), places - 1, "the keep holds the place");
        drop(kept);
        assert_eq!(free(&engine), places, "the keep's drop gave it back");

        drop(engine);
        // SAFETY: the session is live and owned here, and given up by this call.
        unsafe { z_session_drop(z_session_move(&mut session)) };
    }

    /// What a place keeps is ended once, as the place goes back: by the last keep let go of after
    /// the owner's release, or by the owner's release when nothing else holds the place, and never
    /// while a keep stands. Turned red by a give-back that does not end what is kept (a
    /// `give_back_answering` that reads no `KeptPast::END`, or a `retire_answering` that goes
    /// through `retire_lent` for a part with an end), or one that ends it under a keep.
    #[cfg(all(feature = "peer", feature = "advanced"))]
    #[test]
    #[cfg_attr(
        miri,
        ignore = "the test opens a session on the host's network, a free port and its \
                  sockets, which the interpreter does not have"
    )]
    #[cfg(feature = "link-tcp")]
    fn what_a_place_keeps_is_ended_once_as_the_place_goes_back() {
        use crate::session::{
            engine_held, listening_on_loopback, session_handle, z_session_drop, z_session_loan,
            z_session_move,
        };

        /// A kept part whose place ends it, counting each end in the cell it names.
        struct Ended<'a>(&'a core::cell::Cell<usize>);

        impl KeptPast for Ended<'_> {
            const END: Option<unsafe fn(*mut Self)> = Some(count_end);
        }

        /// # Safety
        /// `kept` is a live `Ended`.
        unsafe fn count_end(kept: *mut Ended<'_>) {
            // SAFETY: the caller's.
            let ends = unsafe { (*kept).0 };
            ends.set(ends.get() + 1);
        }

        let mut session = listening_on_loopback();
        // SAFETY: the session is live and owned by this frame.
        let handle = unsafe { session_handle(z_session_loan(&session)) };
        let engine = engine_held(handle.expect("an open session has its handle")).clone();
        // How many advanced publisher places `engine` has free: each claimed, then all given back.
        let free = |engine: &crate::session::EngineHold| {
            let claimed: Vec<Slot<u64>> =
                core::iter::from_fn(|| Slot::<u64>::take_entity(engine, Kind::AdvancedPublisher))
                    .collect();
            claimed.len()
        };
        let places = free(&engine);

        let (drops, ends) = (core::cell::Cell::new(0), core::cell::Cell::new(0));
        let object = Slot::take_entity(&engine, Kind::AdvancedPublisher)
            .expect("an advanced publisher's place")
            .fill(Answering::keeping(Counted(&drops), Ended(&ends)))
            .cast::<Counted<'_>>();
        // SAFETY: `object` was filled for an `Answering` just above, and its owner holds it.
        let kept = unsafe { keep_entity::<_, Ended<'_>>(object) };
        // SAFETY: as above; the owner lets go of `object` once, here.
        unsafe { retire_entity::<_, Ended<'_>>(object) };
        assert_eq!(drops.get(), 1, "the owner's release drops the object");
        assert_eq!(ends.get(), 0, "a keep still holds what the place keeps");
        assert_eq!(free(&engine), places - 1);
        drop(kept);
        assert_eq!(ends.get(), 1, "the last keep's drop ended it, once");
        assert_eq!(free(&engine), places, "and gave the place back");

        let object = Slot::take_entity(&engine, Kind::AdvancedPublisher)
            .expect("an advanced publisher's place")
            .fill(Answering::keeping(Counted(&drops), Ended(&ends)))
            .cast::<Counted<'_>>();
        // SAFETY: as above, with nothing counted.
        unsafe { retire_entity::<_, Ended<'_>>(object) };
        assert_eq!(ends.get(), 2, "the owner, last, ended it");
        assert_eq!(
            free(&engine),
            places,
            "the owner gave the place back itself"
        );

        drop(engine);
        // SAFETY: the session is live and owned here, and given up by this call.
        unsafe { z_session_drop(z_session_move(&mut session)) };
    }

    /// A publisher's place, its owner let go of while a hold counted in it stands, has its object
    /// dropped at once and goes back with the hold's drop; one let go of with nothing held goes back
    /// at once; an advanced publisher's and an advanced subscriber's places do the same through the
    /// one body both kinds share. Turned red by a release that gives the place back under a hold, never, or to no
    /// session (`retire_lent` or `give_back_lent` reading the lender at the wrong place).
    #[cfg(all(feature = "peer", feature = "advanced"))]
    #[test]
    #[cfg_attr(
        miri,
        ignore = "the test opens a session on the host's network, a free port and its \
                  sockets, which the interpreter does not have"
    )]
    #[cfg(feature = "link-tcp")]
    fn a_counted_place_goes_back_with_the_last_of_its_owner_and_holds() {
        use crate::session::{
            engine_held, listening_on_loopback, session_handle, z_session_drop, z_session_loan,
            z_session_move,
        };

        let mut session = listening_on_loopback();
        // SAFETY: the session is live and owned by this frame.
        let handle = unsafe { session_handle(z_session_loan(&session)) };
        let engine = engine_held(handle.expect("an open session has its handle")).clone();
        // How many places of `kind` `engine` has free: each claimed, then all given back.
        let free = |kind: Kind| {
            let claimed: Vec<Slot<u64>> =
                core::iter::from_fn(|| Slot::<u64>::take_entity(&engine, kind)).collect();
            claimed.len()
        };
        let drops = core::cell::Cell::new(0);
        let kinds: &[Kind] = &[Kind::AdvancedPublisher, Kind::AdvancedSubscriber];
        for &kind in kinds {
            let places = free(kind);
            assert!(places > 0, "the session's limit admits the kind");

            let object = Slot::take_entity(&engine, kind)
                .expect("a place")
                .fill(Answering::keeping(Counted(&drops), ()))
                .cast::<Counted<'_>>();
            // SAFETY: `object` was filled for an `Answering` just above, and its owner holds it.
            let held = unsafe { hold_entity::<_, ()>(object) };
            // SAFETY: as above; the owner lets go of `object` once, here.
            unsafe { retire_entity::<_, ()>(object) };
            let dropped = drops.get();
            assert_eq!(free(kind), places - 1, "the hold keeps the place");
            drop(held);
            assert_eq!(free(kind), places, "the hold's drop gave it back");

            let object = Slot::take_entity(&engine, kind)
                .expect("a place")
                .fill(Answering::keeping(Counted(&drops), ()))
                .cast::<Counted<'_>>();
            // SAFETY: as above, with nothing counted.
            unsafe { retire_entity::<_, ()>(object) };
            assert_eq!(drops.get(), dropped + 1, "each release drops its object");
            assert_eq!(free(kind), places, "the owner gave it back itself");
        }
        assert_eq!(drops.get(), 2 * kinds.len(), "each object is dropped once");

        drop(engine);
        // SAFETY: the session is live and owned here, and given up by this call.
        unsafe { z_session_drop(z_session_move(&mut session)) };
    }

    /// Each kind the build keeps a place of is laid one of its object's layout, of bytes enough for
    /// the object and its lender, and every other kind is laid one of no bytes, which the rows of
    /// this ABI's places lay out no table for. Turned red by a kind the build keeps whose place is
    /// of no bytes, or one it does not keep that is laid one of some.
    #[test]
    fn each_built_kind_and_no_other_is_laid_an_objects_place() {
        use wz_session_core::session_tables::EntityKind;
        let built: Vec<(EntityKind, core::alloc::Layout)> = BUILT_KINDS
            .into_iter()
            .flatten()
            .filter_map(entity_place)
            .collect();
        assert_eq!(built.len(), ADVANCED.into_iter().flatten().count());
        for kind in EntityKind::ALL {
            let laid = object_place(kind);
            match built.iter().find(|(entity, _)| *entity == kind) {
                Some((_, layout)) => {
                    assert_eq!(laid, *layout, "{kind:?}");
                    assert!(laid.size() >= core::mem::size_of::<Lender>(), "{kind:?}");
                }
                None => assert_eq!(laid.size(), 0, "{kind:?} keeps no place"),
            }
        }
    }

    /// A subscriber, a queryable, a liveliness token, a liveliness subscriber, a matching listener
    /// and a declaration watch keep no place of their session's: their handles are their
    /// engine and their row ([`crate::entity_handle::EntityHandle`]), so the open lays none out
    /// for them and no kind of the build names their entity kinds; nor do a publisher and a
    /// querier, whose handles name their filter's row, nor a transport or a link events listener,
    /// whose handles name their row of their session's face plane. The CONTROL is an advanced publisher,
    /// which keeps one. Turned red by a place laid out for any of the ten.
    #[test]
    fn a_kind_whose_handle_is_its_row_keeps_no_place() {
        use wz_session_core::session_tables::EntityKind;
        let placed: Vec<EntityKind> = BUILT_KINDS
            .into_iter()
            .flatten()
            .filter_map(|kind| Some(entity_place(kind)?.0))
            .collect();
        #[cfg(feature = "advanced")]
        assert!(
            placed.contains(&EntityKind::AdvancedPublisher),
            "CONTROL: an advanced publisher keeps a place"
        );
        for kind in [
            EntityKind::Publisher,
            EntityKind::Querier,
            EntityKind::Subscriber,
            EntityKind::Queryable,
            EntityKind::Token,
            EntityKind::LivelinessSubscriber,
            EntityKind::MatchingListener,
            EntityKind::DeclWatch,
            EntityKind::TransportEventsListener,
            EntityKind::LinkEventsListener,
        ] {
            assert!(!placed.contains(&kind), "{kind:?} keeps no place");
        }
    }

    /// No pending get keeps a place, a program's, told its end or not, or an advanced subscriber's:
    /// the engine's row of each holds its callback and how its end is told. Its session still
    /// keeps rows of pending gets, which those gets take: the CONTROL of a build that asks gets.
    /// Turned red by a get's place laid out again, or by a build whose rows of pending gets went
    /// with the places.
    #[test]
    fn no_pending_get_is_laid_out_a_place() {
        use wz_session_core::session_tables::EntityKind;
        let placed = BUILT_KINDS
            .into_iter()
            .flatten()
            .filter_map(|kind| Some(entity_place(kind)?.0))
            .any(|entity| matches!(entity, EntityKind::PendingGet));
        assert!(!placed, "a pending get keeps no place");
        #[cfg(any(feature = "query", feature = "advanced"))]
        {
            use crate::session::opening_limits;
            use wz_capi_coop::arena::entity_rows;
            let limits = opening_limits();
            let rows = entity_rows(&limits).expect("the opening limits are the build's");
            assert!(
                rows.of_kind(EntityKind::PendingGet) >= 1,
                "CONTROL: the build's gets have rows"
            );
        }
    }

    /// Every kind of entity the build has, whose door it exports, is laid at least one place in
    /// the arena of a session that opens under the opening limits and states nothing; and queriers
    /// and liveliness subscribers are laid as many as the build's value, what the session opens
    /// with, so a program holds a second of each. Turned red by a kind left out of the rows
    /// (`entity_rows` in `wz-capi-coop`) or a session laid out under counts below the build's
    /// bound.
    #[test]
    fn every_built_kind_is_laid_a_place_by_the_open_of_a_session_that_states_nothing() {
        use crate::session::opening_limits;
        use wz_capi_coop::arena::entity_rows;
        let limits = opening_limits();
        let rows = entity_rows(&limits).expect("the opening limits are the build's");
        let built: Vec<(Kind, wz_session_core::session_tables::EntityKind)> = BUILT_KINDS
            .into_iter()
            .flatten()
            .filter_map(|kind| Some((kind, entity_place(kind)?.0)))
            .collect();
        #[cfg(feature = "advanced")]
        assert!(
            built
                .iter()
                .any(|(kind, _)| *kind == Kind::AdvancedPublisher),
            "CONTROL: a build with advanced publishers has their places"
        );
        for (kind, entity) in &built {
            assert!(
                rows.of_kind(*entity) >= 1,
                "{kind:?} is a kind the build has, and its session is laid no place for one"
            );
        }
        #[cfg(feature = "query")]
        if let Some(queriers) = limits.max_queriers().most() {
            assert_eq!(
                rows.of_kind(wz_session_core::session_tables::EntityKind::Querier),
                queriers
            );
        }
        #[cfg(feature = "liveliness")]
        if let Some(liveliness) = limits.max_liveliness_subscriptions().most() {
            assert_eq!(
                rows.of_kind(wz_session_core::session_tables::EntityKind::LivelinessSubscriber),
                liveliness
            );
        }
    }

    /// The lender of a lent place lies past its object and within the place, aligned for itself,
    /// for objects of several sizes and alignments: the take writes it there before the object is
    /// written, so a fill that wrote over it, or a place with no room for it, would lose the
    /// session that lent the place. Turned red by a `LENDER_AT` that is not `InSession`'s own
    /// offset of its lender.
    #[test]
    fn a_lent_places_lender_lies_past_its_object_within_the_place() {
        fn holds<T>() {
            let at = InSession::<T>::LENDER_AT;
            assert!(at >= core::mem::size_of::<T>(), "past the object");
            assert!(
                at + core::mem::size_of::<Lender>() <= InSession::<T>::LAYOUT.size(),
                "within the place"
            );
            assert_eq!(
                at % core::mem::align_of::<Lender>(),
                0,
                "aligned for itself"
            );
        }
        holds::<u8>();
        holds::<u64>();
        holds::<[u8; 13]>();
        holds::<crate::entity_handle::EntityHandle>();
    }

    /// A lent place whose fill is refused goes back to the session that lent it, its lender read
    /// where the take wrote it, and a filled one goes back at its release: the path a declaration
    /// the engine refuses takes. Turned red by an unfilled lent slot given back as a pool's place,
    /// or by a fill or a release that does not find the lender the take wrote.
    #[cfg(all(feature = "peer", feature = "advanced"))]
    #[test]
    #[cfg_attr(
        miri,
        ignore = "the test opens a session on the host's network, a free port and its \
                  sockets, which the interpreter does not have"
    )]
    #[cfg(feature = "link-tcp")]
    fn a_refused_fill_gives_the_lent_place_back_to_its_session() {
        use crate::session::{
            engine_held, listening_on_loopback, session_handle, z_session_drop, z_session_loan,
            z_session_move,
        };

        // How many advanced publisher places `engine` has free: each claimed, then all given back.
        let free = |engine: &crate::session::EngineHold| {
            let claimed: Vec<Slot<u64>> =
                core::iter::from_fn(|| Slot::<u64>::take_entity(engine, Kind::AdvancedPublisher))
                    .collect();
            claimed.len()
        };
        let mut session = listening_on_loopback();
        // SAFETY: the session is live and owned by this frame.
        let handle = unsafe { session_handle(z_session_loan(&session)) };
        let engine = engine_held(handle.expect("an open session has its handle")).clone();
        let places = free(&engine);
        assert!(places > 0, "the session's limit admits advanced publishers");

        let slot = Slot::<u64>::take_entity(&engine, Kind::AdvancedPublisher).expect("a place");
        assert_eq!(free(&engine), places - 1, "the slot holds its place");
        // SAFETY: the refused write writes nothing.
        let refused = unsafe { slot.try_fill_in_place(|_| Err::<(), i32>(7)) };
        assert_eq!(refused.err(), Some(7));
        assert_eq!(free(&engine), places, "a refused fill gives the place back");

        let drops = core::cell::Cell::new(0);
        let object = Slot::take_entity(&engine, Kind::AdvancedPublisher)
            .expect("a place")
            .fill(Counted(&drops));
        assert_eq!(free(&engine), places - 1, "a filled place stays lent");
        // SAFETY: the object was filled above and is released once.
        unsafe { release_entity(object) };
        assert_eq!(drops.get(), 1, "the object is dropped once");
        assert_eq!(free(&engine), places, "the release gives the place back");

        drop(engine);
        // SAFETY: the session is live and owned here, and given up by this call.
        unsafe { z_session_drop(z_session_move(&mut session)) };
    }

    /// What one entity of each kind takes of its session's arena for the ABI's object, printed for
    /// reading beside the engine's own rows of the kind: the place, the object and the session that
    /// lent it, and the record its table of places keeps once. Run with `cargo test -p wz-capi-pico --lib
    /// print_the_place_bytes_of_each_entity_kind -- --ignored --nocapture` under the features of
    /// the build to read.
    #[test]
    #[ignore = "a measurement printed for reading, not a check"]
    fn print_the_place_bytes_of_each_entity_kind() {
        let record = wz_session_core::byte_cells::LentByteCells::RECORD_BYTES;
        for (kind, layout) in BUILT_KINDS.into_iter().flatten().filter_map(entity_place) {
            std::println!(
                "place-row: {kind:?} place_bytes={} align={} table_record_bytes={record}",
                layout.size(),
                layout.align(),
            );
        }
    }
}
