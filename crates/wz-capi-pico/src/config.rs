// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
//
//! `z_config_*` / `zp_config_insert` — the pico key/value session config.
//!
//! pico's config is an int-keyed string map; the keys wz Round 1 consumes are
//! `Z_CONFIG_MODE_KEY = 0x40` (`"client"` / `"peer"`),
//! `Z_CONFIG_CONNECT_KEY = 0x41` (a dial endpoint like `tcp/127.0.0.1:7447`)
//! and `Z_CONFIG_LISTEN_KEY = 0x42` (a listen endpoint). `z_open` reads these
//! to pick the dial vs accept role. Values verified against
//! `~/zenoh-pico/include/zenoh-pico/config.h.in:84-103`.
//!
//! zenoh-pico keeps the same map of numbered keys on its heap
//! (`vendor/zenoh-pico/include/zenoh-pico/utils/config.h` @ `typedef _z_str_intmap_t _z_config_t;`),
//! one allocation for each value. Here a config is one object of a size the build fixes: a table of
//! `CONFIG_ENTRIES` keys and a text of `CONFIG_TEXT_BYTES` their values lie in, so an insert
//! allocates nothing and a config made before an open is all the memory it will ever take. The
//! object is a slot of the process pool of configs (`HELD_CONFIGS`, `crate::object_slot`), so
//! making one allocates nothing either once the pools are reserved; a full pool refuses it with
//! `_Z_ERR_SYSTEM_OUT_OF_MEMORY`.

use core::ffi::{c_char, c_void, CStr};
use core::ptr::addr_of_mut;

use crate::abi::{
    handle_ref, impl_value_ownership, z_loaned_config_t, z_moved_config_t, z_owned_config_t,
};
use crate::ffi::guarded;
use crate::result::{ZResult, Z_ERR_INVALID, Z_ERR_NULL, Z_ERR_SYSTEM_OUT_OF_MEMORY, Z_OK};

/// pico `Z_CONFIG_MODE_KEY` (config.h.in:84).
pub const Z_CONFIG_MODE_KEY: u8 = 0x40;
/// pico `Z_CONFIG_CONNECT_KEY` (config.h.in:95).
pub const Z_CONFIG_CONNECT_KEY: u8 = 0x41;
/// pico `Z_CONFIG_LISTEN_KEY` (config.h.in:103).
pub const Z_CONFIG_LISTEN_KEY: u8 = 0x42;
/// pico `Z_CONFIG_SESSION_ZID_KEY` (config.h.in:155) — the session zid as a UUID
/// (`8-4-4-4-12` hex digits, read by `_z_uuid_to_bytes`). Scouting reads it for the zid it
/// scouts with, and `z_open` for the zid the session opens on.
pub const Z_CONFIG_SESSION_ZID_KEY: u8 = 0x49;
/// pico `Z_CONFIG_TLS_LISTEN_PRIVATE_KEY_KEY` (config.h.in:168) — the private-key PEM
/// FILE PATH a cert-bearing listener presents. R311y406: value mirrors zenoh-pico's
/// native key. The name is zenoh's tls-block key, which zenoh reuses for quic;
/// wz-capi-pico wires it into the QUIC acceptor (it ships `transport-link-quic`, not a
/// tls acceptor), so today it keys a `quic/` listen.
pub const Z_CONFIG_TLS_LISTEN_PRIVATE_KEY_KEY: u8 = 0x4D;
/// pico `Z_CONFIG_TLS_LISTEN_CERTIFICATE_KEY` (config.h.in:170) — the cert-chain PEM
/// FILE PATH a cert-bearing listener presents (the peer of
/// [`Z_CONFIG_TLS_LISTEN_PRIVATE_KEY_KEY`]). R311y406, value mirrors zenoh-pico's.
pub const Z_CONFIG_TLS_LISTEN_CERTIFICATE_KEY: u8 = 0x4F;

// --- the rest of pico's TLS key block (R311y534) ---------------------------
//
// The two constants above were added when the QUIC acceptor needed a cert, and
// they are two of TWELVE (`config.h.in:166-177`). The other ten are what the
// upstream `z_pub_tls.c` / `z_sub_tls.c` examples actually set, and the shape of
// what was missing is worth stating: every certificate value comes in a PATH
// form AND a `*_BASE64` inline form, and the stock examples default to the
// INLINE one — their CA, cert and key are base64 blobs compiled into the
// program, used unless `-C`/`-P`/`-Q`/`-R`/`-S` overrides them. So a shim that
// reads only the path forms reads none of the values a stock run supplies.
//
// The BASE64 halves decode to exactly the bytes the path halves would have read
// out of a file, so both forms resolve to the same PEM bytes at `z_open` and
// nothing downstream can tell them apart.

