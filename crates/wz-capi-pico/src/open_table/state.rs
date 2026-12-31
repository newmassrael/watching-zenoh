// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A table read into a config.
//!
//! Each row is stated by the body that takes it of a program or of a document, so what a table can
//! state is what they take and it is refused what they refuse.

use alloc::vec::Vec;

#[cfg(any(feature = "config-drive", feature = "key-set-closed"))]
use super::frame::absent_part;
use super::frame::{absent, Part, Row, Rows, Stated, Table, NO_TABLE};
use super::taken;
use super::values::Values;
use crate::config::{ConfigState, KeyedValues, ValueText};
use crate::config_limits::ZEXT_CONFIG_LIMITS_KEY;
use crate::result::{ZResult, Z_ERR_CONFIG_INVALID_VALUE, Z_ERR_SYSTEM_OUT_OF_MEMORY};
use wz_session_core::bounded::push_heap_row;

/// One value of a key, the device's values in their places.
struct Filled<'f, 'v> {
    text: &'f str,
    values: &'f Values<'v>,
}

impl ValueText for Filled<'_, '_> {
    fn write_text(&self, out: &mut dyn core::fmt::Write) -> core::fmt::Result {
        // Why a text is refused was answered before any was written ([`key_row`]).
        let mut write = |piece: &str| {
            out.write_str(piece)
                .map_err(|core::fmt::Error| Z_ERR_CONFIG_INVALID_VALUE)
        };
        self.values
            .fill(self.text, &mut write)
            .map_err(|_| core::fmt::Error)
    }
}

/// The values of a table's keys but the limits', which the config judges alone.
struct Keys<'k, 'v> {
    rows: Rows<'static>,
    values: &'k Values<'v>,
}

impl KeyedValues for Keys<'_, '_> {
    fn each(
        &self,
        take: &mut dyn FnMut(u8, &dyn ValueText) -> core::fmt::Result,
    ) -> core::fmt::Result {
        // Each row was read, and its key judged, before any is handed on.
        for row in self.rows.filter_map(Result::ok) {
            let Ok(key) = u8::try_from(row.word(0)) else {
                continue;
            };
            if key != ZEXT_CONFIG_LIMITS_KEY {
                let (text, values) = (row.text(1), self.values);
                take(key, &Filled { text, values })?;
            }
        }
        Ok(())
    }
}

/// The key `row` states a value of, once its text has the device's values it names. The key of
/// limits is judged as it is inserted and takes no value of a device's.
fn key_row(row: &Row<'_>, values: &Values<'_>) -> Result<u8, ZResult> {
    let key = u8::try_from(row.word(0)).map_err(|_| NO_TABLE)?;
    if key == ZEXT_CONFIG_LIMITS_KEY {
        Values::none().fill(row.text(1), &mut |_| Ok(()))?;
    } else {
        values.fill(row.text(1), &mut |_| Ok(()))?;
    }
    Ok(key)
}

/// What rows of several parts state together, gathered until each was read.
#[derive(Default)]
struct Gathered<'t> {
    ids: Vec<(wz_session_core::wire_id::ExprId, &'t str)>,
    holders: Vec<u128>,
    #[cfg(feature = "listen-set")]
    shares: Vec<wz_session_core::listen_shares::ListenShare>,
}

/// What `table` states, stated of `state`, which states nothing, with the device's `values` where its
/// texts name them. Refused, `state` holds what was stated before the refusal and is good for nothing.
pub(crate) fn state_config(
    state: &mut ConfigState,
    table: &Table<'static>,
    values: &Values<'_>,
) -> Result<(), ZResult> {
    let mut gathered = Gathered::default();
    for part in table.parts() {
        match part? {
            Stated::Rows(part, rows) => {
                for row in rows {
                    state_row(state, part, &row?, values, &mut gathered)?;
                }
            }
            Stated::Unknown {
                number,
                refused: true,
                ..
            } => return Err(absent(format_args!("the part numbered {number}"))),
            Stated::Unknown { number, len, .. } => {
                wz_session_core::diag_info!(
                    "the open table's part numbered {} ({} bytes) is of a later library's",
                    number,
                    len
                );
            }
        }
    }
    // Every key at once, so a config takes them all or none as it takes a document's.
    let rows = table.rows_of(Part::Keys);
    taken(state.insert_each(&Keys { rows, values }))?;
    let Gathered {
        ids,
        holders,
        #[cfg(feature = "listen-set")]
        shares,
    } = gathered;
    #[cfg(feature = "listen-set")]
    if !shares.is_empty() {
        state.listen_shares =
            wz_session_core::listen_shares::ListenShares::of(&shares).ok_or(NO_TABLE)?;
    }
    #[cfg(feature = "shared-key-ids")]
    state.policies.state_key_ids(&ids, holders)?;
    #[cfg(not(feature = "shared-key-ids"))]
    drop((ids, holders));
    state.policies.judge_stated()?;
    values.all_named()
}

