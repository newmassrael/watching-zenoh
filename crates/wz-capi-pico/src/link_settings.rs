// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What one link is opened with apart from the session's, from C: `zext_config_set_link_settings`
//! states, for an endpoint the config dials, listens on or joins, the width of the sequence numbers
//! the link offers, its first sequence number and the stack that carries it, and the open hands the
//! statements to the engine (`docs/design/zext-link-settings.md`).
//!
//! A door wz has and zenoh-pico does not, so it is `zext_*`, declared in `zext.h`, and part of
//! the unstable surface: the `link-settings` capability implies `unstable-api`. The rules a
//! statement is judged by are `wz_session_core::link_settings`'s, one for both engines.
//!
//! The statement is one sized struct (`crate::sized_in`), read whole and judged whole before it
//! replaces the one stated for the same endpoint: a config never holds a width from one call and an
//! origin from another that no single call judged. `z_open` judges the statements against the
//! config before anything is bound or dialled (`admit_at_open`), and the engine each against the
//! layer it opens the link or the group in (`LinkStatements::admit_under`).

use core::ffi::{c_char, CStr};
use core::mem::size_of;

#[cfg(feature = "link-write-filter")]
use wz_session_core::link_settings::LinkWriteFilter;
use wz_session_core::link_settings::{
    LinkCarrier, LinkSettings, LinkSettingsRefused, LinkStatements, PathRefused, PathTasks,
};
use wz_session_core::policy::{CrossingLinks, SnResolution, SubscriberOverload};

use crate::abi::z_loaned_config_t;
use crate::config::{stating, ConfigState};
use crate::result::{
    ZResult, ZEXT_ERR_POLICY_OFF, ZEXT_ERR_UNSUPPORTED, Z_EINVAL, Z_ERR_CONFIG_INVALID_VALUE,
    Z_ERR_NULL, Z_ERR_SYSTEM_OUT_OF_MEMORY,
};
use crate::session::OpenConfig;

/// The width of the sequence numbers a link offers (`ZEXT_SN_RESOLUTION_*`).
pub type zext_sn_resolution_t = u8;
/// The session's width: its `sn-resolution` policy.
pub const ZEXT_SN_RESOLUTION_SESSION: zext_sn_resolution_t = 0;
/// 8 bits: a ring of `0x7F`.
pub const ZEXT_SN_RESOLUTION_BITS_8: zext_sn_resolution_t = 1;
/// 16 bits: a ring of `0x3FFF`.
pub const ZEXT_SN_RESOLUTION_BITS_16: zext_sn_resolution_t = 2;
/// 32 bits: a ring of `0x0FFFFFFF`.
pub const ZEXT_SN_RESOLUTION_BITS_32: zext_sn_resolution_t = 3;
/// 64 bits: a ring of `2^63 - 1`.
pub const ZEXT_SN_RESOLUTION_BITS_64: zext_sn_resolution_t = 4;

/// The stack a link rides (`ZEXT_LINK_CARRIER_*`).
pub type zext_link_carrier_t = u8;
/// The config's: the program's transport when the config is handed one, else the system's sockets.
pub const ZEXT_LINK_CARRIER_CONFIG: zext_link_carrier_t = 0;
/// The system's sockets.
pub const ZEXT_LINK_CARRIER_SYSTEM: zext_link_carrier_t = 1;
/// The program's transport (`zext_config_set_transport`).
pub const ZEXT_LINK_CARRIER_PROGRAM: zext_link_carrier_t = 2;

/// How a second link to a link's node, gone the other way, is judged against it
/// (`ZEXT_LINK_CROSSING_*`).
pub type zext_link_crossing_t = u8;
/// The session's: its `crossing-links` policy.
pub const ZEXT_LINK_CROSSING_SESSION: zext_link_crossing_t = 0;
/// The link the lower zid dialled is kept, as zenoh's transport keeps one link to a node.
pub const ZEXT_LINK_CROSSING_TIE_BY_ZID: zext_link_crossing_t = 1;
/// Each link is a face of its own, as each link zenoh-pico's peer is dialled over is a peer.
pub const ZEXT_LINK_CROSSING_KEEP_EACH: zext_link_crossing_t = 2;

/// How a write filter answers on one link (`ZEXT_LINK_WRITE_FILTER_*`).
pub type zext_link_write_filter_t = u8;
/// The session's: its `write-filter-scope` policy.
pub const ZEXT_LINK_WRITE_FILTER_SESSION: zext_link_write_filter_t = 0;
/// A write is held back from the link by what the link's own peer declared.
pub const ZEXT_LINK_WRITE_FILTER_ON: zext_link_write_filter_t = 1;
/// No write is held back from the link.
pub const ZEXT_LINK_WRITE_FILTER_OFF: zext_link_write_filter_t = 2;

/// What one link is opened with apart from the session's, sized by the program
/// (`crate::sized_in`). Zero is every member's default: the session's width, the config's
/// carrier, the derived origin.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct zext_link_settings_t {
    /// The bytes of the struct the program was compiled with.
    pub struct_size: usize,
    /// Zero: with it `struct_size` takes 8 bytes on every target; no byte on a 64-bit one.
    pub reserved_size: [u8; 8 - core::mem::size_of::<usize>()],
    /// The width the link offers (`ZEXT_SN_RESOLUTION_*`).
    pub sn_resolution: zext_sn_resolution_t,
    /// The stack the link rides (`ZEXT_LINK_CARRIER_*`).
    pub carrier: zext_link_carrier_t,
    /// The C `bool`: 1, `initial_sn` is the link's first sequence number; 0, the session
    /// derives it. Read as a byte, since the program may hand any other, which is refused.
    pub initial_sn_stated: u8,
    /// Zero.
    pub reserved: [u8; 5],
    /// The link's first sequence number, read when `initial_sn_stated` is 1.
    pub initial_sn: u64,
    /// The batch the link or the group offers, at most the session's or the group's; 0 for theirs.
    pub batch_size: u16,
    /// Zero.
    pub reserved_pace: [u8; 2],
    /// The keepalives a link sends in one lease; 0 for the session's. A link's alone.
    pub keep_alive: u32,
    /// The lease the link or the group advertises, in milliseconds; 0 for the session's.
    pub lease_ms: u64,
    /// How often the session beacons on a group, in milliseconds; 0 for the group's. A group's
    /// alone.
    pub join_interval_ms: u64,
    /// How many members the session holds on a group, at most the group's own cap; 0 for the
    /// group's. A group's alone.
    pub max_members: u32,
    /// Zero.
    pub reserved_group: u32,
    /// The bound of the link's dial and handshake, or of the handshake of a link taken on the
    /// endpoint, in milliseconds; 0 for the session's. A link's alone.
    pub handshake_ms: u64,
    /// How a second link to the link's node, gone the other way, is judged against it
    /// (`ZEXT_LINK_CROSSING_*`). A link's alone.
    pub crossing: zext_link_crossing_t,
    /// Zero.
    pub reserved_link: [u8; 7],
    /// How long a message that may not be dropped waits for room on the link or the group, and one
    /// that may be dropped at most, in milliseconds; 0 for the session's.
    pub send_ms: u64,
    /// How long the session waits after the first try of the endpoint that failed, in
    /// milliseconds; 0 for the session's own pace.
    pub retry_ms: u64,
    /// The longest of those waits, each next twice the last, in milliseconds; 0 waits `retry_ms`
    /// after every try. Read with `retry_ms` alone.
    pub retry_most_ms: u64,
    /// The bound of the link's Init exchange within its handshake's, in milliseconds; 0 for the
    /// whole handshake's alone. A link's alone.
    pub init_phase_ms: u64,
    /// The bound of the link's Open exchange within its handshake's, in milliseconds; 0 for the
    /// whole handshake's alone. A link's alone.
    pub open_phase_ms: u64,
    /// How long `z_open` waits for its first link where the config dials the endpoint, in
    /// milliseconds, read when `first_open_stated` is 1: 0 waits for none.
    pub first_open_ms: u64,
    /// The C `bool`: 1, `first_open_ms` is the endpoint's; 0, `z_open` waits as the config says.
    /// Read as a byte, as `initial_sn_stated` is.
    pub first_open_stated: u8,
    /// Zero.
    pub reserved_open: [u8; 3],
    /// The keepalives a group sends in one lease; 0 for the group's. A group's alone.
    pub group_keep_alive: u32,
    /// How many links taken on the endpoint the session holds at once; 0 for the session's limit
    /// alone. A listener's alone.
    pub max_links: u32,
    /// How a write filter answers on the link (`ZEXT_LINK_WRITE_FILTER_*`).
    pub write_filter: zext_link_write_filter_t,
    /// Zero.
    pub reserved_filter: [u8; 3],
}

// The tests' statements start from it; the door writes its defaults row by row.
#[cfg(test)]
impl zext_link_settings_t {
    /// Every member at its default, in a struct of this build's size.
    const DEFAULT: Self = Self {
        struct_size: size_of::<Self>(),
        reserved_size: [0; 8 - core::mem::size_of::<usize>()],
        sn_resolution: ZEXT_SN_RESOLUTION_SESSION,
        carrier: ZEXT_LINK_CARRIER_CONFIG,
        initial_sn_stated: 0,
        reserved: [0; 5],
        initial_sn: 0,
        batch_size: 0,
        reserved_pace: [0; 2],
        keep_alive: 0,
        lease_ms: 0,
        join_interval_ms: 0,
        max_members: 0,
        reserved_group: 0,
        handshake_ms: 0,
        crossing: ZEXT_LINK_CROSSING_SESSION,
        reserved_link: [0; 7],
        send_ms: 0,
        retry_ms: 0,
        retry_most_ms: 0,
        init_phase_ms: 0,
        open_phase_ms: 0,
        first_open_ms: 0,
        first_open_stated: 0,
        reserved_open: [0; 3],
        group_keep_alive: 0,
        max_links: 0,
        write_filter: ZEXT_LINK_WRITE_FILTER_SESSION,
        reserved_filter: [0; 3],
    };
}

// The layout `zext.h` declares, the same on every target.
const _: () = {
    assert!(core::mem::offset_of!(zext_link_settings_t, sn_resolution) == 8);
    assert!(core::mem::offset_of!(zext_link_settings_t, carrier) == 9);
    assert!(core::mem::offset_of!(zext_link_settings_t, initial_sn_stated) == 10);
    assert!(core::mem::offset_of!(zext_link_settings_t, reserved) == 11);
    assert!(core::mem::offset_of!(zext_link_settings_t, initial_sn) == 16);
    assert!(core::mem::offset_of!(zext_link_settings_t, batch_size) == 24);
    assert!(core::mem::offset_of!(zext_link_settings_t, reserved_pace) == 26);
    assert!(core::mem::offset_of!(zext_link_settings_t, keep_alive) == 28);
    assert!(core::mem::offset_of!(zext_link_settings_t, lease_ms) == 32);
    assert!(core::mem::offset_of!(zext_link_settings_t, join_interval_ms) == 40);
    assert!(core::mem::offset_of!(zext_link_settings_t, max_members) == 48);
    assert!(core::mem::offset_of!(zext_link_settings_t, reserved_group) == 52);
    assert!(core::mem::offset_of!(zext_link_settings_t, handshake_ms) == 56);
    assert!(core::mem::offset_of!(zext_link_settings_t, crossing) == 64);
    assert!(core::mem::offset_of!(zext_link_settings_t, reserved_link) == 65);
    assert!(core::mem::offset_of!(zext_link_settings_t, send_ms) == 72);
    assert!(core::mem::offset_of!(zext_link_settings_t, retry_ms) == 80);
    assert!(core::mem::offset_of!(zext_link_settings_t, retry_most_ms) == 88);
    assert!(core::mem::offset_of!(zext_link_settings_t, init_phase_ms) == 96);
    assert!(core::mem::offset_of!(zext_link_settings_t, open_phase_ms) == 104);
    assert!(core::mem::offset_of!(zext_link_settings_t, first_open_ms) == 112);
    assert!(core::mem::offset_of!(zext_link_settings_t, first_open_stated) == 120);
    assert!(core::mem::offset_of!(zext_link_settings_t, reserved_open) == 121);
    assert!(core::mem::offset_of!(zext_link_settings_t, group_keep_alive) == 124);
    assert!(core::mem::offset_of!(zext_link_settings_t, max_links) == 128);
    assert!(core::mem::offset_of!(zext_link_settings_t, write_filter) == 132);
    assert!(core::mem::offset_of!(zext_link_settings_t, reserved_filter) == 133);
    assert!(size_of::<zext_link_settings_t>() == 136);
};

// SAFETY: `#[repr(C)]`, `struct_size` first, and all-zero bytes are the default of every member.
crate::sized_in::sized_in!(unsafe zext_link_settings_t, reserved: [
    reserved_size,
    reserved,
    reserved_pace,
    reserved_group,
    reserved_link,
    reserved_open,
    reserved_filter,
]);

/// The width a code names: `None` for the session's, an `Err` for a code no constant names.
fn width_of(code: zext_sn_resolution_t) -> Result<Option<SnResolution>, ZResult> {
    match code {
        ZEXT_SN_RESOLUTION_SESSION => Ok(None),
        ZEXT_SN_RESOLUTION_BITS_8 => Ok(Some(SnResolution::Bits8)),
        ZEXT_SN_RESOLUTION_BITS_16 => Ok(Some(SnResolution::Bits16)),
        ZEXT_SN_RESOLUTION_BITS_32 => Ok(Some(SnResolution::Bits32)),
        ZEXT_SN_RESOLUTION_BITS_64 => Ok(Some(SnResolution::Bits64)),
        _ => Err(Z_EINVAL),
    }
}

