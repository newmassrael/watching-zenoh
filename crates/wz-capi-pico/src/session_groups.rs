// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! One session in several multicast groups, from C: `zext_config_group` adds a group row to a
//! config, beside the group its listen key names, and the `zext/groups` member of a configuration
//! document and the group entries of its `listen/endpoints` state rows of their own
//! (`docs/design/pico-session-groups.md`). The open composes the rows once, judges them and hands
//! each to the engine as a group of the session, in the slot its place among the groups names.
//!
//! A door wz has and zenoh-pico does not, so it is `zext_*`, declared in `zext.h`, and part of the
//! unstable surface: the `session-groups` capability implies `unstable-api`. A config that states
//! no row opens as it always has.

use alloc::string::String;
use alloc::vec::Vec;
use core::ffi::{c_char, CStr};

use wz_session_core::group_locator::{parse_group_locator, PairRule};
use wz_session_core::link_restriction::{LinkName, LinkSlot};
use wz_session_core::policy::MulticastLoopback;

use crate::abi::z_loaned_config_t;
use crate::config::{stating, ConfigState};
use crate::result::{
    ZResult, ZEXT_ERR_UNSUPPORTED, Z_EINVAL, Z_ERR_CONFIG_FAILED_INSERT,
    Z_ERR_CONFIG_INVALID_VALUE, Z_ERR_NULL, Z_ERR_SYSTEM_OUT_OF_MEMORY,
};

/// The loopback a group's sockets take (`ZEXT_GROUP_LOOPBACK_*`).
pub type zext_group_loopback_t = u8;
/// The session's: its `multicast-loopback` policy.
pub const ZEXT_GROUP_LOOPBACK_SESSION: zext_group_loopback_t = 0;
/// The system's default.
pub const ZEXT_GROUP_LOOPBACK_OS_DEFAULT: zext_group_loopback_t = 1;
/// What the session sends to the group comes back to this host.
pub const ZEXT_GROUP_LOOPBACK_ON: zext_group_loopback_t = 2;
/// What the session sends to the group does not come back to this host.
pub const ZEXT_GROUP_LOOPBACK_OFF: zext_group_loopback_t = 3;

/// What one group row states beside its locator, sized by the program (`crate::sized_in`). Zero
/// is every member's default: the session's loopback, its member cap and its multicast batch.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct zext_group_options_t {
    /// The bytes of the struct the program was compiled with.
    pub struct_size: usize,
    /// The members the session admits in this group, 0 for `MAX_GROUP_MEMBERS`.
    pub members: u16,
    /// The batch the group's Join advertises and its sends fill, 0 for the session's multicast
    /// batch.
    pub batch_bytes: u16,
    /// The loopback of the group's sockets (`ZEXT_GROUP_LOOPBACK_*`).
    pub loopback: zext_group_loopback_t,
    /// Zero.
    pub reserved: [u8; 3],
}

// The tests' options start from it; the door writes its defaults row by row.
#[cfg(test)]
impl zext_group_options_t {
    /// Every member at its default, in a struct of this build's size.
    const DEFAULT: Self = Self {
        struct_size: size_of::<Self>(),
        loopback: ZEXT_GROUP_LOOPBACK_SESSION,
        reserved: [0; 3],
        members: 0,
        batch_bytes: 0,
    };
}

// The layout `zext.h` declares.
const _: () = {
    use core::mem::{offset_of, size_of};
    const WORD: usize = size_of::<usize>();
    assert!(offset_of!(zext_group_options_t, members) == WORD);
    assert!(offset_of!(zext_group_options_t, batch_bytes) == 2 + WORD);
    assert!(offset_of!(zext_group_options_t, loopback) == 4 + WORD);
    assert!(offset_of!(zext_group_options_t, reserved) == 5 + WORD);
    assert!(size_of::<zext_group_options_t>() == 8 + WORD);
};

// SAFETY: `#[repr(C)]`, `struct_size` first, and all-zero bytes are the default of every member.
crate::sized_in::sized_in!(unsafe zext_group_options_t, reserved: [reserved]);

/// The least batch a row may state: a Join and a frame's header fit with room for a message.
pub(crate) const MIN_GROUP_BATCH: u16 = 64;

/// How many group rows a layer of a config holds, and how many groups a session joins whatever its
/// own `MAX_SESSION_GROUPS`: the build's.
pub(crate) const GROUP_ROWS: usize = wz_session_core::caps::MAX_SESSION_GROUPS;

/// What a row states of its group beside its locator; each `None` leaves it to the session.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct GroupOptions {
    /// The loopback of the group's sockets.
    pub(crate) loopback: Option<MulticastLoopback>,
    /// The members the session admits in the group.
    pub(crate) members: Option<u16>,
    /// The batch the group's Join advertises.
    pub(crate) batch_bytes: Option<u16>,
}

impl GroupOptions {
    /// The options whose every value lies in its range: a member cap of 1 to
    /// `MAX_GROUP_MEMBERS` and a batch of at least [`MIN_GROUP_BATCH`]; `Z_EINVAL` otherwise.
    /// A batch past the session's is the open's to judge, which knows the session's.
    pub(crate) fn judged(self) -> Result<Self, ZResult> {
        let members_in_range = self.members.is_none_or(|members| {
            members != 0 && usize::from(members) <= wz_session_core::caps::MAX_GROUP_MEMBERS
        });
        let batch_in_range = self
            .batch_bytes
            .is_none_or(|batch| batch >= MIN_GROUP_BATCH);
        if members_in_range && batch_in_range {
            Ok(self)
        } else {
            Err(Z_EINVAL)
        }
    }
}

/// The code of a stated loopback, which [`loopback_of`] reads.
#[cfg(feature = "open-table-tool")]
pub(crate) fn loopback_code(loopback: Option<MulticastLoopback>) -> zext_group_loopback_t {
    match loopback {
        None => ZEXT_GROUP_LOOPBACK_SESSION,
        Some(MulticastLoopback::OsDefault) => ZEXT_GROUP_LOOPBACK_OS_DEFAULT,
        Some(MulticastLoopback::On) => ZEXT_GROUP_LOOPBACK_ON,
        Some(MulticastLoopback::Off) => ZEXT_GROUP_LOOPBACK_OFF,
    }
}