/// `value` held after the rows of `rows`.
fn hold<T>(rows: &mut Vec<T>, value: T) -> Result<(), ZResult> {
    push_heap_row(rows, value).map_err(|_| Z_ERR_SYSTEM_OUT_OF_MEMORY)
}

/// The sixteen bytes of the zid in the first field of `row`.
fn zid_of(row: &Row<'_>) -> Result<[u8; 16], ZResult> {
    row.raw(0).try_into().map_err(|_| NO_TABLE)
}

/// `row` of `part` stated of `state`.
// Out of line, as the two rows with the most in them are: what one row takes of the stack is given back
// before the next is read, and lies beside no other's.
#[inline(never)]
fn state_row(
    state: &mut ConfigState,
    part: Part,
    row: &Row<'static>,
    values: &Values<'_>,
    gathered: &mut Gathered<'static>,
) -> Result<(), ZResult> {
    match part {
        Part::Keys => {
            if key_row(row, values)? == ZEXT_CONFIG_LIMITS_KEY {
                taken(state.insert(ZEXT_CONFIG_LIMITS_KEY, row.text(1)))?;
            }
        }
        Part::KeyIds if cfg!(feature = "shared-key-ids") => {
            let id = u16::try_from(row.word(0)).map_err(|_| NO_TABLE)?;
            hold(&mut gathered.ids, (id, row.text(1)))?;
        }
        Part::KeyHolders if cfg!(feature = "group-key-form") => {
            hold(&mut gathered.holders, u128::from_le_bytes(zid_of(row)?))?;
        }
        #[cfg(feature = "link-settings")]
        Part::Links => {
            let locator = values.filled(row.text(0))?;
            let settings = settings_of(row, 1)?;
            state
                .beside_mut()
                .link_settings
                .state(&locator, settings)
                .map_err(crate::link_settings::refusal_code)?;
        }
        #[cfg(feature = "link-settings")]
        Part::Nodes => {
            let zid = zid_of(row)?;
            let settings = settings_of(row, 1)?;
            state
                .beside_mut()
                .link_settings
                .state_node(&zid, settings)
                .map_err(crate::link_settings::refusal_code)?;
        }
        #[cfg(feature = "link-settings")]
        Part::Paths => state_path(state, row, values)?,
        #[cfg(feature = "session-groups")]
        Part::Groups => state_group(state, row, values)?,
        #[cfg(feature = "key-set-closed")]
        Part::KeySet => state.key_set = Some(key_set_of(row)?),
        #[cfg(feature = "peer-slots")]
        Part::PeerSlots => state.peer_slots = peer_slots_of(row.raw(0))?,
        #[cfg(feature = "config-drive")]
        Part::Drive => {
            let drive = u8::try_from(row.word(0)).ok();
            state.drive = drive
                .and_then(crate::drive_mode::Drive::of)
                .ok_or_else(|| absent_part(part))?;
        }
        #[cfg(feature = "listen-set")]
        Part::ListenShares => {
            let share = wz_session_core::listen_shares::ListenShare {
                entry: u8::try_from(row.word(0)).map_err(|_| NO_TABLE)?,
                accept_pending: u16::try_from(row.word(1)).map_err(|_| NO_TABLE)?,
            };
            hold(&mut gathered.shares, share)?;
        }
        Part::MadeOfNull => state.made_of_null = row.word(0) != 0,
        #[cfg(feature = "key-wire-forms")]
        Part::KeyForms => {
            // The locator is the device's to fill as the endpoint's own is.
            let locator = values.filled(row.text(0))?;
            state.policies.state_key_form(&locator, row.text(1))?;
        }
        part => state.policies.state_row(part, row)?,
    }
    Ok(())
}

