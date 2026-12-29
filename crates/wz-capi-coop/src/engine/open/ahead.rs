// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The session's block taken before its config is read ([`crate::open_ahead`]), of the size the lend
//! asks for a session of the region its caller names.

use super::*;
#[cfg(wz_open_ahead)]
use crate::arena::PlanFrom;
use crate::arena::{OpenStorage, PlanShape, RegionSet};
#[cfg(wz_open_ahead)]
use crate::open_ahead::SettingsAt;
use crate::open_ahead::{AheadRows, OpenAhead};

impl<L: CoopLinks + 'static, C: ClockSource + Clone + 'static, Abi: EngineCallbacks>
    Session<L, C, Abi>
{
    /// What an open under `limits` takes past its arena: `None` in a build that takes no block
    /// ahead. A `const fn`, asked of the limits the build's regions are laid out under where the
    /// image holds no limits beside it for the sake of it.
    pub const fn ahead_rows(limits: &SessionLimits) -> Option<AheadRows> {
        #[cfg(wz_open_ahead)]
        let rows = match region::past_arena::<Abi>(limits) {
            #[cfg(not(wz_rows_late))]
            Some(past) => Some(AheadRows { past }),
            #[cfg(wz_rows_late)]
            Some(past) => match CountedRows::of(LaidLimits::of(limits)) {
                Ok(counts) => Some(AheadRows {
                    past,
                    late: region::rows_wait::<L, C, Abi>(limits),
                    places: crate::arena::PlacesWait::of(
                        <Abi::Places as wz_capi_port::AbiPlaces>::ROWS,
                        &counts.kinds,
                    ),
                }),
                // No region is laid out under them.
                Err(_) => None,
            },
            None => None,
        };
        #[cfg(not(wz_open_ahead))]
        let rows = {
            let _ = limits;
            None
        };
        rows
    }

    /// The block of a session of the region `storage` names, taken of its memory before the open
    /// reads a config (`crate::open_ahead`), with `rows` past its arena; `None` where the memory takes
    /// none ahead or has none to give, or the storage names no region, and the open then reads its
    /// config apart and answers for its memory where it always does. The block lends the open the room
    /// of an `R` too, in the session's first buffer: a session none of whose holds one is given no
    /// block ahead.
    ///
    /// `counted` answers the shape the config lays its session out in ([`PlanShape`]), and writes
    /// over the build's limits those it states. A build whose sessions may be of another shape than
    /// their kind's region (`runtime-plan`) asks it, and takes no block ahead for one that is, whose
    /// open lays its plan out from the config and asks for its block then.
    pub fn take_ahead<S: RegionSet + ?Sized, R>(
        storage: &OpenStorage<S>,
        rows: AheadRows,
        counted: impl FnOnce(&mut SessionLimits) -> Option<PlanShape>,
    ) -> Option<OpenAhead<R>> {
        #[cfg(wz_open_ahead)]
        let ahead = {
            let region = match storage.plan {
                PlanFrom::Regions { regions, at } => regions.region_at(at).ok()?,
                #[cfg(any(feature = "runtime-plan", test))]
                PlanFrom::Config => return None,
            };
            #[cfg(not(feature = "runtime-plan"))]
            let _ = counted;
            #[cfg(feature = "runtime-plan")]
            {
                let mut limits = SessionLimits::BUILD;
                let shape = counted(&mut limits)?;
                if region.shape.whole() != shape || !LaidLimits::of(&limits).are_the_builds() {
                    return None;
                }
            }
            let plan = region.plan();
            #[cfg(wz_queues_parted)]
            let reserved = plan.reserved_over(storage.memory.link_queues().is_some())?;
            #[cfg(not(wz_queues_parted))]
            let reserved = plan.reserved_bytes()?;
            #[cfg(wz_links_lent)]
            let room_at = {
                const {
                    assert!(
                        core::mem::align_of::<R>() <= wz_session_core::byte_cells::CELL_HEAD,
                        "a buffer lies on its head's alignment"
                    )
                };
                Self::arena_at().saturating_add(plan.first_buffer(core::mem::size_of::<R>())?)
            };
            let block = crate::image::AheadBlock::take::<StateLayout<FaceRec<C, L, Abi>, Abi>, Self>(
                rows.past,
                reserved,
                #[cfg(wz_rows_late)]
                plan.waits(rows.late, rows.places),
                storage.memory,
            )?;
            let engine = block.engine_at::<StateLayout<FaceRec<C, L, Abi>, Abi>, Self>();
            #[cfg(not(wz_links_lent))]
            let room = core::marker::PhantomData;
            #[cfg(wz_links_lent)]
            // SAFETY: the plan the block was taken by lays the buffer out that far into its arena,
            // which lies there in the block.
            let room = unsafe { block.byte_at(room_at) }.cast();
            // SAFETY: the engine's place lies in the block, aligned for an engine, so the places of
            // its fields lie in it and are not null; no reference to what is not written is made.
            unsafe {
                let core = Self::state_place(engine).as_ptr();
                // The session's own place of its limits; in a build whose holds keep them, the
                // engine's hold, which is the value and no more.
                let limits = SettingsRoom::limits_place(NonNull::new_unchecked(addr_of_mut!(
                    (*engine.as_ptr()).settings
                )))
                .unwrap_or(NonNull::new_unchecked(addr_of_mut!((*core).engine.limits)).cast());
                Some(OpenAhead {
                    room,
                    settings: SettingsAt {
                        limits: limits.cast(),
                        config: NonNull::new_unchecked(addr_of_mut!((*core).engine.config)).cast(),
                    },
                    block,
                })
            }
        };
        #[cfg(not(wz_open_ahead))]
        let ahead = {
            let _ = (storage, rows, counted);
            None
        };
        ahead
    }
}