/// pico `Z_CONFIG_TLS_ROOT_CA_CERTIFICATE_KEY` (config.h.in:166) — FILE PATH of the
/// trust bundle a `tls/...` dial verifies the peer's server cert against.
pub const Z_CONFIG_TLS_ROOT_CA_CERTIFICATE_KEY: u8 = 0x4B;
/// pico `Z_CONFIG_TLS_ROOT_CA_CERTIFICATE_BASE64_KEY` (config.h.in:167) — the same
/// trust bundle, base64-wrapped inline. What the stock examples use by default.
pub const Z_CONFIG_TLS_ROOT_CA_CERTIFICATE_BASE64_KEY: u8 = 0x4C;
/// pico `Z_CONFIG_TLS_LISTEN_PRIVATE_KEY_BASE64_KEY` (config.h.in:169) — inline form
/// of [`Z_CONFIG_TLS_LISTEN_PRIVATE_KEY_KEY`].
pub const Z_CONFIG_TLS_LISTEN_PRIVATE_KEY_BASE64_KEY: u8 = 0x4E;
/// pico `Z_CONFIG_TLS_LISTEN_CERTIFICATE_BASE64_KEY` (config.h.in:171) — inline form
/// of [`Z_CONFIG_TLS_LISTEN_CERTIFICATE_KEY`].
pub const Z_CONFIG_TLS_LISTEN_CERTIFICATE_BASE64_KEY: u8 = 0x50;
/// pico `Z_CONFIG_TLS_ENABLE_MTLS_KEY` (config.h.in:172) — `"true"` turns on MUTUAL
/// TLS: the dialer presents a client cert, and a listener requires one.
pub const Z_CONFIG_TLS_ENABLE_MTLS_KEY: u8 = 0x51;
/// pico `Z_CONFIG_TLS_CONNECT_PRIVATE_KEY_KEY` (config.h.in:173) — FILE PATH of the
/// private key an mTLS DIALER presents.
pub const Z_CONFIG_TLS_CONNECT_PRIVATE_KEY_KEY: u8 = 0x52;
/// pico `Z_CONFIG_TLS_CONNECT_PRIVATE_KEY_BASE64_KEY` (config.h.in:174) — inline form
/// of [`Z_CONFIG_TLS_CONNECT_PRIVATE_KEY_KEY`].
pub const Z_CONFIG_TLS_CONNECT_PRIVATE_KEY_BASE64_KEY: u8 = 0x53;
/// pico `Z_CONFIG_TLS_CONNECT_CERTIFICATE_KEY` (config.h.in:175) — FILE PATH of the
/// cert chain an mTLS DIALER presents.
pub const Z_CONFIG_TLS_CONNECT_CERTIFICATE_KEY: u8 = 0x54;
/// pico `Z_CONFIG_TLS_CONNECT_CERTIFICATE_BASE64_KEY` (config.h.in:176) — inline form
/// of [`Z_CONFIG_TLS_CONNECT_CERTIFICATE_KEY`].
pub const Z_CONFIG_TLS_CONNECT_CERTIFICATE_BASE64_KEY: u8 = 0x55;
/// pico `Z_CONFIG_TLS_VERIFY_NAME_ON_CONNECT_KEY` (config.h.in:177) — `"true"`
/// requires the peer cert's SAN to match the dialed host. pico's DEFAULT is
/// `false`, and the stock examples depend on it: they dial a numeric
/// `tls/127.0.0.1:<port>` while their bundled cert names `localhost`.
pub const Z_CONFIG_TLS_VERIFY_NAME_ON_CONNECT_KEY: u8 = 0x56;

/// The table of a config's keys and the text their values lie in, in a module of its own so that
/// only its methods write the text: the invariant [`ConfigEntries::get`] reads by is theirs to
/// keep and no other code of the crate's can break it.
mod entries {
    use core::ffi::c_char;
    use core::ptr::addr_of_mut;

    use wz_session_core::caps;

    use crate::result::{ZResult, Z_ERR_CONFIG_FAILED_INSERT, Z_OK};

    /// One key of a config and the place of its value in the config's text.
    #[derive(Clone, Copy)]
    struct Row {
        key: u8,
        /// The value's first byte.
        start: u32,
        /// The value's bytes with its terminator.
        len: u32,
    }

    impl Row {
        const EMPTY: Self = Self {
            key: 0,
            start: 0,
            len: 0,
        };
    }

    /// The numbered keys of a config and their values, each value NUL-terminated in one text.
    ///
    /// The terminator is stored rather than appended per read because [`super::zp_config_get`]
    /// hands the C side a `const char *` into this text: zenoh-pico's contract is a borrow of the
    /// config, not a rendered copy, and a borrow is a C string only if the stored bytes are one.
    /// An insert writes its value after the last one; the value it replaces is left dead, as
    /// zenoh-pico frees the value it replaces. Only when the text after the last value is short for
    /// it are the values held moved to the front, once, the dead ones dropped, and then a borrow of
    /// another key moves with its value; an insert that finds room moves no other key's value.
    ///
    /// The invariant [`Self::get`] reads by: the bytes each held row spans before its terminator
    /// are those of the `&str` the last insert of its key copied there. An insert takes its value as
    /// a `&str` and writes only past every value held, a compaction moves each held value whole
    /// with its row, an empty table holds no row and a copy is the bytes of a table that keeps it,
    /// so a value is read back as the text it was written as, with no second check of its bytes.
    #[derive(Clone)]
    pub(crate) struct ConfigEntries {
        /// The keys held, the first `held` of the rows, in the order each was first inserted.
        rows: [Row; caps::CONFIG_ENTRIES],
        held: usize,
        /// The values' places, from the start up to `end`.
        text: [u8; caps::CONFIG_TEXT_BYTES],
        end: usize,
    }

    impl Default for ConfigEntries {
        fn default() -> Self {
            Self {
                rows: [Row::EMPTY; caps::CONFIG_ENTRIES],
                held: 0,
                text: [0; caps::CONFIG_TEXT_BYTES],
                end: 0,
            }
        }
    }

    impl ConfigEntries {
        /// Writes an empty table at `at` in place: the text is most of a config, and a value built
        /// on the stack and moved would take its size twice.
        ///
        /// # Safety
        /// `at` is a place for a `ConfigEntries` that holds none.
        pub(super) unsafe fn write_empty(at: *mut Self) {
            addr_of_mut!((*at).rows).write([Row::EMPTY; caps::CONFIG_ENTRIES]);
            addr_of_mut!((*at).held).write(0);
            addr_of_mut!((*at).end).write(0);
            addr_of_mut!((*at).text)
                .cast::<u8>()
                .write_bytes(0, caps::CONFIG_TEXT_BYTES);
        }

