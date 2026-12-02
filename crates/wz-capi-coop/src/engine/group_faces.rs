// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The groups a session holds beside its unicast links, and more than one
//! (`multicast-beside-unicast`, wz's own): the session's carrier of groups as a row for each group
//! its config states, walked by row. A build without the feature holds one group or its links, as
//! zenoh-pico's session holds one transport, and has none of this
//! (docs/design/d2-multicast-one-transport.md).

use super::group::{GroupCarrier, GroupFace, GroupSlot};
use wz_runtime_coop::group_transport::SplitGroup;
use wz_runtime_coop::session_drive::DynSink;
use wz_runtime_coop::transport::GroupRows;
use wz_runtime_coop::ClockSource;

impl<K: ?Sized + DynSink, C: ClockSource + 'static, G: SplitGroup + 'static> GroupCarrier<K, C, G> {
    /// Hold `group`, joined at the place `at` of the face table, in the row of its config's
    /// group, the join it replaces let go of; a group past the rows is let go of.
    pub(super) fn hold(&mut self, at: usize, group: GroupFace<K, C, G>) {
        if let Some(slot) = self.rows.get(group.row()) {
            // SAFETY: the carrier is held alone, so no reference to the row's join is live; the
            // handles of the row reach its other parts alone.
            unsafe { *slot.held.get() = Some((at, group)) };
        }
    }
}

impl<K: ?Sized + DynSink, C: ClockSource + 'static, G: SplitGroup + 'static> GroupRows
    for GroupCarrier<K, C, G>
{
    type Group = GroupFace<K, C, G>;

    fn placed(&self) -> impl Iterator<Item = (usize, &GroupFace<K, C, G>)> {
        self.rows
            .iter()
            .filter_map(|slot| GroupSlot::held(slot).map(|(at, group)| (*at, group)))
    }

    fn placed_mut(&mut self, at: usize) -> Option<&mut GroupFace<K, C, G>> {
        self.rows.iter().find_map(|slot| {
            // SAFETY: the carrier is held alone, so this is the one reference to the row's join.
            let held = unsafe { &mut *slot.held.get() };
            held.as_mut()
                .filter(|(place, _)| *place == at)
                .map(|(_, group)| group)
        })
    }

    fn let_go(&mut self, free: &mut dyn FnMut(usize)) {
        for slot in self.rows.iter() {
            // SAFETY: as in `Self::placed_mut`.
            if let Some((at, group)) = unsafe { &mut *slot.held.get() }.take() {
                drop(group);
                free(at);
            }
        }
    }
}
