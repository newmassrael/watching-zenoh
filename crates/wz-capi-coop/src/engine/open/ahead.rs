// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The session's block taken before its config is read ([`crate::open_ahead`]), of the size the lend
//! would ask for a session of the region its caller names.

use super::*;
#[cfg(wz_open_ahead)]
use crate::arena::PlanFrom;
use crate::arena::{OpenStorage, RegionSet};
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
            Some(past) => Some(AheadRows {
                past,
                #[cfg(wz_rows_late)]
                late: region::rows_wait::<L, C, Abi>(region::rows_kept(limits)),
            }),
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
    /// of an `R` too, where its first link's buffer holds one.
    pub fn take_ahead<S: RegionSet + ?Sized, R>(
        storage: &OpenStorage<S>,
        rows: AheadRows,
    ) -> Option<OpenAhead<R>> {
        #[cfg(wz_open_ahead)]
        let ahead = {
            let plan = match storage.plan {
                PlanFrom::Regions { regions, at } => regions.region_at(at).ok()?.plan(),
                #[cfg(any(feature = "runtime-plan", test))]
                PlanFrom::Config => return None,
            };
            #[cfg(wz_queues_parted)]
            let reserved = plan.reserved_over(storage.memory.link_queues().is_some())?;
            #[cfg(not(wz_queues_parted))]
            let reserved = plan.reserved_bytes()?;
            let block = crate::image::AheadBlock::take::<StateLayout<FaceRec<C, L, Abi>, Abi>, Self>(
                rows.past,
                reserved,
                #[cfg(wz_rows_late)]
                rows.late,
                storage.memory,
            )?;
            let engine = block.engine_at::<StateLayout<FaceRec<C, L, Abi>, Abi>, Self>();
            #[cfg(wz_links_lent)]
            let room = {
                const {
                    assert!(
                        core::mem::align_of::<R>() <= wz_session_core::byte_cells::CELL_HEAD,
                        "a buffer lies on its head's alignment"
                    )
                };
                plan.first_receive_buffer()
                    .filter(|(_, bytes)| *bytes >= core::mem::size_of::<R>())
                    // SAFETY: the plan the block was taken by lays the buffer out that far into its
                    // arena.
                    .map(|(at, _)| {
                        unsafe { block.byte_at(Self::arena_at().saturating_add(at)) }.cast()
                    })
            };
            // A link's buffers are its own, taken as it opens.
            #[cfg(not(wz_links_lent))]
            let room = None;
            // SAFETY: the engine's place lies in the block, aligned for an engine, so the places of
            // its fields lie in it and are not null; no reference to what is not written is made.
            unsafe {
                let core = Self::state_place(engine).as_ptr();
                Some(OpenAhead {
                    room,
                    limits: NonNull::new_unchecked(addr_of_mut!((*core).engine.limits)),
                    config: NonNull::new_unchecked(addr_of_mut!((*core).engine.config)),
                    block,
                })
            }
        };
        #[cfg(not(wz_open_ahead))]
        let ahead = {
            let _ = (storage, rows);
            None
        };
        ahead
    }
}