        /// Writes a copy of `self` at `at` in place. Every field is plain data, so the copy of its
        /// bytes is the clone.
        ///
        /// # Safety
        /// As [`Self::write_empty`].
        pub(super) unsafe fn write_copy(&self, at: *mut Self) {
            core::ptr::copy_nonoverlapping(self as *const Self, at, 1);
        }

        /// The value of `key` with its terminator, as its place holds it: the one lookup of a key,
        /// which the Rust side's read and the C side's borrow both take. Out of line: an open reads
        /// several keys, and each read inlined carried the search of the rows of its own.
        #[inline(never)]
        pub(super) fn stored(&self, key: u8) -> Option<&[u8]> {
            let row = self
                .rows
                .get(..self.held)?
                .iter()
                .find(|row| row.key == key)?;
            self.text.get(row.start as usize..)?.get(..row.len as usize)
        }

        /// The value of `key`, without its terminator.
        pub(crate) fn get(&self, key: u8) -> Option<&str> {
            let (_terminator, value) = self.stored(key)?.split_last()?;
            // SAFETY: `value` is the bytes the row of `key` spans before its terminator, which
            // are those of the `&str` the last insert of the key copied there (the invariant of
            // `ConfigEntries`, kept by every write of this module).
            Some(unsafe { core::str::from_utf8_unchecked(value) })
        }

        /// The value of `key` as the C string [`super::zp_config_get`] lends.
        pub(super) fn c_str(&self, key: u8) -> Option<*const c_char> {
            self.stored(key)
                .map(|stored| stored.as_ptr().cast::<c_char>())
        }

        /// Keeps `value` under `key`, in place of the value the key held, or
        /// `Z_ERR_CONFIG_FAILED_INSERT` when a new key finds no row or the value no room, the
        /// table then as it was.
        pub(crate) fn insert(&mut self, key: u8, value: &str) -> ZResult {
            // Every refusal is taken before anything is written, so a refused insert leaves the
            // table as it was; each index is read checked, so no refusal of the config's is a
            // panic.
            let Some(need) = value.len().checked_add(1) else {
                return Z_ERR_CONFIG_FAILED_INSERT;
            };
            let found = self
                .rows
                .get(..self.held)
                .and_then(|held| held.iter().position(|row| row.key == key));
            if found.is_none() && self.held >= self.rows.len() {
                return Z_ERR_CONFIG_FAILED_INSERT;
            }
            let capacity = self.text.len();
            let fits_after =
                |used: usize| used.checked_add(need).is_some_and(|end| end <= capacity);
            if !fits_after(self.end) {
                // The text after the last value is short: the values held, the one replaced left
                // out, are moved to the front once, when they and this one fit the text.
                if !fits_after(self.live_bytes(found)) {
                    return Z_ERR_CONFIG_FAILED_INSERT;
                }
                self.compact(found);
            }
            let start = self.end;
            let (Some(place), Some(slot)) = (
                self.text
                    .get_mut(start..)
                    .and_then(|rest| rest.get_mut(..need)),
                self.rows.get_mut(found.unwrap_or(self.held)),
            ) else {
                return Z_ERR_CONFIG_FAILED_INSERT;
            };
            if let Some((terminator, body)) = place.split_last_mut() {
                body.copy_from_slice(value.as_bytes());
                *terminator = 0;
            }
            *slot = Row {
                key,
                start: start as u32,
                len: need as u32,
            };
            if found.is_none() {
                // A new key was refused above unless a row past the held ones was free.
                self.held = self.held.saturating_add(1);
            }
            self.end = start.saturating_add(need);
            Z_OK
        }

        /// The bytes of the values held, the row at `skip` (the key an insert replaces) left out.
        fn live_bytes(&self, skip: Option<usize>) -> usize {
            self.rows
                .get(..self.held)
                .unwrap_or_default()
                .iter()
                .enumerate()
                .filter(|&(at, _)| Some(at) != skip)
                .fold(0, |sum, (_, row)| sum.saturating_add(row.len as usize))
        }

        /// Moves every value held, the row at `skip` left out, to the front of the text in the
        /// order the values lie in, and sets the end after the last: the text replaced values
        /// left dead is free again. A value moves toward the front past none still to be moved,
        /// so no copy writes over a value before it is moved.
        #[inline(never)]
        fn compact(&mut self, skip: Option<usize>) {
            let mut cursor = 0usize;
            loop {
                // The value that lies first at or after the cursor; every value before the cursor
                // is one already moved.
                let next = self
                    .rows
                    .get(..self.held)
                    .unwrap_or_default()
                    .iter()
                    .enumerate()
                    .filter(|&(at, row)| Some(at) != skip && row.start as usize >= cursor)
                    .min_by_key(|&(_, row)| row.start)
                    .map(|(at, row)| (at, *row));
                let Some((at, row)) = next else {
                    break;
                };
                let (from, len) = (row.start as usize, row.len as usize);
                if let Some(end) = from.checked_add(len).filter(|end| *end <= self.text.len()) {
                    self.text.copy_within(from..end, cursor);
                }
                if let Some(moved) = self.rows.get_mut(at) {
                    moved.start = cursor as u32;
                }
                cursor = cursor.saturating_add(len);
            }
            self.end = cursor;
        }
    }
}

pub(crate) use entries::ConfigEntries;