/// The members the field at `at` of `row` states of a link.
#[cfg(feature = "link-settings")]
fn settings_of(
    row: &Row<'_>,
    at: usize,
) -> Result<wz_session_core::link_settings::LinkSettings, ZResult> {
    use wz_session_core::link_settings::LinkSettings;
    let mut settings = LinkSettings::default();
    for member in row.rows(at) {
        let member = member?;
        let (number, value) = (member.word(0), member.long(1));
        let stated =
            u8::try_from(number).is_ok_and(|number| settings.state_numbered(number, value));
        if !stated {
            return Err(absent(format_args!(
                "a link's setting numbered {number} as {value}"
            )));
        }
    }
    Ok(settings)
}

/// The path `row` states.
#[cfg(feature = "link-settings")]
#[inline(never)]
fn state_path(state: &mut ConfigState, row: &Row<'_>, values: &Values<'_>) -> Result<(), ZResult> {
    use path_task::{LEASE_APART, RECEIVE};
    use wz_session_core::link_settings::PathTasks;
    use wz_session_core::policy::SubscriberOverload;
    use wz_session_core::policy_binding::PolicyValue;
    let mut links = Vec::new();
    for link in row.rows(1) {
        hold(&mut links, values.filled(link?.text(0))?)?;
    }
    let mut members = Vec::new();
    for link in &links {
        hold(&mut members, &**link)?;
    }
    let asked = row.word(3);
    if asked & !(RECEIVE | LEASE_APART) != 0 {
        return Err(absent(format_args!("a task of a path's")));
    }
    let bound = |at: usize| {
        usize::try_from(row.long(at))
            .map(core::num::NonZeroUsize::new)
            .map_err(|_| absent(format_args!("a path's bound of {}", row.long(at))))
    };
    let overload = row.text(7);
    let overload = SubscriberOverload::ALL
        .iter()
        .copied()
        .find(|value| value.id() == overload)
        .ok_or_else(|| absent(format_args!("a path's dispatch_overload {overload}")))?;
    let tasks = crate::link_settings::tasks_run_here(PathTasks {
        receive: asked & RECEIVE != 0,
        lease_apart: asked & LEASE_APART != 0,
        dispatch_bytes: bound(4)?,
        dispatch_events: bound(5)?,
        dispatch_callbacks: bound(6)?,
        dispatch_overload: overload,
    })?;
    let settings = settings_of(row, 2)?;
    state
        .beside_mut()
        .link_settings
        .state_path(row.text(0), &members, settings, tasks)
        .map_err(crate::link_settings::path_refusal_code)
}

/// The tasks a path's row asks, a bit each.
#[cfg(feature = "link-settings")]
pub(super) mod path_task {
    /// `PathTasks::receive`.
    pub(crate) const RECEIVE: u32 = 1;
    /// `PathTasks::lease_apart`.
    pub(crate) const LEASE_APART: u32 = 1 << 1;
}

/// Whose a group's row is.
#[cfg(feature = "session-groups")]
pub(super) mod group_from {
    /// A program's (`zext_config_group`).
    pub(crate) const PROGRAM: u32 = 1;
    /// The document's `zext/groups`.
    pub(crate) const DOCUMENT: u32 = 2;
    /// The document's listen list.
    pub(crate) const LISTENED: u32 = 3;
}

/// The group `row` states.
#[cfg(feature = "session-groups")]
#[inline(never)]
fn state_group(state: &mut ConfigState, row: &Row<'_>, values: &Values<'_>) -> Result<(), ZResult> {
    use crate::session_groups::{loopback_of, GroupOptions, GroupRow};
    let id = Some(row.text(1)).filter(|id| !id.is_empty());
    let locator = values.filled(row.text(2))?;
    let number = |at: usize| match u16::try_from(row.word(at)) {
        Ok(0) => Ok(None),
        Ok(number) => Ok(Some(number)),
        Err(_) => Err(NO_TABLE),
    };
    let loopback = u8::try_from(row.word(3)).map_err(|_| NO_TABLE)?;
    let options = GroupOptions {
        loopback: loopback_of(loopback)
            .map_err(|_| absent(format_args!("the loopback numbered {loopback}")))?,
        members: number(4)?,
        batch_bytes: number(5)?,
    };
    let group = GroupRow::judged(id, &locator, options)?;
    match row.word(0) {
        group_from::PROGRAM => state.beside_mut().groups.state(group),
        group_from::DOCUMENT => state.policies.state_group(group),
        group_from::LISTENED => state.beside_mut().listed_groups.state(group),
        from => Err(absent(format_args!(
            "a group from the place numbered {from}"
        ))),
    }
}