/// The carrier a code names: an `Err` for a code no constant names, and
/// [`ZEXT_ERR_UNSUPPORTED`] for the program's transport in a build that has none.
fn carrier_of(code: zext_link_carrier_t) -> Result<LinkCarrier, ZResult> {
    match code {
        ZEXT_LINK_CARRIER_CONFIG => Ok(LinkCarrier::Config),
        ZEXT_LINK_CARRIER_SYSTEM => Ok(LinkCarrier::System),
        #[cfg(feature = "app-transport")]
        ZEXT_LINK_CARRIER_PROGRAM => Ok(LinkCarrier::Program),
        #[cfg(not(feature = "app-transport"))]
        ZEXT_LINK_CARRIER_PROGRAM => Err(ZEXT_ERR_UNSUPPORTED),
        _ => Err(Z_EINVAL),
    }
}

/// The crossing a code names: `None` for the session's, an `Err` for a code no constant names.
fn crossing_of(code: zext_link_crossing_t) -> Result<Option<CrossingLinks>, ZResult> {
    match code {
        ZEXT_LINK_CROSSING_SESSION => Ok(None),
        ZEXT_LINK_CROSSING_TIE_BY_ZID => Ok(Some(CrossingLinks::TieByZid)),
        ZEXT_LINK_CROSSING_KEEP_EACH => Ok(Some(CrossingLinks::KeepEach)),
        _ => Err(Z_EINVAL),
    }
}

/// The rule for the write filters a code names: `None` for the session's, an `Err` for a code no
/// constant names, and [`ZEXT_ERR_UNSUPPORTED`] for a rule in a build that reads none.
#[cfg(feature = "link-write-filter")]
fn write_filter_of(code: zext_link_write_filter_t) -> Result<Option<LinkWriteFilter>, ZResult> {
    match code {
        ZEXT_LINK_WRITE_FILTER_SESSION => Ok(None),
        ZEXT_LINK_WRITE_FILTER_ON => Ok(Some(LinkWriteFilter::On)),
        ZEXT_LINK_WRITE_FILTER_OFF => Ok(Some(LinkWriteFilter::Off)),
        _ => Err(Z_EINVAL),
    }
}

/// [`ZEXT_ERR_UNSUPPORTED`] for a rule for the write filters, which a build without
/// `link-write-filter` refuses rather than open the link by the session's, and an `Err` for a
/// code no constant names.
#[cfg(not(feature = "link-write-filter"))]
fn no_write_filter(code: zext_link_write_filter_t) -> Result<(), ZResult> {
    match code {
        ZEXT_LINK_WRITE_FILTER_SESSION => Ok(()),
        ZEXT_LINK_WRITE_FILTER_ON | ZEXT_LINK_WRITE_FILTER_OFF => Err(ZEXT_ERR_UNSUPPORTED),
        _ => Err(Z_EINVAL),
    }
}

/// Whether the program's struct states a time of the link's own, which a build without `link-times`
/// refuses rather than open the link at the session's as though it had stated none.
#[cfg(not(feature = "link-times"))]
fn states_times(raw: &zext_link_settings_t) -> bool {
    let waits = raw.send_ms | raw.retry_ms | raw.retry_most_ms;
    let opens = raw.init_phase_ms | raw.open_phase_ms | raw.first_open_ms;
    let rest = u64::from(raw.first_open_stated) | u64::from(raw.group_keep_alive);
    waits | opens | rest != 0
}

/// The statement the program's struct makes, every member checked: the codes the constants name,
/// a stated flag of 0 or 1, a count or a span of 0 the session's, and [`ZEXT_ERR_UNSUPPORTED`] for a
/// reserved byte set. What
/// the session core judges of it (the domain, the ring, the layer outside it) is judged as the
/// config keeps it ([`LinkStatements::state`]) and at the open.
fn settings_of(raw: &zext_link_settings_t) -> Result<LinkSettings, ZResult> {
    if raw.reserved != [0; 5]
        || raw.reserved_size.iter().any(|byte| *byte != 0)
        || raw.reserved_pace != [0; 2]
        || raw.reserved_group != 0
        || raw.reserved_link != [0; 7]
        || raw.reserved_open != [0; 3]
        || raw.reserved_filter != [0; 3]
    {
        return Err(ZEXT_ERR_UNSUPPORTED);
    }
    let sn_resolution = width_of(raw.sn_resolution)?;
    #[cfg(feature = "link-write-filter")]
    let write_filter = write_filter_of(raw.write_filter)?;
    #[cfg(not(feature = "link-write-filter"))]
    no_write_filter(raw.write_filter)?;
    #[cfg(feature = "link-capacity")]
    if raw.max_links > u32::from(u16::MAX) {
        return Err(Z_EINVAL);
    }
    // Refused rather than read as the session's bound alone.
    #[cfg(not(feature = "link-capacity"))]
    if raw.max_links != 0 {
        return Err(ZEXT_ERR_UNSUPPORTED);
    }
    let initial_sn = match raw.initial_sn_stated {
        0 => None,
        1 => Some(raw.initial_sn),
        _ => return Err(Z_EINVAL),
    };
    #[cfg(not(feature = "link-times"))]
    if states_times(raw) {
        return Err(ZEXT_ERR_UNSUPPORTED);
    }
    // In the order of the members (`LinkSettings::of_counts`).
    let settings = LinkSettings::of_counts([
        u64::from(raw.batch_size),
        raw.lease_ms,
        u64::from(raw.keep_alive),
        raw.join_interval_ms,
        u64::from(raw.max_members),
        raw.handshake_ms,
        #[cfg(feature = "link-times")]
        raw.send_ms,
        #[cfg(feature = "link-times")]
        raw.retry_ms,
        // A longest of 0 holds every wait at the first, and one with no first is refused as the
        // config keeps the statement.
        #[cfg(feature = "link-times")]
        raw.retry_most_ms.max(raw.retry_ms),
        #[cfg(feature = "link-times")]
        raw.init_phase_ms,
        #[cfg(feature = "link-times")]
        raw.open_phase_ms,
        #[cfg(feature = "link-times")]
        u64::from(raw.group_keep_alive),
        #[cfg(feature = "link-capacity")]
        u64::from(raw.max_links),
    ]);
    #[cfg(feature = "link-times")]
    let settings = match (raw.first_open_stated, raw.first_open_ms) {
        (0, 0) => settings,
        (1, wait_ms) => settings.with_first_open_ms(Some(wait_ms)),
        // A wait with the flag that states it left out is one the program meant to state.
        _ => return Err(Z_EINVAL),
    };
    #[cfg(feature = "link-write-filter")]
    let settings = settings.with_write_filter(write_filter);
    Ok(settings
        .with_sn_resolution(sn_resolution)
        .with_initial_sn(initial_sn)
        .with_carrier(carrier_of(raw.carrier)?)
        .with_crossing(crossing_of(raw.crossing)?))
}

/// The statement at `settings` as a door that reads one takes it: the code its size is refused by
/// (`crate::sized_in::read_in`), and within it what [`settings_of`] makes of its members, apart
/// so that a door judges its own arguments between the two.
///
/// # Safety
/// `settings` is null or holds `struct_size` readable bytes.
// Out of line: the doors read the struct through this one body.
#[inline(never)]
unsafe fn stated_at(
    settings: *const zext_link_settings_t,
) -> Result<Result<LinkSettings, ZResult>, ZResult> {
    // SAFETY: the caller's.
    let raw = unsafe { crate::sized_in::read_in(settings) }?;
    Ok(settings_of(&raw))
}

/// The code the door answers a refusal of the session core's with.
pub(crate) fn refusal_code(refused: LinkSettingsRefused) -> ZResult {
    match refused {
        LinkSettingsRefused::WidthOutsideDomain { .. }
        | LinkSettingsRefused::CrossingOutsideDomain { .. } => ZEXT_ERR_POLICY_OFF,
        LinkSettingsRefused::OriginPastRing { .. } => Z_EINVAL,
        LinkSettingsRefused::NoRoom => Z_ERR_SYSTEM_OUT_OF_MEMORY,
        LinkSettingsRefused::Zero(_)
        | LinkSettingsRefused::NotOfItsKind(_)
        | LinkSettingsRefused::PastOuter { .. }
        | LinkSettingsRefused::LeaseSpentSilent { .. }
        | LinkSettingsRefused::NoNode => Z_EINVAL,
        // Judged by the open alone, which answers its own code.
        #[cfg(feature = "link-write-filter")]
        LinkSettingsRefused::RoutedWriteFilter => Z_EINVAL,
    }
}

/// The defaults [`zext_link_settings_default`] writes.
const SETTINGS_DEFAULTS: crate::option_defaults::Defaults = crate::option_defaults::defaults!(
    sized zext_link_settings_t,
    &[
        crate::option_defaults::preset!(zext_link_settings_t, sn_resolution: zext_sn_resolution_t = ZEXT_SN_RESOLUTION_SESSION),
        crate::option_defaults::preset!(zext_link_settings_t, carrier: zext_link_carrier_t = ZEXT_LINK_CARRIER_CONFIG),
    ]
);

/// Fill in the default statement: the session's width, the config's carrier, the derived origin;
/// no further than the program's `struct_size` (`crate::option_defaults::write_defaults`).
///
/// # Safety
/// `settings` is null or holds `struct_size` writable bytes.
#[no_mangle]
pub unsafe extern "C" fn zext_link_settings_default(settings: *mut zext_link_settings_t) {
    // SAFETY: the caller's.
    unsafe { crate::option_defaults::write_defaults(settings.cast(), SETTINGS_DEFAULTS) };
}

/// State what the link to `locator` is opened with apart from the session's: `locator` is an
/// endpoint the config dials, listens on or joins, written as the config writes it, and
/// `settings` the whole statement, read no further than its `struct_size`. It replaces whatever
/// was stated for the endpoint before, whole: no member of the earlier statement survives.
///
/// `Z_OK`; `Z_ERR_NULL` for a NULL config, locator or settings; `Z_EINVAL` for a `struct_size`
/// under the struct; `ZEXT_ERR_UNSUPPORTED` for a longer one with a byte set past this library's,
/// for a reserved byte set, and for `ZEXT_LINK_CARRIER_PROGRAM` in a build without the program's transport;
/// `Z_EINVAL` for a locator that is empty or not UTF-8, a width, carrier, crossing or write filter
/// code no constant names, an `initial_sn_stated` other than 0 or 1, and an origin
/// past the ring of the width the same statement states; a batch, lease, keep-alive, beacon
/// interval, member cap, handshake bound, exchange's bound, wait for room or wait between tries of
/// 0 is the session's or the group's, and a `retry_most_ms` with no `retry_ms`, a
/// `first_open_stated` other than 0 or 1 or a `first_open_ms` with it 0 is `Z_EINVAL`, where a
/// build without `link-times` answers any of the times stated, from `send_ms` on, with
/// `ZEXT_ERR_UNSUPPORTED`, as one without `link-write-filter` answers a write filter's rule and one
/// without `link-capacity` a `max_links`, which past 65535 is `Z_EINVAL`; `ZEXT_ERR_POLICY_OFF` for a width the build's `sn-resolution` domain
/// leaves out, and a crossing its `crossing-links` domain leaves out;
/// `_Z_ERR_SYSTEM_OUT_OF_MEMORY` when the heap has no room for a new endpoint. A refused call leaves the config as it was, the earlier statement included.
///
/// # Safety
/// `config` is null or a live loaned config; `locator` is null or a NUL-terminated string;
/// `settings` is null or holds `struct_size` readable bytes.
#[no_mangle]
pub unsafe extern "C" fn zext_config_set_link_settings(
    config: *mut z_loaned_config_t,
    locator: *const c_char,
    settings: *const zext_link_settings_t,
) -> ZResult {
    stating(config, |state| {
        if locator.is_null() {
            return Err(Z_ERR_NULL);
        }
        let stated = stated_at(settings)?;
        let locator = CStr::from_ptr(locator).to_str().map_err(|_| Z_EINVAL)?;
        if locator.is_empty() {
            return Err(Z_EINVAL);
        }
        state
            .beside_mut()
            .link_settings
            .state(locator, stated?)
            .map_err(refusal_code)
    })
}

/// State what every link to the node `zid` reads once it names that node, in place of whatever was
/// stated for the node before, whole: a link dialled for the node reads it before its handshake,
/// inside its endpoint's statement, and a link taken on a listener answers the node its InitSyn
/// names by it, over its listener's (`docs/design/link-paths.md`, section 2). A node's statement
/// is a link's and names no carrier, no beacon interval, no member cap, no group's keep-alive, no
/// wait of the open for its first link and no count of links.
///
/// `Z_OK`; `Z_ERR_NULL` for a NULL config, zid or settings; `Z_EINVAL` for a zid of zeros, a
/// carrier, beacon interval, member cap, group's keep-alive, first open or count of links stated, and every refusal
/// [`zext_config_set_link_settings`] answers for the statement itself; `ZEXT_ERR_POLICY_OFF` as
/// it answers; `_Z_ERR_SYSTEM_OUT_OF_MEMORY` when the heap has no room for a new node. A refused
/// call leaves the config as it was, the earlier statement of the node included.
///
/// # Safety
/// `config` is null or a live loaned config; `zid` is null or points to a `z_id_t`; `settings`
/// is null or holds `struct_size` readable bytes.
#[no_mangle]
pub unsafe extern "C" fn zext_config_set_node_settings(
    config: *mut z_loaned_config_t,
    zid: *const crate::zid::z_id_t,
    settings: *const zext_link_settings_t,
) -> ZResult {
    stating(config, |state| {
        if zid.is_null() {
            return Err(Z_ERR_NULL);
        }
        let settings = stated_at(settings)??;
        state
            .beside_mut()
            .link_settings
            .state_node(&(*zid).id, settings)
            .map_err(refusal_code)
    })
}