/// The payload behind a `z_owned_config_t` handle.
#[derive(Clone, Default)]
pub(crate) struct ConfigState {
    pub(crate) entries: ConfigEntries,
    /// What wz's own doors state about the session's policies, which no numbered key carries
    /// (`zext_config_policy`, `zext_config_profile`, `zext_config_document`); nothing in a
    /// build without `config-policy`.
    pub(crate) policies: crate::config_policy::PolicyStatements,
    /// The transport the program supplies (`zext_config_transport`), which the session opened
    /// from this config uses for every link in place of the system's sockets.
    #[cfg(feature = "app-transport")]
    pub(crate) transport: Option<alloc::sync::Arc<wz_session_core::app_transport::AppTransport>>,
    /// The key ids every node of the deployment shares (`zext_config_key_ids`) and the
    /// endpoints whose key-wire form is stated apart (`zext_config_key_wire_form_for`), which
    /// the open hands the engine.
    #[cfg(feature = "shared-key-ids")]
    pub(crate) key_ids: wz_session_core::shared_key_ids::KeyIdsAtOpen,
    /// The time base the program supplies (`zext_config_time_base`), which the session opened
    /// from this config times its deadlines by in place of the system's clock.
    #[cfg(feature = "time-base")]
    pub(crate) time_base: Option<wz_node_time::time_base::TimeBaseHold>,
}

impl ConfigState {
    #[inline]
    pub(crate) fn get(&self, key: u8) -> Option<&str> {
        self.entries.get(key)
    }

    /// Record `value` under `key` (see [`ConfigEntries::insert`]): `Z_OK`, or
    /// `Z_ERR_CONFIG_FAILED_INSERT` with the config as it was. In a build that reads the limits
    /// key (`config-limits`) a value of it is judged as the open will compose it, so a count the
    /// build refuses is refused here, with `Z_ERR_CONFIG_INVALID_VALUE`, and the config keeps its
    /// earlier value: the one place a value enters a config, so no door records one unjudged. A
    /// build without it records the key as any other, as zenoh-pico's config holds a key its open
    /// does not read.
    pub(crate) fn insert(&mut self, key: u8, value: &str) -> ZResult {
        #[cfg(feature = "config-limits")]
        if key == crate::config_limits::ZEXT_CONFIG_LIMITS_KEY {
            // Judged over a copy of what an open composes from, which the judgement drops.
            let mut probe = crate::config_limits::Stated::OPENING;
            if let Err(code) = crate::config_limits::state_over(Some(value), &mut probe) {
                return code;
            }
        }
        self.entries.insert(key, value)
    }

    /// A config in a slot of its own, empty or a copy of `from`, written in place; `None` when the
    /// pool of configs has no free slot. Released by [`free_config`].
    fn place(from: Option<&ConfigState>) -> Option<*mut ConfigState> {
        let slot = crate::object_slot::Slot::<ConfigState>::take(crate::object_slot::Kind::Config)?;
        // SAFETY: `write_at` writes every field of a config at the place it is handed.
        Some(unsafe { slot.fill_in_place(|at| Self::write_at(at, from)) })
    }

    /// Writes a config at `at` field by field.
    ///
    /// # Safety
    /// `at` is a place for a `ConfigState` that holds none.
    unsafe fn write_at(at: *mut ConfigState, from: Option<&ConfigState>) {
        let Some(from) = from else {
            ConfigEntries::write_empty(addr_of_mut!((*at).entries));
            addr_of_mut!((*at).policies).write(Default::default());
            #[cfg(feature = "app-transport")]
            addr_of_mut!((*at).transport).write(None);
            #[cfg(feature = "shared-key-ids")]
            addr_of_mut!((*at).key_ids).write(Default::default());
            #[cfg(feature = "time-base")]
            addr_of_mut!((*at).time_base).write(None);
            return;
        };
        // Destructured whole, so a field added to the struct is refused here until it is written
        // in both arms.
        let ConfigState {
            entries,
            policies,
            #[cfg(feature = "app-transport")]
            transport,
            #[cfg(feature = "shared-key-ids")]
            key_ids,
            #[cfg(feature = "time-base")]
            time_base,
        } = from;
        entries.write_copy(addr_of_mut!((*at).entries));
        addr_of_mut!((*at).policies).write(policies.clone());
        #[cfg(feature = "app-transport")]
        addr_of_mut!((*at).transport).write(transport.clone());
        #[cfg(feature = "shared-key-ids")]
        addr_of_mut!((*at).key_ids).write(key_ids.clone());
        #[cfg(feature = "time-base")]
        addr_of_mut!((*at).time_base).write(time_base.clone());
    }
}

/// Free-fn for the ownership macro: the config is dropped and its slot given back.
///
/// # Safety
/// `h` must be a live config [`ConfigState::place`] made, or a `Box::into_raw::<ConfigState>`.
unsafe fn free_config(h: *mut c_void) {
    crate::object_slot::release(h as *mut ConfigState);
}

impl_value_ownership!(
    z_owned_config_t,
    z_loaned_config_t,
    z_moved_config_t,
    free_config,
    z_internal_config_null,
    z_internal_config_check,
    z_config_loan,
    z_config_loan_mut,
    z_config_move,
    z_config_take,
    z_config_drop,
    z_config_take_from_loaned
);

/// Initialise an empty default config (pico `z_config_default`).
#[no_mangle]
pub unsafe extern "C" fn z_config_default(config: *mut z_owned_config_t) -> ZResult {
    guarded(|| {
        if config.is_null() {
            return Z_ERR_NULL;
        }
        *config = z_owned_config_t::null_value();
        let Some(state) = ConfigState::place(None) else {
            return Z_ERR_SYSTEM_OUT_OF_MEMORY;
        };
        *config = z_owned_config_t {
            handle: state as *mut c_void,
            _pad: [core::ptr::null_mut(); 3],
        };
        Z_OK
    })
}