#[cfg(all(test, feature = "std", wz_open_ahead))]
mod tests {
    use super::*;
    use crate::tests::client_config;
    use crate::tests::region::{taken_ahead, Paged};

    /// The addresses of the value at `place`.
    fn span<T>(place: NonNull<T>) -> core::ops::Range<usize> {
        let at = place.as_ptr().addr();
        at..at + core::mem::size_of::<T>()
    }

    /// The bytes of the value at `place`, each written as `byte`.
    ///
    /// # Safety
    /// `place` is valid for writes of a `T`, whose bytes nothing else reads or writes.
    unsafe fn fill<T>(place: NonNull<T>, byte: u8) {
        // SAFETY: the caller's.
        unsafe { place.as_ptr().write_bytes(byte, 1) };
    }

    /// Whether each byte of the value at `place` is `byte`.
    ///
    /// # Safety
    /// `place` was filled ([`fill`]) and is written by nothing meanwhile.
    unsafe fn holds<T>(place: NonNull<T>, byte: u8) -> bool {
        let size = core::mem::size_of::<T>();
        // SAFETY: the caller's: each byte of the place is written.
        let bytes = unsafe { core::slice::from_raw_parts(place.as_ptr().cast::<u8>(), size) };
        bytes.iter().all(|at| *at == byte)
    }

    /// The places an open reads its limits and its config to lie in the block taken for it, aligned
    /// and apart, and each takes a whole value beside the block's count, which gives the block back
    /// once. Turned red by a place past the block or not of its field, by one that lies on the other,
    /// or by one that lies on the count.
    #[test]
    fn the_places_a_config_is_read_to_lie_in_the_block_apart() {
        static PAGES: Paged = Paged::new();
        let OpenAhead {
            block,
            settings: SettingsAt { limits, config },
            ..
        } = taken_ahead::<()>(&client_config(), crate::arena::AnyMemory::of(&PAGES));
        assert!(limits.as_ptr().is_aligned());
        assert!(config.as_ptr().is_aligned());
        let (one, other, of) = (span(limits), span(config), PAGES.block());
        assert!(of.start <= one.start && one.end <= of.end);
        assert!(of.start <= other.start && other.end <= of.end);
        assert!(one.end <= other.start || other.end <= one.start);
        // SAFETY: both places lie in the block, apart, and no session is assembled in it.
        unsafe {
            fill(limits, 0x5a);
            fill(config, 0xa5);
            assert!(holds(limits, 0x5a));
            assert!(holds(config, 0xa5));
        }
        assert_eq!(PAGES.counts(), (1, 0));
        drop(block);
        assert_eq!(PAGES.counts(), (1, 1));
    }
}