/// The tasks a path asks to run apart from the session's read, sized by the program
/// (`crate::sized_in`). Zero is every member's default: no task of the path's own, its links read
/// by the session's read as every other link is.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct zext_path_tasks_t {
    /// The bytes of the struct the program was compiled with.
    pub struct_size: usize,
    /// Zero: with it `struct_size` takes 8 bytes on every target; no byte on a 64-bit one.
    pub reserved_size: [u8; 8 - core::mem::size_of::<usize>()],
    /// 1: the path's links are read by a task of the path's own, named as the path is.
    pub receive: u8,
    /// 1: the keep-alives of the path's links are sent, and their peers' leases judged, by a task
    /// `<path>/lease` apart from the reads.
    pub lease_apart: u8,
    /// Zero.
    pub reserved: [u8; 6],
    /// What the path's links deliver may wait this many bytes for a task `<path>/dispatch` that
    /// runs the callbacks; 0 runs them where the links are read.
    pub dispatch_bytes: u64,
    /// The most samples that wait in the dispatch lane at once, at most the build's
    /// `DELIVERY_LANE_EVENTS`; 0 is the session's.
    pub dispatch_events: u32,
    /// The most callbacks the samples waiting in the lane owe at once, one a sample; 0 is the
    /// session's.
    pub dispatch_callbacks: u32,
    /// What a full lane does with a sample: `ZEXT_DISPATCH_OVERLOAD_*`.
    pub dispatch_overload: zext_dispatch_overload_t,
    /// Zero.
    pub reserved_dispatch: [u8; 7],
}

/// What a path's full dispatch lane does with a sample (`ZEXT_DISPATCH_OVERLOAD_*`).
pub type zext_dispatch_overload_t = u8;
/// The sample waits outside the lane, and the path's read with it, until it goes in: nothing lost.
pub const ZEXT_DISPATCH_OVERLOAD_BLOCK: zext_dispatch_overload_t = 0;
/// The sample is refused and counted; the read goes on.
pub const ZEXT_DISPATCH_OVERLOAD_REJECT: zext_dispatch_overload_t = 1;
/// The newest samples queued behind the lane's head are taken out for it, each counted; the read
/// goes on.
pub const ZEXT_DISPATCH_OVERLOAD_KEEP_LATEST: zext_dispatch_overload_t = 2;

// The layout `zext.h` declares, the same on every target.
const _: () = {
    assert!(core::mem::offset_of!(zext_path_tasks_t, receive) == 8);
    assert!(core::mem::offset_of!(zext_path_tasks_t, lease_apart) == 9);
    assert!(core::mem::offset_of!(zext_path_tasks_t, reserved) == 10);
    assert!(core::mem::offset_of!(zext_path_tasks_t, dispatch_bytes) == 16);
    assert!(core::mem::offset_of!(zext_path_tasks_t, dispatch_events) == 24);
    assert!(core::mem::offset_of!(zext_path_tasks_t, dispatch_callbacks) == 28);
    assert!(core::mem::offset_of!(zext_path_tasks_t, dispatch_overload) == 32);
    assert!(core::mem::offset_of!(zext_path_tasks_t, reserved_dispatch) == 33);
    assert!(size_of::<zext_path_tasks_t>() == 40);
};

// SAFETY: `#[repr(C)]`, `struct_size` first, and all-zero bytes are the default of every member.
// The base is the struct before `dispatch_events`, which a program compiled before it hands.
crate::sized_in::sized_in!(unsafe zext_path_tasks_t, reserved: [
    reserved_size,
    reserved,
    reserved_dispatch,
]);

/// The tasks the program's struct asks, every member checked: a flag of 0 or 1, an overload a
/// constant names, a bound of 0 none. `ZEXT_ERR_UNSUPPORTED` for a reserved byte set, and for a task
/// the build does not run: a dispatch task in a build without `link-dispatch`, and a receive or a lease task in one
/// without `link-tasks`. A path that asks one is refused rather than read by the session's read
/// as though it had asked none.
fn tasks_of(raw: &zext_path_tasks_t) -> Result<PathTasks, ZResult> {
    if raw.reserved != [0; 6]
        || raw.reserved_dispatch != [0; 7]
        || raw.reserved_size.iter().any(|byte| *byte != 0)
    {
        return Err(ZEXT_ERR_UNSUPPORTED);
    }
    let flag = |byte: u8| match byte {
        0 => Ok(false),
        1 => Ok(true),
        _ => Err(Z_EINVAL),
    };
    let bound = |stated: u64| -> Result<Option<core::num::NonZeroUsize>, ZResult> {
        Ok(usize::try_from(stated)
            .map_err(|_| Z_EINVAL)?
            .try_into()
            .ok())
    };
    let tasks = PathTasks {
        receive: flag(raw.receive)?,
        lease_apart: flag(raw.lease_apart)?,
        dispatch_bytes: bound(raw.dispatch_bytes)?,
        dispatch_events: bound(raw.dispatch_events.into())?,
        dispatch_callbacks: bound(raw.dispatch_callbacks.into())?,
        dispatch_overload: match raw.dispatch_overload {
            ZEXT_DISPATCH_OVERLOAD_BLOCK => SubscriberOverload::Block,
            ZEXT_DISPATCH_OVERLOAD_REJECT => SubscriberOverload::Reject,
            ZEXT_DISPATCH_OVERLOAD_KEEP_LATEST => SubscriberOverload::KeepLatest,
            _ => return Err(Z_EINVAL),
        },
    };
    tasks_run_here(tasks)
}

/// `tasks` where the build runs them, `ZEXT_ERR_UNSUPPORTED` for a task it does not ([`tasks_of`]).
pub(crate) fn tasks_run_here(tasks: PathTasks) -> Result<PathTasks, ZResult> {
    #[cfg(not(feature = "link-dispatch"))]
    if tasks.dispatch_bytes.is_some() {
        return Err(ZEXT_ERR_UNSUPPORTED);
    }
    #[cfg(not(feature = "link-tasks"))]
    if tasks.receive || tasks.lease_apart {
        return Err(ZEXT_ERR_UNSUPPORTED);
    }
    Ok(tasks)
}

/// The code the path door answers a refusal of the session core's with.
pub(crate) fn path_refusal_code(refused: PathRefused) -> ZResult {
    match refused {
        PathRefused::Name
        | PathRefused::NoMembers
        | PathRefused::Member
        | PathRefused::MemberOfAnother
        | PathRefused::UnreadDispatch
        | PathRefused::DispatchLaneUnasked
        | PathRefused::DispatchEventsPastSlots => Z_EINVAL,
        PathRefused::OverloadOutsideDomain { .. } => ZEXT_ERR_POLICY_OFF,
        PathRefused::Settings(refused) => refusal_code(refused),
        PathRefused::NoRoom => Z_ERR_SYSTEM_OUT_OF_MEMORY,
    }
}

/// Bundle the `count` endpoints `endpoints` names under the path `name`, in place of the path
/// stated under `name` before, whole: the path's links read `settings` as the layer between the
/// session's statement and their endpoint's, and `tasks` names the tasks the path runs apart
/// from the session's read (`docs/design/link-paths.md`, section 4). A NULL `settings` states
/// nothing of the path's own, a NULL `tasks` asks none.
///
/// `Z_OK`; `Z_ERR_NULL` for a NULL config or name, a NULL `endpoints` with a count, or a NULL
/// endpoint among them; `Z_EINVAL` for a name that is empty, longer than 32 bytes, not UTF-8,
/// holds a `/` or is `read`, a count of 0, an endpoint that is empty, not UTF-8, named twice or
/// bundled by another path, a `struct_size` under either struct, a flag of `tasks` other than 0
/// or 1, a dispatch lane's events, callbacks or overload stated without its
/// bytes, an overload no constant names, more events than the build's lane slots, and every refusal [`zext_config_set_link_settings`] answers for
/// `settings`; `ZEXT_ERR_POLICY_OFF` as it answers; `ZEXT_ERR_UNSUPPORTED` for a task asked
/// and for a reserved byte set;
/// `_Z_ERR_SYSTEM_OUT_OF_MEMORY` when the heap has no room for the path. A refused call leaves
/// the config as it was, the earlier path of the name included.
///
/// # Safety
/// `config` is null or a live loaned config; `name` is null or a NUL-terminated string;
/// `endpoints` is null or holds `count` pointers, each null or a NUL-terminated string;
/// `settings` and `tasks` are each null or hold their `struct_size` readable bytes.
#[no_mangle]
pub unsafe extern "C" fn zext_config_set_path(
    config: *mut z_loaned_config_t,
    name: *const c_char,
    endpoints: *const *const c_char,
    count: usize,
    settings: *const zext_link_settings_t,
    tasks: *const zext_path_tasks_t,
) -> ZResult {
    stating(config, |state| {
        if name.is_null() || (endpoints.is_null() && count != 0) {
            return Err(Z_ERR_NULL);
        }
        let settings = if settings.is_null() {
            LinkSettings::default()
        } else {
            stated_at(settings)??
        };
        let tasks = if tasks.is_null() {
            PathTasks::default()
        } else {
            tasks_of(&crate::sized_in::read_in(tasks)?)?
        };
        let name = CStr::from_ptr(name).to_str().map_err(|_| Z_EINVAL)?;
        let named: &[*const c_char] = if count == 0 {
            &[]
        } else {
            core::slice::from_raw_parts(endpoints, count)
        };
        let mut members = alloc::vec::Vec::new();
        members
            .try_reserve_exact(named.len())
            .map_err(|_| Z_ERR_SYSTEM_OUT_OF_MEMORY)?;
        for endpoint in named {
            if endpoint.is_null() {
                return Err(Z_ERR_NULL);
            }
            members.push(CStr::from_ptr(*endpoint).to_str().map_err(|_| Z_EINVAL)?);
        }
        state
            .beside_mut()
            .link_settings
            .state_path(name, &members, settings, tasks)
            .map_err(path_refusal_code)
    })
}

/// Whether the link to `locator` of a session opened from `cfg` rides the program's transport:
/// its statement's carrier, or the config's when it states none.
#[cfg(feature = "app-transport")]
pub(crate) fn rides_program(cfg: &ConfigState, locator: &str) -> bool {
    cfg.beside()
        .map_or(LinkCarrier::Config, |beside| {
            beside.link_settings.carrier_of(locator)
        })
        .rides_program(cfg.transport.is_some())
}

/// The stacks a session opens its links over (`session_stacks`).
#[cfg(feature = "app-transport")]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum SessionStacks {
    /// The system's sockets alone: the transport the config is handed, if any, is left unused.
    System,
    /// The program's transport alone.
    Program,
    /// Both, side by side: each link opens over the one its endpoint states
    /// (`wz_capi_coop::either_links::EitherLinks::Both`).
    Both,
}

/// The stacks a session opened from `cfg` opens over: those its links ride, or, when
/// it names no link, the program's transport if the config is handed one. Its links are every
/// connect locator and the listen locator, or the group a client joins off its connect locators
/// alone (`group`), the rest being alternatives it opens none of (`crate::session::read_open`); and
/// beside them the groups the config's rows join, which ride a stack as the keys' links do.
#[cfg(feature = "app-transport")]
pub(crate) fn session_stacks(
    cfg: &ConfigState,
    open: &OpenConfig<'_>,
    group: Option<&str>,
) -> SessionStacks {
    let mut stacks = None;
    // Every link is read, as two links of one stack say nothing of the third.
    let mut read = |link: &str| {
        let on = if rides_program(cfg, link) {
            SessionStacks::Program
        } else {
            SessionStacks::System
        };
        stacks = match stacks {
            Some(so_far) if so_far != on => Some(SessionStacks::Both),
            _ => Some(on),
        };
    };
    if let Some(group) = group.filter(|_| open.dial_whatami == wz_session_core::WhatAmI::Client) {
        read(group);
    } else {
        #[cfg(not(feature = "listen-set"))]
        open.connect.iter().chain(open.listen).for_each(&mut read);
        #[cfg(feature = "listen-set")]
        open.connect
            .iter()
            .chain(open.listen_each())
            .for_each(&mut read);
    }
    #[cfg(feature = "session-groups")]
    crate::session_groups::row_endpoints(cfg).for_each(&mut read);
    stacks.unwrap_or(if cfg.transport.is_some() {
        SessionStacks::Program
    } else {
        SessionStacks::System
    })
}