/// Insert a string value under an int key (pico `zp_config_insert`), in place of the value the
/// key held. A new key past the config's `CONFIG_ENTRIES` rows, or a value its `CONFIG_TEXT_BYTES`
/// of text have no room for, is refused with `_Z_ERR_CONFIG_FAILED_INSERT`, pico's code for an
/// insert it could not make (`vendor/zenoh-pico/src/protocol/config.c` @
/// `ret = _Z_ERR_CONFIG_FAILED_INSERT;`), and the config keeps what it held.
#[no_mangle]
pub unsafe extern "C" fn zp_config_insert(
    config: *mut z_loaned_config_t,
    key: u8,
    value: *const c_char,
) -> ZResult {
    guarded(|| {
        if config.is_null() || value.is_null() {
            return Z_ERR_NULL;
        }
        let handle = (*config).handle;
        if handle.is_null() {
            return Z_ERR_NULL;
        }
        let state = &mut *(handle as *mut ConfigState);
        let Some(val) = crate::abi::text_of(CStr::from_ptr(value).to_bytes()) else {
            return Z_ERR_INVALID;
        };
        state.insert(key, val)
    })
}

/// Read a config value by int key (pico `zp_config_get`), or NULL when unset.
///
/// R311y559 — a symbol the census found missing. The returned pointer borrows
/// the config's OWN storage, which is upstream's contract and is why the value
/// is not rendered into a temporary: a caller holds it for as long as it holds
/// the config and does not insert the same key again (zenoh-pico frees the old
/// value then). An insert of another key moves it only when the config's text
/// is full and its values are moved to the front to make room (`ConfigEntries`).
///
/// The stored bytes carry the terminator, which is what makes the borrow a
/// valid C string.
///
/// # Safety
/// `config` must be null or a live loaned config; the result must not outlive
/// it.
#[no_mangle]
pub unsafe extern "C" fn zp_config_get(config: *const z_loaned_config_t, key: u8) -> *const c_char {
    crate::ffi::guard_val(|| {
        if config.is_null() {
            return core::ptr::null();
        }
        let handle = (*config).handle;
        if handle.is_null() {
            return core::ptr::null();
        }
        let state = &*(handle as *const ConfigState);
        state.entries.c_str(key).unwrap_or(core::ptr::null())
    })
}