/// The loopback a code names, `None` for the session's, `Z_EINVAL` for a code no constant names.
pub(crate) fn loopback_of(
    code: zext_group_loopback_t,
) -> Result<Option<MulticastLoopback>, ZResult> {
    match code {
        ZEXT_GROUP_LOOPBACK_SESSION => Ok(None),
        ZEXT_GROUP_LOOPBACK_OS_DEFAULT => Ok(Some(MulticastLoopback::OsDefault)),
        ZEXT_GROUP_LOOPBACK_ON => Ok(Some(MulticastLoopback::On)),
        ZEXT_GROUP_LOOPBACK_OFF => Ok(Some(MulticastLoopback::Off)),
        _ => Err(Z_EINVAL),
    }
}

/// The options the program's struct states, every member checked: a code a constant names, and each
/// value in its range ([`GroupOptions::judged`]); `ZEXT_ERR_UNSUPPORTED` for a reserved byte set.
fn options_of(raw: &zext_group_options_t) -> Result<GroupOptions, ZResult> {
    if raw.reserved != [0; 3] {
        return Err(ZEXT_ERR_UNSUPPORTED);
    }
    GroupOptions {
        loopback: loopback_of(raw.loopback)?,
        members: (raw.members != 0).then_some(raw.members),
        batch_bytes: (raw.batch_bytes != 0).then_some(raw.batch_bytes),
    }
    .judged()
}

/// One group row: its name, the locator it joins, as the config writes it, and what it states of
/// its group.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct GroupRow {
    /// The row's name, by which a later row replaces it; `None` for an unnamed row.
    pub(crate) id: Option<LinkName>,
    /// The group's locator.
    pub(crate) endpoint: String,
    /// What the row states of its group.
    pub(crate) options: GroupOptions,
}

impl GroupRow {
    /// The row `id`, `endpoint` and `options` state, judged: `Z_EINVAL` for an id outside the
    /// name rule (`LinkName`), a locator that names no group the build reads (one past
    /// `MAX_GROUP_ENDPOINT_LEN` among them) and an option outside its range;
    /// `Z_ERR_CONFIG_FAILED_INSERT` when the heap has no room for the locator's text.
    pub(crate) fn judged(
        id: Option<&str>,
        endpoint: &str,
        options: GroupOptions,
    ) -> Result<Self, ZResult> {
        let id = id.map(LinkName::new).transpose().map_err(|_| Z_EINVAL)?;
        // A group is what pico's listen joins: a `udp/` locator that names its interface, or a
        // `reth/` one where the build has the raweth transport.
        if !crate::session::is_group_endpoint(endpoint) {
            return Err(Z_EINVAL);
        }
        parse_group_locator(endpoint, PairRule::OF_THE_BUILD).map_err(|_| Z_EINVAL)?;
        let options = options.judged()?;
        // Taken fallibly: a door of a C library answers a full heap rather than ending the program.
        let mut text = String::new();
        text.try_reserve_exact(endpoint.len())
            .map_err(|_| Z_ERR_CONFIG_FAILED_INSERT)?;
        text.push_str(endpoint);
        Ok(Self {
            id,
            endpoint: text,
            options,
        })
    }
}

/// The rows a layer of a config states, in the order they were first stated: at most
/// [`GROUP_ROWS`], a named row replaced in place by a later row of its name.
#[derive(Clone, Debug, Default)]
pub(crate) struct StatedGroups {
    rows: Vec<GroupRow>,
    /// What admits the rows at an open, none where no row was ever held. [`Self::state`] alone
    /// writes it, so every door that states a row states it, and a program that calls no such door
    /// refers to no body of the admission.
    admit: Option<AdmitGroups>,
}

/// What judges the group rows a config states and hands them to the open ([`admit_rows`]).
pub(crate) type AdmitGroups = fn(
    &ConfigState,
    Option<&str>,
    &wz_session_core::limits::SessionLimits,
) -> Result<Vec<SessionGroup>, ZResult>;

// The rows alone: the pointer follows from them.
impl PartialEq for StatedGroups {
    fn eq(&self, other: &Self) -> bool {
        self.rows == other.rows
    }
}

impl Eq for StatedGroups {}

impl StatedGroups {
    /// No row.
    #[cfg(feature = "config-document")]
    pub(crate) const NONE: Self = Self {
        rows: Vec::new(),
        admit: None,
    };

    /// These rows again, or `None` where the heap has no room for them.
    pub(crate) fn try_copy(&self) -> Option<Self> {
        let mut rows = Vec::new();
        rows.try_reserve_exact(self.rows.len()).ok()?;
        for row in &self.rows {
            rows.push(GroupRow {
                id: row.id,
                endpoint: wz_session_core::bounded::heap_text_copy(&row.endpoint)?,
                options: row.options,
            });
        }
        Some(Self {
            rows,
            admit: self.admit,
        })
    }

    /// Hold `row`: in place of the row of its name, keeping that row's place, or after the rows
    /// held. `Z_ERR_CONFIG_FAILED_INSERT` when it replaces none and the rows are full or the heap
    /// has no room, the rows as they were.
    pub(crate) fn state(&mut self, row: GroupRow) -> Result<(), ZResult> {
        if let Some(id) = row.id {
            if let Some(held) = self.rows.iter_mut().find(|held| held.id == Some(id)) {
                *held = row;
                return Ok(());
            }
        }
        if self.rows.len() >= GROUP_ROWS {
            return Err(Z_ERR_CONFIG_FAILED_INSERT);
        }
        self.rows
            .try_reserve(1)
            .map_err(|_| Z_ERR_CONFIG_FAILED_INSERT)?;
        self.rows.push(row);
        self.admit = Some(admit_rows);
        Ok(())
    }

    /// Whether a row more is refused for the rows held, whatever the heap has.
    #[cfg(feature = "config-document")]
    pub(crate) fn is_full(&self) -> bool {
        self.rows.len() >= GROUP_ROWS
    }

    /// The rows, in their order.
    pub(crate) fn rows(&self) -> &[GroupRow] {
        &self.rows
    }

    /// Whether no row is held: what the document door asks of the rows a document states.
    #[cfg(feature = "config-document")]
    pub(crate) fn is_empty(&self) -> bool {
        self.rows.is_empty()
    }
}

/// The defaults [`zext_group_options_default`] writes: every member's zero.
const GROUP_OPTIONS_DEFAULTS: crate::option_defaults::Defaults =
    crate::option_defaults::defaults!(sized zext_group_options_t);