/// Whether a session may open with what `cfg` states of its links, or the code `z_open` answers,
/// judged against the config before anything is bound or dialled: `_Z_ERR_CONFIG_INVALID_VALUE` for
/// a statement whose endpoint the config neither dials nor listens on, and for the program's
/// transport stated for a link of a config handed none. What a statement is judged by against the session's width, batch and a
/// group's cap is the engine's, which knows each link's layer and refuses at its open before
/// anything is bound or dialled. A config that states nothing opens as it always has.
#[inline(always)]
pub(crate) fn admit_at_open(cfg: &ConfigState, open: &OpenConfig<'_>) -> Result<(), ZResult> {
    match cfg.beside() {
        Some(beside) if !beside.link_settings.is_empty() => {
            admit_stated(cfg, &beside.link_settings, open)
        }
        _ => Ok(()),
    }
}

/// [`admit_at_open`] of a config that states something of its links.
// Out of line: a statement is some 200 bytes and a path's more, and the open's other tables are
// admitted under a frame that holds none.
#[inline(never)]
fn admit_stated(
    cfg: &ConfigState,
    statements: &LinkStatements,
    open: &OpenConfig<'_>,
) -> Result<(), ZResult> {
    // A group a row of the config joins is a link of the session as the keys' are.
    #[cfg(feature = "session-groups")]
    let joined = |locator: &str| {
        crate::session_groups::row_endpoints(cfg).any(|endpoint| endpoint == locator)
    };
    #[cfg(not(feature = "session-groups"))]
    let joined = |_: &str| false;
    #[cfg(not(feature = "listen-set"))]
    let listened = |locator: &str| Some(locator) == open.listen;
    #[cfg(feature = "listen-set")]
    let listened = |locator: &str| open.listen_each().any(|listen| listen == locator);
    let named = |locator: &str| {
        open.connect.iter().any(|connect| connect == locator)
            || listened(locator)
            || joined(locator)
    };
    if let Some(unnamed) = statements.first_unnamed(named) {
        let shown = wz_session_core::endpoint::ShownEndpoint(unnamed);
        wz_session_core::diag_warn!(
            "z_open: the config states a link to {shown} and names no such endpoint"
        );
        return Err(Z_ERR_CONFIG_INVALID_VALUE);
    }
    // What else is read of the config is read in these builds alone.
    #[cfg(not(any(feature = "session-groups", feature = "app-transport")))]
    let _ = cfg;
    // A path's carrier is read by its endpoints as their own.
    #[cfg(feature = "app-transport")]
    if cfg.transport.is_none() && statements.states_carrier(LinkCarrier::Program) {
        wz_session_core::diag_warn!(
            "z_open: the config states a link carried by the program and holds no transport of its"
        );
        return Err(Z_ERR_CONFIG_INVALID_VALUE);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::{Z_CONFIG_CONNECT_KEY, Z_CONFIG_LISTEN_KEY};
    use crate::config_limits::Stated;
    use crate::result::{Z_EINVAL, Z_OK};
    use crate::session::{open_config, read_open, OpenRefused, ReadEndpoints};
    use wz_session_core::policy::SessionPolicy;
    use wz_session_core::transport_refusal::EndpointAt;

    /// The endpoints the tests' configs dial and listen on. Synthetic.
    const DIAL: &CStr = c"tcp/192.0.2.1:7447";
    const LISTEN: &CStr = c"tcp/192.0.2.2:7447";

    /// `state` as the loaned config the door is handed.
    fn loaned(state: &mut ConfigState) -> z_loaned_config_t {
        z_loaned_config_t {
            handle: state as *mut ConfigState as *mut core::ffi::c_void,
            _pad: [core::ptr::null_mut(); 3],
        }
    }

    /// A whole statement of this build's size.
    fn statement(
        width: zext_sn_resolution_t,
        origin: Option<u64>,
        carrier: zext_link_carrier_t,
    ) -> zext_link_settings_t {
        zext_link_settings_t {
            sn_resolution: width,
            carrier,
            initial_sn_stated: u8::from(origin.is_some()),
            initial_sn: origin.unwrap_or(0),
            ..zext_link_settings_t::DEFAULT
        }
    }

    /// The door's answer for `raw` stated for `locator` of `cfg`.
    fn state(cfg: &mut ConfigState, locator: &CStr, raw: &zext_link_settings_t) -> ZResult {
        let mut config = loaned(cfg);
        // SAFETY: a live config, a NUL-terminated locator and a whole statement.
        unsafe { zext_config_set_link_settings(&mut config, locator.as_ptr(), raw) }
    }

    /// What `cfg` states of its links.
    fn stated_by(cfg: &ConfigState) -> &LinkStatements {
        static NOTHING: LinkStatements = LinkStatements::new();
        cfg.beside()
            .map_or(&NOTHING, |beside| &beside.link_settings)
    }

    /// What a session that dials `locator` holds of what `cfg` states of its link.
    fn held(cfg: &ConfigState, locator: &CStr) -> LinkSettings {
        let at = EndpointAt::Dial(0);
        let rows = [(at, locator.to_str().expect("UTF-8"))];
        let bound = stated_by(cfg).bind(rows.into_iter());
        bound.expect("the heap has room").of(Some(at))
    }

    /// A config that dials `DIAL`, and listens on `LISTEN` when `listens`.
    fn config(listens: bool) -> ConfigState {
        let mut cfg = ConfigState::default();
        assert_eq!(
            cfg.insert(Z_CONFIG_CONNECT_KEY, DIAL.to_str().unwrap()),
            Z_OK
        );
        if listens {
            assert_eq!(
                cfg.insert(Z_CONFIG_LISTEN_KEY, LISTEN.to_str().unwrap()),
                Z_OK
            );
        }
        cfg
    }

    /// What the open admits of `cfg`'s statements under the default policies.
    fn admitted(cfg: &ConfigState) -> Result<(), ZResult> {
        let open = open_config(cfg).expect("a mode pico has a role for");
        admit_at_open(cfg, &open)
    }

    /// What `z_open`'s reading of `cfg` answers.
    fn read(cfg: &ConfigState) -> Result<(), OpenRefused> {
        let mut stated = Stated::OPENING;
        read_open(
            cfg,
            &open_config(cfg),
            &mut ReadEndpoints::unread(),
            stated.at(),
        )
        .map(|_| ())
    }

    /// The default fills every member with the session's own, no further than the program's
    /// `struct_size`, and the door reads a statement no further than it: a default statement is
    /// taken whole, at the base and with a zero tail, and refused short or with a byte set past
    /// this build's struct. Turned red by a default that writes the whole struct whatever its
    /// size, or a door that reads it whole.
    #[test]
    fn the_statement_is_read_and_defaulted_no_further_than_its_size() {
        crate::sized_options::the_default_writes_no_further_than_its_size(
            SETTINGS_DEFAULTS,
            &zext_link_settings_t::DEFAULT,
            |a, b| a == b,
            // SAFETY: the check's buffers hold their `struct_size` bytes, or are null.
            |at| unsafe { zext_link_settings_default(at) },
        );
        crate::sized_in::the_size_rule_holds::<zext_link_settings_t>(
            &zext_link_settings_t::DEFAULT,
            Z_OK,
            |at| {
                let mut cfg = config(false);
                let mut config = loaned(&mut cfg);
                // SAFETY: a live config; the rule's buffers hold their `struct_size` bytes.
                let code = unsafe { zext_config_set_link_settings(&mut config, DIAL.as_ptr(), at) };
                assert_eq!(stated_by(&cfg).is_empty(), code != Z_OK);
                code
            },
        );
        crate::sized_in::the_size_rule_holds::<zext_path_tasks_t>(
            // SAFETY: all-zero bytes are a struct that asks no task (`SizedIn`).
            &unsafe { core::mem::zeroed() },
            Z_OK,
            |at| {
                // SAFETY: the rule's buffers hold their `struct_size` bytes.
                unsafe { crate::sized_in::read_in(at) }
                    .and_then(|raw| tasks_of(&raw))
                    .map_or_else(|code| code, |_| Z_OK)
            },
        );
        let mut cfg = config(false);
        assert_eq!(state(&mut cfg, DIAL, &zext_link_settings_t::DEFAULT), Z_OK);
        assert_eq!(
            held(&cfg, DIAL),
            LinkSettings::default(),
            "the default states the session's own of every member"
        );
    }

    /// A statement is kept whole, every member as the program set it, and one stated again for the
    /// same endpoint replaces it whole: a member the second leaves at its default is the
    /// session's, not the first statement's. Turned red by a door that merges the two, or drops a
    /// member on the way in.
    #[test]
    fn a_statement_is_kept_whole_and_replaced_whole() {
        let mut cfg = config(true);
        let first = zext_link_settings_t {
            lease_ms: 1_500,
            ..statement(
                ZEXT_SN_RESOLUTION_BITS_16,
                Some(0x1234),
                ZEXT_LINK_CARRIER_SYSTEM,
            )
        };
        assert_eq!(state(&mut cfg, DIAL, &first), Z_OK);
        assert_eq!(
            held(&cfg, DIAL),
            LinkSettings::default()
                .with_sn_resolution(Some(SnResolution::Bits16))
                .with_initial_sn(Some(0x1234))
                .with_carrier(LinkCarrier::System)
                .with_lease_ms(Some(1_500))
        );
        assert_eq!(
            held(&cfg, LISTEN),
            LinkSettings::default(),
            "a statement names one endpoint"
        );
        let second = statement(
            ZEXT_SN_RESOLUTION_SESSION,
            Some(9),
            ZEXT_LINK_CARRIER_CONFIG,
        );
        assert_eq!(state(&mut cfg, DIAL, &second), Z_OK);
        assert_eq!(
            held(&cfg, DIAL),
            LinkSettings::default()
                .with_sn_resolution(None)
                .with_initial_sn(Some(9))
                .with_carrier(LinkCarrier::Config),
            "no member of the earlier statement survives"
        );
    }

    /// Each fault is refused by its code, and a refused call leaves the config as it was, the
    /// earlier statement for the endpoint included. Turned red by a door that writes a member
    /// before every member is judged, or answers a fault with another's code.
    #[test]
    fn each_fault_is_refused_by_its_code_and_keeps_the_earlier_statement() {
        let mut cfg = config(false);
        let earlier = statement(
            ZEXT_SN_RESOLUTION_BITS_16,
            Some(7),
            ZEXT_LINK_CARRIER_SYSTEM,
        );
        assert_eq!(state(&mut cfg, DIAL, &earlier), Z_OK);
        let kept = held(&cfg, DIAL);
        let good = statement(ZEXT_SN_RESOLUTION_BITS_8, Some(1), ZEXT_LINK_CARRIER_CONFIG);
        let mut config = loaned(&mut cfg);
        // SAFETY: each pointer is null, or live and whole.
        unsafe {
            assert_eq!(
                zext_config_set_link_settings(core::ptr::null_mut(), DIAL.as_ptr(), &good),
                Z_ERR_NULL
            );
            assert_eq!(
                zext_config_set_link_settings(&mut config, core::ptr::null(), &good),
                Z_ERR_NULL
            );
            assert_eq!(
                zext_config_set_link_settings(&mut config, DIAL.as_ptr(), core::ptr::null()),
                Z_ERR_NULL
            );
            let short = zext_link_settings_t {
                struct_size: size_of::<usize>(),
                ..good
            };
            assert_eq!(
                zext_config_set_link_settings(&mut config, DIAL.as_ptr(), &short),
                Z_EINVAL
            );
            assert_eq!(
                zext_config_set_link_settings(&mut config, c"".as_ptr(), &good),
                Z_EINVAL
            );
            let not_utf8 = c"tcp/\xff:7447";
            assert_eq!(
                zext_config_set_link_settings(&mut config, not_utf8.as_ptr(), &good),
                Z_EINVAL
            );
        }
        let faults = [
            (statement(5, None, ZEXT_LINK_CARRIER_CONFIG), Z_EINVAL),
            (statement(ZEXT_SN_RESOLUTION_BITS_8, None, 3), Z_EINVAL),
            (
                zext_link_settings_t {
                    initial_sn_stated: 2,
                    ..good
                },
                Z_EINVAL,
            ),
            (
                zext_link_settings_t {
                    reserved: [0, 0, 1, 0, 0],
                    ..good
                },
                ZEXT_ERR_UNSUPPORTED,
            ),
            // The origin past the ring of the width the same statement states: 8 bits' is 0x7F.
            (
                statement(
                    ZEXT_SN_RESOLUTION_BITS_8,
                    Some(0x80),
                    ZEXT_LINK_CARRIER_CONFIG,
                ),
                Z_EINVAL,
            ),
        ];
        for (raw, code) in faults {
            assert_eq!(state(&mut cfg, DIAL, &raw), code, "{raw:?}");
            assert_eq!(
                held(&cfg, DIAL),
                kept,
                "a refused {raw:?} leaves the earlier"
            );
        }
        // Only a 32-bit target has a reserved byte beside `struct_size`.
        #[cfg(target_pointer_width = "32")]
        {
            let mut reserved_size_set = good;
            reserved_size_set.reserved_size[0] = 1;
            assert_eq!(
                state(&mut cfg, DIAL, &reserved_size_set),
                ZEXT_ERR_UNSUPPORTED
            );
            assert_eq!(held(&cfg, DIAL), kept);
        }
        let edge = statement(
            ZEXT_SN_RESOLUTION_BITS_8,
            Some(0x7F),
            ZEXT_LINK_CARRIER_CONFIG,
        );
        assert_eq!(
            state(&mut cfg, DIAL, &edge),
            Z_OK,
            "the ring's last number is on it"
        );
        let program = statement(ZEXT_SN_RESOLUTION_SESSION, None, ZEXT_LINK_CARRIER_PROGRAM);
        #[cfg(feature = "app-transport")]
        assert_eq!(state(&mut cfg, DIAL, &program), Z_OK);
        #[cfg(not(feature = "app-transport"))]
        {
            assert_eq!(state(&mut cfg, DIAL, &program), ZEXT_ERR_UNSUPPORTED);
            assert_eq!(
                held(&cfg, DIAL).initial_sn(),
                Some(0x7F),
                "a build without the program's transport keeps the earlier statement"
            );
        }
    }

    /// A width the build's `sn-resolution` domain leaves out is refused as a policy the build has
    /// off, and every width it holds is taken; each refusal of the session core's has its code.
    /// Turned red by a door that takes a width the build holds no word for.
    #[test]
    fn a_width_the_domain_leaves_out_is_refused_as_a_policy_the_build_has_off() {
        for (code, width) in [
            (ZEXT_SN_RESOLUTION_BITS_8, SnResolution::Bits8),
            (ZEXT_SN_RESOLUTION_BITS_16, SnResolution::Bits16),
            (ZEXT_SN_RESOLUTION_BITS_32, SnResolution::Bits32),
            (ZEXT_SN_RESOLUTION_BITS_64, SnResolution::Bits64),
        ] {
            let mut cfg = config(false);
            let answer = state(
                &mut cfg,
                DIAL,
                &statement(code, None, ZEXT_LINK_CARRIER_CONFIG),
            );
            let expected = match wz_session_core::sn::sn_resolution_admitted(width) {
                Ok(()) => Z_OK,
                Err(_) => ZEXT_ERR_POLICY_OFF,
            };
            assert_eq!(answer, expected, "{width:?}");
        }
        assert_eq!(
            refusal_code(LinkSettingsRefused::WidthOutsideDomain {
                width: SnResolution::Bits64
            }),
            ZEXT_ERR_POLICY_OFF
        );
        assert_eq!(
            refusal_code(LinkSettingsRefused::OriginPastRing {
                origin: 0x80,
                ring: 0x7F
            }),
            Z_EINVAL
        );
        assert_eq!(
            refusal_code(LinkSettingsRefused::NoRoom),
            Z_ERR_SYSTEM_OUT_OF_MEMORY
        );
    }

    /// The open refuses, before anything is bound or dialled, a statement for an endpoint the
    /// config neither dials nor listens on, and hands the engine an origin it judges against the
    /// link's own layer; a config that states nothing opens as it always has. Turned red by an
    /// open that drops a statement it cannot honour, or judges an origin by a layer it does not
    /// open the link in.
    #[test]
    fn the_open_refuses_a_statement_it_cannot_honour() {
        let cfg = config(false);
        assert_eq!(admitted(&cfg), Ok(()));
        assert!(stated_by(&cfg).is_empty());
        assert_eq!(read(&cfg), Ok(()));

        let mut cfg = config(false);
        let elsewhere = c"tcp/192.0.2.9:7447";
        let raw = statement(ZEXT_SN_RESOLUTION_BITS_16, None, ZEXT_LINK_CARRIER_CONFIG);
        assert_eq!(
            state(&mut cfg, elsewhere, &raw),
            Z_OK,
            "the door judges no endpoint"
        );
        assert_eq!(admitted(&cfg).err(), Some(Z_ERR_CONFIG_INVALID_VALUE));
        assert_eq!(
            read(&cfg),
            Err(OpenRefused::LinkSettings(Z_ERR_CONFIG_INVALID_VALUE))
        );

        let session = SessionPolicy::defaults().sn_resolution();
        let past = wz_session_core::link_settings::ring_of(session) + 1;
        let mut cfg = config(false);
        let raw = statement(
            ZEXT_SN_RESOLUTION_SESSION,
            Some(past),
            ZEXT_LINK_CARRIER_CONFIG,
        );
        assert_eq!(
            state(&mut cfg, DIAL, &raw),
            Z_OK,
            "the session's width is the open's"
        );
        // The engine judges it against the layer it opens the link in, before anything is dialled
        // (`files::link_settings::cooperative::an_open_that_cannot_honour_a_statement_dials_nothing`).
        assert_eq!(admitted(&cfg), Ok(()));
        assert_eq!(
            held(&cfg, DIAL),
            LinkSettings::default().with_initial_sn(Some(past))
        );
        assert_eq!(read(&cfg), Ok(()));
        assert_eq!(
            OpenRefused::LinkSettings(Z_ERR_CONFIG_INVALID_VALUE).code(),
            Z_ERR_CONFIG_INVALID_VALUE
        );
    }

    /// A statement for any address of a listen list names an endpoint of the session, the second
    /// as the first; one for an address the list does not hold is refused. Turned red by the
    /// list read as its first address alone (`admit_at_open`).
    #[cfg(feature = "listen-set")]
    #[test]
    fn a_statement_for_each_address_of_a_listen_list_is_admitted() {
        let second = c"tcp/192.0.2.3:7447";
        let listening = || {
            let mut cfg = config(false);
            let listens = [LISTEN, second]
                .map(|listen| (Z_CONFIG_LISTEN_KEY, listen.to_str().expect("UTF-8")));
            assert_eq!(cfg.entries.insert_each(&listens.into_iter()), Z_OK);
            cfg
        };
        let raw = statement(ZEXT_SN_RESOLUTION_BITS_16, None, ZEXT_LINK_CARRIER_CONFIG);
        for named in [LISTEN, second] {
            let mut cfg = listening();
            assert_eq!(state(&mut cfg, named, &raw), Z_OK);
            assert_eq!(admitted(&cfg), Ok(()), "{named:?}");
        }
        let mut cfg = listening();
        assert_eq!(state(&mut cfg, c"tcp/192.0.2.9:7447", &raw), Z_OK);
        assert_eq!(admitted(&cfg).err(), Some(Z_ERR_CONFIG_INVALID_VALUE));
    }

    /// The batch, lease, keep-alive, beacon interval and member cap are read as stated, 0 as the
    /// session's; their reserved bytes are zero; a program built before them hands a struct that
    /// ends at the origin, which states none of them. Turned red by a member read off another's
    /// bytes, a 0 read as a value, or a base past the origin.
    #[test]
    fn the_pace_members_are_read_and_zero_is_the_sessions() {
        let mut cfg = config(false);
        let raw = zext_link_settings_t {
            batch_size: 512,
            keep_alive: 3,
            lease_ms: 1_500,
            join_interval_ms: 250,
            max_members: 6,
            ..zext_link_settings_t::DEFAULT
        };
        assert_eq!(state(&mut cfg, DIAL, &raw), Z_OK);
        assert_eq!(
            held(&cfg, DIAL),
            LinkSettings::default()
                .with_batch_size(Some(512))
                .with_keep_alive(Some(3))
                .with_lease_ms(Some(1_500))
                .with_join_interval_ms(Some(250))
                .with_max_members(Some(6))
        );
        assert_eq!(state(&mut cfg, DIAL, &zext_link_settings_t::DEFAULT), Z_OK);
        assert_eq!(held(&cfg, DIAL), LinkSettings::default());
        for raw in [
            zext_link_settings_t {
                reserved_pace: [0, 1],
                ..zext_link_settings_t::DEFAULT
            },
            zext_link_settings_t {
                reserved_group: 1,
                ..zext_link_settings_t::DEFAULT
            },
            // Read before a value: a member this library does not have may say how to read one.
            zext_link_settings_t {
                reserved: [0, 0, 0, 0, 1],
                sn_resolution: 9,
                ..zext_link_settings_t::DEFAULT
            },
        ] {
            assert_eq!(state(&mut cfg, DIAL, &raw), ZEXT_ERR_UNSUPPORTED, "{raw:?}");
        }
        assert_eq!(held(&cfg, DIAL), LinkSettings::default());
        // The struct of a program built before the pace members: it ends at the origin.
        let earlier = zext_link_settings_t {
            struct_size: core::mem::offset_of!(zext_link_settings_t, batch_size),
            lease_ms: 9,
            ..statement(
                ZEXT_SN_RESOLUTION_BITS_16,
                Some(3),
                ZEXT_LINK_CARRIER_CONFIG,
            )
        };
        assert_eq!(state(&mut cfg, DIAL, &earlier), Z_OK);
        assert_eq!(
            held(&cfg, DIAL),
            LinkSettings::default()
                .with_sn_resolution(Some(SnResolution::Bits16))
                .with_initial_sn(Some(3)),
            "no byte past its size is read"
        );
        assert_eq!(
            refusal_code(LinkSettingsRefused::Zero(
                wz_session_core::link_settings::LinkMember::Lease
            )),
            Z_EINVAL
        );
    }

    /// A write filter's rule is held as its code names it, for an endpoint and for a node, 0 the
    /// session's; a code no constant names and a reserved byte set are refused, and a struct that
    /// ends where the program was built before the member states none. A build without
    /// `link-write-filter` refuses a rule and holds nothing. Turned red by a rule read off another
    /// byte, or one a build cannot keep and answers as kept.
    #[test]
    fn a_write_filters_rule_is_held_as_its_code_names_it() {
        let mut cfg = config(false);
        let ruled = |write_filter| zext_link_settings_t {
            write_filter,
            ..zext_link_settings_t::DEFAULT
        };
        let reserved = zext_link_settings_t {
            reserved_filter: [0, 0, 1],
            ..zext_link_settings_t::DEFAULT
        };
        assert_eq!(state(&mut cfg, DIAL, &ruled(3)), Z_EINVAL);
        assert_eq!(state(&mut cfg, DIAL, &reserved), ZEXT_ERR_UNSUPPORTED);
        let node = crate::zid::z_id_t { id: [7; 16] };
        let state_node = |raw: &zext_link_settings_t| {
            let mut other = config(false);
            // SAFETY: a live config, a zid and a whole statement.
            unsafe { zext_config_set_node_settings(&mut loaned(&mut other), &node, raw) }
        };
        #[cfg(feature = "link-write-filter")]
        {
            for (code, rule) in [
                (ZEXT_LINK_WRITE_FILTER_ON, Some(LinkWriteFilter::On)),
                (ZEXT_LINK_WRITE_FILTER_OFF, Some(LinkWriteFilter::Off)),
                (ZEXT_LINK_WRITE_FILTER_SESSION, None),
            ] {
                assert_eq!(state(&mut cfg, DIAL, &ruled(code)), Z_OK);
                assert_eq!(
                    held(&cfg, DIAL),
                    LinkSettings::default().with_write_filter(rule)
                );
                assert_eq!(state_node(&ruled(code)), Z_OK);
            }
        }
        #[cfg(not(feature = "link-write-filter"))]
        for code in [ZEXT_LINK_WRITE_FILTER_ON, ZEXT_LINK_WRITE_FILTER_OFF] {
            assert_eq!(state(&mut cfg, DIAL, &ruled(code)), ZEXT_ERR_UNSUPPORTED);
            assert_eq!(state_node(&ruled(code)), ZEXT_ERR_UNSUPPORTED);
        }
        // The struct of a program built before the member: it ends at the group's keep-alives.
        let earlier = zext_link_settings_t {
            struct_size: core::mem::offset_of!(zext_link_settings_t, max_links),
            ..ruled(ZEXT_LINK_WRITE_FILTER_ON)
        };
        assert_eq!(state(&mut cfg, DIAL, &earlier), Z_OK);
        assert_eq!(
            held(&cfg, DIAL),
            LinkSettings::default(),
            "no byte past its size is read"
        );
    }

    /// A count of links is held for an endpoint from 1 to 65535, 0 the session's bound alone; one
    /// past that is refused, and one stated for a node. A build without `link-capacity` refuses
    /// every count and holds nothing. Turned red by a count cut to fit its member, one a build
    /// cannot keep and answers as kept, or one read as another count of the statement's.
    #[test]
    fn a_count_of_links_is_held_up_to_the_most_a_listener_takes() {
        let mut cfg = config(false);
        let counted = |max_links| zext_link_settings_t {
            max_links,
            ..zext_link_settings_t::DEFAULT
        };
        let node = crate::zid::z_id_t { id: [7; 16] };
        let mut other = config(false);
        // SAFETY: a live config, a zid and a whole statement.
        let of_node =
            unsafe { zext_config_set_node_settings(&mut loaned(&mut other), &node, &counted(1)) };
        #[cfg(feature = "link-capacity")]
        {
            for (count, held_as) in [(1, Some(1)), (65535, Some(65535)), (0, None)] {
                assert_eq!(state(&mut cfg, LISTEN, &counted(count)), Z_OK);
                assert_eq!(
                    held(&cfg, LISTEN),
                    LinkSettings::default().with_max_links(held_as)
                );
            }
            assert_eq!(state(&mut cfg, LISTEN, &counted(65536)), Z_EINVAL);
            assert_eq!(of_node, Z_EINVAL);
        }
        #[cfg(not(feature = "link-capacity"))]
        {
            for count in [1, 65535, 65536] {
                assert_eq!(
                    state(&mut cfg, LISTEN, &counted(count)),
                    ZEXT_ERR_UNSUPPORTED
                );
            }
            assert_eq!(state(&mut cfg, LISTEN, &counted(0)), Z_OK);
            assert_eq!(held(&cfg, LISTEN), LinkSettings::default());
            assert_eq!(of_node, ZEXT_ERR_UNSUPPORTED);
        }
    }

    /// A path bundles endpoints under a name: its statement is the layer its endpoints read
    /// between the session's and their own, a path stated again under its name is replaced whole,
    /// and the open refuses a path that bundles an endpoint the config neither dials nor listens
    /// on. A name the tasks could not be named by, no endpoint, an endpoint twice or another
    /// path's, a task the build does not run and a missing argument are refused and leave the
    /// config as it was; a receive or a lease task is held where the build runs it (`link-tasks`).
    /// Turned red by a door that keeps the path's statement as an endpoint's, a path that asks a
    /// task the build does not run and is read as one that asks none, or a receive or a lease task
    /// the build runs and the door drops.
    #[test]
    fn a_path_bundles_its_endpoints_under_a_layer_and_asks_the_tasks_built() {
        let stated = |cfg: &mut ConfigState,
                      name: &CStr,
                      endpoints: &[&CStr],
                      settings: *const zext_link_settings_t,
                      tasks: *const zext_path_tasks_t| {
            let pointers: Vec<*const c_char> =
                endpoints.iter().map(|endpoint| endpoint.as_ptr()).collect();
            let mut config = loaned(cfg);
            // SAFETY: a live config, NUL-terminated strings, and statements null or whole.
            unsafe {
                zext_config_set_path(
                    &mut config,
                    name.as_ptr(),
                    pointers.as_ptr(),
                    pointers.len(),
                    settings,
                    tasks,
                )
            }
        };
        let lease = zext_link_settings_t {
            lease_ms: 2_000,
            batch_size: 1024,
            ..zext_link_settings_t::DEFAULT
        };
        let mut cfg = config(true);
        assert_eq!(
            stated(
                &mut cfg,
                c"pair",
                &[DIAL, LISTEN],
                &lease,
                core::ptr::null()
            ),
            Z_OK
        );
        let read = LinkSettings::default()
            .with_lease_ms(Some(2_000))
            .with_batch_size(Some(1024));
        assert_eq!(held(&cfg, DIAL), read, "the path's layer");
        assert_eq!(held(&cfg, LISTEN), read);
        assert_eq!(stated_by(&cfg).iter().count(), 0, "no endpoint's statement");
        let own = zext_link_settings_t {
            batch_size: 512,
            ..zext_link_settings_t::DEFAULT
        };
        assert_eq!(state(&mut cfg, DIAL, &own), Z_OK);
        assert_eq!(
            held(&cfg, DIAL),
            read.with_batch_size(Some(512)),
            "the endpoint's inside the path's"
        );
        assert!(admitted(&cfg).is_ok());
        // Stated again with no statement, the path is a name alone.
        assert_eq!(
            stated(
                &mut cfg,
                c"pair",
                &[LISTEN],
                core::ptr::null(),
                core::ptr::null()
            ),
            Z_OK
        );
        assert_eq!(held(&cfg, LISTEN), LinkSettings::default());
        let path = stated_by(&cfg).path("pair").expect("the path");
        assert_eq!(path.members(), [LISTEN.to_str().unwrap()]);
        assert_eq!(path.tasks(), PathTasks::default());

        let before = stated_by(&cfg).clone();
        // A dispatch task holds back its path's own read: alone it asks a read the path does not.
        #[cfg(feature = "link-dispatch")]
        const DISPATCH_ALONE: ZResult = Z_EINVAL;
        #[cfg(not(feature = "link-dispatch"))]
        const DISPATCH_ALONE: ZResult = ZEXT_ERR_UNSUPPORTED;
        let tasks = |receive, lease_apart, dispatch_bytes| zext_path_tasks_t {
            struct_size: size_of::<zext_path_tasks_t>(),
            reserved_size: [0; 8 - core::mem::size_of::<usize>()],
            receive,
            lease_apart,
            reserved: [0; 6],
            dispatch_bytes,
            dispatch_events: 0,
            dispatch_callbacks: 0,
            dispatch_overload: ZEXT_DISPATCH_OVERLOAD_BLOCK,
            reserved_dispatch: [0; 7],
        };
        let none = tasks(0, 0, 0);
        let mut reserved = none;
        reserved.reserved[0] = 1;
        let null = core::ptr::null::<zext_link_settings_t>();
        let no_width = zext_link_settings_t {
            sn_resolution: 9,
            ..zext_link_settings_t::DEFAULT
        };
        for (name, endpoints, settings, asked, refused) in [
            (c"", &[DIAL][..], null, &none, Z_EINVAL),
            (c"read", &[DIAL][..], null, &none, Z_EINVAL),
            (c"a/b", &[DIAL][..], null, &none, Z_EINVAL),
            (
                c"a-name-of-thirty-three-bytes-long",
                &[DIAL][..],
                null,
                &none,
                Z_EINVAL,
            ),
            (c"other", &[][..], null, &none, Z_EINVAL),
            (c"other", &[DIAL, DIAL][..], null, &none, Z_EINVAL),
            (c"other", &[c""][..], null, &none, Z_EINVAL),
            (c"other", &[LISTEN][..], null, &none, Z_EINVAL),
            (c"other", &[DIAL][..], null, &reserved, ZEXT_ERR_UNSUPPORTED),
            (c"other", &[DIAL][..], null, &tasks(2, 0, 0), Z_EINVAL),
            (
                c"other",
                &[DIAL][..],
                null,
                &tasks(0, 0, 4096),
                DISPATCH_ALONE,
            ),
            (
                c"other",
                &[DIAL][..],
                core::ptr::from_ref(&no_width),
                &none,
                Z_EINVAL,
            ),
        ] {
            assert_eq!(
                stated(&mut cfg, name, endpoints, settings, asked),
                refused,
                "{name:?} {endpoints:?}"
            );
            assert_eq!(*stated_by(&cfg), before, "a refusal leaves the config");
        }
        {
            let mut config = loaned(&mut cfg);
            // SAFETY: a live config; the NULL arguments are the ones refused.
            unsafe {
                assert_eq!(
                    zext_config_set_path(
                        &mut config,
                        core::ptr::null(),
                        [DIAL.as_ptr()].as_ptr(),
                        1,
                        null,
                        core::ptr::null()
                    ),
                    Z_ERR_NULL
                );
                assert_eq!(
                    zext_config_set_path(
                        &mut config,
                        c"other".as_ptr(),
                        core::ptr::null(),
                        1,
                        null,
                        core::ptr::null()
                    ),
                    Z_ERR_NULL
                );
                assert_eq!(
                    zext_config_set_path(
                        &mut config,
                        c"other".as_ptr(),
                        [core::ptr::null()].as_ptr(),
                        1,
                        null,
                        core::ptr::null()
                    ),
                    Z_ERR_NULL
                );
            }
        }
        assert_eq!(*stated_by(&cfg), before);

        // A receive or a lease task is a task the build runs or one it refuses whole.
        for (receive, lease_apart) in [(1, 0), (0, 1), (1, 1)] {
            let asked = stated(
                &mut cfg,
                c"other",
                &[DIAL],
                null,
                &tasks(receive, lease_apart, 0),
            );
            #[cfg(not(feature = "link-tasks"))]
            {
                assert_eq!(asked, ZEXT_ERR_UNSUPPORTED, "{receive} {lease_apart}");
                assert_eq!(*stated_by(&cfg), before, "a refusal leaves the config");
            }
            #[cfg(feature = "link-tasks")]
            {
                assert_eq!(asked, Z_OK, "{receive} {lease_apart}");
                let path = stated_by(&cfg).path("other").expect("the path");
                assert_eq!(
                    path.tasks(),
                    PathTasks {
                        receive: receive == 1,
                        lease_apart: lease_apart == 1,
                        ..PathTasks::default()
                    }
                );
            }
        }

        // A dispatch task beside the path's receive task is a task the build runs or refuses whole.
        let asked = stated(&mut cfg, c"other", &[DIAL], null, &tasks(1, 0, 4096));
        #[cfg(not(feature = "link-dispatch"))]
        assert_eq!(asked, ZEXT_ERR_UNSUPPORTED);
        #[cfg(feature = "link-dispatch")]
        {
            assert_eq!(asked, Z_OK);
            let path = stated_by(&cfg).path("other").expect("the path");
            assert_eq!(
                path.tasks(),
                PathTasks {
                    receive: true,
                    dispatch_bytes: core::num::NonZeroUsize::new(4096),
                    ..PathTasks::default()
                }
            );
        }

        // A path that bundles an endpoint the config names nowhere is a statement no link reads.
        let mut unnamed = config(false);
        assert_eq!(
            stated(&mut unnamed, c"pair", &[DIAL, LISTEN], null, &none),
            Z_OK
        );
        assert_eq!(admitted(&unnamed).err(), Some(Z_ERR_CONFIG_INVALID_VALUE));
    }

    /// A path's dispatch lane takes the events, callbacks and overload its tasks state, read no
    /// further than the program's `struct_size`; an overload no constant names, a reserved byte
    /// set, a lane member without a dispatch task and more events than the build's slots are
    /// refused and leave the config as it was. Turned red by a member dropped or read as another,
    /// a program sized before the members refused, or a refusal that changes the config.
    #[test]
    fn a_path_states_the_bounds_and_overload_of_its_dispatch_lane() {
        let stated = |cfg: &mut ConfigState, tasks: &zext_path_tasks_t| {
            let pointers = [DIAL.as_ptr()];
            let mut config = loaned(cfg);
            // SAFETY: a live config, NUL-terminated strings, and a whole struct of tasks.
            unsafe {
                zext_config_set_path(
                    &mut config,
                    c"slow".as_ptr(),
                    pointers.as_ptr(),
                    1,
                    core::ptr::null(),
                    tasks,
                )
            }
        };
        let lane = zext_path_tasks_t {
            struct_size: size_of::<zext_path_tasks_t>(),
            reserved_size: [0; 8 - core::mem::size_of::<usize>()],
            receive: 1,
            lease_apart: 0,
            reserved: [0; 6],
            dispatch_bytes: 4096,
            dispatch_events: 2,
            dispatch_callbacks: 1,
            dispatch_overload: ZEXT_DISPATCH_OVERLOAD_REJECT,
            reserved_dispatch: [0; 7],
        };
        let mut cfg = config(false);
        let asked = stated(&mut cfg, &lane);
        #[cfg(not(feature = "link-dispatch"))]
        {
            assert_eq!(
                asked, ZEXT_ERR_UNSUPPORTED,
                "a dispatch task the build lacks"
            );
            assert!(stated_by(&cfg).path("slow").is_none());
        }
        #[cfg(feature = "link-dispatch")]
        {
            assert_eq!(asked, Z_OK);
            use wz_session_core::link_settings::LinkPath;
            let held = |cfg: &ConfigState| stated_by(cfg).path("slow").map(LinkPath::tasks);
            assert_eq!(
                held(&cfg),
                Some(PathTasks {
                    receive: true,
                    dispatch_bytes: core::num::NonZeroUsize::new(4096),
                    dispatch_events: core::num::NonZeroUsize::new(2),
                    dispatch_callbacks: core::num::NonZeroUsize::new(1),
                    dispatch_overload: SubscriberOverload::Reject,
                    ..PathTasks::NONE
                })
            );
            let keep_latest = zext_path_tasks_t {
                dispatch_overload: ZEXT_DISPATCH_OVERLOAD_KEEP_LATEST,
                ..lane
            };
            assert_eq!(stated(&mut cfg, &keep_latest), Z_OK);
            assert_eq!(
                held(&cfg).map(|tasks| tasks.dispatch_overload),
                Some(SubscriberOverload::KeepLatest)
            );
            // A program compiled before the lane's members hands the struct without them: its
            // lane is the session's, and it holds what it is handed.
            let before_members = zext_path_tasks_t {
                struct_size: core::mem::offset_of!(zext_path_tasks_t, dispatch_events),
                ..lane
            };
            assert_eq!(stated(&mut cfg, &before_members), Z_OK);
            assert_eq!(
                held(&cfg),
                Some(PathTasks {
                    receive: true,
                    dispatch_bytes: core::num::NonZeroUsize::new(4096),
                    ..PathTasks::NONE
                })
            );
        }
        let before = stated_by(&cfg).clone();
        let mut reserved = lane;
        reserved.reserved_dispatch[6] = 1;
        // More events than the slots is judged where the build runs the task, and the task
        // itself refused where it does not.
        let past_slots = if cfg!(feature = "link-dispatch") {
            Z_EINVAL
        } else {
            crate::result::ZEXT_ERR_UNSUPPORTED
        };
        // A lane's members without its bytes are judged where the build runs the receive task the
        // lane is asked beside, and that task itself refused where it does not, as a task the
        // build lacks is refused before what is asked of it is read.
        let lane_unasked = if cfg!(feature = "link-tasks") {
            Z_EINVAL
        } else {
            crate::result::ZEXT_ERR_UNSUPPORTED
        };
        let refused = [
            (
                zext_path_tasks_t {
                    dispatch_overload: 3,
                    ..lane
                },
                Z_EINVAL,
            ),
            (reserved, ZEXT_ERR_UNSUPPORTED),
            (
                zext_path_tasks_t {
                    dispatch_bytes: 0,
                    ..lane
                },
                lane_unasked,
            ),
            (
                zext_path_tasks_t {
                    dispatch_events: u32::try_from(wz_session_core::caps::DELIVERY_LANE_EVENTS + 1)
                        .unwrap_or(u32::MAX),
                    ..lane
                },
                past_slots,
            ),
        ];
        for (at, (tasks, code)) in refused.iter().enumerate() {
            assert_eq!(stated(&mut cfg, tasks), *code, "refusal {at}");
            assert_eq!(*stated_by(&cfg), before, "refusal {at} left the config");
        }
        assert_eq!(
            [
                ZEXT_DISPATCH_OVERLOAD_BLOCK,
                ZEXT_DISPATCH_OVERLOAD_REJECT,
                ZEXT_DISPATCH_OVERLOAD_KEEP_LATEST
            ],
            [0, 1, 2]
        );
    }

    /// A node's statement is held by its zid, as zenoh writes a zid with its trailing zeros
    /// dropped, and replaced whole when stated again; a zid of zeros, a missing argument and a
    /// carrier, beacon interval or member cap, members no node's statement has, are refused and
    /// leave the config as it was. Turned red by a door that stores the statement under the
    /// endpoints, or one that takes a carrier for a node.
    #[test]
    fn a_nodes_statement_is_held_by_its_zid_and_refused_with_a_member_of_another_kind() {
        let node = crate::zid::z_id_t {
            id: [0xa1, 0xa2, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0],
        };
        let paced = zext_link_settings_t {
            lease_ms: 1_500,
            keep_alive: 3,
            batch_size: 512,
            ..zext_link_settings_t::DEFAULT
        };
        let stated = |cfg: &mut ConfigState,
                      zid: *const crate::zid::z_id_t,
                      raw: *const zext_link_settings_t| {
            let mut config = loaned(cfg);
            // SAFETY: a live config, a zid that is null or a whole one, and a whole statement.
            unsafe { zext_config_set_node_settings(&mut config, zid, raw) }
        };
        let mut cfg = config(false);
        assert_eq!(stated(&mut cfg, &node, &paced), Z_OK);
        let read = LinkSettings::default()
            .with_lease_ms(Some(1_500))
            .with_keep_alive(Some(3))
            .with_batch_size(Some(512));
        assert_eq!(stated_by(&cfg).node(&[0xa1, 0xa2]), Some(read));
        assert_eq!(stated_by(&cfg).node(&[0xa1]), None, "another node");
        assert_eq!(
            held(&cfg, DIAL),
            LinkSettings::default(),
            "no endpoint's statement"
        );
        // Stated again, the node's statement is replaced whole.
        let lease = zext_link_settings_t {
            lease_ms: 900,
            ..zext_link_settings_t::DEFAULT
        };
        assert_eq!(stated(&mut cfg, &node, &lease), Z_OK);
        assert_eq!(
            stated_by(&cfg).node(&node.id),
            Some(LinkSettings::default().with_lease_ms(Some(900)))
        );
        let before = stated_by(&cfg).clone();
        let zero = crate::zid::z_id_t { id: [0; 16] };
        for (zid, raw, refused) in [
            (&zero as *const _, &paced, Z_EINVAL),
            (core::ptr::null(), &paced, Z_ERR_NULL),
            (
                &node as *const _,
                &zext_link_settings_t {
                    carrier: ZEXT_LINK_CARRIER_SYSTEM,
                    ..zext_link_settings_t::DEFAULT
                },
                Z_EINVAL,
            ),
            (
                &node as *const _,
                &zext_link_settings_t {
                    join_interval_ms: 100,
                    ..zext_link_settings_t::DEFAULT
                },
                Z_EINVAL,
            ),
            (
                &node as *const _,
                &zext_link_settings_t {
                    max_members: 2,
                    ..zext_link_settings_t::DEFAULT
                },
                Z_EINVAL,
            ),
        ] {
            assert_eq!(stated(&mut cfg, zid, raw), refused);
            assert_eq!(*stated_by(&cfg), before, "a refusal leaves the config");
        }
        assert_eq!(stated(&mut cfg, &node, core::ptr::null()), Z_ERR_NULL);
    }

    /// The handshake bound and the crossing are read as stated, 0 and `ZEXT_LINK_CROSSING_SESSION`
    /// as the session's; a crossing code no constant names and a reserved byte set are refused, a
    /// crossing the build's `crossing-links` domain leaves out is refused as a width outside the
    /// domain is, and a program built before them hands a struct that ends at the group's members,
    /// which states neither. Turned red by a member read off another's bytes, a 0 read as a bound,
    /// a code read as another, or a base past the group's members.
    #[test]
    fn the_handshake_bound_and_the_crossing_are_read_and_zero_is_the_sessions() {
        use wz_session_core::policy_binding::PolicyValue;
        let mut cfg = config(false);
        let raw = zext_link_settings_t {
            handshake_ms: 250,
            crossing: ZEXT_LINK_CROSSING_TIE_BY_ZID,
            ..zext_link_settings_t::DEFAULT
        };
        let tie_allowed = <CrossingLinks as PolicyValue>::DOMAIN.contains(CrossingLinks::TieByZid);
        assert_eq!(
            state(&mut cfg, DIAL, &raw),
            if tie_allowed {
                Z_OK
            } else {
                ZEXT_ERR_POLICY_OFF
            }
        );
        if tie_allowed {
            assert_eq!(
                held(&cfg, DIAL),
                LinkSettings::default()
                    .with_handshake_ms(Some(250))
                    .with_crossing(Some(CrossingLinks::TieByZid))
            );
        }
        let keep = zext_link_settings_t {
            crossing: ZEXT_LINK_CROSSING_KEEP_EACH,
            ..zext_link_settings_t::DEFAULT
        };
        let keep_allowed = <CrossingLinks as PolicyValue>::DOMAIN.contains(CrossingLinks::KeepEach);
        let mut cfg = config(false);
        assert_eq!(
            state(&mut cfg, DIAL, &keep),
            if keep_allowed {
                Z_OK
            } else {
                ZEXT_ERR_POLICY_OFF
            }
        );
        assert_eq!(
            held(&cfg, DIAL).crossing(),
            keep_allowed.then_some(CrossingLinks::KeepEach)
        );
        let mut cfg = config(false);
        assert_eq!(state(&mut cfg, DIAL, &zext_link_settings_t::DEFAULT), Z_OK);
        assert_eq!(
            held(&cfg, DIAL),
            LinkSettings::default(),
            "0 is the session's"
        );
        let unknown = zext_link_settings_t {
            crossing: 3,
            ..zext_link_settings_t::DEFAULT
        };
        let reserved = zext_link_settings_t {
            reserved_link: [0, 0, 0, 0, 0, 0, 1],
            ..zext_link_settings_t::DEFAULT
        };
        assert_eq!(state(&mut cfg, DIAL, &unknown), Z_EINVAL);
        assert_eq!(state(&mut cfg, DIAL, &reserved), ZEXT_ERR_UNSUPPORTED);
        assert_eq!(held(&cfg, DIAL), LinkSettings::default());
        // The struct of a program built before them: it ends at the group's members.
        let earlier = zext_link_settings_t {
            struct_size: core::mem::offset_of!(zext_link_settings_t, handshake_ms),
            handshake_ms: 9,
            crossing: 7,
            lease_ms: 1_500,
            ..zext_link_settings_t::DEFAULT
        };
        assert_eq!(state(&mut cfg, DIAL, &earlier), Z_OK);
        assert_eq!(
            held(&cfg, DIAL),
            LinkSettings::default().with_lease_ms(Some(1_500)),
            "no byte past its size is read"
        );
        assert_eq!(
            refusal_code(LinkSettingsRefused::CrossingOutsideDomain {
                crossing: CrossingLinks::KeepEach
            }),
            ZEXT_ERR_POLICY_OFF
        );
        assert_eq!(
            path_refusal_code(PathRefused::OverloadOutsideDomain {
                overload: SubscriberOverload::KeepLatest
            }),
            ZEXT_ERR_POLICY_OFF,
            "a lane answer the build leaves out, as a crossing"
        );
    }

    /// A build without the times refuses a statement that names any one of them, and keeps the
    /// earlier statement; a struct that states none of them is read as it was before them. Turned
    /// red by a time the refusal leaves out, which the link would be opened without.
    #[cfg(not(feature = "link-times"))]
    #[test]
    fn a_build_without_the_times_refuses_a_statement_that_names_one() {
        type Stated = fn(&mut zext_link_settings_t);
        let mut cfg = config(false);
        let lease = zext_link_settings_t {
            lease_ms: 2_000,
            ..zext_link_settings_t::DEFAULT
        };
        assert_eq!(state(&mut cfg, DIAL, &lease), Z_OK, "CONTROL: no time");
        let before = held(&cfg, DIAL);
        let times: [Stated; 8] = [
            |raw| raw.send_ms = 1,
            |raw| raw.retry_ms = 1,
            |raw| raw.retry_most_ms = 1,
            |raw| raw.init_phase_ms = 1,
            |raw| raw.open_phase_ms = 1,
            |raw| raw.first_open_ms = 1,
            |raw| raw.first_open_stated = 1,
            |raw| raw.group_keep_alive = 1,
        ];
        for stated in times {
            let mut raw = lease;
            stated(&mut raw);
            assert_eq!(state(&mut cfg, DIAL, &raw), ZEXT_ERR_UNSUPPORTED, "{raw:?}");
            assert_eq!(held(&cfg, DIAL), before);
        }
    }

    /// The wait for room is read as stated, 0 as the session's, and a program built before it hands
    /// a struct that ends at the crossing, which states none. Turned red by a member read off
    /// another's bytes, a 0 read as a wait, or a byte read past the program's size.
    #[cfg(feature = "link-times")]
    #[test]
    fn the_wait_for_room_is_read_and_zero_is_the_sessions() {
        let mut cfg = config(false);
        for (raw, read) in [
            (
                zext_link_settings_t {
                    send_ms: 150,
                    ..zext_link_settings_t::DEFAULT
                },
                Some(150),
            ),
            (zext_link_settings_t::DEFAULT, None),
            (
                zext_link_settings_t {
                    struct_size: core::mem::offset_of!(zext_link_settings_t, send_ms),
                    send_ms: 9,
                    ..zext_link_settings_t::DEFAULT
                },
                None,
            ),
        ] {
            assert_eq!(state(&mut cfg, DIAL, &raw), Z_OK);
            assert_eq!(held(&cfg, DIAL), LinkSettings::default().with_send_ms(read));
        }
    }

    /// The waits between the tries of an endpoint are read as stated: a longest of 0 holds every
    /// wait at the first, none is the session's pace, a longest with no first is refused, and a
    /// program built before them hands a struct that ends at the wait for room, which states none.
    /// Turned red by a longest of 0 read as no bound, by one with no first taken, or by a byte read
    /// past the program's size.
    #[cfg(feature = "link-times")]
    #[test]
    fn the_waits_between_tries_are_read_and_none_is_the_sessions() {
        use wz_session_core::link_settings::LinkRetry;

        let waits = |first_ms, most_ms| Some(LinkRetry { first_ms, most_ms });
        let mut cfg = config(false);
        for (retry_ms, retry_most_ms, read) in [
            (40, 0, waits(40, 40)),
            (40, 320, waits(40, 320)),
            (0, 0, None),
        ] {
            let raw = zext_link_settings_t {
                retry_ms,
                retry_most_ms,
                ..zext_link_settings_t::DEFAULT
            };
            assert_eq!(state(&mut cfg, DIAL, &raw), Z_OK);
            assert_eq!(held(&cfg, DIAL), LinkSettings::default().with_retry(read));
        }
        let no_first = zext_link_settings_t {
            retry_most_ms: 320,
            ..zext_link_settings_t::DEFAULT
        };
        assert_eq!(state(&mut cfg, DIAL, &no_first), Z_EINVAL);
        let earlier = zext_link_settings_t {
            struct_size: core::mem::offset_of!(zext_link_settings_t, retry_ms),
            retry_ms: 9,
            ..zext_link_settings_t::DEFAULT
        };
        assert_eq!(state(&mut cfg, DIAL, &earlier), Z_OK);
        assert_eq!(held(&cfg, DIAL), LinkSettings::default());
    }

    /// The bounds of the two exchanges, the open's wait for its first link and the group's
    /// keepalives are read each off its own bytes: 0 is the session's for each but the first open,
    /// whose 0 is a wait for none once its flag states it; a wait with no flag, a flag other than
    /// 0 or 1 and a reserved byte set are refused, and a program built before them states none.
    /// Turned red by a member read off another's bytes, a first open of 0 read as none stated, or
    /// a byte read past the program's size.
    #[cfg(feature = "link-times")]
    #[test]
    fn the_exchanges_first_open_and_group_keepalives_are_read_each_off_its_own() {
        let mut cfg = config(false);
        let raw = zext_link_settings_t {
            init_phase_ms: 40,
            open_phase_ms: 90,
            first_open_stated: 1,
            group_keep_alive: 5,
            ..zext_link_settings_t::DEFAULT
        };
        assert_eq!(state(&mut cfg, DIAL, &raw), Z_OK);
        assert_eq!(
            held(&cfg, DIAL),
            LinkSettings::default()
                .with_init_phase_ms(Some(40))
                .with_open_phase_ms(Some(90))
                .with_first_open_ms(Some(0))
                .with_group_keep_alive(Some(5))
        );
        let waits = zext_link_settings_t {
            first_open_ms: 700,
            first_open_stated: 1,
            ..zext_link_settings_t::DEFAULT
        };
        assert_eq!(state(&mut cfg, DIAL, &waits), Z_OK);
        assert_eq!(held(&cfg, DIAL).first_open_ms(), Some(700));
        for refused in [
            zext_link_settings_t {
                first_open_ms: 700,
                ..zext_link_settings_t::DEFAULT
            },
            zext_link_settings_t {
                first_open_stated: 2,
                ..zext_link_settings_t::DEFAULT
            },
        ] {
            assert_eq!(state(&mut cfg, DIAL, &refused), Z_EINVAL, "{refused:?}");
        }
        let reserved = zext_link_settings_t {
            reserved_open: [0, 0, 1],
            ..zext_link_settings_t::DEFAULT
        };
        assert_eq!(state(&mut cfg, DIAL, &reserved), ZEXT_ERR_UNSUPPORTED);
        let earlier = zext_link_settings_t {
            struct_size: core::mem::offset_of!(zext_link_settings_t, init_phase_ms),
            ..raw
        };
        assert_eq!(state(&mut cfg, DIAL, &earlier), Z_OK);
        assert_eq!(held(&cfg, DIAL), LinkSettings::default());
    }

    /// The cooperative engine opens what a statement states, so the open hands it the statements
    /// whole; the tokio engine opens every link with the session's own, so it refuses any
    /// statement rather than open a link otherwise than stated. Turned red by an engine that takes
    /// a statement it does not honour.
    #[test]
    fn the_open_hands_the_engine_what_it_honours() {
        let mut cfg = config(true);
        let raw = statement(
            ZEXT_SN_RESOLUTION_BITS_16,
            Some(5),
            ZEXT_LINK_CARRIER_CONFIG,
        );
        assert_eq!(state(&mut cfg, LISTEN, &raw), Z_OK);
        assert_eq!(admitted(&cfg), Ok(()));
        assert_eq!(
            held(&cfg, LISTEN),
            LinkSettings::default()
                .with_sn_resolution(Some(SnResolution::Bits16))
                .with_initial_sn(Some(5))
                .with_carrier(LinkCarrier::Config)
        );
        assert_eq!(held(&cfg, DIAL), LinkSettings::default());
    }

    /// The stack a link rides: the program's transport stated for a config handed none is refused
    /// at the open; a link stated onto the system's sockets is not one the transport must carry,
    /// so the transport's refusal of a locator it does not carry does not reach it; and a session
    /// whose links ride both stacks opens over both on the cooperative engine. Turned red by a
    /// refusal of a locator the transport never carries, an open that rides one stack for a link
    /// stated onto the other, or one refused for links on both.
    #[cfg(feature = "app-transport")]
    #[test]
    fn each_link_rides_the_stack_stated_for_it() {
        use crate::app_transport::{
            zext_config_set_transport, zext_link_kind_t, zext_link_result_t, zext_link_t,
            zext_owned_transport_t, zext_transport_drop, zext_transport_loan, zext_transport_move,
            zext_transport_new_in, zext_transport_storage_size, zext_transport_t, ZEXT_LINK_FAILED,
        };
        use crate::result::Z_ERR_CONFIG_LOCATOR_SCHEMA_UNKNOWN;
        use wz_host_test_support::program_storage::ProgramStorage;

        unsafe extern "C" fn refuse_open(
            _context: *mut core::ffi::c_void,
            _link: zext_link_t,
            _kind: zext_link_kind_t,
            _locator: *const c_char,
        ) -> zext_link_result_t {
            ZEXT_LINK_FAILED
        }
        unsafe extern "C" fn refuse_send(
            _context: *mut core::ffi::c_void,
            _link: zext_link_t,
            _data: *const u8,
            _len: usize,
            _written: *mut usize,
        ) -> zext_link_result_t {
            ZEXT_LINK_FAILED
        }
        unsafe extern "C" fn ignore_close(_context: *mut core::ffi::c_void, _link: zext_link_t) {}

        /// `cfg` handed a transport of the program's, whose calls the test never reaches.
        fn handed(cfg: &mut ConfigState) {
            let calls = zext_transport_t {
                struct_size: size_of::<zext_transport_t>(),
                context: core::ptr::null_mut(),
                open: Some(refuse_open),
                send: Some(refuse_send),
                close: Some(ignore_close),
                drained: None,
                drop: None,
                datagram_facts: 0,
                reserved: 0,
            };
            let mut owned = zext_owned_transport_t {
                handle: core::ptr::null_mut(),
            };
            let mut config = loaned(cfg);
            // SAFETY: a writable slot and a whole table; the config takes a reference of its own,
            // so the program's is dropped here.
            unsafe {
                let storage = ProgramStorage::leaked(zext_transport_storage_size);
                assert_eq!(
                    zext_transport_new_in(&mut owned, storage.at(), storage.bytes(), &calls),
                    Z_OK
                );
                assert_eq!(
                    zext_config_set_transport(&mut config, zext_transport_loan(&owned)),
                    Z_OK
                );
                zext_transport_drop(zext_transport_move(&mut owned));
            }
        }

        // The stacks of an open under `policy`, whose choice of a group it connects to is the
        // policy's.
        let stacks = |cfg: &ConfigState,
                      open: &OpenConfig<'_>,
                      policy: &wz_session_core::policy::SessionPolicy| {
            let listened = open.listen.is_some_and(crate::session::is_group_endpoint);
            let group = crate::session::group_opened(open.listen, listened, open.connect, policy);
            session_stacks(cfg, open, group)
        };

        let program = statement(ZEXT_SN_RESOLUTION_SESSION, None, ZEXT_LINK_CARRIER_PROGRAM);
        let system = statement(ZEXT_SN_RESOLUTION_SESSION, None, ZEXT_LINK_CARRIER_SYSTEM);

        let mut cfg = config(false);
        assert_eq!(state(&mut cfg, DIAL, &program), Z_OK);
        assert_eq!(admitted(&cfg).err(), Some(Z_ERR_CONFIG_INVALID_VALUE));
        handed(&mut cfg);
        assert!(rides_program(&cfg, DIAL.to_str().unwrap()));

        // A scheme no kind of the program's carries and no build of this library links: refused
        // while the link rides the transport, not as one the transport must carry once the link is
        // stated onto the sockets, but as an endpoint its reading refuses.
        let unknown = "vsock/2:7447";
        let mut cfg = ConfigState::default();
        assert_eq!(cfg.insert(Z_CONFIG_CONNECT_KEY, unknown), Z_OK);
        handed(&mut cfg);
        assert_eq!(
            read(&cfg),
            Err(OpenRefused::NotCarried(Z_ERR_CONFIG_LOCATOR_SCHEMA_UNKNOWN))
        );
        // A `tcp/` one that names no address is no link of the transport's either, though its scheme
        // is one it carries, and is refused as such before it is refused as an endpoint unread.
        let mut unread = ConfigState::default();
        assert_eq!(unread.insert(Z_CONFIG_CONNECT_KEY, "tcp/"), Z_OK);
        handed(&mut unread);
        assert_eq!(
            read(&unread),
            Err(OpenRefused::NotCarried(Z_ERR_CONFIG_LOCATOR_SCHEMA_UNKNOWN))
        );
        // One of several is refused whichever list names it and wherever it is read, and a config that
        // names none is refused as one that would scout on the sockets.
        for (listens, dials) in [
            (None, &[DIAL.to_str().unwrap(), unknown][..]),
            (None, &[unknown, DIAL.to_str().unwrap()]),
            (Some(unknown), &[DIAL.to_str().unwrap()]),
        ] {
            let mut several = ConfigState::default();
            for dial in dials {
                assert_eq!(several.insert(Z_CONFIG_CONNECT_KEY, dial), Z_OK);
            }
            if let Some(listen) = listens {
                assert_eq!(several.insert(Z_CONFIG_LISTEN_KEY, listen), Z_OK);
            }
            handed(&mut several);
            assert_eq!(
                read(&several),
                Err(OpenRefused::NotCarried(Z_ERR_CONFIG_LOCATOR_SCHEMA_UNKNOWN)),
                "{listens:?} {dials:?}"
            );
        }
        let mut none = ConfigState::default();
        handed(&mut none);
        assert_eq!(
            read(&none),
            Err(OpenRefused::NotCarried(crate::result::ZEXT_ERR_UNSUPPORTED))
        );
        let named = alloc::ffi::CString::new(unknown).unwrap();
        assert_eq!(state(&mut cfg, &named, &system), Z_OK);
        assert!(!rides_program(&cfg, unknown));
        assert_eq!(
            read(&cfg),
            Err(OpenRefused::Endpoint(Z_ERR_CONFIG_LOCATOR_SCHEMA_UNKNOWN))
        );
        let open = open_config(&cfg).unwrap();
        assert_eq!(
            stacks(&cfg, &open, &crate::session::opening_policy()),
            SessionStacks::System
        );

        // The program's interfaces have names of its own, so one no interface of the host may have is
        // the program's to read, until its link is stated onto the sockets.
        #[cfg(all(unix, feature = "link-udp", feature = "udp-listen"))]
        {
            let named = c"udp/192.0.2.8:7447#iface=an-interface-of-the-program";
            let mut cfg = config(false);
            assert_eq!(
                cfg.insert(Z_CONFIG_CONNECT_KEY, named.to_str().unwrap()),
                Z_OK
            );
            handed(&mut cfg);
            assert_eq!(read(&cfg), Ok(()));
            assert_eq!(state(&mut cfg, named, &system), Z_OK);
            assert!(matches!(read(&cfg), Err(OpenRefused::NoInterface(_))));
        }

        // A config handed a transport that states nothing rides the transport alone.
        let mut cfg = config(true);
        handed(&mut cfg);
        let open = open_config(&cfg).unwrap();
        assert_eq!(
            stacks(&cfg, &open, &crate::session::opening_policy()),
            SessionStacks::Program
        );

        // One link on the sockets and the other on the transport: both stacks, each link on its
        // own, the dial's whichever of the two names it.
        assert_eq!(state(&mut cfg, DIAL, &system), Z_OK);
        assert!(admitted(&cfg).is_ok(), "the links ride both stacks");
        let open = open_config(&cfg).unwrap();
        assert_eq!(
            stacks(&cfg, &open, &crate::session::opening_policy()),
            SessionStacks::Both
        );
        let mut cfg = config(true);
        handed(&mut cfg);
        assert_eq!(state(&mut cfg, LISTEN, &system), Z_OK);
        let open = open_config(&cfg).unwrap();
        assert_eq!(
            stacks(&cfg, &open, &crate::session::opening_policy()),
            SessionStacks::Both
        );
        assert_eq!(state(&mut cfg, DIAL, &system), Z_OK);
        assert!(admitted(&cfg).is_ok(), "both links on the sockets");
        let open = open_config(&cfg).unwrap();
        assert_eq!(
            stacks(&cfg, &open, &crate::session::opening_policy()),
            SessionStacks::System
        );

        // A group listened on is joined beside what the session dials, so the stack of each is the
        // session's.
        let group = c"udp/224.0.0.224:7447#iface=lo";
        let mut cfg = ConfigState::default();
        for (key, locator) in [(Z_CONFIG_LISTEN_KEY, group), (Z_CONFIG_CONNECT_KEY, DIAL)] {
            assert_eq!(cfg.insert(key, locator.to_str().unwrap()), Z_OK);
        }
        handed(&mut cfg);
        assert_eq!(state(&mut cfg, group, &system), Z_OK);
        let open = open_config(&cfg).unwrap();
        assert_eq!(
            stacks(&cfg, &open, &crate::session::opening_policy()),
            SessionStacks::Both
        );

        // A group's port of 0 is the program's stack's to give where the group rides the program's
        // transport, and names no link where it is stated onto the sockets.
        #[cfg(all(feature = "peer", feature = "multicast-transport"))]
        {
            let unnamed = c"udp/224.0.0.224:0#iface=lo";
            let mut cfg = ConfigState::default();
            assert_eq!(
                cfg.insert(Z_CONFIG_LISTEN_KEY, unnamed.to_str().unwrap()),
                Z_OK
            );
            handed(&mut cfg);
            assert_eq!(read(&cfg), Ok(()));
            assert_eq!(state(&mut cfg, unnamed, &system), Z_OK);
            assert_eq!(
                read(&cfg),
                Err(OpenRefused::Endpoint(Z_ERR_CONFIG_LOCATOR_SCHEMA_UNKNOWN))
            );
        }

        // A group a client joins off its connect locators is the first of its alternatives, so the
        // stack of the locator after it is none of the session's.
        let mut cfg = ConfigState::default();
        for locator in [DIAL.to_str().unwrap(), group.to_str().unwrap()] {
            assert_eq!(cfg.insert(Z_CONFIG_CONNECT_KEY, locator), Z_OK);
        }
        handed(&mut cfg);
        assert_eq!(state(&mut cfg, group, &system), Z_OK);
        let open = open_config(&cfg).unwrap();
        assert_eq!(
            open.connect.first(),
            group.to_str().ok(),
            "CONTROL: tried first"
        );
        #[cfg(feature = "connect-joins-group")]
        assert_eq!(
            stacks(&cfg, &open, &crate::session::joining_policy()),
            SessionStacks::System
        );
        // A session that joins no group it connects to dials the group's locator as a unicast UDP
        // endpoint on the sockets, beside the locator stated for none, which rides the transport.
        assert_eq!(
            stacks(&cfg, &open, &crate::session::opening_policy()),
            SessionStacks::Both
        );
    }
}