/// Deep-copy a config (pico `z_config_clone`).
#[no_mangle]
pub unsafe extern "C" fn z_config_clone(
    dst: *mut z_owned_config_t,
    src: *const z_loaned_config_t,
) -> ZResult {
    guarded(|| {
        if dst.is_null() {
            return Z_ERR_NULL;
        }
        let Some(state) = handle_ref::<z_loaned_config_t, ConfigState>(src) else {
            return Z_ERR_NULL;
        };
        let Some(cloned) = ConfigState::place(Some(state)) else {
            *dst = z_owned_config_t::null_value();
            return Z_ERR_SYSTEM_OUT_OF_MEMORY;
        };
        *dst = z_owned_config_t {
            handle: cloned as *mut c_void,
            _pad: [core::ptr::null_mut(); 3],
        };
        Z_OK
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::prelude::*;
    use crate::result::Z_ERR_CONFIG_FAILED_INSERT;
    use alloc::ffi::CString;
    use wz_session_core::caps;

    /// A config the C doors made, dropped through them.
    struct Config(z_owned_config_t);

    impl Config {
        fn new() -> Self {
            let mut owned = z_owned_config_t::null_value();
            // SAFETY: `owned` is a live local.
            assert_eq!(unsafe { z_config_default(&mut owned) }, Z_OK);
            Self(owned)
        }

        fn insert(&mut self, key: u8, value: &str) -> ZResult {
            let value = CString::new(value).expect("no NUL");
            // SAFETY: a live config and a live string.
            unsafe { zp_config_insert(z_config_loan_mut(&mut self.0), key, value.as_ptr()) }
        }

        fn get(&self, key: u8) -> *const c_char {
            // SAFETY: a live config.
            unsafe { zp_config_get(z_config_loan(&self.0), key) }
        }

        fn text(&self, key: u8) -> Option<String> {
            let at = self.get(key);
            // SAFETY: a value the config lends is a C string while the config lives.
            (!at.is_null()).then(|| unsafe { CStr::from_ptr(at) }.to_str().unwrap().to_owned())
        }
    }

    impl Drop for Config {
        fn drop(&mut self) {
            // SAFETY: the owned config is live or already null.
            unsafe { z_config_drop(z_config_move(&mut self.0)) }
        }
    }

    /// A value of `len` bytes, none of them NUL.
    fn value_of(len: usize, byte: u8) -> String {
        String::from_utf8(vec![byte; len]).expect("ASCII")
    }

    /// An inserted value is read back, as the C string the config lends and through the reader of
    /// the Rust side; an unset key reads as none.
    #[test]
    fn an_inserted_value_is_read_back_and_an_unset_key_is_none() {
        let mut config = Config::new();
        assert!(config.get(Z_CONFIG_MODE_KEY).is_null());
        assert_eq!(config.insert(Z_CONFIG_MODE_KEY, "client"), Z_OK);
        assert_eq!(config.text(Z_CONFIG_MODE_KEY).as_deref(), Some("client"));
        // SAFETY: the config is live and holds a `ConfigState`.
        let state = unsafe { &*(config.0.handle as *const ConfigState) };
        assert_eq!(state.get(Z_CONFIG_MODE_KEY), Some("client"));
        assert_eq!(state.get(Z_CONFIG_CONNECT_KEY), None);
    }

    /// A value of the limits key the build refuses is refused where it enters the config, through
    /// the door and through the config's own insert alike, and the value before it stays; one the
    /// build takes is recorded. Turned red by an insert that records the key unjudged.
    #[cfg(feature = "config-limits")]
    #[test]
    fn a_limits_value_the_build_refuses_is_not_recorded() {
        use crate::config_limits::ZEXT_CONFIG_LIMITS_KEY as LIMITS;
        use crate::result::Z_ERR_CONFIG_INVALID_VALUE;
        let mut config = Config::new();
        assert_eq!(config.insert(LIMITS, ""), Z_OK);
        assert_eq!(
            config.insert(LIMITS, "NO_SUCH_LIMIT=1"),
            Z_ERR_CONFIG_INVALID_VALUE
        );
        assert_eq!(config.text(LIMITS).as_deref(), Some(""));
        // SAFETY: the config is live, holds a `ConfigState` and is borrowed nowhere else.
        let state = unsafe { &mut *(config.0.handle as *mut ConfigState) };
        assert_eq!(
            state.insert(LIMITS, "MAX_SUBSCRIPTIONS"),
            Z_ERR_CONFIG_INVALID_VALUE
        );
        assert_eq!(state.get(LIMITS), Some(""));
    }

    /// An open writes the counts of the limits key over the statement it is handed, under the
    /// build's policies for a config that states none, and refuses a config the build refuses
    /// without a policy. Turned red by an open that answers the statement it was handed unwritten.
    #[cfg(feature = "config-limits")]
    #[test]
    fn an_open_writes_the_limits_keys_counts_over_its_statement() {
        use crate::config_limits::{state_over, Stated, ZEXT_CONFIG_LIMITS_KEY as LIMITS};
        use wz_session_core::policy::SessionPolicy;
        let Some(fewer) = Stated::OPENING
            .limits
            .max_subscriptions()
            .most()
            .and_then(|count| count.checked_sub(1))
        else {
            return;
        };
        let text = alloc::format!("MAX_SUBSCRIPTIONS={fewer}");
        let mut expected = Stated::OPENING;
        if state_over(Some(text.as_str()), &mut expected).is_err() || expected == Stated::OPENING {
            return;
        }
        let mut config = Config::new();
        assert_eq!(config.insert(LIMITS, &text), Z_OK);
        // SAFETY: the config is live and holds a `ConfigState`.
        let state = unsafe { &*(config.0.handle as *const ConfigState) };
        let mut stated = Stated::OPENING;
        assert_eq!(
            crate::session::resolve_open(state, &mut stated),
            Ok(SessionPolicy::defaults())
        );
        assert_eq!(stated, expected);
    }

    /// A library without the limits key (`config-limits`, off in the zenoh-pico preset) records a
    /// value of it as any other key, one that names no limit included, and its open reads none of
    /// it: the statement the open composes is the one it was handed. Turned red by the judgement
    /// of the insert or the read of the open compiled without the capability.
    #[cfg(not(feature = "config-limits"))]
    #[test]
    fn a_build_without_the_limits_key_records_it_unread() {
        use crate::config_limits::{Stated, ZEXT_CONFIG_LIMITS_KEY as LIMITS};
        use wz_session_core::policy::SessionPolicy;
        let mut config = Config::new();
        for text in [
            "NO_SUCH_LIMIT=1",
            "MAX_SUBSCRIPTIONS=1",
            "MAX_SUBSCRIPTIONS",
        ] {
            assert_eq!(config.insert(LIMITS, text), Z_OK, "{text}");
            assert_eq!(config.text(LIMITS).as_deref(), Some(text));
            // SAFETY: the config is live and holds a `ConfigState`.
            let state = unsafe { &*(config.0.handle as *const ConfigState) };
            let mut stated = Stated::OPENING;
            assert_eq!(
                crate::session::resolve_open(state, &mut stated),
                Ok(SessionPolicy::defaults()),
                "{text}"
            );
            assert_eq!(stated, Stated::OPENING, "{text}");
        }
    }

    /// An empty value is its terminator alone: read back empty, and lent as a C string of no
    /// bytes.
    #[test]
    fn an_empty_value_is_read_back_empty() {
        let mut config = Config::new();
        assert_eq!(config.insert(Z_CONFIG_LISTEN_KEY, ""), Z_OK);
        assert_eq!(config.text(Z_CONFIG_LISTEN_KEY).as_deref(), Some(""));
        // SAFETY: the config is live and holds a `ConfigState`.
        let state = unsafe { &*(config.0.handle as *const ConfigState) };
        assert_eq!(state.get(Z_CONFIG_LISTEN_KEY), Some(""));
        assert_eq!(state.entries.stored(Z_CONFIG_LISTEN_KEY), Some(&[0u8][..]));
        assert_eq!(state.entries.stored(Z_CONFIG_MODE_KEY), None);
    }

    /// An insert of a key held replaces its value, and the door lends the new one; the value it
    /// replaced is dead text, which a config replaced in a loop takes back once the text is full,
    /// as zenoh-pico's insert frees the value it replaces. Turned red by an insert that leaves the
    /// old value lent, or one that refuses where the dead text would make room.
    #[test]
    fn an_insert_of_a_held_key_replaces_its_value_and_the_door_lends_the_new_one() {
        let mut config = Config::new();
        assert_eq!(
            config.insert(Z_CONFIG_CONNECT_KEY, "tcp/127.0.0.1:7447"),
            Z_OK
        );
        assert_eq!(config.insert(Z_CONFIG_CONNECT_KEY, "tcp/10.0.0.1:1"), Z_OK);
        assert_eq!(
            config.text(Z_CONFIG_CONNECT_KEY).as_deref(),
            Some("tcp/10.0.0.1:1")
        );
        // Every byte of the text taken by one key, replaced many times, still fits.
        let whole = value_of(
            caps::CONFIG_TEXT_BYTES - 1 - "tcp/127.0.0.1:7447".len() - 1,
            b'a',
        );
        assert_eq!(config.insert(Z_CONFIG_LISTEN_KEY, &whole), Z_OK);
        for _ in 0..4 {
            assert_eq!(
                config.insert(Z_CONFIG_CONNECT_KEY, "tcp/127.0.0.1:7447"),
                Z_OK
            );
        }
    }

    /// An insert that finds room after the last value moves no other key's value: the pointer the
    /// door lent for another key is unmoved and still reads its text. Turned red by an insert that
    /// moves the values held when it has room.
    #[test]
    fn an_insert_that_does_not_compact_leaves_every_other_borrow_where_it_was() {
        let mut config = Config::new();
        assert_eq!(config.insert(Z_CONFIG_MODE_KEY, "peer"), Z_OK);
        assert_eq!(config.insert(Z_CONFIG_LISTEN_KEY, "udp/0.0.0.0:7447"), Z_OK);
        let listen = config.get(Z_CONFIG_LISTEN_KEY);
        assert_eq!(config.insert(Z_CONFIG_MODE_KEY, "client"), Z_OK);
        assert_eq!(config.get(Z_CONFIG_LISTEN_KEY), listen);
        assert_eq!(
            config.text(Z_CONFIG_LISTEN_KEY).as_deref(),
            Some("udp/0.0.0.0:7447")
        );
        assert_eq!(config.text(Z_CONFIG_MODE_KEY).as_deref(), Some("client"));
    }

    /// The value an insert replaces is no part of what has to fit: a key replaced by a value as
    /// long as the whole text is kept, its old value dropped by the compaction that makes room.
    #[test]
    fn the_replaced_value_is_not_counted_against_its_replacement() {
        let mut config = Config::new();
        assert_eq!(config.insert(Z_CONFIG_SESSION_ZID_KEY, "a"), Z_OK);
        let longest = value_of(caps::CONFIG_TEXT_BYTES - 1, b'b');
        assert_eq!(config.insert(Z_CONFIG_SESSION_ZID_KEY, &longest), Z_OK);
        assert_eq!(config.text(Z_CONFIG_SESSION_ZID_KEY), Some(longest));
    }

    /// A value the text has no room for is refused with pico's code for a failed insert, and the
    /// config keeps what it held: the key's old value and no new key.
    #[test]
    fn a_value_past_the_text_is_refused_and_the_config_kept() {
        let mut config = Config::new();
        assert_eq!(config.insert(Z_CONFIG_MODE_KEY, "client"), Z_OK);
        let past = value_of(caps::CONFIG_TEXT_BYTES, b'c');
        assert_eq!(
            config.insert(Z_CONFIG_MODE_KEY, &past),
            Z_ERR_CONFIG_FAILED_INSERT
        );
        assert_eq!(config.text(Z_CONFIG_MODE_KEY).as_deref(), Some("client"));
        assert_eq!(
            config.insert(Z_CONFIG_CONNECT_KEY, &past),
            Z_ERR_CONFIG_FAILED_INSERT
        );
        assert!(config.get(Z_CONFIG_CONNECT_KEY).is_null());
        // What is left of the text is still taken whole.
        let rest = value_of(caps::CONFIG_TEXT_BYTES - "client".len() - 2, b'd');
        assert_eq!(config.insert(Z_CONFIG_CONNECT_KEY, &rest), Z_OK);
        assert_eq!(
            config.insert(Z_CONFIG_LISTEN_KEY, ""),
            Z_ERR_CONFIG_FAILED_INSERT
        );
    }

    /// An insert into a full text moves the values held to the front once, the dead text of the
    /// values replaced dropped, and fits; one that would not fit even then is refused with
    /// pico's code, and every value is kept as it was. Turned red by a compaction that moves a
    /// value over one still to be moved, keeps a replaced value, or runs for a refused insert.
    #[test]
    fn an_insert_into_a_full_text_compacts_once_and_fits_or_is_refused() {
        let text = caps::CONFIG_TEXT_BYTES;
        let half = value_of(text / 2 - 1, b'h');
        let shorter = value_of(text / 2 - 4, b's');
        let mut entries = ConfigEntries::default();
        assert_eq!(entries.insert(1, &half), Z_OK);
        assert_eq!(entries.insert(2, "x"), Z_OK);
        let lent = entries.c_str(2);
        // The first value's text is dead; the replacement still fits after the last value.
        assert_eq!(entries.insert(1, &shorter), Z_OK);
        assert_eq!(entries.c_str(2), lent, "no compaction, no move");
        // Nothing fits after the last value now: the held ones move to the front, in the order
        // they lay in, and the new one follows them.
        assert_eq!(entries.insert(3, "yy"), Z_OK);
        let at = |key| entries.c_str(key).expect("a held key") as usize;
        assert_eq!(
            at(1) - at(2),
            2,
            "the second key's value first, then the first's"
        );
        assert_eq!(at(3) - at(1), shorter.len() + 1);
        assert_eq!(entries.get(1), Some(shorter.as_str()));
        assert_eq!(entries.get(2), Some("x"));
        assert_eq!(entries.get(3), Some("yy"));
        // What is held now leaves less than this needs, whatever moves: refused, all kept.
        let past = value_of(text - (shorter.len() + 1) - 2 - 3, b'p');
        let before = (entries.c_str(1), entries.c_str(2), entries.c_str(3));
        assert_eq!(entries.insert(4, &past), Z_ERR_CONFIG_FAILED_INSERT);
        assert_eq!(
            (entries.c_str(1), entries.c_str(2), entries.c_str(3)),
            before
        );
        assert_eq!(entries.get(4), None);
        assert_eq!(entries.get(1), Some(shorter.as_str()));
        assert_eq!(entries.get(2), Some("x"));
        assert_eq!(entries.get(3), Some("yy"));
        // One byte less fits exactly.
        let exact = value_of(past.len() - 1, b'e');
        assert_eq!(entries.insert(4, &exact), Z_OK);
        assert_eq!(entries.get(4), Some(exact.as_str()));
    }

    /// A key past the config's rows is refused and the keys it holds keep their values; a key it
    /// holds is still replaced.
    #[test]
    fn a_key_past_the_rows_is_refused_and_a_held_one_still_replaced() {
        let mut entries = ConfigEntries::default();
        let keys = u8::try_from(caps::CONFIG_ENTRIES).expect("rows fit the key space");
        for key in 0..keys {
            assert_eq!(entries.insert(key, ""), Z_OK, "key {key}");
        }
        assert_eq!(entries.insert(keys, ""), Z_ERR_CONFIG_FAILED_INSERT);
        assert_eq!(entries.get(keys), None);
        assert_eq!(entries.insert(0, "x"), Z_OK);
        assert_eq!(entries.get(0), Some("x"));
        assert_eq!(entries.get(keys - 1), Some(""));
    }

    /// Each value a config holds reads back as the text last inserted under its key, after every
    /// insert and in a copy: an insert writes only past every value held and a compaction moves
    /// each value whole with its row, which is the invariant `get` reads its text by without
    /// checking it again. Values of several
    /// bytes a char make a write into another key's place a cut value here. Turned red by an insert
    /// that writes over a place another key holds.
    #[test]
    fn every_held_value_reads_back_whole_after_each_write() {
        fn check(entries: &ConfigEntries, expected: &[(u8, &str)]) {
            for &(key, value) in expected {
                let stored = entries.stored(key).expect("a held key");
                let (terminator, body) = stored.split_last().expect("a terminated value");
                assert_eq!(*terminator, 0, "key {key}");
                assert_eq!(core::str::from_utf8(body), Ok(value), "key {key}");
                assert_eq!(entries.get(key), Some(value), "key {key}");
            }
        }
        let mut entries = ConfigEntries::default();
        let mut expected: Vec<(u8, &str)> = Vec::new();
        // Each key replaced shorter, as long and longer, the dead text growing behind the values.
        let writes: [(u8, &str); 9] = [
            (1, "\u{e9}\u{e9}\u{e9}"),
            (2, "\u{fc}"),
            (1, "x"),
            (1, "\u{e9}\u{e9}"),
            (1, "\u{e9}\u{e9}\u{e9}\u{e9}\u{e9}"),
            (2, "\u{fc}\u{fc}\u{fc}\u{fc}\u{fc}\u{fc}"),
            (2, "\u{fc}"),
            (3, "\u{65e5}\u{672c}"),
            (
                3,
                "\u{65e5}\u{672c}\u{8a9e}\u{30c6}\u{30ad}\u{30b9}\u{30c8}",
            ),
        ];
        for (key, value) in writes {
            assert_eq!(entries.insert(key, value), Z_OK, "{key} {value}");
            match expected.iter_mut().find(|(held, _)| *held == key) {
                Some(row) => row.1 = value,
                None => expected.push((key, value)),
            }
            check(&entries, &expected);
        }
        // A refused insert writes nothing.
        let past = "\u{e9}".repeat(caps::CONFIG_TEXT_BYTES);
        assert_eq!(entries.insert(2, &past), Z_ERR_CONFIG_FAILED_INSERT);
        check(&entries, &expected);
        check(&entries.clone(), &expected);
    }

    /// A clone holds the values of its source in a text of its own: an insert into one is not read
    /// through the other.
    #[test]
    fn a_clone_holds_its_own_copy_of_the_values() {
        let mut config = Config::new();
        assert_eq!(config.insert(Z_CONFIG_MODE_KEY, "peer"), Z_OK);
        let mut clone = Config(z_owned_config_t::null_value());
        // SAFETY: a live destination and a live source.
        assert_eq!(
            unsafe { z_config_clone(&mut clone.0, z_config_loan(&config.0)) },
            Z_OK
        );
        assert_eq!(clone.text(Z_CONFIG_MODE_KEY).as_deref(), Some("peer"));
        assert_eq!(clone.insert(Z_CONFIG_MODE_KEY, "client"), Z_OK);
        assert_eq!(config.text(Z_CONFIG_MODE_KEY).as_deref(), Some("peer"));
        assert_eq!(config.insert(Z_CONFIG_LISTEN_KEY, "tcp/0.0.0.0:7447"), Z_OK);
        assert!(clone.get(Z_CONFIG_LISTEN_KEY).is_null());
        assert_ne!(clone.get(Z_CONFIG_MODE_KEY), config.get(Z_CONFIG_MODE_KEY));
    }

    /// The doors refuse a null config and a null value, and a value that is not UTF-8.
    #[test]
    fn the_doors_refuse_what_they_cannot_read() {
        let mut config = Config::new();
        // SAFETY: null arguments are refused before they are read.
        unsafe {
            assert_eq!(
                zp_config_insert(core::ptr::null_mut(), 0, c"v".as_ptr()),
                Z_ERR_NULL
            );
            assert_eq!(
                zp_config_insert(z_config_loan_mut(&mut config.0), 0, core::ptr::null()),
                Z_ERR_NULL
            );
            assert!(zp_config_get(core::ptr::null(), 0).is_null());
            assert_eq!(z_config_default(core::ptr::null_mut()), Z_ERR_NULL);
        }
        let invalid = [0xFFu8, 0];
        // SAFETY: a live config and a NUL-terminated buffer.
        let code = unsafe {
            zp_config_insert(z_config_loan_mut(&mut config.0), 0, invalid.as_ptr().cast())
        };
        assert_eq!(code, Z_ERR_INVALID);
        assert!(config.get(0).is_null());
    }

    /// With the process pools, a config and its clone are each a slot of them, not the heap's.
    #[cfg(wz_process_pools)]
    #[test]
    fn a_config_and_its_clone_lie_in_the_process_pools() {
        let config = Config::new();
        let mut clone = Config(z_owned_config_t::null_value());
        // SAFETY: a live destination and a live source.
        assert_eq!(
            unsafe { z_config_clone(&mut clone.0, z_config_loan(&config.0)) },
            Z_OK
        );
        for held in [&config, &clone] {
            let place = core::ptr::NonNull::new(held.0.handle.cast::<u8>()).expect("a live config");
            assert!(
                crate::process_pool::lies_in_pools(place),
                "a config is a slot of the pools"
            );
        }
    }
}