/// The key set `row` states, whose arrays it borrows of the table: they lie there as
/// `zext_key_set_t` lays them out, for a target that reads a number's low byte first. For another they
/// would be a copy the session keeps, which no reader makes.
#[cfg(feature = "key-set-closed")]
fn key_set_of(
    row: &Row<'static>,
) -> Result<wz_session_core::key_catalogue::KeyCatalogue<'static>, ZResult> {
    use crate::key_set::{zext_key_set_entity_t, zext_key_set_t};
    if cfg!(target_endian = "big") {
        return Err(absent_part(Part::KeySet));
    }
    /// The elements `raw` holds, `NO_TABLE` for bytes that are no whole number of them.
    fn count<T>(raw: &[u8]) -> Result<usize, ZResult> {
        let size = core::mem::size_of::<T>();
        raw.len()
            .checked_div(size)
            .filter(|count| count.checked_mul(size) == Some(raw.len()))
            .ok_or(NO_TABLE)
    }
    let [text, ends, offsets, members, entities] = [0, 1, 2, 3, 4].map(|at| row.raw(at));
    let set = zext_key_set_t {
        struct_size: core::mem::size_of::<zext_key_set_t>(),
        text: text.as_ptr().cast(),
        text_len: text.len(),
        ends: ends.as_ptr().cast(),
        key_count: count::<u32>(ends)?,
        offsets: offsets.as_ptr().cast(),
        offset_count: count::<u32>(offsets)?,
        members: members.as_ptr().cast(),
        member_count: count::<u32>(members)?,
        entities: entities.as_ptr().cast(),
        entity_count: count::<zext_key_set_entity_t>(entities)?,
    };
    // SAFETY: each array is bytes of the table, readable and unchanged for `'static` as the reader's
    // caller promised, and holds the count of elements stated of it, each a plain number.
    unsafe { crate::key_set::judged(&set) }
}

/// The rows of peers `raw` holds, borrowed of the table as [`key_set_of`]'s arrays are.
#[cfg(feature = "peer-slots")]
fn peer_slots_of(
    raw: &'static [u8],
) -> Result<&'static [wz_session_core::link_restriction::PeerSlotRow], ZResult> {
    use wz_session_core::link_restriction::PeerSlotRow;
    const ROW: usize = core::mem::size_of::<PeerSlotRow>();
    const _: () = assert!(core::mem::align_of::<PeerSlotRow>() == 1);
    let (rows, left) = raw.as_chunks::<ROW>();
    if !left.is_empty() {
        return Err(NO_TABLE);
    }
    // SAFETY: a row is bytes alone, each of any value, with none between them, so `ROW` bytes at any
    // address are one; the borrow is the table's.
    let rows =
        unsafe { core::slice::from_raw_parts(rows.as_ptr().cast::<PeerSlotRow>(), rows.len()) };
    crate::peer_slots::admitted(rows)
}

#[cfg(all(test, feature = "peer-slots", feature = "key-set-closed"))]
mod tests {
    use super::*;
    use crate::open_table::door::zext_open_device_t;
    use crate::open_table::tests::{
        counted, joined, key_set, part, peer_slot, refusal, stated, table,
    };

    /// The rows a config lends are the table's own bytes, which outlive the session, and no copy: the
    /// slots of its peers and the arrays of its key set. Turned red by either copied, which would be
    /// memory no reader counts, or by an array found at another place of the row.
    #[test]
    fn a_config_borrows_a_tables_rows_where_they_lie() {
        let peer = peer_slot();
        let table = table(&[
            part(18, &[key_set()]),
            part(19, &[joined(&[counted(&peer)])]),
        ]);
        let config = stated(&table, &zext_open_device_t::NOTHING).expect("both are taken");
        let within = |at: *const u8| table.as_ptr_range().contains(&at.cast());
        let state = config.state();
        let [slot] = state.peer_slots else {
            panic!("one peer's row: {:?}", state.peer_slots);
        };
        assert_eq!((slot.zid, slot.zid_len, slot.slot), ([0xa1; 16], 16, 35));
        assert!(within(core::ptr::from_ref(slot).cast()));
        let (text, ends, _, _, entities) = state.key_set.as_ref().expect("a key set").arrays();
        assert_eq!((text, ends), ("lab/ks/outlab/ks/pub", [10, 20].as_slice()));
        assert!(within(text.as_ptr()) && within(ends.as_ptr().cast()));
        assert!(within(entities.as_ptr().cast()));
        // Rows of no whole row are no table.
        let short = joined(&[counted(&peer[..20])]);
        assert_eq!(refusal(&[part(19, &[short])]), NO_TABLE);
    }
}