/// Fill in the default options: the session's loopback, member cap and multicast batch; no
/// further than the program's `struct_size` (`crate::option_defaults::write_defaults`).
///
/// # Safety
/// `options` is null or holds `struct_size` writable bytes.
#[no_mangle]
pub unsafe extern "C" fn zext_group_options_default(options: *mut zext_group_options_t) {
    // SAFETY: the caller's.
    unsafe { crate::option_defaults::write_defaults(options.cast(), GROUP_OPTIONS_DEFAULTS) };
}

/// Join the group `locator` names, beside what the config's keys open: one group row of the
/// config, named `id` (NULL for an unnamed row), with what `options` states of its group (NULL for
/// nothing stated), read no further than its `struct_size`. A row whose id another row the door
/// added has replaces that row in place, its place among the groups, and so its slot, kept.
///
/// `Z_OK`; `Z_ERR_NULL` for a NULL config or locator; `Z_EINVAL` for a `struct_size` under the
/// struct, text that is not UTF-8, a locator that names no group pico's listen joins (one that
/// names no interface, and one past `MAX_GROUP_ENDPOINT_LEN`, among them), an id outside the name rule, a loopback code no constant
/// names, a member cap past `MAX_GROUP_MEMBERS`, and a batch of 1 to 63 bytes;
/// `ZEXT_ERR_UNSUPPORTED` for a reserved byte set, and for a longer `struct_size` with a byte set
/// past this library's;
/// `Z_ERR_CONFIG_FAILED_INSERT` when the config holds as many rows as the build's
/// `MAX_SESSION_GROUPS` and `id` replaces none, or the heap has no room for the
/// row. A refused call leaves the config as it was.
///
/// # Safety
/// `config` is null or a live loaned config; `id` and `locator` are null or NUL-terminated
/// strings; `options` is null or holds `struct_size` readable bytes.
#[no_mangle]
pub unsafe extern "C" fn zext_config_group(
    config: *mut z_loaned_config_t,
    id: *const c_char,
    locator: *const c_char,
    options: *const zext_group_options_t,
) -> ZResult {
    stating(config, |state| {
        if locator.is_null() {
            return Err(Z_ERR_NULL);
        }
        let stated = if options.is_null() {
            GroupOptions::default()
        } else {
            options_of(&crate::sized_in::read_in(options)?)?
        };
        let text = |text| CStr::from_ptr(text).to_str().map_err(|_| Z_EINVAL);
        let locator = text(locator)?;
        let id = if id.is_null() { None } else { Some(text(id)?) };
        let row = GroupRow::judged(id, locator, stated)?;
        state.beside_mut().groups.state(row)
    })
}

/// The rows the door added to `cfg`.
fn door_rows(cfg: &ConfigState) -> &[GroupRow] {
    cfg.beside().map_or(&[], |beside| beside.groups.rows())
}

/// The groups the listen list of `cfg` names beside what its listen key's rows hold, in its order.
#[cfg(feature = "config-document")]
fn listed_rows(cfg: &ConfigState) -> &[GroupRow] {
    cfg.beside()
        .map_or(&[], |beside| beside.listed_groups.rows())
}

/// None: only a document lists several.
#[cfg(not(feature = "config-document"))]
fn listed_rows(_cfg: &ConfigState) -> &[GroupRow] {
    &[]
}

/// Whether `cfg` states a row beside those of its document's `zext`: one the door added, or one its
/// listen list names.
#[cfg(feature = "app-transport")]
#[inline(always)]
pub(crate) fn states_a_row_of_its_own(cfg: &ConfigState) -> bool {
    !(door_rows(cfg).is_empty() && listed_rows(cfg).is_empty())
}

/// The locators of every group row `cfg` states, the door's and the document's.
pub(crate) fn row_endpoints(cfg: &ConfigState) -> impl Iterator<Item = &str> + '_ {
    door_rows(cfg)
        .iter()
        .chain(cfg.policies.document_groups())
        .chain(listed_rows(cfg))
        .map(|row| row.endpoint.as_str())
}

/// Whether `cfg` states a group row of its own, by the door or by its document: such a config
/// names a link to open, so the open does not scout for one.
pub(crate) fn states_groups(cfg: &ConfigState) -> bool {
    row_endpoints(cfg).next().is_some()
}

/// Whether the group `endpoint` of a session opened from `cfg` rides the program's transport: its
/// statement's carrier, or the config's when it states none (`crate::link_settings`).
#[cfg(all(feature = "app-transport", feature = "link-settings"))]
pub(crate) fn rides_program(cfg: &ConfigState, endpoint: &str) -> bool {
    crate::link_settings::rides_program(cfg, endpoint)
}

/// Whether the group `endpoint` of a session opened from `cfg` rides the program's transport: every
/// link does when the config is handed one, in a build that states no link apart.
#[cfg(all(feature = "app-transport", not(feature = "link-settings")))]
pub(crate) fn rides_program(cfg: &ConfigState, _endpoint: &str) -> bool {
    cfg.transport.is_some()
}

/// None does in a build without the program's transport.
#[cfg(not(feature = "app-transport"))]
pub(crate) fn rides_program(_cfg: &ConfigState, _endpoint: &str) -> bool {
    false
}

/// One group a session joins beyond the one its listen key names, as the open hands it on.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct SessionGroup {
    /// The group's locator.
    pub(crate) endpoint: String,
    /// What its row states of it.
    pub(crate) options: GroupOptions,
}

/// The rows of `cfg` in the order the session joins them: the document's `zext/groups`, a door
/// row whose id one of them has taking its place; the group entries of the listen list but
/// `listened`, the group the listen key names, which is joined once as the
/// key's; then the door's other rows.
fn composed<'c>(
    cfg: &'c ConfigState,
    listened: Option<&'c str>,
) -> impl Iterator<Item = &'c GroupRow> + 'c {
    let door = door_rows(cfg);
    let document = cfg.policies.document_groups();
    let named_in = |rows: &'c [GroupRow], id: Option<LinkName>| {
        id.and_then(|id| rows.iter().find(|held| held.id == Some(id)))
    };
    document
        .iter()
        .map(move |row| named_in(door, row.id).unwrap_or(row))
        .chain(
            listed_rows(cfg)
                .iter()
                .filter(move |row| Some(row.endpoint.as_str()) != listened),
        )
        .chain(
            door.iter()
                .filter(move |row| named_in(document, row.id).is_none()),
        )
}

/// What admits the rows of `cfg` ([`admit_rows`]), none where it states no row: a config whose
/// tables state something else joins no group of a row, and its open asks nothing more of them.
#[inline(always)]
pub(crate) fn admission(cfg: &ConfigState) -> Option<AdmitGroups> {
    cfg.beside()
        .and_then(|beside| beside.groups.admit)
        .or_else(|| cfg.policies.document_groups_admission())
        .or_else(|| listed_admission(cfg))
}

/// The admission the groups of the listen list state.
#[cfg(feature = "config-document")]
fn listed_admission(cfg: &ConfigState) -> Option<AdmitGroups> {
    cfg.beside().and_then(|beside| beside.listed_groups.admit)
}

/// None: only a document lists several.
#[cfg(not(feature = "config-document"))]
fn listed_admission(_cfg: &ConfigState) -> Option<AdmitGroups> {
    None
}

impl StatedGroups {
    /// What admits these rows, none where none is held.
    #[cfg(feature = "config-document")]
    pub(crate) fn admission(&self) -> Option<AdmitGroups> {
        self.admit
    }
}

/// [`admit_at_open`] of the rows of `cfg`, each over the carrier its statement names.
fn admit_rows(
    cfg: &ConfigState,
    listened: Option<&str>,
    limits: &wz_session_core::limits::SessionLimits,
) -> Result<Vec<SessionGroup>, ZResult> {
    admit_at_open(cfg, listened, limits, |endpoint| {
        rides_program(cfg, endpoint)
    })
}

/// The groups a session opened from `cfg` joins beyond `listened`, the group its listen key names,
/// in the order of their slots, or the code `z_open` answers, judged before anything is bound or
/// dialled: `Z_ERR_CONFIG_INVALID_VALUE` for more groups, `listened` among them, than the
/// session's `MAX_SESSION_GROUPS` (`limits`) admits or the build's, a group joined
/// twice, and a batch past the session's multicast batch; `ZEXT_ERR_UNSUPPORTED` for a loopback
/// stated for a group that rides the program's transport (`rides_program`), whose sockets are the
/// program's; `Z_ERR_SYSTEM_OUT_OF_MEMORY` when the heap has no room for the session's copy.
#[inline(never)]
pub(crate) fn admit_at_open(
    cfg: &ConfigState,
    listened: Option<&str>,
    limits: &wz_session_core::limits::SessionLimits,
    rides_program: impl Fn(&str) -> bool,
) -> Result<Vec<SessionGroup>, ZResult> {
    let batch = limits.pico_multicast_batch_bytes();
    let quota = limits.max_session_groups();
    let mut groups: Vec<SessionGroup> = Vec::new();
    for row in composed(cfg, listened) {
        let joined = groups
            .len()
            .saturating_add(1)
            .saturating_add(usize::from(listened.is_some()));
        let joined_twice = Some(row.endpoint.as_str()) == listened
            || groups.iter().any(|group| group.endpoint == row.endpoint);
        if !quota.admits(joined)
            || joined > GROUP_ROWS
            || joined_twice
            || row
                .options
                .batch_bytes
                .is_some_and(|stated| usize::from(stated) > batch)
        {
            return Err(Z_ERR_CONFIG_INVALID_VALUE);
        }
        if row.options.loopback.is_some() && rides_program(&row.endpoint) {
            return Err(ZEXT_ERR_UNSUPPORTED);
        }
        let mut endpoint = String::new();
        endpoint
            .try_reserve_exact(row.endpoint.len())
            .map_err(|_| Z_ERR_SYSTEM_OUT_OF_MEMORY)?;
        endpoint.push_str(&row.endpoint);
        groups
            .try_reserve(1)
            .map_err(|_| Z_ERR_SYSTEM_OUT_OF_MEMORY)?;
        groups.push(SessionGroup {
            endpoint,
            options: row.options,
        });
    }
    Ok(groups)
}

/// The slot of the group at place `at` among the groups the session joins beyond the key's: the
/// key's group, when `listened`, is the first of the session's groups.
pub(crate) fn slot_of(listened: bool, at: usize) -> Option<LinkSlot> {
    LinkSlot::group(at.saturating_add(usize::from(listened)))
}

/// The slot of the group of the row whose id is `id` among the rows a session opened from `cfg`
/// joins beyond `listened`, the group its listen key names: its place in the order
/// [`admit_at_open`] admits them. `None` for an id no row has. The key's group has no row, so
/// no id names it.
#[cfg(feature = "named-link-sets")]
pub(crate) fn slot_of_id(
    cfg: &ConfigState,
    listened: Option<&str>,
    id: LinkName,
) -> Option<LinkSlot> {
    let at = composed(cfg, listened).position(|row| row.id == Some(id))?;
    slot_of(listened.is_some(), at)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[cfg(feature = "config-document")]
    use crate::config::Z_CONFIG_LISTEN_KEY;
    use crate::result::Z_OK;
    use wz_session_core::limit_binding::Quota;
    use wz_session_core::limits::SessionLimits;

    /// The group the listen key names in the tests' configs. Synthetic.
    const KEY_GROUP: &str = "udp/239.10.0.1:7450#iface=lo";

    /// A group locator of its own for each `n`. Synthetic.
    fn group_at(n: u16) -> alloc::ffi::CString {
        alloc::ffi::CString::new(alloc::format!(
            "udp/239.10.1.{}:{}#iface=lo",
            n % 200,
            7500 + n
        ))
        .unwrap()
    }

    /// `state` as the loaned config the door is handed.
    fn loaned(state: &mut ConfigState) -> z_loaned_config_t {
        z_loaned_config_t {
            handle: state as *mut ConfigState as *mut core::ffi::c_void,
            _pad: [core::ptr::null_mut(); 3],
        }
    }

    /// Options of this build's size stating `loopback`, `members` and `batch_bytes`.
    fn options(
        loopback: zext_group_loopback_t,
        members: u16,
        batch_bytes: u16,
    ) -> zext_group_options_t {
        zext_group_options_t {
            loopback,
            members,
            batch_bytes,
            ..zext_group_options_t::DEFAULT
        }
    }

    /// The door's answer for a row of `cfg`.
    fn group(
        cfg: &mut ConfigState,
        id: Option<&CStr>,
        locator: &CStr,
        options: Option<&zext_group_options_t>,
    ) -> ZResult {
        let mut config = loaned(cfg);
        // SAFETY: a live config, NUL-terminated strings or null, and whole options or null.
        unsafe {
            zext_config_group(
                &mut config,
                id.map_or(core::ptr::null(), CStr::as_ptr),
                locator.as_ptr(),
                options.map_or(core::ptr::null(), core::ptr::from_ref),
            )
        }
    }

    /// The locators of the rows the door holds, in their order.
    fn rows(cfg: &ConfigState) -> Vec<&str> {
        door_rows(cfg)
            .iter()
            .map(|row| row.endpoint.as_str())
            .collect()
    }

    /// The locators the open joins beyond `key`, or its code, with nothing riding the program's
    /// transport.
    fn joined(
        cfg: &ConfigState,
        key: Option<&str>,
        limits: &SessionLimits,
    ) -> Result<Vec<String>, ZResult> {
        let admitted = admit_at_open(cfg, key, limits, |_| false);
        if admission(cfg).is_none() {
            assert_eq!(admitted.as_ref().map(Vec::len).ok(), Some(0), "no row");
        }
        admitted.map(|groups| groups.into_iter().map(|group| group.endpoint).collect())
    }

    /// The default states the session's own of every member, no further than the program's
    /// `struct_size`, and the door reads the options no further than it: taken whole, at the base
    /// and with a zero tail, refused short or with a byte set past this build's struct. Turned red
    /// by a default that writes the whole struct whatever its size, or a door that reads it whole.
    #[test]
    fn the_options_are_read_and_defaulted_no_further_than_their_size() {
        crate::sized_options::the_default_writes_no_further_than_its_size(
            GROUP_OPTIONS_DEFAULTS,
            &zext_group_options_t::DEFAULT,
            |a, b| a == b,
            // SAFETY: the check's buffers hold their `struct_size` bytes, or are null.
            |at| unsafe { zext_group_options_default(at) },
        );
        let locator = group_at(1);
        crate::sized_in::the_size_rule_holds::<zext_group_options_t>(
            &zext_group_options_t::DEFAULT,
            Z_OK,
            |at| {
                let mut cfg = ConfigState::default();
                let mut config = loaned(&mut cfg);
                // SAFETY: a live config; the rule's buffers hold their `struct_size` bytes.
                let code = unsafe {
                    zext_config_group(&mut config, core::ptr::null(), locator.as_ptr(), at)
                };
                assert_eq!(door_rows(&cfg).is_empty(), code != Z_OK);
                code
            },
        );
        let mut cfg = ConfigState::default();
        assert_eq!(
            group(
                &mut cfg,
                None,
                &locator,
                Some(&zext_group_options_t::DEFAULT)
            ),
            Z_OK
        );
        assert_eq!(group(&mut cfg, None, &group_at(2), None), Z_OK);
        for row in door_rows(&cfg) {
            assert_eq!(
                row.options,
                GroupOptions::default(),
                "the default states nothing"
            );
        }
    }

    /// A row keeps what its options state, and a row of an id the door holds replaces that row
    /// whole, in its place: its locator and options are the later row's, and the rows after it keep
    /// theirs. Turned red by a door that appends a row of a held id, keeps a member of the earlier
    /// row, or drops one of the struct's members on the way in.
    #[test]
    fn a_row_is_kept_whole_and_replaced_in_place_by_its_id() {
        let mut cfg = ConfigState::default();
        let (first, second, third) = (group_at(1), group_at(2), group_at(3));
        let stated = options(ZEXT_GROUP_LOOPBACK_OFF, 3, 1024);
        assert_eq!(group(&mut cfg, Some(c"cell"), &first, Some(&stated)), Z_OK);
        assert_eq!(group(&mut cfg, None, &second, None), Z_OK);
        assert_eq!(
            door_rows(&cfg).first().map(|row| row.options),
            Some(GroupOptions {
                loopback: Some(MulticastLoopback::Off),
                members: Some(3),
                batch_bytes: Some(1024),
            })
        );
        assert_eq!(group(&mut cfg, Some(c"cell"), &third, None), Z_OK);
        assert_eq!(
            rows(&cfg),
            [third.to_str().unwrap(), second.to_str().unwrap()],
            "the row of the id keeps its place"
        );
        assert_eq!(
            door_rows(&cfg)
                .first()
                .map(|row| (row.id.map(|id| String::from(id.as_str())), row.options)),
            Some((Some(String::from("cell")), GroupOptions::default())),
            "no member of the earlier row survives"
        );
        for (code, loopback) in [
            (ZEXT_GROUP_LOOPBACK_SESSION, None),
            (
                ZEXT_GROUP_LOOPBACK_OS_DEFAULT,
                Some(MulticastLoopback::OsDefault),
            ),
            (ZEXT_GROUP_LOOPBACK_ON, Some(MulticastLoopback::On)),
            (ZEXT_GROUP_LOOPBACK_OFF, Some(MulticastLoopback::Off)),
        ] {
            assert_eq!(
                group(&mut cfg, Some(c"cell"), &third, Some(&options(code, 0, 0))),
                Z_OK
            );
            assert_eq!(
                door_rows(&cfg).first().and_then(|row| row.options.loopback),
                loopback
            );
        }
    }

    /// Each fault is refused by its code and leaves the rows as they were. Turned red by a door
    /// that takes a locator pico's listen joins no group of (`is_group_endpoint`), an id outside
    /// the name rule, a code no constant names, a value outside its range or a reserved byte set,
    /// or that writes a row before every argument is judged.
    #[test]
    fn each_fault_is_refused_by_its_code_and_leaves_the_rows() {
        let mut cfg = ConfigState::default();
        let held = group_at(1);
        assert_eq!(group(&mut cfg, Some(c"held"), &held, None), Z_OK);
        let kept = door_rows(&cfg).to_vec();
        let good = zext_group_options_t::DEFAULT;
        let locator = group_at(2);
        // SAFETY: each pointer is null, or live and whole.
        unsafe {
            assert_eq!(
                zext_config_group(
                    core::ptr::null_mut(),
                    core::ptr::null(),
                    locator.as_ptr(),
                    &good
                ),
                Z_ERR_NULL
            );
            let mut config = loaned(&mut cfg);
            assert_eq!(
                zext_config_group(&mut config, core::ptr::null(), core::ptr::null(), &good),
                Z_ERR_NULL
            );
        }
        let short = zext_group_options_t {
            struct_size: size_of::<usize>(),
            ..good
        };
        let past_members =
            u16::try_from(wz_session_core::caps::MAX_GROUP_MEMBERS + 1).unwrap_or(u16::MAX);
        let faults: [(Option<&CStr>, &CStr, zext_group_options_t, ZResult); 12] = [
            (None, &locator, short, Z_EINVAL),
            (None, c"udp/\xff:7447#iface=lo", good, Z_EINVAL),
            (None, c"tcp/192.0.2.1:7447", good, Z_EINVAL),
            // A `udp/` group that names no interface is none pico's listen joins.
            (None, c"udp/239.10.0.9:7459", good, Z_EINVAL),
            (Some(c""), &locator, good, Z_EINVAL),
            (Some(c"1cell"), &locator, good, Z_EINVAL),
            (
                Some(c"a-name-of-thirty-two-bytes-long-"),
                &locator,
                good,
                Z_EINVAL,
            ),
            (None, &locator, options(4, 0, 0), Z_EINVAL),
            (None, &locator, options(0, past_members, 0), Z_EINVAL),
            (None, &locator, options(0, 0, MIN_GROUP_BATCH - 1), Z_EINVAL),
            (
                None,
                &locator,
                zext_group_options_t {
                    reserved: [0, 0, 1],
                    ..good
                },
                ZEXT_ERR_UNSUPPORTED,
            ),
            (Some(c"held"), c"udp/\xff:7447#iface=lo", good, Z_EINVAL),
        ];
        for (id, locator, raw, code) in faults {
            assert_eq!(
                group(&mut cfg, id, locator, Some(&raw)),
                code,
                "{id:?} {locator:?} {raw:?}"
            );
            assert_eq!(
                door_rows(&cfg),
                kept,
                "a refused {id:?} {locator:?} {raw:?} leaves the rows"
            );
        }
        // The edges of each range are taken.
        let most = u16::try_from(wz_session_core::caps::MAX_GROUP_MEMBERS).unwrap_or(u16::MAX);
        assert_eq!(
            group(
                &mut cfg,
                None,
                &locator,
                Some(&options(0, most, MIN_GROUP_BATCH))
            ),
            Z_OK
        );
        assert_eq!(
            group(
                &mut cfg,
                Some(c"a-name-of-thirty-one-bytes-long"),
                &group_at(3),
                Some(&options(0, 1, 0))
            ),
            Z_OK
        );
    }

    /// The door holds a row for each group of the build, and refuses a new one past them with
    /// `Z_ERR_CONFIG_FAILED_INSERT` while it still takes a row that replaces one it holds. Turned
    /// red by a table with no bound, or one that refuses a replacement when it is full.
    #[test]
    fn a_full_table_refuses_a_new_row_and_takes_a_replacement() {
        let mut cfg = ConfigState::default();
        let ids: Vec<alloc::ffi::CString> = (0..GROUP_ROWS)
            .map(|n| alloc::ffi::CString::new(alloc::format!("g{n}")).unwrap())
            .collect();
        for (n, id) in ids.iter().enumerate() {
            let locator = group_at(u16::try_from(n).unwrap());
            assert_eq!(group(&mut cfg, Some(id), &locator, None), Z_OK, "row {n}");
        }
        let past = group_at(100);
        assert_eq!(
            group(&mut cfg, None, &past, None),
            Z_ERR_CONFIG_FAILED_INSERT
        );
        assert_eq!(
            group(&mut cfg, Some(c"another"), &past, None),
            Z_ERR_CONFIG_FAILED_INSERT
        );
        let last = GROUP_ROWS - 1;
        assert_eq!(group(&mut cfg, Some(&ids[last]), &past, None), Z_OK);
        assert_eq!(door_rows(&cfg).len(), GROUP_ROWS);
        assert_eq!(
            door_rows(&cfg).get(last).map(|row| row.endpoint.as_str()),
            past.to_str().ok()
        );
    }

    /// The open joins the door's rows after the group the listen key names, each in the slot its
    /// place names: the key's group is group 0, the first row group 1. A config with rows names a
    /// link to open, so the open does not scout. Turned red by an open that drops a row, joins them
    /// out of order, or numbers the rows from 0 beside the key's group.
    #[test]
    fn the_open_joins_the_rows_after_the_keys_group() {
        let mut cfg = ConfigState::default();
        let open = crate::session::open_config(&cfg).expect("a mode pico has a role for");
        assert!(
            crate::session::names_no_link(&cfg, &open),
            "the CONTROL: nothing named"
        );
        let (first, second) = (group_at(1), group_at(2));
        assert_eq!(group(&mut cfg, None, &first, None), Z_OK);
        assert_eq!(group(&mut cfg, Some(c"cell"), &second, None), Z_OK);
        let open = crate::session::open_config(&cfg).expect("a mode pico has a role for");
        assert!(
            !crate::session::names_no_link(&cfg, &open),
            "a row is a link to open"
        );
        let limits = crate::session::opening_limits();
        let expected = [first.to_str().unwrap(), second.to_str().unwrap()];
        assert_eq!(
            joined(&cfg, Some(KEY_GROUP), &limits),
            Ok(expected.map(String::from).to_vec())
        );
        assert_eq!(
            joined(&cfg, None, &limits),
            Ok(expected.map(String::from).to_vec())
        );
        assert_eq!(slot_of(true, 0), LinkSlot::group(1));
        assert_eq!(slot_of(true, 1), LinkSlot::group(2));
        assert_eq!(slot_of(false, 0), LinkSlot::group(0));
        assert_eq!(
            slot_of(
                true,
                wz_session_core::link_restriction::GROUP_SLOTS.len() - 1
            ),
            None,
            "no slot past the last group's"
        );
    }

    /// The open joins no more groups than the session's `MAX_SESSION_GROUPS` admits, the key's
    /// among them, and refuses the config with `Z_ERR_CONFIG_INVALID_VALUE` past it: at the
    /// build's value, and at a value the config lowers it to. Turned red by an open that leaves the
    /// key's group out of the count, or reads the build's value over the session's.
    #[test]
    fn the_open_joins_no_more_groups_than_the_session_admits() {
        let limits = crate::session::opening_limits();
        let most = limits
            .max_session_groups()
            .most()
            .unwrap_or(GROUP_ROWS)
            .min(GROUP_ROWS);
        let mut cfg = ConfigState::default();
        for n in 1..most {
            assert_eq!(
                group(&mut cfg, None, &group_at(u16::try_from(n).unwrap()), None),
                Z_OK
            );
        }
        assert_eq!(
            joined(&cfg, Some(KEY_GROUP), &limits).map(|groups| groups.len()),
            Ok(most - 1)
        );
        assert_eq!(group(&mut cfg, None, &group_at(99), None), Z_OK);
        assert_eq!(
            joined(&cfg, Some(KEY_GROUP), &limits),
            Err(Z_ERR_CONFIG_INVALID_VALUE),
            "one past the session's groups with the key's"
        );
        assert_eq!(
            joined(&cfg, None, &limits).map(|groups| groups.len()),
            Ok(most),
            "the same rows without it"
        );
        let mut lowered = limits;
        lowered
            .select_max_session_groups(Quota::at_most(1))
            .expect("a count under the build's is in its domain");
        let mut one = ConfigState::default();
        assert_eq!(group(&mut one, None, &group_at(1), None), Z_OK);
        assert_eq!(
            joined(&one, None, &lowered).map(|groups| groups.len()),
            Ok(1)
        );
        assert_eq!(
            joined(&one, Some(KEY_GROUP), &lowered),
            Err(Z_ERR_CONFIG_INVALID_VALUE)
        );
    }

    /// The open refuses a group joined twice, the key's as a row's or two rows', and a batch past
    /// the session's multicast batch; the session's own batch is taken. Turned red by an open that
    /// compares a row against the other rows alone, or that lets a row's Join advertise more than
    /// the session reads a group's datagrams into.
    #[test]
    fn the_open_refuses_a_group_joined_twice_and_a_batch_past_the_sessions() {
        let limits = crate::session::opening_limits();
        let mut keyed = ConfigState::default();
        let key = alloc::ffi::CString::new(KEY_GROUP).unwrap();
        assert_eq!(group(&mut keyed, None, &key, None), Z_OK);
        assert_eq!(
            joined(&keyed, None, &limits).map(|groups| groups.len()),
            Ok(1),
            "the CONTROL"
        );
        assert_eq!(
            joined(&keyed, Some(KEY_GROUP), &limits),
            Err(Z_ERR_CONFIG_INVALID_VALUE)
        );
        let mut twice = ConfigState::default();
        let locator = group_at(1);
        assert_eq!(group(&mut twice, Some(c"one"), &locator, None), Z_OK);
        assert_eq!(group(&mut twice, Some(c"two"), &locator, None), Z_OK);
        assert_eq!(
            joined(&twice, None, &limits),
            Err(Z_ERR_CONFIG_INVALID_VALUE)
        );
        let own = u16::try_from(limits.pico_multicast_batch_bytes()).unwrap_or(u16::MAX);
        let mut batch = ConfigState::default();
        assert_eq!(
            group(&mut batch, None, &locator, Some(&options(0, 0, own))),
            Z_OK
        );
        assert_eq!(
            joined(&batch, None, &limits).map(|groups| groups.len()),
            Ok(1)
        );
        if let Some(past) = own.checked_add(1) {
            assert_eq!(
                group(&mut batch, None, &group_at(2), Some(&options(0, 0, past))),
                Z_OK
            );
            assert_eq!(
                joined(&batch, None, &limits),
                Err(Z_ERR_CONFIG_INVALID_VALUE)
            );
        }
    }

    /// Every way a row enters a config states what admits it, and a config with no row states
    /// none: the door of one group, a copy of the config, and the rows of a replaced name. A
    /// document's and a table's rows enter through [`StatedGroups::state`] too, which the tests
    /// of the table read. Turned red by a row held with no admission, or an admission stated where
    /// no row is.
    #[test]
    fn a_row_states_what_admits_it() {
        let mut stated = ConfigState::default();
        assert!(admission(&stated).is_none());
        assert_eq!(group(&mut stated, Some(c"one"), &group_at(1), None), Z_OK);
        assert!(admission(&stated).is_some());
        assert_eq!(group(&mut stated, Some(c"one"), &group_at(2), None), Z_OK);
        let mut held = StatedGroups::default();
        assert!(held.admit.is_none());
        let endpoint = group_at(3);
        let row = GroupRow::judged(
            None,
            endpoint.to_str().expect("ASCII"),
            GroupOptions::default(),
        )
        .expect("a group");
        held.state(row).expect("room");
        assert!(held.try_copy().expect("room").admit.is_some());
        let mut refused = ConfigState::default();
        assert_eq!(
            group(&mut refused, None, c"tcp/192.0.2.1:7447", None),
            Z_EINVAL
        );
        assert!(admission(&refused).is_none());
    }

    /// A loopback stated for a group that rides the program's transport is refused with
    /// `ZEXT_ERR_UNSUPPORTED`, as its sockets are the program's; the same row over the system's
    /// sockets, and a row that states none over the program's, are taken. Turned red by an open
    /// that hands the program a statement it cannot carry out.
    #[test]
    fn a_loopback_over_the_programs_transport_is_refused() {
        let limits = crate::session::opening_limits();
        let mut stated = ConfigState::default();
        assert_eq!(
            group(
                &mut stated,
                None,
                &group_at(1),
                Some(&options(ZEXT_GROUP_LOOPBACK_ON, 0, 0))
            ),
            Z_OK
        );
        assert_eq!(
            admit_at_open(&stated, None, &limits, |_| true).err(),
            Some(ZEXT_ERR_UNSUPPORTED)
        );
        assert!(admit_at_open(&stated, None, &limits, |_| false).is_ok());
        let mut unstated = ConfigState::default();
        assert_eq!(group(&mut unstated, None, &group_at(1), None), Z_OK);
        assert!(admit_at_open(&unstated, None, &limits, |_| true).is_ok());
    }

    /// The engine is handed each row as a join of the session's profile with what the row states
    /// over it, after the key's group and in the slot its place names; a row that states nothing
    /// is the session's. Turned red by a join that drops a row's member cap, batch or loopback, or
    /// numbers the rows from the key's slot.
    #[test]
    fn each_row_is_handed_on_as_a_join_of_what_it_states() {
        use wz_capi_port::group::{GroupDeclarations, GroupJoin, GroupProfile};
        let profile = GroupProfile {
            lease_ms: 10_000,
            join_interval_ms: 2_500,
            max_sessions: None,
            seq_num_res: wz_session_core::policy::SnResolution::Bits32,
            req_id_res: 0x02,
            batch_size: 2048,
            is_qos: false,
            compression: false,
        };
        let key = GroupJoin {
            endpoint: KEY_GROUP,
            profile,
            is_shm: false,
            declarations: GroupDeclarations::Entities,
            slot: LinkSlot::group(0),
            loopback: None,
        };
        let rows = alloc::vec![
            SessionGroup {
                endpoint: String::from("udp/239.10.0.2:7451#iface=lo"),
                options: GroupOptions {
                    loopback: Some(MulticastLoopback::Off),
                    members: Some(1),
                    batch_bytes: Some(1024),
                },
            },
            SessionGroup {
                endpoint: String::from("udp/239.10.0.3:7452#iface=lo"),
                options: GroupOptions::default(),
            },
        ];
        let joins = crate::session::session_group_joins(
            Some(key),
            &rows,
            profile,
            GroupDeclarations::Entities,
        )
        .expect("room for three joins");
        let seen: Vec<_> = joins
            .iter()
            .map(|join| {
                (
                    join.endpoint,
                    join.slot,
                    join.loopback,
                    join.profile.max_sessions,
                    join.profile.batch_size,
                )
            })
            .collect();
        assert_eq!(
            seen,
            [
                (KEY_GROUP, LinkSlot::group(0), None, None, 2048),
                (
                    "udp/239.10.0.2:7451#iface=lo",
                    LinkSlot::group(1),
                    Some(MulticastLoopback::Off),
                    Some(1),
                    1024
                ),
                (
                    "udp/239.10.0.3:7452#iface=lo",
                    LinkSlot::group(2),
                    None,
                    None,
                    2048
                ),
            ]
        );
        assert!(joins
            .iter()
            .all(|join| join.profile.lease_ms == 10_000 && !join.is_shm));
    }

    /// A config that names no row makes no list, and takes nothing of the heap for one: the open
    /// reads the key's group where it lies. The CONTROL is the same key with a row after it, whose
    /// list holds both. Turned red by a list made for the key's group alone, which every open of a
    /// session with no group pays for too.
    #[test]
    fn no_list_is_made_where_no_row_is_named() {
        use wz_capi_port::group::{GroupDeclarations, GroupJoin, GroupProfile};
        let profile = GroupProfile {
            lease_ms: 10_000,
            join_interval_ms: 2_500,
            max_sessions: None,
            seq_num_res: wz_session_core::policy::SnResolution::Bits32,
            req_id_res: 0x02,
            batch_size: 2048,
            is_qos: false,
            compression: false,
        };
        let key = GroupJoin {
            endpoint: KEY_GROUP,
            profile,
            is_shm: false,
            declarations: GroupDeclarations::Entities,
            slot: LinkSlot::group(0),
            loopback: None,
        };
        let list = |keyed, rows: &[SessionGroup]| {
            crate::session::session_group_joins(keyed, rows, profile, GroupDeclarations::Entities)
                .expect("room for the joins")
                .capacity()
        };
        assert_eq!((list(None, &[]), list(Some(key), &[])), (0, 0));
        let row = SessionGroup {
            endpoint: String::from("udp/239.10.0.3:7452#iface=lo"),
            options: GroupOptions::default(),
        };
        assert_eq!(list(Some(key), &[row]), 2, "CONTROL: the key and one row");
    }

    /// The document's rows join first (a door row of one's id in its place), then the group
    /// entries of its `listen/endpoints` but the key's own, then the door's other rows; every row
    /// of every layer is a group a link statement may name. Turned red by an open that reads the
    /// layers in another order, joins the key's group twice, or drops a layer.
    #[cfg(feature = "config-document")]
    #[test]
    fn the_document_rows_join_before_the_doors_and_a_door_row_takes_an_ids_place() {
        let mut cfg = ConfigState::default();
        let text = alloc::ffi::CString::new(alloc::format!(
            r#"{{ mode: "peer",
                 listen: {{ endpoints: ["{KEY_GROUP}", "tcp/192.0.2.1:7447",
                                        "udp/239.10.0.20:7470#iface=lo"] }},
                 zext: {{ groups: [ {{ id: "cell", endpoint: "udp/239.10.0.10:7460#iface=lo" }},
                                   {{ endpoint: "udp/239.10.0.11:7461#iface=lo" }} ] }} }}"#
        ))
        .unwrap();
        let mut config = loaned(&mut cfg);
        // SAFETY: a live config and a NUL-terminated document.
        let applied =
            unsafe { crate::config_policy::zext_config_apply_document(&mut config, text.as_ptr()) };
        assert_eq!(applied, Z_OK);
        assert_eq!(
            group(
                &mut cfg,
                Some(c"cell"),
                c"udp/239.10.0.31:7481#iface=lo",
                None
            ),
            Z_OK
        );
        let expected = [
            "udp/239.10.0.31:7481#iface=lo",
            "udp/239.10.0.11:7461#iface=lo",
            "udp/239.10.0.20:7470#iface=lo",
        ];
        let limits = crate::session::opening_limits();
        let most = limits.max_session_groups().most().unwrap_or(GROUP_ROWS);
        let got = joined(&cfg, Some(KEY_GROUP), &limits);
        if most > expected.len() {
            assert_eq!(got, Ok(expected.map(String::from).to_vec()));
        } else {
            assert_eq!(
                got,
                Err(Z_ERR_CONFIG_INVALID_VALUE),
                "a build of {most} groups a session"
            );
        }
        let mut door_only = ConfigState::default();
        assert_eq!(
            group(
                &mut door_only,
                Some(c"cell"),
                c"udp/239.10.0.31:7481#iface=lo",
                None
            ),
            Z_OK
        );
        assert_eq!(
            group(&mut door_only, None, c"udp/239.10.0.32:7482#iface=lo", None),
            Z_OK
        );
        assert_eq!(
            joined(&door_only, None, &limits).map(|groups| groups.len()),
            Ok(2),
            "the CONTROL: the door's rows alone"
        );
        assert_eq!(
            row_endpoints(&cfg).count(),
            5,
            "the door's row, the document's two and both group entries of its list"
        );
        assert_eq!(cfg.insert(Z_CONFIG_LISTEN_KEY, KEY_GROUP), Z_OK);
        assert_eq!(
            joined(&cfg, Some(KEY_GROUP), &limits),
            if most > 2 {
                Ok(expected[..2].iter().copied().map(String::from).collect())
            } else {
                Err(Z_ERR_CONFIG_INVALID_VALUE)
            },
            "a value inserted for the key leaves none of the list it replaces"
        );
    }
}
