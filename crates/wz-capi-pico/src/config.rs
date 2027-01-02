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
use crate::result::{ZResult, Z_EINVAL, Z_ERR_NULL, Z_ERR_SYSTEM_OUT_OF_MEMORY, Z_OK};

/// pico `Z_CONFIG_MODE_KEY` (config.h.in:84).
pub const Z_CONFIG_MODE_KEY: u8 = 0x40;
/// pico `Z_CONFIG_MODE_CLIENT`, the value of [`Z_CONFIG_MODE_KEY`] for a client
/// (`vendor/zenoh-pico/include/zenoh-pico/config.h.in` @ `#define Z_CONFIG_MODE_CLIENT "client"`).
pub const Z_CONFIG_MODE_CLIENT: &str = "client";
/// pico `Z_CONFIG_MODE_DEFAULT`, the mode of a config that states none
/// (`vendor/zenoh-pico/include/zenoh-pico/config.h.in` @
/// `#define Z_CONFIG_MODE_DEFAULT Z_CONFIG_MODE_CLIENT`).
pub const Z_CONFIG_MODE_DEFAULT: &str = Z_CONFIG_MODE_CLIENT;
/// pico `Z_CONFIG_MULTICAST_SCOUTING_KEY`: whether the open scouts for a peer
/// (`vendor/zenoh-pico/include/zenoh-pico/config.h.in` @ `#define Z_CONFIG_MULTICAST_SCOUTING_KEY 0x45`).
pub(crate) const MULTICAST_SCOUTING_KEY: u8 = 0x45;
/// pico `Z_CONFIG_ADD_TIMESTAMP_KEY`: whether what the session puts and deletes is stamped
/// (`vendor/zenoh-pico/include/zenoh-pico/config.h.in` @ `#define Z_CONFIG_ADD_TIMESTAMP_KEY 0x4A`).
pub(crate) const ADD_TIMESTAMP_KEY: u8 = 0x4A;
/// pico `Z_CONFIG_MULTICAST_LOCATOR_KEY`: the scouting group, a `udp/` locator
/// (`vendor/zenoh-pico/include/zenoh-pico/config.h.in` @ `#define Z_CONFIG_MULTICAST_LOCATOR_KEY 0x46`).
pub(crate) const MULTICAST_LOCATOR_KEY: u8 = 0x46;
/// pico `Z_CONFIG_SCOUTING_TIMEOUT_KEY`: the scout's budget in milliseconds
/// (`vendor/zenoh-pico/include/zenoh-pico/config.h.in` @ `#define Z_CONFIG_SCOUTING_TIMEOUT_KEY 0x47`).
pub(crate) const SCOUTING_TIMEOUT_KEY: u8 = 0x47;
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
/// wz-capi-pico wires it into the QUIC acceptor (it carries `transport-link-quic`, not a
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
/// pico `Z_CONFIG_TLS_ENABLE_MTLS_KEY` (config.h.in:172) — a value pico reads as yes
/// (`"true"`, `"1"`, anything not opening with `0`/`n`/`f`) turns on MUTUAL TLS: the
/// dialer presents a client cert, and a listener requires one. Off when absent.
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
/// pico `Z_CONFIG_TLS_VERIFY_NAME_ON_CONNECT_KEY` (config.h.in:177) — whether the peer
/// cert must name the dialed host. pico checks unless the value reads as no (opens with
/// `0`/`n`/`N`/`f`/`F`); an absent key checks. The stock examples state `"false"`
/// themselves, as they dial a numeric `tls/127.0.0.1:<port>` while their bundled cert
/// names `localhost`.
pub const Z_CONFIG_TLS_VERIFY_NAME_ON_CONNECT_KEY: u8 = 0x56;

/// pico `Z_CONFIG_CONNECT_TIMEOUT_KEY` (unstable API): how long the open tries the locators it
/// connects to again, in milliseconds, `0` once and `-1` without end, and the longest it stays with
/// one that does not answer, each being tried once whatever the ones before it took
/// (`vendor/zenoh-pico/include/zenoh-pico/config.h.in` @ `#define Z_CONFIG_CONNECT_TIMEOUT_KEY 0x57`).
#[cfg(feature = "unstable-api")]
pub const Z_CONFIG_CONNECT_TIMEOUT_KEY: u8 = 0x57;
/// pico `Z_CONFIG_CONNECT_EXIT_ON_FAILURE_KEY` (unstable API): whether the open fails when it
/// does not reach a locator it connects to by that timeout
/// (`vendor/zenoh-pico/include/zenoh-pico/config.h.in` @
/// `#define Z_CONFIG_CONNECT_EXIT_ON_FAILURE_KEY 0x58`).
#[cfg(feature = "unstable-api")]
pub const Z_CONFIG_CONNECT_EXIT_ON_FAILURE_KEY: u8 = 0x58;
/// pico `Z_CONFIG_LISTEN_TIMEOUT_KEY` (unstable API): how long the open tries the locator it
/// listens on again (`vendor/zenoh-pico/include/zenoh-pico/config.h.in` @
/// `#define Z_CONFIG_LISTEN_TIMEOUT_KEY 0x59`).
#[cfg(feature = "unstable-api")]
pub const Z_CONFIG_LISTEN_TIMEOUT_KEY: u8 = 0x59;
/// pico `Z_CONFIG_LISTEN_EXIT_ON_FAILURE_KEY` (unstable API): whether the open fails when it
/// cannot listen on that locator by that timeout
/// (`vendor/zenoh-pico/include/zenoh-pico/config.h.in` @
/// `#define Z_CONFIG_LISTEN_EXIT_ON_FAILURE_KEY 0x5A`).
#[cfg(feature = "unstable-api")]
pub const Z_CONFIG_LISTEN_EXIT_ON_FAILURE_KEY: u8 = 0x5A;

/// The table of a config's keys and the text their values lie in, in a module of its own so that
/// only its methods write the text: the invariant [`ConfigEntries::get`] reads by is theirs to
/// keep and no other code of the crate's can break it.
mod entries {
    use core::cell::UnsafeCell;
    use core::ffi::c_char;
    use core::mem::MaybeUninit;
    use core::ptr::addr_of_mut;
    #[cfg(feature = "config-document")]
    use core::sync::atomic::{AtomicUsize, Ordering};

    use wz_session_core::caps;
    #[cfg(feature = "config-document")]
    use wz_session_core::kept_text;

    use crate::result::{ZResult, Z_ERR_CONFIG_FAILED_INSERT, Z_OK};

    /// One value of a config: its key, the place of its text in the config's, and the row its key's
    /// bucket holds before it, in two words.
    #[derive(Clone, Copy)]
    struct Row {
        /// The key in the low byte, and where the value starts above it.
        key_start: u32,
        /// The number of the row before it in its bucket ([`ConfigEntries::row`]) in the low byte, 0
        /// for the bucket's first, and the value's bytes with its terminator above it.
        before_len: u32,
    }

    impl Row {
        const fn of(key: u8, start: usize, len: usize, before: u8) -> Self {
            Self {
                key_start: key as u32 | (start as u32) << 8,
                before_len: before as u32 | (len as u32) << 8,
            }
        }

        const fn key(self) -> u8 {
            self.key_start as u8
        }

        const fn start(self) -> usize {
            (self.key_start >> 8) as usize
        }

        const fn len(self) -> usize {
            (self.before_len >> 8) as usize
        }

        const fn before(self) -> u8 {
            self.before_len as u8
        }

        const fn with_before(self, before: u8) -> Self {
            Self::of(self.key(), self.start(), self.len(), before)
        }
    }

    /// How much of a table is written, in one word: the rows held in its low byte and the end of
    /// the text above it, which no build's bounds are past, nor those a [`Row`] keeps so.
    #[derive(Clone, Copy)]
    struct Filled(u32);

    const _: () =
        assert!(caps::CONFIG_ENTRIES <= u8::MAX as usize && caps::CONFIG_TEXT_BYTES < 1 << 24);

    impl Filled {
        /// No row and no text.
        const NONE: Self = Self(0);

        /// The rows held and the end of the text their values lie in.
        const fn of(held: usize, end: usize) -> Self {
            Self(held as u32 | (end as u32) << 8)
        }
    }

    /// The rows of one bucket from the row numbered `at` back, the one held last first.
    #[derive(Clone)]
    struct Chain<'a> {
        entries: &'a ConfigEntries,
        at: u8,
    }

    impl<'a> Iterator for Chain<'a> {
        type Item = &'a Row;

        fn next(&mut self) -> Option<&'a Row> {
            let row = self.entries.row(self.at)?;
            self.at = row.before();
            Some(row)
        }
    }

    /// The buckets of zenoh-pico's map of a config's keys, sixteen
    /// (`vendor/zenoh-pico/include/zenoh-pico/collections/intmap.h` @
    /// `#define _Z_DEFAULT_INT_MAP_CAPACITY 16`): the map hashes a
    /// key to itself and takes its bucket as the hash modulo the buckets (`vendor/zenoh-pico/src/collections/hashmap.c` @
    /// `size_t idx = map->_f_hash(k) % map->_capacity;`).
    const BUCKETS: usize = 16;

    /// The bucket of `key`.
    const fn bucket(key: u8) -> usize {
        key as usize % BUCKETS
    }

    /// The number of the row each bucket's last inserted value is held in ([`ConfigEntries::row`]), 0
    /// for a bucket that holds none.
    #[derive(Clone, Copy)]
    struct Heads([u8; BUCKETS]);

    impl Heads {
        /// Buckets that hold no value.
        const NONE: Self = Self([0; BUCKETS]);

        /// The head of the bucket of `key`.
        fn of(&self, key: u8) -> u8 {
            self.0.get(bucket(key)).copied().unwrap_or(0)
        }

        /// Makes the row numbered `at` the head of the bucket of `key`.
        fn set(&mut self, key: u8, at: u8) {
            if let Some(head) = self.0.get_mut(bucket(key)) {
                *head = at;
            }
        }
    }

    /// The most bytes of a table's text that keep the document its config was handed last
    /// ([`ConfigEntries::keep_document`]).
    #[cfg(feature = "config-document")]
    const KEPT_BYTES: usize = 1024;

    /// The fewest bytes a host's page has: a wider one holds each such run of them whole.
    #[cfg(feature = "config-document")]
    const PAGE: usize = 4096;

    /// Where in a text that lies at the address `text`, and whose values end at `end`, `need` bytes
    /// of a document are kept: last in the page the next value would be written in, or in the page
    /// after it where that one is short for them, and never past the text. So a document a config's
    /// values leave room for beside them takes no page of its own, and the values still to come
    /// find the most room there is before they reach it. `None` for a text short for them.
    #[cfg(feature = "config-document")]
    const fn kept_at(text: usize, end: usize, need: usize) -> Option<usize> {
        let Some(room) = caps::CONFIG_TEXT_BYTES.checked_sub(end) else {
            return None;
        };
        let left = PAGE.saturating_sub(text.wrapping_add(end) % PAGE);
        let span = if need <= left {
            left
        } else {
            left.saturating_add(PAGE)
        };
        let span = if span < room { span } else { room };
        match span.checked_sub(need) {
            Some(past) => end.checked_add(past),
            None => None,
        }
    }

    // Wherever a text lies in its page and its values end, what is kept lies past them, within the
    // text and in one page, which is that of the next value where that page has the room.
    #[cfg(feature = "config-document")]
    const _: () = {
        assert!(KEPT_BYTES <= PAGE);
        let mut text = PAGE;
        while text < 2 * PAGE {
            let mut end = 0;
            while end < 2 * PAGE {
                let mut need = 1;
                while need <= KEPT_BYTES {
                    if let Some(at) = kept_at(text, end, need) {
                        assert!(at >= end && at + need <= caps::CONFIG_TEXT_BYTES);
                        let (next, first) = ((text + end) / PAGE, (text + at) / PAGE);
                        let fits = PAGE - (text + end) % PAGE >= need;
                        let whole = end + 2 * PAGE <= caps::CONFIG_TEXT_BYTES;
                        assert!(!fits || first == next);
                        assert!(!whole || first == (text + at + need - 1) / PAGE);
                    } else {
                        assert!(end + need > caps::CONFIG_TEXT_BYTES);
                    }
                    need += 341;
                }
                end += 409;
            }
            text += 136;
        }
    };

    /// The address in a table's text that a document is kept at, 0 for none: the table is a slot of
    /// the pool of configs, which stays as its config left it until the next one takes it.
    ///
    /// Only the config in a slot reads this for that slot, writes a place in it here and takes it
    /// out before it writes over what is kept. A slot passes from one config to the next through
    /// the pools' lock, so a config that finds a place of its own here finds what the last of them
    /// to write it kept, and no order of its own is needed.
    #[cfg(feature = "config-document")]
    static KEPT: AtomicUsize = AtomicUsize::new(0);

    /// No table keeps a document any longer: what the pools' owner says before their memory goes.
    #[cfg(feature = "config-document")]
    pub(crate) fn forget_kept_document() {
        KEPT.store(0, Ordering::Relaxed);
    }

    /// The numbered keys of a config and their values, each value NUL-terminated in one text.
    ///
    /// The terminator is stored rather than appended per read because [`super::zp_config_get`]
    /// hands the C side a `const char *` into this text: zenoh-pico's contract is a borrow of the
    /// config, not a rendered copy, and a borrow is a C string only if the stored bytes are one.
    /// An insert writes its value after the last one and the value it replaces is left dead, as
    /// zenoh-pico frees the value it replaces. No held value is ever moved: zenoh-pico's borrow of
    /// one key stays valid across inserts of others, and a C caller may hold it that long. The
    /// cost is that dead text is not taken back while the config lives; an insert that finds the
    /// text after the last value short is refused. In a build that reads certificate material a
    /// value can be a private key or a pre-shared one, so the text a value replaced lay in is wiped
    /// with zeros, as every value's is when the config is dropped, and a copy takes the values
    /// alone.
    ///
    /// Only what the table holds is ever written: the rows before `held` and the text before
    /// `end`. The rest of either is left as the place held it, so making a config costs the
    /// writes of its values and not of its bounds, and of a fresh place only the pages its values
    /// reach become resident. The bounds are a build's values (a host's text bound is many times
    /// the few endpoints an open's config holds), and zenoh-pico's config takes no more than
    /// its values either.
    ///
    /// A key is held in one row, which an insert of the key writes the new value in, or, for a key
    /// whose every value is kept ([`Self::push`]), in a row for each value. The rows of a bucket are a
    /// list from the one whose value was inserted last back, as zenoh-pico's map keeps each: a key is
    /// looked up from its bucket's head, and a row stays where it is as others come and go.
    ///
    /// The invariant [`Self::get`] reads by: `held` and `end` are never past their storage, the
    /// rows before `held` and the bytes of the text before `end` are written, a head of a bucket and
    /// the row before a held one name a held row or none, and the bytes each
    /// held row spans before its terminator are those of the `&str` the last write of that row
    /// copied there. An insert takes its value as a `&str` and writes only past every value held,
    /// an empty table holds no row and a copy writes what its source holds, so a value is read back
    /// as the text it was written as, with no second check of its bytes.
    ///
    /// Laid in the order of its fields (`repr(C)`), the counts and the buckets first, the rows
    /// after them and the text last: what a config's first values write lies together at its front, so a config
    /// taken from a fresh slot holds the pages its values reach and no page of its far end.
    #[repr(C)]
    pub(crate) struct ConfigEntries {
        filled: Filled,
        heads: Heads,
        /// The rows held, the first `held` of the rows, in no order of their own.
        rows: [MaybeUninit<Row>; caps::CONFIG_ENTRIES],
        /// The values' places, from the start up to `end`. A cell, as the C side holds a value
        /// it was lent across inserts of other keys: a pointer taken of shared bytes outside a
        /// cell is one the next insert's `&mut self` leaves no longer valid.
        text: UnsafeCell<[MaybeUninit<u8>; caps::CONFIG_TEXT_BYTES]>,
    }

    // SAFETY: the text is written only through `&mut self`, so a config shared between threads
    // reads it as plain bytes; the cell is there for the borrow the C side holds, not for writes
    // through `&self`.
    unsafe impl Sync for ConfigEntries {}

    impl Default for ConfigEntries {
        fn default() -> Self {
            Self {
                filled: Filled::NONE,
                heads: Heads::NONE,
                rows: [const { MaybeUninit::uninit() }; caps::CONFIG_ENTRIES],
                text: UnsafeCell::new([const { MaybeUninit::uninit() }; caps::CONFIG_TEXT_BYTES]),
            }
        }
    }

    impl Clone for ConfigEntries {
        fn clone(&self) -> Self {
            let mut copy = MaybeUninit::<Self>::uninit();
            // SAFETY: `copy` is a place for one table that holds none, and `write_copy` writes
            // its counts and what they say is written; the rest of it is `MaybeUninit`.
            unsafe {
                self.write_copy(copy.as_mut_ptr());
                copy.assume_init()
            }
        }
    }

    #[cfg(any(
        feature = "transport-link-tls",
        feature = "transport-link-quic",
        feature = "tls-mbedtls"
    ))]
    impl Drop for ConfigEntries {
        fn drop(&mut self) {
            self.wipe(0, self.end());
        }
    }

    impl ConfigEntries {
        /// Writes an empty table at `at` in place: that it holds no key, and none of its rows or text,
        /// which hold nothing until an insert writes them.
        ///
        /// # Safety
        /// `at` is a place for a `ConfigEntries` that holds none.
        pub(super) unsafe fn write_empty(at: *mut Self) {
            addr_of_mut!((*at).filled).write(Filled::NONE);
            addr_of_mut!((*at).heads).write(Heads::NONE);
        }

        /// Writes a copy of `self` at `at` in place: the rows and the text `self` holds, and
        /// none of the storage past them.
        ///
        /// # Safety
        /// As [`Self::write_empty`].
        pub(super) unsafe fn write_copy(&self, at: *mut Self) {
            // No copy reaches further than its source.
            #[cfg(feature = "config-document")]
            Self::text_reaches(at, self.end());
            let rows = self.held_rows();
            let rows_at = addr_of_mut!((*at).rows).cast::<Row>();
            let text_at = addr_of_mut!((*at).text).cast::<u8>();
            #[cfg(not(any(
                feature = "transport-link-tls",
                feature = "transport-link-quic",
                feature = "tls-mbedtls"
            )))]
            let end = {
                let text = self.written_text();
                rows_at.copy_from_nonoverlapping(rows.as_ptr(), rows.len());
                text_at.copy_from_nonoverlapping(text.as_ptr(), text.len());
                text.len()
            };
            // The values lie apart in the source's text, so together they reach no further than it.
            #[cfg(any(
                feature = "transport-link-tls",
                feature = "transport-link-quic",
                feature = "tls-mbedtls"
            ))]
            let end = {
                let mut end = 0usize;
                for (index, row) in rows.iter().enumerate() {
                    let value = self.row_bytes(row).unwrap_or(&[]);
                    text_at
                        .add(end)
                        .copy_from_nonoverlapping(value.as_ptr(), value.len());
                    rows_at
                        .add(index)
                        .write(Row::of(row.key(), end, value.len(), row.before()));
                    end = end.saturating_add(value.len());
                }
                end
            };
            addr_of_mut!((*at).heads).write(self.heads);
            addr_of_mut!((*at).filled).write(Filled::of(rows.len(), end));
        }

        /// Overwrites the `len` bytes of the text at `start`, which hold no value any more.
        #[cfg(any(
            feature = "transport-link-tls",
            feature = "transport-link-quic",
            feature = "tls-mbedtls"
        ))]
        fn wipe(&mut self, start: usize, len: usize) {
            if let Some(room) = self
                .text
                .get_mut()
                .get_mut(start..)
                .and_then(|rest| rest.get_mut(..len))
            {
                wz_platform::secret_bytes::wipe_room(room);
            }
        }

        /// The values of the table at `at` are to be written up to `end`, over a document kept
        /// there where they reach it.
        #[cfg(feature = "config-document")]
        #[inline(always)]
        fn text_reaches(at: *const Self, end: usize) {
            if Self::kept_from(at).is_some_and(|from| from < end) {
                // Another table named between the two is one the process then reads again.
                forget_kept_document();
            }
        }

        /// Where the text of the table at `at` lies.
        #[cfg(feature = "config-document")]
        #[inline(always)]
        fn text_at(at: *const Self) -> usize {
            at.addr().wrapping_add(core::mem::offset_of!(Self, text))
        }

        /// Where in the text of the table at `at` the process keeps a document: `None` where it
        /// keeps none there.
        #[cfg(feature = "config-document")]
        #[inline(always)]
        fn kept_from(at: *const Self) -> Option<usize> {
            let from = KEPT.load(Ordering::Relaxed).wrapping_sub(Self::text_at(at));
            (from < caps::CONFIG_TEXT_BYTES).then_some(from)
        }

        /// Keep `document` with `value` and `numbers`, what its reader has to know of it, for the
        /// next config of this one's place ([`Self::kept_document`]), in place of the one the
        /// process kept, where [`kept_at`] says. Nothing is kept by a table in no slot of the pools,
        /// whose place no next config takes, or of a document that finds no room.
        #[cfg(feature = "config-document")]
        pub(crate) fn keep_document<T: Copy + Send + Sync + 'static>(
            &mut self,
            document: &[u8],
            value: &T,
            numbers: impl Iterator<Item = usize> + Clone,
        ) {
            let place = core::ptr::NonNull::from(&*self).cast();
            let text = Self::text_at(self);
            let need = kept_text::text_bytes::<T>(document.len(), numbers.clone().count());
            let need = need.filter(|need| *need <= KEPT_BYTES);
            let Some(from) = need.and_then(|need| kept_at(text, self.end(), need)) else {
                return;
            };
            if !crate::process_pool::lies_in_pools(place) {
                return;
            }
            // What is written lies past the values, so all of the text is let go of.
            Self::text_reaches(self, caps::CONFIG_TEXT_BYTES);
            let room = self.text.get_mut().get_mut(from..).unwrap_or_default();
            if kept_text::keep_text(room, document, value, numbers).is_some() {
                KEPT.store(text.wrapping_add(from), Ordering::Relaxed);
            }
        }

        /// Whether the process keeps a document with this table's place ([`Self::keep_document`]).
        #[cfg(feature = "config-document")]
        #[inline(always)]
        pub(crate) fn keeps_a_document(&self) -> bool {
            Self::kept_from(self).is_some()
        }

        /// What was kept of `document` with this table's place ([`Self::keep_document`]), by this
        /// config or one before it: `None` where the process keeps no document there, or another.
        #[cfg(feature = "config-document")]
        pub(crate) fn kept_document<T: Copy + Send + Sync + 'static>(
            &self,
            document: &[u8],
        ) -> Option<(T, impl Iterator<Item = usize> + '_)> {
            let room = self.text_read().get(Self::kept_from(self)?..)?;
            // SAFETY: `KEPT` names this place, so the last `keep_text` of these bytes answered
            // `Some`, and no value was written over them since ([`Self::text_reaches`]) nor were
            // the pools given up, whose slots nothing but a config of theirs writes past the links
            // of a free one.
            unsafe { kept_text::text_kept(room, document) }
        }

        /// How many rows are held.
        const fn held(&self) -> usize {
            (self.filled.0 & 0xFF) as usize
        }

        /// Where the text the values held lie in ends.
        const fn end(&self) -> usize {
            (self.filled.0 >> 8) as usize
        }

        /// The rows held.
        fn held_rows(&self) -> &[Row] {
            let rows = self.rows.get(..self.held()).unwrap_or(&[]);
            // SAFETY: the rows before `held` are written (the invariant of the table), and a
            // `MaybeUninit<Row>` is laid out as a `Row`.
            unsafe { core::slice::from_raw_parts(rows.as_ptr().cast::<Row>(), rows.len()) }
        }

        /// The text's storage, read.
        fn text_read(&self) -> &[MaybeUninit<u8>; caps::CONFIG_TEXT_BYTES] {
            // SAFETY: every write of the text takes `&mut self`, so none runs while `&self` lives.
            unsafe { &*self.text.get() }
        }

        /// The text the values held lie in, dead text among it.
        fn written_text(&self) -> &[u8] {
            let text = self.text_read().get(..self.end()).unwrap_or(&[]);
            // SAFETY: the bytes before `end` are written (the invariant of the table), and a
            // `MaybeUninit<u8>` is laid out as a `u8`.
            unsafe { core::slice::from_raw_parts(text.as_ptr().cast::<u8>(), text.len()) }
        }

        /// The row numbered `at`, the first numbered 1; `None` for 0, which a head or a row names no
        /// row by.
        fn row(&self, at: u8) -> Option<&Row> {
            // SAFETY: a number a head or a held row names is a held row's, which is written (the
            // invariant of the table), and no other number is asked for but 0, which is past every
            // row here.
            self.rows
                .get(usize::from(at).wrapping_sub(1))
                .map(|row| unsafe { row.assume_init_ref() })
        }

        /// The number of the row `key` holds its last value in, 0 where it holds none: the one
        /// lookup of a key, which its read, its walk and its insert all take.
        fn last_of(&self, key: u8) -> u8 {
            let mut at = self.heads.of(key);
            while let Some(row) = self.row(at) {
                if row.key() == key {
                    break;
                }
                at = row.before();
            }
            at
        }

        /// The rows `key` holds a value in, the one held last first.
        fn rows_of(&self, key: u8) -> impl Iterator<Item = &Row> + Clone + '_ {
            Chain {
                entries: self,
                at: self.last_of(key),
            }
            .filter(move |row| row.key() == key)
        }

        /// The key of each value held, in the order the rows were taken: once a value.
        #[cfg(feature = "log-sink")]
        pub(crate) fn keys(&self) -> impl Iterator<Item = u8> + Clone + '_ {
            self.held_rows().iter().map(|row| row.key())
        }

        /// Whether a value is held under a key of `FIRST..=LAST`.
        pub(crate) fn holds_any<const FIRST: u8, const LAST: u8>(&self) -> bool {
            self.held_rows()
                .iter()
                .any(|row| (FIRST..=LAST).contains(&row.key()))
        }

        /// The bytes `row` spans, its terminator last.
        fn row_bytes(&self, row: &Row) -> Option<&[u8]> {
            self.written_text().get(row.start()..)?.get(..row.len())
        }

        /// The value `row` holds, without its terminator.
        fn row_value(&self, row: &Row) -> Option<&str> {
            let (_terminator, value) = self.row_bytes(row)?.split_last()?;
            // SAFETY: `value` is the bytes `row` spans before its terminator, which are those of
            // the `&str` the last write of the row copied there (the invariant of
            // `ConfigEntries`, kept by every write of this module).
            Some(unsafe { core::str::from_utf8_unchecked(value) })
        }

        /// The value of `key`, without its terminator, which lies after it in the text: the last one
        /// pushed of a key whose values are pushed, as zenoh-pico's map hands the value it pushed
        /// last (`vendor/zenoh-pico/src/collections/list.c` @ `lst->_next = xs;`, which
        /// `_z_hashmap_get` finds first).
        // Out of line: an open reads several keys, and each read inlined carried the search of
        // the rows and the read of a row's value of its own.
        #[inline(never)]
        pub(crate) fn get(&self, key: u8) -> Option<&str> {
            self.row_value(self.row(self.last_of(key))?)
        }

        /// The values held under `key`, the one held last first, as zenoh-pico's map hands them. Its
        /// read of every value of a key answers the rest of the key's bucket with them
        /// (`vendor/zenoh-pico/src/collections/hashmap.c` @
        /// `return _z_list_find(map->_vals[idx], map->_f_equals, &e);`), so a value of another key
        /// is an endpoint to its open; none is here (`z_open 0 scene-a-key-of-the-listen-keys-bucket`).
        pub(super) fn values(&self, key: u8) -> impl Iterator<Item = &str> + Clone + '_ {
            self.rows_of(key).filter_map(|row| self.row_value(row))
        }

        /// The value of `key` as the C string [`super::zp_config_get`] lends.
        pub(super) fn c_str(&self, key: u8) -> Option<*const c_char> {
            // The borrow is taken of the text's cell, at the offset of the value found, and not of
            // the shared slice the value is read as, which the next insert leaves no longer valid.
            let text = self.text.get().cast::<u8>().cast_const();
            self.get(key).map(|value| {
                text.wrapping_add(value.as_ptr().addr().wrapping_sub(text.addr()))
                    .cast::<c_char>()
            })
        }

        /// Keeps `value` under `key` in place of the value the key held last, or
        /// `Z_ERR_CONFIG_FAILED_INSERT` when a new key finds no row or the value no room, the
        /// table then as it was.
        pub(crate) fn insert(&mut self, key: u8, value: &str) -> ZResult {
            self.write(self.last_of(key), key, value)
        }

        /// Keeps `value` under `key` beside every value the key holds, in a row of its own, or
        /// `Z_ERR_CONFIG_FAILED_INSERT` when no row or no room is left for it, the table then as
        /// it was.
        pub(crate) fn push(&mut self, key: u8, value: &str) -> ZResult {
            self.write(0, key, value)
        }

        /// Writes `value` under `key`: in the row numbered `replaced`, a held one of the key's, or in
        /// one past those held, at the head of the key's bucket, where that is 0.
        // Out of line: the door's insert takes a replacing write or a pushing one, and each
        // inlined carried every refusal and the copy of its own.
        #[inline(never)]
        fn write(&mut self, replaced: u8, key: u8, value: &str) -> ZResult {
            // Every refusal is taken before anything is written, so a refused insert leaves the
            // table as it was; each index is read checked, so no refusal of the config's is a
            // panic.
            let Some(need) = value.len().checked_add(1) else {
                return Z_ERR_CONFIG_FAILED_INSERT;
            };
            let at = match replaced {
                0 => self.held().saturating_add(1),
                held => usize::from(held),
            };
            if at > self.rows.len() {
                return Z_ERR_CONFIG_FAILED_INSERT;
            }
            // The value goes past every value held: the place is none when the text after the last
            // value is short for it, and the insert is refused.
            let start = self.end();
            #[cfg(feature = "config-document")]
            Self::text_reaches(self, start.saturating_add(need));
            let Some(place) = self
                .text
                .get_mut()
                .get_mut(start..)
                .and_then(|rest| rest.get_mut(..need))
            else {
                return Z_ERR_CONFIG_FAILED_INSERT;
            };
            if let Some((terminator, body)) = place.split_last_mut() {
                for (byte, &value) in body.iter_mut().zip(value.as_bytes()) {
                    *byte = MaybeUninit::new(value);
                }
                *terminator = MaybeUninit::new(0);
            }
            match self.row(replaced).copied() {
                // Wiped after the value was written, which may be a borrow of this one.
                Some(row) => {
                    self.wipe_row(row);
                    self.set_row(replaced, Row::of(key, start, need, row.before()));
                }
                None => self.link(at as u8, 0, key, start, need),
            }
            self.filled = Filled::of(self.held().max(at), start.saturating_add(need));
            Z_OK
        }

        /// Writes the row numbered `at`, of `len` bytes of text at `start`, into the bucket of `key`:
        /// at its head where `after` is 0, and otherwise read just after the row `after`.
        fn link(&mut self, at: u8, after: u8, key: u8, start: usize, len: usize) {
            let before = self
                .row(after)
                .map_or(self.heads.of(key), |row| row.before());
            self.set_row(at, Row::of(key, start, len, before));
            self.name_after(after, key, at);
        }

        /// Wipes the text of `row`, whose value is held no more, in a build that reads certificate
        /// material.
        fn wipe_row(&mut self, row: Row) {
            #[cfg(any(
                feature = "transport-link-tls",
                feature = "transport-link-quic",
                feature = "tls-mbedtls"
            ))]
            self.wipe(row.start(), row.len());
            let _ = row;
        }

        /// Takes the held row numbered `at` out of its bucket and wipes its text
        /// ([`Self::wipe_row`]). The row stays written, for its owner to write again.
        #[cfg(feature = "config-document")]
        fn unlink(&mut self, at: u8) {
            if let Some(&row) = self.row(at) {
                self.wipe_row(row);
                self.name_instead(row.key(), at, row.before());
            }
        }

        /// Makes `to` what the bucket of `key` reads where it read the row `at`: after the row that
        /// names `at` as the row before it, or first where the bucket's head is `at`.
        // Out of line: a value taken out asks it of its own row and of the one moved into its place.
        #[cfg(feature = "config-document")]
        #[inline(never)]
        fn name_instead(&mut self, key: u8, at: u8, to: u8) {
            let (mut after, mut next) = (0, self.heads.of(key));
            while next != at {
                let Some(row) = self.row(next) else { break };
                (after, next) = (next, row.before());
            }
            self.name_after(after, key, to);
        }

        /// Makes `at` the row read after the row `after` of the bucket of `key`, its head where
        /// `after` is 0.
        fn name_after(&mut self, after: u8, key: u8, at: u8) {
            match self.row(after) {
                Some(row) => self.set_row(after, row.with_before(at)),
                None => self.heads.set(key, at),
            }
        }

        /// Writes the row numbered `at`.
        fn set_row(&mut self, at: u8, row: Row) {
            if let Some(slot) = self.rows.get_mut(usize::from(at).wrapping_sub(1)) {
                *slot = MaybeUninit::new(row);
            }
        }

        /// Keeps the values `values` names under their keys, all of them or none. Each key named
        /// there takes, in place of every value it holds, the values named with it, one row each,
        /// held after every other row so that the first named is read first ([`Self::values`] reads
        /// the row held last first, as zenoh-pico's open reads a pushed key's value pushed last
        /// first). A key whose values are those it holds, in that order, is not written again, so
        /// it takes no text and the place a borrow of it reads stays.
        /// `Z_ERR_CONFIG_FAILED_INSERT`, the table as it was, when the rows or the text have no
        /// room for the values, a value holds a NUL, which no C string the config lends carries,
        /// or a value's writer fails.
        ///
        /// The values are measured, then written past every value held, and only then placed in
        /// rows, so a refusal at any step writes no row. The text past `end` holds no value, which
        /// is why the second step may write there and leave it on a refusal. The bytes come only
        /// through `write_str` of whole `&str` pieces, so a value's place holds the bytes of a
        /// `&str`, the invariant [`Self::get`] reads by.
        // One body for every caller, which hands its values as [`KeyedValues`]: each kind of walk had a
        // body of its own compiled.
        #[cfg(feature = "config-document")]
        #[inline(never)]
        pub(crate) fn insert_each(&mut self, values: &dyn KeyedValues) -> ZResult {
            use core::fmt::Error;
            // The keys written, by their number, decided before any row moves.
            let (mut met, mut writes) = (KeyNumbers::default(), KeyNumbers::default());
            let (mut need, mut rows) = (0usize, self.held());
            let planned = values.each(&mut |key, _| {
                if !met.add(key) {
                    return Ok(());
                }
                let Some(plan) = self.planned(key, values)? else {
                    return Ok(());
                };
                need = need.checked_add(plan.bytes).ok_or(Error)?;
                let kept = rows.checked_sub(plan.held).ok_or(Error)?;
                rows = kept.saturating_add(plan.count);
                writes.add(key);
                Ok(())
            });
            let text_fits = self
                .end()
                .checked_add(need)
                .is_some_and(|end| end <= caps::CONFIG_TEXT_BYTES);
            if planned.is_err() || rows > self.rows.len() || !text_fits {
                return Z_ERR_CONFIG_FAILED_INSERT;
            }
            // The text, past every value held, each value and its terminator in the order named.
            let mut cursor = self.end();
            Self::text_reaches(self, cursor.saturating_add(need));
            let written = values.each(&mut |key, value| {
                if !writes.has(key) {
                    return Ok(());
                }
                let room = self.text.get_mut().get_mut(cursor..).ok_or(Error)?;
                let mut sink = Place { room, len: 0 };
                value.write_text(&mut sink)?;
                let (terminator, _) = sink
                    .room
                    .get_mut(sink.len..)
                    .and_then(<[_]>::split_first_mut)
                    .ok_or(Error)?;
                *terminator = MaybeUninit::new(0);
                cursor = cursor.saturating_add(sink.len).saturating_add(1);
                Ok(())
            });
            // A writer that wrote other pieces than it measured is refused before a row moves.
            if written.is_err() || self.end().checked_add(need) != Some(cursor) {
                return self.refused_past_the_values(need);
            }
            // The rows: every row of a key written goes, and each key's values take its bucket's head
            // in the order they are named. Neither walk refuses a value.
            let _ = values.each(&mut |key, _| {
                while writes.has(key) && self.take(key) {}
                Ok(())
            });
            let (mut start, written_to) = (self.end(), cursor);
            let _ = values.each(&mut |key, _| {
                if !writes.has(key) {
                    return Ok(());
                }
                let len = self.terminated_len(start, written_to);
                // Read just after the key's value placed before it, which with those before that one is
                // all its bucket holds of the key.
                let mut after = self.last_of(key);
                while let Some(before) = self.row(after).map(|row| row.before()) {
                    if self.row(before).is_none_or(|row| row.key() != key) {
                        break;
                    }
                    after = before;
                }
                let at = self.held().saturating_add(1);
                self.link(at as u8, after, key, start, len);
                start = start.saturating_add(len);
                self.filled = Filled::of(at, cursor);
                Ok(())
            });
            self.filled = Filled::of(self.held(), cursor);
            Z_OK
        }

        /// Takes out the row `key` holds its last value in, the last held row moved into its place;
        /// `false` where it holds none.
        #[cfg(feature = "config-document")]
        fn take(&mut self, key: u8) -> bool {
            let at = self.last_of(key);
            if at == 0 {
                return false;
            }
            self.unlink(at);
            let last = self.held() as u8;
            if let Some(&moved) = self.row(last).filter(|_| last != at) {
                self.name_instead(moved.key(), last, at);
                self.set_row(at, moved);
            }
            self.filled = Filled::of(self.held().saturating_sub(1), self.end());
            true
        }

        /// The refusal of [`Self::insert_each`] once it began to write `need` bytes of text past the
        /// values held: what it wrote is no value's.
        #[cfg(feature = "config-document")]
        fn refused_past_the_values(&mut self, need: usize) -> ZResult {
            #[cfg(any(
                feature = "transport-link-tls",
                feature = "transport-link-quic",
                feature = "tls-mbedtls"
            ))]
            self.wipe(self.end(), need);
            let _ = need;
            Z_ERR_CONFIG_FAILED_INSERT
        }

        /// The bytes of the value written at `start` with its terminator, the text before `to`
        /// written by [`Self::insert_each`]'s second step.
        #[cfg(feature = "config-document")]
        fn terminated_len(&self, start: usize, to: usize) -> usize {
            let text = self.text_read().get(start..to).unwrap_or(&[]);
            // SAFETY: the bytes between the end of the values held and `to` were written by the
            // step that wrote every value of the call, and a `MaybeUninit<u8>` is laid out as a
            // `u8`.
            let text =
                unsafe { core::slice::from_raw_parts(text.as_ptr().cast::<u8>(), text.len()) };
            text.iter()
                .position(|&byte| byte == 0)
                .map_or(text.len(), |nul| nul.saturating_add(1))
        }

        /// What writing the values `values` names for `key` takes, `None` when the key holds
        /// those values already, in the order the open reads them, or `Err` for a value whose
        /// writer fails or that holds a NUL.
        #[cfg(feature = "config-document")]
        fn planned(
            &self,
            key: u8,
            values: &dyn KeyedValues,
        ) -> Result<Option<Plan>, core::fmt::Error> {
            let held_rows = self.rows_of(key);
            let mut held_values = held_rows
                .clone()
                .map(|row| self.row_value(row).map(str::as_bytes));
            let mut plan = Plan {
                bytes: 0,
                count: 0,
                held: held_rows.count(),
            };
            let mut same = true;
            values.each(&mut |named, value| {
                if named != key {
                    return Ok(());
                }
                let held = held_values.next().flatten();
                let mut measure = Measure {
                    held,
                    len: 0,
                    same: held.is_some(),
                };
                value.write_text(&mut measure)?;
                same = same && measure.same && held.map(<[u8]>::len) == Some(measure.len);
                plan.bytes = measure
                    .len
                    .checked_add(1)
                    .and_then(|place| plan.bytes.checked_add(place))
                    .ok_or(core::fmt::Error)?;
                plan.count = plan.count.saturating_add(1);
                Ok(())
            })?;
            let same = same && held_values.next().is_none();
            Ok((!same).then_some(plan))
        }
    }

    /// What writing one key's values takes: the bytes of their text with terminators, their
    /// rows, and the rows the key holds now, which they replace.
    #[cfg(feature = "config-document")]
    struct Plan {
        bytes: usize,
        count: usize,
        held: usize,
    }

    /// A set of key numbers. Not the policy value `KeySet`, which names a closed set of key
    /// expressions.
    #[cfg(feature = "config-document")]
    #[derive(Default)]
    pub(super) struct KeyNumbers([u64; 4]);

    #[cfg(feature = "config-document")]
    impl KeyNumbers {
        /// Puts `key` in the set; `false` where it was in it.
        pub(super) fn add(&mut self, key: u8) -> bool {
            let added = !self.has(key);
            if let Some(word) = self.0.get_mut(usize::from(key / 64)) {
                *word |= 1u64 << (key % 64);
            }
            added
        }

        fn has(&self, key: u8) -> bool {
            self.0
                .get(usize::from(key / 64))
                .is_some_and(|word| word & (1u64 << (key % 64)) != 0)
        }
    }

    /// The values [`ConfigEntries::insert_each`] keeps, each with its key. They are walked more than
    /// once, the same each time.
    #[cfg(feature = "config-document")]
    pub(crate) trait KeyedValues {
        /// Hands each to `take`, in order; one it refuses ends the walk with that refusal.
        fn each(
            &self,
            take: &mut dyn FnMut(u8, &dyn ValueText) -> core::fmt::Result,
        ) -> core::fmt::Result;
    }

    #[cfg(feature = "config-document")]
    impl<V: ValueText, I: Iterator<Item = (u8, V)> + Clone> KeyedValues for I {
        fn each(
            &self,
            take: &mut dyn FnMut(u8, &dyn ValueText) -> core::fmt::Result,
        ) -> core::fmt::Result {
            self.clone().try_for_each(|(key, value)| take(key, &value))
        }
    }

    /// A value [`ConfigEntries::insert_each`] writes from pieces of text. It is written more than
    /// once, and writes the same pieces each time.
    #[cfg(feature = "config-document")]
    pub(crate) trait ValueText {
        /// Writes the value's pieces to `out`.
        fn write_text(&self, out: &mut dyn core::fmt::Write) -> core::fmt::Result;
    }

    #[cfg(feature = "config-document")]
    impl<T: ValueText + ?Sized> ValueText for &T {
        fn write_text(&self, out: &mut dyn core::fmt::Write) -> core::fmt::Result {
            (**self).write_text(out)
        }
    }

    /// A value the program hands whole: the listen key's, which takes the place of every listen
    /// value a document wrote (`ConfigState::insert`).
    #[cfg(feature = "listen-set")]
    impl ValueText for str {
        fn write_text(&self, out: &mut dyn core::fmt::Write) -> core::fmt::Result {
            out.write_str(self)
        }
    }

    /// The length of the bytes a value writes, whether they are those its key holds, and a
    /// refusal of a NUL.
    #[cfg(feature = "config-document")]
    struct Measure<'h> {
        held: Option<&'h [u8]>,
        len: usize,
        same: bool,
    }

    #[cfg(feature = "config-document")]
    impl core::fmt::Write for Measure<'_> {
        fn write_str(&mut self, text: &str) -> core::fmt::Result {
            if text.as_bytes().contains(&0) {
                return Err(core::fmt::Error);
            }
            let end = self.len.checked_add(text.len()).ok_or(core::fmt::Error)?;
            self.same = self.same
                && self.held.and_then(|held| held.get(self.len..end)) == Some(text.as_bytes());
            self.len = end;
            Ok(())
        }
    }

    /// The place of one value in the config's text, written from its first byte; a NUL is
    /// refused as [`Measure`] refuses one.
    #[cfg(feature = "config-document")]
    struct Place<'p> {
        room: &'p mut [MaybeUninit<u8>],
        len: usize,
    }

    #[cfg(feature = "config-document")]
    impl core::fmt::Write for Place<'_> {
        fn write_str(&mut self, text: &str) -> core::fmt::Result {
            if text.as_bytes().contains(&0) {
                return Err(core::fmt::Error);
            }
            let end = self.len.checked_add(text.len()).ok_or(core::fmt::Error)?;
            let room = self.room.get_mut(self.len..end).ok_or(core::fmt::Error)?;
            for (slot, &byte) in room.iter_mut().zip(text.as_bytes()) {
                *slot = MaybeUninit::new(byte);
            }
            self.len = end;
            Ok(())
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;
        use crate::prelude::*;
        use crate::result::Z_OK;

        /// The counts lie first, the rows after them and the text last, so the bytes a config's
        /// first values write lie at its front. Turned red by a field order the compiler chooses,
        /// or by the text laid before the rows.
        #[test]
        fn the_counts_and_the_rows_lie_before_the_text() {
            use core::mem::{offset_of, size_of};
            assert_eq!(offset_of!(ConfigEntries, filled), 0);
            assert!(offset_of!(ConfigEntries, heads) < offset_of!(ConfigEntries, rows));
            assert!(offset_of!(ConfigEntries, rows) < offset_of!(ConfigEntries, text));
            let past_text = offset_of!(ConfigEntries, text) + caps::CONFIG_TEXT_BYTES;
            assert!(
                size_of::<ConfigEntries>() - past_text < core::mem::align_of::<ConfigEntries>()
            );
        }

        /// A place for a table whose every byte is `fill`, which no write of the table's leaves.
        fn place_filled(fill: u8) -> Box<MaybeUninit<ConfigEntries>> {
            let mut place = Box::new(MaybeUninit::<ConfigEntries>::uninit());
            // SAFETY: the place is a live allocation of one table's size.
            unsafe {
                place
                    .as_mut_ptr()
                    .cast::<u8>()
                    .write_bytes(fill, core::mem::size_of::<ConfigEntries>())
            };
            place
        }

        /// The bytes of the rows past the first `held` and of the text past the first `end` of
        /// the table at `at`, the storage it holds nothing in.
        ///
        /// # Safety
        /// `at` is a live table whose bytes past those counts were written as bytes.
        unsafe fn unwritten(
            at: *const ConfigEntries,
            held: usize,
            end: usize,
        ) -> (Vec<u8>, Vec<u8>) {
            let row = core::mem::size_of::<Row>();
            let rows = core::ptr::addr_of!((*at).rows).cast::<u8>().add(held * row);
            let text = core::ptr::addr_of!((*at).text).cast::<u8>().add(end);
            (
                core::slice::from_raw_parts(rows, (caps::CONFIG_ENTRIES - held) * row).to_vec(),
                core::slice::from_raw_parts(text, caps::CONFIG_TEXT_BYTES - end).to_vec(),
            )
        }

        /// An empty table writes its counts and none of its rows or text, and an insert writes its
        /// row and its value and nothing past them: the storage a config has not taken yet reads
        /// as its place held it. Turned red by an empty table that writes its storage whole, as
        /// a zeroed text or rows did, at the text's bound on every config made.
        #[test]
        fn an_empty_table_and_an_insert_write_nothing_past_what_is_held() {
            const UNTOUCHED: u8 = 0xA5;
            let mut place = place_filled(UNTOUCHED);
            let at = place.as_mut_ptr();
            // SAFETY: a place for one table that holds none.
            unsafe { ConfigEntries::write_empty(at) };
            {
                // SAFETY: `write_empty` left a table there, borrowed nowhere else.
                let entries = unsafe { &mut *at };
                assert_eq!(entries.get(1), None);
                assert_eq!(entries.insert(1, "client"), Z_OK);
                assert_eq!(entries.get(1), Some("client"));
            }
            // SAFETY: a live table, its bytes past one row and the value's seven written as bytes
            // by `place_filled` and by nothing since, if no write of the table's reached them.
            let (rows, text) = unsafe { unwritten(at, 1, "client".len() + 1) };
            assert_eq!(text.len(), caps::CONFIG_TEXT_BYTES - 7);
            assert!(rows.iter().all(|&byte| byte == UNTOUCHED), "rows written");
            assert!(text.iter().all(|&byte| byte == UNTOUCHED), "text written");
        }

        /// The bytes of the text of the table at `at` before `to`.
        ///
        /// # Safety
        /// `at` is a place whose every byte was written, borrowed by nothing.
        #[cfg(any(
            feature = "transport-link-tls",
            feature = "transport-link-quic",
            feature = "tls-mbedtls"
        ))]
        unsafe fn text_at<'a>(at: *const ConfigEntries, to: usize) -> &'a [u8] {
            let text = at
                .cast::<u8>()
                .add(core::mem::offset_of!(ConfigEntries, text));
            core::slice::from_raw_parts(text, to)
        }

        /// A value replaced is overwritten where it lay, by an insert and by a document's write, a
        /// copy holds none of it, and a config dropped in its place leaves no value there: the
        /// place is this test's own, so it reads no memory given back. Turned red by a write that
        /// leaves the replaced text (`write`, `insert_each`), a copy of the whole text
        /// (`write_copy`) or a table with no `Drop`.
        #[cfg(any(
            feature = "transport-link-tls",
            feature = "transport-link-quic",
            feature = "tls-mbedtls"
        ))]
        #[test]
        fn a_replaced_or_dropped_value_leaves_no_byte() {
            const SECRET: &str = "0badc0de";
            let holds = |text: &[u8]| {
                text.windows(SECRET.len())
                    .any(|bytes| bytes == SECRET.as_bytes())
            };
            let mut place = place_filled(0xA5);
            let at = place.as_mut_ptr();
            // SAFETY: a place for one table that holds none; the table is dropped once, below,
            // and the place's bytes are all written.
            unsafe {
                ConfigEntries::write_empty(at);
                assert_eq!((*at).insert(1, SECRET), Z_OK);
                assert_eq!((*at).insert(2, "kept"), Z_OK);
                assert!(holds(text_at(at, 64)), "CONTROL: it lies in the text");
                assert_eq!((*at).insert(1, "other"), Z_OK);
                assert!(!holds(text_at(at, 64)), "replaced");
                assert_eq!((*at).get(1), Some("other"));
                assert_eq!((*at).get(2), Some("kept"));

                assert_eq!((*at).insert(1, SECRET), Z_OK);
                let mut copied = place_filled(0xA5);
                let copy = copied.as_mut_ptr();
                (*at).write_copy(copy);
                assert_eq!((*copy).get(1), Some(SECRET));
                assert_eq!((*copy).get(2), Some("kept"));
                assert_eq!((*copy).insert(3, "after"), Z_OK);
                assert_eq!((*copy).get(2), Some("kept"));
                core::ptr::drop_in_place(copy);
                assert!(!holds(text_at(copy, 64)), "a dropped copy");

                assert!(holds(text_at(at, 64)), "CONTROL: the source keeps its own");
                core::ptr::drop_in_place(at);
                assert!(!holds(text_at(at, 64)), "dropped");
            }
        }

        /// A copy writes the rows and the text its source holds, dead text included but in a build
        /// that reads certificate material, and none of the storage past them, which reads as the copy's place held it and not as the source's.
        /// Turned red by a copy of the whole table.
        #[test]
        fn a_copy_writes_only_what_its_source_holds() {
            let mut source = place_filled(0xA5);
            let from = source.as_mut_ptr();
            // SAFETY: a place for one table that holds none.
            unsafe { ConfigEntries::write_empty(from) };
            // SAFETY: `write_empty` left a table there, borrowed nowhere else.
            let from = unsafe { &mut *from };
            assert_eq!(from.insert(1, "peer"), Z_OK);
            assert_eq!(from.insert(2, "tcp/0.0.0.0:7447"), Z_OK);
            assert_eq!(from.insert(1, "client"), Z_OK);
            let dead = if cfg!(any(
                feature = "transport-link-tls",
                feature = "transport-link-quic",
                feature = "tls-mbedtls"
            )) {
                0
            } else {
                "peer".len() + 1
            };
            let end = dead + "tcp/0.0.0.0:7447".len() + "client".len() + 2;

            const UNTOUCHED: u8 = 0x5A;
            let mut place = place_filled(UNTOUCHED);
            let at = place.as_mut_ptr();
            // SAFETY: a place for one table that holds none.
            unsafe { from.write_copy(at) };
            {
                // SAFETY: `write_copy` left a table there, borrowed nowhere else.
                let copy = unsafe { &*at };
                assert_eq!(copy.get(1), Some("client"));
                assert_eq!(copy.get(2), Some("tcp/0.0.0.0:7447"));
                assert_eq!(copy.get(3), None);
            }
            // SAFETY: a live table, its bytes past two rows and `end` bytes of text written as
            // bytes by `place_filled` and by nothing since, if the copy did not reach them.
            let (rows, text) = unsafe { unwritten(at, 2, end) };
            assert!(
                rows.iter().all(|&byte| byte == UNTOUCHED),
                "rows copied whole"
            );
            assert!(
                text.iter().all(|&byte| byte == UNTOUCHED),
                "text copied whole"
            );
        }

        /// A run of keys is held where a value of any of its keys is, the first and the last among
        /// them, and by no key beside it. Turned red by a range that leaves out one of its ends or
        /// takes the key before or past it.
        #[cfg(feature = "unstable-api")]
        #[test]
        fn a_run_of_keys_is_held_where_any_of_it_is() {
            for (key, held) in [(4, false), (5, true), (6, true), (7, true), (8, false)] {
                let mut entries = ConfigEntries::default();
                assert!(!entries.holds_any::<5, 7>());
                assert_eq!(entries.insert(0, "far"), Z_OK);
                assert_eq!(entries.insert(key, "value"), Z_OK);
                assert_eq!(entries.holds_any::<5, 7>(), held, "{key}");
            }
        }

        /// A key's values are read from the one inserted last back, as a model of zenoh-pico's
        /// lists holds them, whatever was inserted, pushed or replaced before under it or under the
        /// other keys of its bucket: the only row, the head, one between two and the bucket's first.
        /// No insert takes a row more than the values held need. Turned red by a row a bucket loses
        /// or names twice, a value read of another key, or a replacing insert that takes a new row.
        #[test]
        fn a_key_reads_its_values_from_the_last_inserted_back() {
            // Three keys of one bucket and one of another.
            let keys = [0x41, 0x51, 0xC1, 0x42];
            let mut entries = ConfigEntries::default();
            // The model: the values, the last inserted first.
            let mut model: Vec<(u8, String)> = Vec::new();
            for step in 0..200usize {
                // Every pair of a key and a way of the last step is followed by every other.
                let mixed = step.wrapping_mul(step).wrapping_add(step / 7);
                let (key, value) = (keys[mixed % 4], step.to_string());
                if mixed % 3 == 0 && model.len() < caps::CONFIG_ENTRIES.min(8) {
                    assert_eq!(entries.push(key, &value), Z_OK);
                } else {
                    if let Some(at) = model.iter().position(|(held, _)| *held == key) {
                        model.remove(at);
                    }
                    if model.len() == caps::CONFIG_ENTRIES {
                        continue;
                    }
                    assert_eq!(entries.insert(key, &value), Z_OK);
                }
                model.insert(0, (key, value));
                assert_eq!(entries.held(), model.len(), "step {step}");
                for key in keys {
                    let read: Vec<&str> = entries.values(key).collect();
                    let pico: Vec<&str> = model
                        .iter()
                        .filter(|(held, _)| *held == key)
                        .map(|(_, value)| value.as_str())
                        .collect();
                    assert_eq!(read, pico, "step {step}, key {key:#x}");
                    assert_eq!(entries.get(key), pico.first().copied());
                }
            }
            // A copy reads as its source does.
            let copy = entries.clone();
            for key in keys {
                assert!(copy.values(key).eq(entries.values(key)), "{key:#x}");
            }
        }

        /// The values of one call take the head of their buckets, the first named of a key read
        /// first, and the rows they replace go wherever those stood, every other value still read as
        /// it was. Turned red by a row moved into a freed place that its bucket still names where it
        /// was, or a call's values read in another order.
        #[cfg(feature = "config-document")]
        #[test]
        fn a_calls_values_take_the_rows_of_those_they_replace() {
            struct Text(&'static str);
            impl ValueText for Text {
                fn write_text(&self, out: &mut dyn core::fmt::Write) -> core::fmt::Result {
                    out.write_str(self.0)
                }
            }
            fn read(entries: &ConfigEntries, key: u8) -> Vec<&str> {
                entries.values(key).collect()
            }
            let mut entries = ConfigEntries::default();
            for (key, value) in [
                (0x41, "a"),
                (0x51, "b"),
                (0x41, "c"),
                (0x42, "d"),
                (0x51, "e"),
            ] {
                assert_eq!(entries.push(key, value), Z_OK);
            }
            let named = [(0x41, &Text("f")), (0x51, &Text("g")), (0x41, &Text("h"))];
            assert_eq!(entries.insert_each(&named.into_iter()), Z_OK);
            assert_eq!(entries.held(), 4);
            assert_eq!(read(&entries, 0x51), ["g"]);
            assert_eq!(read(&entries, 0x41), ["f", "h"]);
            assert_eq!(read(&entries, 0x42), ["d"]);
            // One key's alone, whose rows lie before another's.
            assert_eq!(entries.insert_each(&[(0x42, &Text("i"))].into_iter()), Z_OK);
            assert_eq!(entries.insert_each(&[(0x41, &Text("j"))].into_iter()), Z_OK);
            assert_eq!(entries.held(), 3);
            assert_eq!(read(&entries, 0x41), ["j"]);
            assert_eq!(read(&entries, 0x51), ["g"]);
            assert_eq!(read(&entries, 0x42), ["i"]);
        }
    }
}

#[cfg(feature = "config-document")]
pub(crate) use entries::forget_kept_document;
pub(crate) use entries::ConfigEntries;
#[cfg(feature = "config-document")]
pub(crate) use entries::{KeyedValues, ValueText};

/// Every value one key holds, the last inserted first (`ConfigEntries::values`), read where the
/// config holds them: the endpoints it states to connect to ([`Z_CONFIG_CONNECT_KEY`]), in the
/// order zenoh-pico's open tries them, and to listen on ([`Z_CONFIG_LISTEN_KEY`]).
#[derive(Clone, Copy)]
pub(crate) struct KeyValues<'a> {
    entries: &'a ConfigEntries,
    key: u8,
}

impl<'a> KeyValues<'a> {
    /// The values, the last inserted first.
    pub(crate) fn iter(self) -> impl Iterator<Item = &'a str> + Clone + 'a {
        self.entries.values(self.key)
    }

    /// The value inserted last, which zenoh-pico's open tries first: the first of
    /// [`Self::iter`], read by the one out-of-line read of a key's value
    /// ([`ConfigEntries::get`]) rather than by a walk of each reader's own.
    pub(crate) fn first(self) -> Option<&'a str> {
        self.entries.get(self.key)
    }

    /// How many values [`Self::iter`] reads.
    // Out of line: the open counts the locators of two keys.
    #[inline(never)]
    pub(crate) fn count(self) -> usize {
        self.iter().count()
    }

    /// Whether the key holds no value: what a client build asks of its dials.
    #[cfg(any(test, not(feature = "peer")))]
    pub(crate) fn is_empty(self) -> bool {
        self.first().is_none()
    }
}

/// The payload behind a `z_owned_config_t` handle.
///
/// Laid in the order of its fields (`repr(C)`), its table of keys last: a config's statements
/// and the counts, rows and text its values begin at lie together at its front
/// ([`ConfigEntries`]), so a config the process pools hand out holds one page of its slot where
/// its values are few.
#[derive(Default)]
#[repr(C)]
pub(crate) struct ConfigState {
    /// What wz's own doors state about the session's policies, which no numbered key carries
    /// (`zext_config_set_policy`, `zext_config_set_profile`, `zext_config_apply_document`); nothing in a
    /// build without `config-policy`.
    pub(crate) policies: crate::config_policy::PolicyStatements,
    /// The transport the program supplies (`zext_config_set_transport`), which the session opened
    /// from this config uses for every link in place of the system's sockets.
    #[cfg(feature = "app-transport")]
    pub(crate) transport: Option<wz_session_core::app_transport::TransportHold>,
    /// The tables doors of their own write (`crate::config_beside`), none until one does.
    #[cfg(any(
        feature = "key-wire-forms",
        feature = "link-settings",
        feature = "session-groups"
    ))]
    pub(crate) beside: crate::config_beside::BesideStated,
    /// The time base the program supplies (`zext_config_set_time_base`), which the session opened
    /// from this config times its deadlines by in place of the system's clock.
    #[cfg(feature = "time-base")]
    pub(crate) time_base: Option<wz_node_time::time_base::TimeBaseHold>,
    /// The entropy source the program supplies (`zext_config_set_entropy`), which the session
    /// opened from this config draws every random byte from in place of the system's generator.
    #[cfg(feature = "entropy-source")]
    pub(crate) entropy: Option<crate::entropy::EntropyHold>,
    /// How the session opened from this config is driven (`zext_config_set_drive`).
    #[cfg(any(feature = "multi-thread", feature = "config-drive"))]
    pub(crate) drive: crate::drive_mode::Drive,
    /// The sets of links the entities of the closed key set name by number
    /// (`zext_config_set_link_sets`), borrowed from the program; they replace the sets the
    /// config's document states (`crate::link_table::LinkSets::of_config`).
    #[cfg(feature = "entity-link-table")]
    pub(crate) link_sets: crate::link_table::LinkSets,
    /// The closed key set the program states (`zext_config_set_key_set`), its arrays borrowed from
    /// the program and judged whole when they were handed.
    #[cfg(feature = "key-set-closed")]
    pub(crate) key_set: Option<wz_session_core::key_catalogue::KeyCatalogue<'static>>,
    /// The rows that give a node, by its zid, a slot besides its link's (`zext_config_set_peer_slots`),
    /// borrowed from the program and judged row by row when they were handed.
    #[cfg(feature = "peer-slots")]
    pub(crate) peer_slots: &'static [wz_session_core::link_restriction::PeerSlotRow],
    /// The region of the program's memory the session opened from this config reserves its arena
    /// in (`zext_config_set_session_region`), in place of the build's memory.
    #[cfg(feature = "object-pool-region")]
    pub(crate) region: Option<crate::session_region::SessionRegion>,
    /// The share of each listen address the config holds, in their order: the budget of
    /// handshakes of its listener entry, or the session's (`zext/listen-entries`).
    #[cfg(feature = "listen-set")]
    pub(crate) listen_shares: wz_session_core::listen_shares::ListenShares,
    /// Whether the config was made by an insert into a null one, which zenoh-pico's config of no
    /// property is: a key it does not hold is read as none, where a default config's is read as
    /// its default ([`default_value`]).
    pub(crate) made_of_null: bool,
    /// The behaviours the session opened from this is without, a bit each
    /// (`crate::behaviours`): none unless an open that names its behaviours judged the config.
    #[cfg(feature = "open-named")]
    pub(crate) unnamed: u32,
    /// What carries out the behaviours of the open this config is handed to (`crate::carried`):
    /// none until a door states it.
    pub(crate) carried: crate::carried::Carried,
    pub(crate) entries: ConfigEntries,
}

/// wz's own numbered keys (`zext/config.h`), each with the name a program writes it by and whether
/// this library's open reads it. A config that holds one it does not is refused by the open
/// ([`ConfigState::unread_key`]): zenoh-pico's own keys and numbers nobody names are held as
/// zenoh-pico holds them.
const WZ_KEYS: [(u8, &str, bool); 1] = [(
    crate::config_limits::ZEXT_CONFIG_LIMITS_KEY,
    "ZEXT_CONFIG_LIMITS_KEY",
    cfg!(feature = "config-limits"),
)];

impl ConfigState {
    /// The config the moved `config` holds; none for a null one or one that holds nothing.
    ///
    /// # Safety
    /// `config` is null or a live moved config nothing else reaches while the answer is held.
    pub(crate) unsafe fn moved_mut<'a>(
        config: *mut crate::abi::z_moved_config_t,
    ) -> Option<&'a mut ConfigState> {
        // SAFETY: the caller's; a config's handle is a `ConfigState` or null.
        unsafe {
            config
                .as_ref()
                .and_then(|config| (config._this.handle as *mut ConfigState).as_mut())
        }
    }

    /// State every behaviour into `config`, as an open that does not name them does. A null
    /// config, or one that holds nothing, is the open's to refuse.
    ///
    /// # Safety
    /// `config` is null or a live moved config.
    pub(crate) unsafe fn state_every(config: *mut crate::abi::z_moved_config_t) {
        // SAFETY: the caller's.
        if let Some(cfg) = unsafe { Self::moved_mut(config) } {
            cfg.carried = crate::carried::Carried::every();
        }
    }

    /// The name of the first of wz's own keys ([`WZ_KEYS`]) the config holds and this library does
    /// not read.
    pub(crate) fn unread_key(&self) -> Option<&'static str> {
        WZ_KEYS
            .iter()
            .find(|(key, _, read)| !read && self.get(*key).is_some())
            .map(|(_, name, _)| *name)
    }

    /// Whether the config states, beside its keys' values, anything the open has a question about
    /// (`crate::session::read_asked`): a group, a set, a catalogue, a TLS key, or a row of its
    /// document that is one of these. What it states of its transport, its time, its entropy and
    /// its drive the open takes as it is, its key ids and its links' settings it admits either way,
    /// and its policies are asked by value.
    #[cfg(feature = "app-transport")]
    #[inline(always)]
    pub(crate) fn states_beside_its_keys(&self) -> bool {
        // Every member is named, so one added is judged here.
        let Self {
            policies,
            transport,
            #[cfg(any(
                feature = "key-wire-forms",
                feature = "link-settings",
                feature = "session-groups"
            ))]
                beside: _,
            #[cfg(feature = "time-base")]
                time_base: _,
            #[cfg(feature = "entropy-source")]
                entropy: _,
            #[cfg(any(feature = "multi-thread", feature = "config-drive"))]
                drive: _,
            #[cfg(feature = "entity-link-table")]
            link_sets,
            #[cfg(feature = "key-set-closed")]
            key_set,
            #[cfg(feature = "peer-slots")]
            peer_slots,
            #[cfg(feature = "object-pool-region")]
                region: _,
            #[cfg(feature = "listen-set")]
                listen_shares: _,
            made_of_null: _,
            #[cfg(feature = "open-named")]
                unnamed: _,
            carried: _,
            entries: _,
        } = self;
        let asks = policies.document_asks_at_open(transport.is_some());
        #[cfg(feature = "session-groups")]
        let asks = asks | crate::session_groups::states_a_row_of_its_own(self);
        #[cfg(feature = "entity-link-table")]
        let asks = asks | !link_sets.is_empty();
        #[cfg(feature = "key-set-closed")]
        let asks = asks | key_set.is_some();
        #[cfg(feature = "peer-slots")]
        let asks = asks | !peer_slots.is_empty();
        #[cfg(any(
            feature = "transport-link-tls",
            feature = "transport-link-quic",
            feature = "tls-mbedtls"
        ))]
        let asks = asks | crate::tls_config::states_material(self);
        asks
    }

    #[inline]
    pub(crate) fn get(&self, key: u8) -> Option<&str> {
        self.entries.get(key)
    }

    /// Every value held under `key`, the last inserted first ([`KeyValues`]).
    pub(crate) fn values(&self, key: u8) -> KeyValues<'_> {
        KeyValues {
            entries: &self.entries,
            key,
        }
    }

    /// Record `value` under `key` (see [`ConfigEntries::insert`]): `Z_OK`, or
    /// `Z_ERR_CONFIG_FAILED_INSERT` with the config as it was. A value of
    /// [`Z_CONFIG_CONNECT_KEY`] is kept beside the ones the key holds ([`ConfigEntries::push`]),
    /// each an endpoint the session opened from the config dials, as zenoh-pico's insert pushes
    /// that key alone (`vendor/zenoh-pico/src/protocol/config.c` @
    /// `res = _z_str_intmap_insert_push(ps, key, _z_str_clone(value));`); any other key's
    /// replaces the value it held. In a build that reads the limits
    /// key (`config-limits`) a value of it is judged as the open will compose it, so a count the
    /// build refuses is refused here, with `Z_ERR_CONFIG_INVALID_VALUE`, and the config keeps its
    /// earlier value: the one place a value enters a config, so no door records one unjudged. A
    /// build without it records the key as any other, and its open refuses the config
    /// ([`Self::unread_key`]).
    // Out of line: the door inserts into the config it is handed or into the one it makes of a null
    // one, and each inlined carried the walk of the rows.
    #[inline(never)]
    pub(crate) fn insert(&mut self, key: u8, value: &str) -> ZResult {
        #[cfg(feature = "config-limits")]
        if key == crate::config_limits::ZEXT_CONFIG_LIMITS_KEY {
            // Judged over a copy of what an open composes from, which the judgement drops.
            let mut probe = crate::config_limits::Stated::OPENING;
            if let Err(code) = crate::config_limits::state_over(Some(value), probe.at()) {
                return code;
            }
        }
        // A document's listen list gives way whole to the one value, its addresses with their
        // entries and the groups it names beside them, as zenoh-pico's insert replaces the key's
        // value.
        #[cfg(any(
            feature = "listen-set",
            all(feature = "config-document", feature = "session-groups")
        ))]
        if key == Z_CONFIG_LISTEN_KEY {
            #[cfg(feature = "listen-set")]
            let code = self.entries.insert_each(&core::iter::once((key, value)));
            #[cfg(not(feature = "listen-set"))]
            let code = self.entries.insert(key, value);
            if code == Z_OK {
                #[cfg(feature = "listen-set")]
                {
                    self.listen_shares = Default::default();
                }
                #[cfg(feature = "session-groups")]
                self.list_groups(Default::default());
            }
            return code;
        }
        if key == Z_CONFIG_CONNECT_KEY {
            self.entries.push(key, value)
        } else {
            self.entries.insert(key, value)
        }
    }

    /// Records the values `values` names under their keys, each key's in place of the values it
    /// held, or none of them ([`ConfigEntries::insert_each`]). Only [`Z_CONFIG_CONNECT_KEY`], the
    /// key zenoh-pico's insert pushes ([`Self::insert`]), holds several values: any other key named
    /// twice is refused with `Z_ERR_CONFIG_FAILED_INSERT`, as the config has one row for it. A
    /// document is the one caller, and writes no key whose value a door judges: a value of the
    /// limits key is refused with `Z_ERR_CONFIG_INVALID_VALUE` and the config kept, so no value of
    /// it enters unjudged.
    #[cfg(feature = "config-document")]
    pub(crate) fn insert_each(&mut self, values: &dyn KeyedValues) -> ZResult {
        // The listen key holds each address of a session that listens on several
        // (`listen-set`).
        let several = |key: u8| {
            key == Z_CONFIG_CONNECT_KEY
                || (cfg!(feature = "listen-set") && key == Z_CONFIG_LISTEN_KEY)
        };
        #[cfg(feature = "config-limits")]
        let mut limits = false;
        let (mut met, mut twice) = (entries::KeyNumbers::default(), false);
        // Refuses no value: the refusal of the limits key is the first of the two.
        let _ = values.each(&mut |key, _| {
            #[cfg(feature = "config-limits")]
            {
                limits |= key == crate::config_limits::ZEXT_CONFIG_LIMITS_KEY;
            }
            twice |= !met.add(key) && !several(key);
            Ok(())
        });
        #[cfg(feature = "config-limits")]
        if limits {
            return crate::result::Z_ERR_CONFIG_INVALID_VALUE;
        }
        if twice {
            return crate::result::Z_ERR_CONFIG_FAILED_INSERT;
        }
        self.entries.insert_each(values)
    }

    /// A config that holds no key, in a slot of its own ([`Self::place`]), made of a null one or not
    /// ([`Self::made_of_null`]); null when the pool of configs has no free slot.
    // One body for the two doors that make a config of no key.
    #[inline(never)]
    fn made(made_of_null: bool) -> *mut ConfigState {
        let Some(state) = Self::place(None) else {
            return core::ptr::null_mut();
        };
        // SAFETY: `place` wrote a config there, which nothing else reaches yet.
        unsafe { (*state).made_of_null = made_of_null };
        state
    }

    /// A config in a slot of its own, empty or a copy of `from`, written in place; `None` when the
    /// pool of configs has no free slot, or the heap no room for what `from` holds there. Released
    /// by [`free_config`].
    fn place(from: Option<&ConfigState>) -> Option<*mut ConfigState> {
        use crate::object_slot::{Kind, Slot};
        let Some(from) = from else {
            let slot = Slot::<ConfigState>::take(Kind::Config)?;
            // SAFETY: `write_empty` writes every field of a config at the place it is handed.
            return Some(unsafe { slot.fill_in_place(|at| Self::write_empty(at)) });
        };
        // Destructured whole, so a field added to the struct is refused here until it is written
        // here and in `write_empty`.
        let ConfigState {
            entries,
            policies,
            #[cfg(feature = "app-transport")]
            transport,
            #[cfg(any(
                feature = "key-wire-forms",
                feature = "link-settings",
                feature = "session-groups"
            ))]
            beside,
            #[cfg(feature = "time-base")]
            time_base,
            #[cfg(feature = "entropy-source")]
            entropy,
            #[cfg(any(feature = "multi-thread", feature = "config-drive"))]
            drive,
            #[cfg(feature = "entity-link-table")]
            link_sets,
            #[cfg(feature = "key-set-closed")]
            key_set,
            #[cfg(feature = "peer-slots")]
            peer_slots,
            #[cfg(feature = "object-pool-region")]
            region,
            #[cfg(feature = "listen-set")]
            listen_shares,
            made_of_null,
            #[cfg(feature = "open-named")]
            unnamed,
            carried,
        } = from;
        // The heap's refusals are answered before a slot is taken.
        let policies = policies.try_copy()?;
        #[cfg(any(
            feature = "key-wire-forms",
            feature = "link-settings",
            feature = "session-groups"
        ))]
        let beside = beside.try_copy()?;
        #[cfg(feature = "entity-link-table")]
        let link_sets = link_sets.try_copy()?;
        let slot = Slot::<ConfigState>::take(Kind::Config)?;
        let write = |at: *mut ConfigState| {
            // SAFETY: `at` is the slot's place for a config, which holds none, and every field of
            // one is written there.
            unsafe {
                addr_of_mut!((*at).made_of_null).write(*made_of_null);
                #[cfg(feature = "open-named")]
                addr_of_mut!((*at).unnamed).write(*unnamed);
                addr_of_mut!((*at).carried).write(*carried);
                entries.write_copy(addr_of_mut!((*at).entries));
                addr_of_mut!((*at).policies).write(policies);
                #[cfg(feature = "app-transport")]
                addr_of_mut!((*at).transport).write(transport.clone());
                #[cfg(any(
                    feature = "key-wire-forms",
                    feature = "link-settings",
                    feature = "session-groups"
                ))]
                addr_of_mut!((*at).beside).write(beside);
                #[cfg(feature = "time-base")]
                addr_of_mut!((*at).time_base).write(time_base.clone());
                #[cfg(feature = "entropy-source")]
                addr_of_mut!((*at).entropy).write(entropy.clone());
                #[cfg(any(feature = "multi-thread", feature = "config-drive"))]
                addr_of_mut!((*at).drive).write(*drive);
                #[cfg(feature = "entity-link-table")]
                addr_of_mut!((*at).link_sets).write(link_sets);
                #[cfg(feature = "key-set-closed")]
                addr_of_mut!((*at).key_set).write(*key_set);
                #[cfg(feature = "peer-slots")]
                addr_of_mut!((*at).peer_slots).write(*peer_slots);
                #[cfg(feature = "object-pool-region")]
                addr_of_mut!((*at).region).write(*region);
                #[cfg(feature = "listen-set")]
                addr_of_mut!((*at).listen_shares).write(*listen_shares);
            }
        };
        // SAFETY: `write` writes every field of a config at the place it is handed.
        Some(unsafe { slot.fill_in_place(write) })
    }

    /// Writes a config that holds no key at `at` field by field.
    ///
    /// # Safety
    /// `at` is a place for a `ConfigState` that holds none.
    unsafe fn write_empty(at: *mut ConfigState) {
        ConfigEntries::write_empty(addr_of_mut!((*at).entries));
        addr_of_mut!((*at).policies).write(Default::default());
        #[cfg(feature = "app-transport")]
        addr_of_mut!((*at).transport).write(None);
        #[cfg(any(
            feature = "key-wire-forms",
            feature = "link-settings",
            feature = "session-groups"
        ))]
        addr_of_mut!((*at).beside).write(Default::default());
        #[cfg(feature = "time-base")]
        addr_of_mut!((*at).time_base).write(None);
        #[cfg(feature = "entropy-source")]
        addr_of_mut!((*at).entropy).write(None);
        #[cfg(any(feature = "multi-thread", feature = "config-drive"))]
        addr_of_mut!((*at).drive).write(Default::default());
        #[cfg(feature = "entity-link-table")]
        addr_of_mut!((*at).link_sets).write(crate::link_table::LinkSets::EMPTY);
        #[cfg(feature = "key-set-closed")]
        addr_of_mut!((*at).key_set).write(None);
        #[cfg(feature = "peer-slots")]
        addr_of_mut!((*at).peer_slots).write(&[]);
        #[cfg(feature = "object-pool-region")]
        addr_of_mut!((*at).region).write(None);
        #[cfg(feature = "listen-set")]
        addr_of_mut!((*at).listen_shares).write(Default::default());
        addr_of_mut!((*at).made_of_null).write(false);
        #[cfg(feature = "open-named")]
        addr_of_mut!((*at).unnamed).write(0);
        addr_of_mut!((*at).carried).write(Default::default());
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

/// The door that states something of `config`: `state` run on what lies behind the handle, whose
/// refusal is the door's, or `Z_ERR_NULL` for a null config and for a null handle. The one body that
/// takes a loaned config a door writes for its state.
///
/// # Safety
/// `config` must be null or a live loaned config, which nothing else reads until this returns.
#[cfg(wz_states_configs)]
#[inline(always)]
pub(crate) unsafe fn stating(
    config: *mut z_loaned_config_t,
    state: impl FnOnce(&mut ConfigState) -> Result<(), ZResult>,
) -> ZResult {
    guarded(|| {
        if config.is_null() || (*config).handle.is_null() {
            return Z_ERR_NULL;
        }
        match state(&mut *((*config).handle as *mut ConfigState)) {
            Ok(()) => Z_OK,
            Err(code) => code,
        }
    })
}

/// Initialise a default config (pico `z_config_default`): one that reads as zenoh-pico's, a
/// client's that scouts with the defaults (`default_value`), and holds no key of its own.
#[no_mangle]
pub unsafe extern "C" fn z_config_default(config: *mut z_owned_config_t) -> ZResult {
    guarded(|| {
        if config.is_null() {
            return Z_ERR_NULL;
        }
        let state = ConfigState::made(false);
        *config = z_owned_config_t {
            handle: state as *mut c_void,
            _pad: [core::ptr::null_mut(); 3],
        };
        if state.is_null() {
            return Z_ERR_SYSTEM_OUT_OF_MEMORY;
        }
        Z_OK
    })
}

/// Insert a string value under an int key (pico `zp_config_insert`), in place of the value the
/// key held, or beside the ones it holds for `Z_CONFIG_CONNECT_KEY` (`ConfigState::insert`).
/// A new row past the config's `CONFIG_ENTRIES`, or a value its `CONFIG_TEXT_BYTES`
/// of text have no room for, is refused with `_Z_ERR_CONFIG_FAILED_INSERT`, pico's code for an
/// insert it could not make (`vendor/zenoh-pico/src/protocol/config.c` @
/// `ret = _Z_ERR_CONFIG_FAILED_INSERT;`), and the config keeps what it held. A null config is
/// zenoh-pico's config of no property (`vendor/zenoh-pico/src/api/api.c` @
/// `_z_config_t _z_config_null(void) { return _z_str_intmap_make(); }`), so an insert makes one of
/// it that holds the value alone; a refused insert leaves it null.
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
        let Some(val) = crate::abi::text_of(CStr::from_ptr(value).to_bytes()) else {
            return Z_EINVAL;
        };
        let mut state = (*config).handle as *mut ConfigState;
        let null = state.is_null();
        if null {
            state = ConfigState::made(true);
            if state.is_null() {
                return Z_ERR_SYSTEM_OUT_OF_MEMORY;
            }
        }
        let code = (*state).insert(key, val);
        if null {
            if code == Z_OK {
                (*config).handle = state as *mut c_void;
            } else {
                free_config(state as *mut c_void);
            }
        }
        code
    })
}

/// Read a config value by int key (pico `zp_config_get`), or NULL when unset; of
/// `Z_CONFIG_CONNECT_KEY`, the endpoint inserted last, which zenoh-pico's read hands too
/// (`ConfigEntries::stored`).
///
/// R311y559 — a symbol the census found missing. The returned pointer borrows
/// the config's OWN storage, which is upstream's contract and is why the value
/// is not rendered into a temporary: a caller holds it for as long as it holds
/// the config and does not insert the same key again (zenoh-pico frees the old
/// value then). An insert of another key never moves it, as zenoh-pico's does
/// not (`ConfigEntries`).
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
        state
            .entries
            .c_str(key)
            .or_else(|| {
                if state.made_of_null {
                    return None;
                }
                default_value(key).map(CStr::as_ptr)
            })
            .unwrap_or(core::ptr::null())
    })
}

/// What a config reads for `key` while it holds no value of it: the values zenoh-pico's default
/// config is made with, the client's mode and its scouting (`vendor/zenoh-pico/src/net/config.c` @
/// `z_result_t _z_config_client(_z_config_t *ps, const char *locator) {`), each as pico's header
/// defines it (`vendor/zenoh-pico/include/zenoh-pico/config.h.in` @
/// `#define Z_CONFIG_MULTICAST_LOCATOR_DEFAULT "udp/224.0.0.224:7446"`). Read and not held: a
/// config of the few rows a small build gives it keeps them for the keys its program inserts, and
/// the open and the scout read these same values where a key is absent.
fn default_value(key: u8) -> Option<&'static CStr> {
    match key {
        Z_CONFIG_MODE_KEY => Some(c"client"),
        MULTICAST_SCOUTING_KEY => Some(c"true"),
        MULTICAST_LOCATOR_KEY => Some(c"udp/224.0.0.224:7446"),
        SCOUTING_TIMEOUT_KEY => Some(c"1000"),
        _ => None,
    }
}

/// Deep-copy a config (pico `z_config_clone`). The copy of a null config is a null one: a config of
/// no property, as `zp_config_insert` reads it.
#[no_mangle]
pub unsafe extern "C" fn z_config_clone(
    dst: *mut z_owned_config_t,
    src: *const z_loaned_config_t,
) -> ZResult {
    guarded(|| {
        if dst.is_null() {
            return Z_ERR_NULL;
        }
        *dst = z_owned_config_t::null_value();
        if src.is_null() {
            return Z_ERR_NULL;
        }
        let Some(state) = handle_ref::<z_loaned_config_t, ConfigState>(src) else {
            return Z_OK;
        };
        let Some(cloned) = ConfigState::place(Some(state)) else {
            return Z_ERR_SYSTEM_OUT_OF_MEMORY;
        };
        (*dst).handle = cloned as *mut c_void;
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

    /// A config's table of keys lies last in it, its statements before it. Turned red by a field
    /// order the compiler chooses, or by a field declared after the table.
    #[test]
    fn the_table_of_keys_lies_last_in_a_config() {
        use core::mem::{align_of, offset_of, size_of};
        let past_table = offset_of!(ConfigState, entries) + size_of::<ConfigEntries>();
        assert!(size_of::<ConfigState>() - past_table < align_of::<ConfigState>());
    }

    /// The door that states something of a config answers a null config and a null handle
    /// `Z_ERR_NULL` without running the statement, hands the statement the config's own state, and
    /// answers its refusal. Turned red by a null check left out of the door, or by a refusal it
    /// does not pass on.
    #[cfg(wz_states_configs)]
    #[test]
    fn a_config_is_stated_of_through_one_door() {
        // SAFETY: null, a null handle of this frame, and a config of this frame, dropped once.
        unsafe {
            assert_eq!(
                stating(core::ptr::null_mut(), |_| unreachable!("no config")),
                Z_ERR_NULL
            );
            let mut none = z_loaned_config_t {
                handle: core::ptr::null_mut(),
                _pad: [core::ptr::null_mut(); 3],
            };
            assert_eq!(stating(&mut none, |_| unreachable!("no state")), Z_ERR_NULL);
            let mut config = Config::new();
            let loaned = z_config_loan_mut(&mut config.0);
            let held = (*loaned).handle;
            let kept = stating(loaned, |state| {
                assert_eq!(core::ptr::from_mut(state).cast::<c_void>(), held);
                Ok(())
            });
            assert_eq!(kept, Z_OK);
            assert_eq!(stating(loaned, |_| Err(Z_EINVAL)), Z_EINVAL);
        }
    }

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

    /// zenoh-pico's default config, key by key (`vendor/zenoh-pico/src/net/config.c` @
    /// `z_result_t _z_config_client(_z_config_t *ps, const char *locator) {`).
    const PICO_DEFAULTS: [(u8, &str); 4] = [
        (Z_CONFIG_MODE_KEY, "client"),
        (MULTICAST_SCOUTING_KEY, "true"),
        (MULTICAST_LOCATOR_KEY, "udp/224.0.0.224:7446"),
        (SCOUTING_TIMEOUT_KEY, "1000"),
    ];

    /// A default config reads as zenoh-pico's through the door a program reads it by, a client's
    /// that scouts the default group for the default budget, and holds no row for it; a value
    /// inserted is read in its place, and a key pico's default states nothing of reads none.
    /// Turned red by a default config that reads none of the four (`default_value`), or one that
    /// takes a row for them.
    #[test]
    fn a_default_config_reads_as_picos() {
        let mut config = Config::new();
        for (key, value) in PICO_DEFAULTS {
            assert_eq!(config.text(key).as_deref(), Some(value), "{key:#x}");
        }
        assert!(config.get(Z_CONFIG_CONNECT_KEY).is_null());
        assert!(config.get(Z_CONFIG_LISTEN_KEY).is_null());
        {
            // SAFETY: the config is live and holds a `ConfigState`.
            let state = unsafe { &*(config.0.handle as *const ConfigState) };
            for (key, _) in PICO_DEFAULTS {
                assert_eq!(state.get(key), None, "no row for {key:#x}");
            }
        }
        assert_eq!(PICO_DEFAULTS[0].1, Z_CONFIG_MODE_DEFAULT);
        #[cfg(any(feature = "scout", feature = "scout-mcu"))]
        {
            use wz_session_core::scouting_host::{
                MULTICAST_LOCATOR_DEFAULT, SCOUTING_TIMEOUT_DEFAULT_MS,
            };
            assert_eq!(PICO_DEFAULTS[2].1, MULTICAST_LOCATOR_DEFAULT);
            assert_eq!(
                PICO_DEFAULTS[3].1.parse::<u64>(),
                Ok(SCOUTING_TIMEOUT_DEFAULT_MS)
            );
        }
        assert_eq!(config.insert(MULTICAST_SCOUTING_KEY, "false"), Z_OK);
        assert_eq!(
            config.text(MULTICAST_SCOUTING_KEY).as_deref(),
            Some("false")
        );
    }

    /// The open reads a default config as it reads one that states pico's defaults: a client's
    /// that names no link, so it scouts for a node. Turned red by a default whose reading opens
    /// another role or a link.
    #[test]
    fn the_open_reads_a_default_config_as_one_stating_picos_defaults() {
        let default = Config::new();
        let mut stated = Config::new();
        for (key, value) in PICO_DEFAULTS {
            assert_eq!(stated.insert(key, value), Z_OK);
        }
        for config in [&default, &stated] {
            // SAFETY: the config is live and holds a `ConfigState`.
            let state = unsafe { &*(config.0.handle as *const ConfigState) };
            let open = crate::session::open_config(state).expect("a client's config");
            assert!(open.dial_whatami == wz_session_core::WhatAmI::Client);
            assert!(open.connect.is_empty() && open.listen.is_none());
            assert!(crate::session::names_no_link(state, &open), "it scouts");
        }
    }

    /// An inserted value is read back, as the C string the config lends and through the reader of
    /// the Rust side; an unset key reads as none.
    #[test]
    fn an_inserted_value_is_read_back_and_an_unset_key_is_none() {
        let mut config = Config::new();
        assert!(config.get(Z_CONFIG_CONNECT_KEY).is_null());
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
        if state_over(Some(text.as_str()), expected.at()).is_err() || expected == Stated::OPENING {
            return;
        }
        let mut config = Config::new();
        assert_eq!(config.insert(LIMITS, &text), Z_OK);
        // SAFETY: the config is live and holds a `ConfigState`.
        let state = unsafe { &*(config.0.handle as *const ConfigState) };
        let mut stated = Stated::OPENING;
        assert_eq!(crate::session::resolve_limits(state, stated.at()), Ok(()));
        assert_eq!(stated, expected);
    }

    /// Each `ZEXT_CONFIG_*_KEY` of the header a program reads is a key the open knows by that name
    /// and number, and no other. Turned red by a key added to the header alone, which a library
    /// that does not read it would hold in silence.
    #[test]
    fn every_key_of_wzs_the_header_names_is_one_the_open_knows() {
        const HEADER: &str = include_str!("../../wz-capi-port/include/zext/config.h");
        let named: Vec<(String, u8)> = HEADER
            .lines()
            .filter_map(|line| line.strip_prefix("#define ZEXT_CONFIG_"))
            .filter_map(|line| line.split_once("_KEY "))
            .map(|(name, value)| {
                let digits = value
                    .trim()
                    .trim_start_matches("((uint8_t)0x")
                    .trim_end_matches(')');
                (
                    format!("ZEXT_CONFIG_{name}_KEY"),
                    u8::from_str_radix(digits, 16).expect("a key's number"),
                )
            })
            .collect();
        let known = super::WZ_KEYS.map(|(key, name, _)| (name.to_owned(), key));
        assert_eq!(named, known);
    }

    /// A key of wz's the library reads, zenoh-pico's own, and one nobody names are none the open
    /// refuses a config for.
    #[test]
    fn a_config_is_refused_for_no_key_the_library_reads_or_no_header_names() {
        use crate::config_limits::ZEXT_CONFIG_LIMITS_KEY as LIMITS;
        let mut config = Config::new();
        for (key, value) in [(Z_CONFIG_MODE_KEY, "client"), (0x62, "x"), (0xC1, "x")] {
            assert_eq!(config.insert(key, value), Z_OK, "{key:#x}");
        }
        // SAFETY: the config is live and holds a `ConfigState`.
        let unread =
            |config: &Config| unsafe { (*(config.0.handle as *const ConfigState)).unread_key() };
        assert_eq!(unread(&config), None);
        assert_eq!(config.insert(LIMITS, "MAX_SUBSCRIPTIONS=1"), Z_OK);
        assert_eq!(
            unread(&config),
            (!cfg!(feature = "config-limits")).then_some("ZEXT_CONFIG_LIMITS_KEY")
        );
    }

    /// A library without the limits key (`config-limits`, off in the zenoh-pico preset) records a
    /// value of it as any other key, one that names no limit included, composes no limit from it,
    /// and refuses the open of the config, which would otherwise go on under limits the program
    /// did not state. Turned red by an open that reads past the key.
    #[cfg(not(feature = "config-limits"))]
    #[test]
    fn a_build_without_the_limits_key_records_it_and_refuses_its_open() {
        use crate::config_limits::{Stated, ZEXT_CONFIG_LIMITS_KEY as LIMITS};
        let mut config = Config::new();
        assert_eq!(
            config.insert(Z_CONFIG_CONNECT_KEY, "tcp/127.0.0.1:7447"),
            Z_OK
        );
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
                crate::session::resolve_limits(state, stated.at()),
                Ok(()),
                "{text}"
            );
            assert_eq!(stated, Stated::OPENING, "{text}");
            let open = crate::session::open_config(state);
            let mut endpoints = crate::session::ReadEndpoints::unread();
            let refused = crate::session::read_open(state, &open, &mut endpoints, stated.at());
            assert_eq!(
                refused.err().map(crate::session::OpenRefused::code),
                Some(crate::result::ZEXT_ERR_UNSUPPORTED),
                "{text}"
            );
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
        assert!(state.entries.c_str(Z_CONFIG_MODE_KEY).is_none());
    }

    /// An insert of a key held replaces its value, and the door lends the new one; the key holds
    /// the one value. Turned red by an insert that leaves the old value lent, or keeps it beside
    /// the new one.
    #[test]
    fn an_insert_of_a_held_key_replaces_its_value_and_the_door_lends_the_new_one() {
        let mut config = Config::new();
        assert_eq!(config.insert(Z_CONFIG_LISTEN_KEY, "tcp/0.0.0.0:7447"), Z_OK);
        assert_eq!(config.insert(Z_CONFIG_LISTEN_KEY, "tcp/0.0.0.0:7448"), Z_OK);
        assert_eq!(
            config.text(Z_CONFIG_LISTEN_KEY).as_deref(),
            Some("tcp/0.0.0.0:7448")
        );
        // SAFETY: the config is live and holds a `ConfigState`.
        let state = unsafe { &*(config.0.handle as *const ConfigState) };
        assert_eq!(
            state.values(Z_CONFIG_LISTEN_KEY).iter().collect::<Vec<_>>(),
            ["tcp/0.0.0.0:7448"]
        );
    }

    /// Each endpoint inserted under the connect key is kept, as zenoh-pico pushes that key: the
    /// door lends the one inserted last, the config holds them all, the last inserted first, and a
    /// value lent before a later insert of the key stays where it was. Turned red by an insert of
    /// the connect key that replaces the value it held.
    #[test]
    fn every_endpoint_inserted_to_connect_to_is_kept_the_last_first() {
        let mut config = Config::new();
        assert_eq!(
            config.insert(Z_CONFIG_CONNECT_KEY, "tcp/10.0.0.1:7447"),
            Z_OK
        );
        let first = config.get(Z_CONFIG_CONNECT_KEY);
        assert_eq!(
            config.insert(Z_CONFIG_CONNECT_KEY, "tcp/10.0.0.2:7447"),
            Z_OK
        );
        assert_eq!(
            config.insert(Z_CONFIG_CONNECT_KEY, "udp/10.0.0.3:7447"),
            Z_OK
        );
        assert_eq!(
            config.text(Z_CONFIG_CONNECT_KEY).as_deref(),
            Some("udp/10.0.0.3:7447")
        );
        // SAFETY: a value the config lends is a C string while the config lives.
        assert_eq!(
            unsafe { CStr::from_ptr(first) }.to_bytes(),
            b"tcp/10.0.0.1:7447"
        );
        // SAFETY: the config is live and holds a `ConfigState`.
        let state = unsafe { &*(config.0.handle as *const ConfigState) };
        let connect = state.values(Z_CONFIG_CONNECT_KEY);
        assert_eq!(
            connect.iter().collect::<Vec<_>>(),
            [
                "udp/10.0.0.3:7447",
                "tcp/10.0.0.2:7447",
                "tcp/10.0.0.1:7447"
            ]
        );
        assert_eq!(connect.first(), Some("udp/10.0.0.3:7447"));
        assert!(!connect.is_empty());
        assert!(state.values(Z_CONFIG_LISTEN_KEY).is_empty());
    }

    /// A copy of a config holds every endpoint its source states to connect to, in the same
    /// order. Turned red by a copy that keeps one row of a key.
    #[test]
    fn a_clone_holds_every_endpoint_to_connect_to() {
        let mut config = Config::new();
        assert_eq!(
            config.insert(Z_CONFIG_CONNECT_KEY, "tcp/10.0.0.1:7447"),
            Z_OK
        );
        assert_eq!(config.insert(Z_CONFIG_MODE_KEY, "peer"), Z_OK);
        assert_eq!(
            config.insert(Z_CONFIG_CONNECT_KEY, "tcp/10.0.0.2:7447"),
            Z_OK
        );
        let mut clone = Config(z_owned_config_t::null_value());
        // SAFETY: a live destination and a live source.
        assert_eq!(
            unsafe { z_config_clone(&mut clone.0, z_config_loan(&config.0)) },
            Z_OK
        );
        // SAFETY: the clone is live and holds a `ConfigState`.
        let state = unsafe { &*(clone.0.handle as *const ConfigState) };
        assert_eq!(
            state
                .values(Z_CONFIG_CONNECT_KEY)
                .iter()
                .collect::<Vec<_>>(),
            ["tcp/10.0.0.2:7447", "tcp/10.0.0.1:7447"]
        );
    }

    /// The endpoints to connect to and to listen on are the values of their own keys alone, whichever
    /// key of their bucket is held before them or after them, stated once or replaced: a value of a
    /// TLS key is no endpoint, though zenoh-pico's open reads one held before as such. Turned red by
    /// a read of the key's bucket in place of its own values (`ConfigEntries::rows_of`'s filter).
    #[test]
    fn a_key_reads_no_value_of_its_buckets_other_keys() {
        const FIRST: &str = "tcp/10.0.0.1:7447";
        const LAST: &str = "tcp/10.0.0.2:7447";
        for (key, mate) in [
            (Z_CONFIG_CONNECT_KEY, Z_CONFIG_TLS_ENABLE_MTLS_KEY),
            (Z_CONFIG_LISTEN_KEY, Z_CONFIG_TLS_CONNECT_PRIVATE_KEY_KEY),
        ] {
            let mut state = ConfigState::default();
            let values = |state: &ConfigState| {
                let values = state.values(key);
                let read: Vec<_> = values.iter().map(String::from).collect();
                assert_eq!(values.count(), read.len());
                assert_eq!(values.first(), read.first().map(String::as_str));
                read
            };
            assert_eq!(state.insert(mate, "before"), Z_OK);
            assert!(values(&state).is_empty(), "{key:#x}: none of its own yet");
            assert_eq!(state.entries.push(key, FIRST), Z_OK);
            assert_eq!(values(&state), [FIRST], "{key:#x}: held after {mate:#x}");
            assert_eq!(state.entries.push(key, LAST), Z_OK);
            assert_eq!(state.insert(mate, "after"), Z_OK);
            assert_eq!(values(&state), [LAST, FIRST], "{key:#x}: a replaced mate");
            assert_eq!(state.get(mate), Some("after"));
        }
    }

    /// A key no row holds reads no value, by its walk as by its read, where another key of its
    /// bucket holds one: the bucket is read from the key's own last value on. Turned red by a walk
    /// that starts at the bucket's head (`ConfigEntries::last_of`).
    #[test]
    fn a_key_not_held_reads_no_value_of_its_bucket() {
        let mut state = ConfigState::default();
        assert_eq!(state.insert(Z_CONFIG_TLS_ENABLE_MTLS_KEY, "true"), Z_OK);
        let connect = state.values(Z_CONFIG_CONNECT_KEY);
        assert!(connect.is_empty());
        assert_eq!(connect.iter().next(), None);
        assert_eq!(state.get(Z_CONFIG_CONNECT_KEY), None);
    }

    /// A key whose bucket holds another key's value alone reads as none until it is held itself, and
    /// each then reads its own value. Turned red by a read that takes the bucket's head for the
    /// key's (`ConfigEntries::last_of`).
    #[test]
    fn a_key_that_shares_a_held_keys_bucket_is_none_until_it_is_held() {
        const LIMITS: u8 = 0xC0;
        for (held, other) in [(LIMITS, Z_CONFIG_MODE_KEY), (Z_CONFIG_MODE_KEY, LIMITS)] {
            let mut entries = ConfigEntries::default();
            assert_eq!(entries.insert(held, "held"), Z_OK);
            assert_eq!(entries.get(other), None);
            assert_eq!(entries.values(other).count(), 0);
            assert_eq!(entries.insert(other, "other"), Z_OK);
            assert_eq!(entries.get(held), Some("held"));
            assert_eq!(entries.get(other), Some("other"));
        }
    }

    /// A pushed value takes a row of its own, so one past the config's rows is refused and the
    /// table keeps what it held. Turned red by a push that writes past the rows or into a held one.
    #[test]
    fn a_value_pushed_past_the_rows_is_refused_and_the_table_kept() {
        let mut entries = ConfigEntries::default();
        for at in 0..caps::CONFIG_ENTRIES {
            assert_eq!(entries.push(Z_CONFIG_CONNECT_KEY, "e"), Z_OK, "row {at}");
        }
        assert_eq!(
            entries.push(Z_CONFIG_CONNECT_KEY, "past"),
            Z_ERR_CONFIG_FAILED_INSERT
        );
        assert_eq!(
            entries.insert(Z_CONFIG_MODE_KEY, "peer"),
            Z_ERR_CONFIG_FAILED_INSERT
        );
        assert_eq!(
            entries.values(Z_CONFIG_CONNECT_KEY).count(),
            caps::CONFIG_ENTRIES
        );
        assert!(entries
            .values(Z_CONFIG_CONNECT_KEY)
            .all(|value| value == "e"));
        assert_eq!(entries.get(Z_CONFIG_MODE_KEY), None);
    }

    /// The pointer the door lent for one key stays where it was and reads its text across every
    /// insert of other keys: a replacement, a new key, and inserts refused once the text is full,
    /// where the dead text of the replaced value would have made room had the values held been
    /// moved. Turned red by an insert that moves a held value to make room.
    #[test]
    fn a_value_lent_for_one_key_stays_where_it_was_across_inserts_of_others() {
        let mut config = Config::new();
        let (first, second) = ("udp/0.0.0.0:7447", "tcp/0.0.0.0:7447");
        assert_eq!(config.insert(Z_CONFIG_LISTEN_KEY, first), Z_OK);
        assert_eq!(config.insert(Z_CONFIG_MODE_KEY, "peer"), Z_OK);
        let lent = config.get(Z_CONFIG_MODE_KEY);
        assert_eq!(config.insert(Z_CONFIG_LISTEN_KEY, second), Z_OK);
        assert_eq!(config.get(Z_CONFIG_MODE_KEY), lent);
        let used = first.len() + 1 + "peer".len() + 1 + second.len() + 1;
        let rest = value_of(caps::CONFIG_TEXT_BYTES - used - 1, b'c');
        assert_eq!(config.insert(Z_CONFIG_CONNECT_KEY, &rest), Z_OK);
        assert_eq!(
            config.insert(Z_CONFIG_LISTEN_KEY, ""),
            Z_ERR_CONFIG_FAILED_INSERT
        );
        assert_eq!(
            config.insert(Z_CONFIG_SESSION_ZID_KEY, ""),
            Z_ERR_CONFIG_FAILED_INSERT
        );
        assert_eq!(config.get(Z_CONFIG_MODE_KEY), lent);
        // SAFETY: a value the config lends is a C string while the config lives.
        assert_eq!(unsafe { CStr::from_ptr(lent) }.to_bytes(), b"peer");
        assert_eq!(config.text(Z_CONFIG_LISTEN_KEY).as_deref(), Some(second));
        assert_eq!(config.text(Z_CONFIG_CONNECT_KEY), Some(rest));
        assert!(config.get(Z_CONFIG_SESSION_ZID_KEY).is_null());
    }

    /// The value an insert replaces keeps its text taken while the config lives: a replacement
    /// fits only in the text after the last value, which the replaced value does not give back.
    /// Turned red by an insert that writes over the place it replaces or takes the dead text back.
    #[test]
    fn a_replaced_value_keeps_its_text_taken() {
        let mut config = Config::new();
        assert_eq!(config.insert(Z_CONFIG_SESSION_ZID_KEY, "a"), Z_OK);
        let one_past = value_of(caps::CONFIG_TEXT_BYTES - "a".len() - 1, b'b');
        assert_eq!(
            config.insert(Z_CONFIG_SESSION_ZID_KEY, &one_past),
            Z_ERR_CONFIG_FAILED_INSERT
        );
        assert_eq!(config.text(Z_CONFIG_SESSION_ZID_KEY).as_deref(), Some("a"));
        let exact = value_of(one_past.len() - 1, b'e');
        assert_eq!(config.insert(Z_CONFIG_SESSION_ZID_KEY, &exact), Z_OK);
        assert_eq!(config.text(Z_CONFIG_SESSION_ZID_KEY), Some(exact));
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
    /// insert and in a copy: an insert writes only past every value held, which is the invariant
    /// `get` reads its text by without checking it again. Values of several bytes a char make a
    /// write into another key's place a cut value here. Turned red by an insert that writes over a
    /// place another key holds.
    #[test]
    fn every_held_value_reads_back_whole_after_each_write() {
        fn check(entries: &ConfigEntries, expected: &[(u8, &str)]) {
            for &(key, value) in expected {
                let lent = entries.c_str(key).expect("a held key");
                // SAFETY: a held value is terminated in the text of `entries`, borrowed here.
                let lent = unsafe { CStr::from_ptr(lent) };
                assert_eq!(lent.to_str(), Ok(value), "key {key}");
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

    /// A null config is zenoh-pico's config of no property: it is copied as one, an insert makes one
    /// of it that holds the value and none of the defaults, and so is a copy of that; an insert
    /// refused leaves it null. Turned red by an insert or a clone that refuses it, by one that reads
    /// the defaults in the keys it does not hold, or by a copy that forgets which it is of.
    #[test]
    fn an_insert_into_a_null_config_makes_one_of_that_value_alone() {
        let null = || Config(z_owned_config_t::null_value());
        let held = |config: &Config| !config.0.handle.is_null();

        let (mut config, mut copy) = (null(), Config::new());
        // SAFETY: live configs; the copy's place held one, which the test gives up first.
        unsafe {
            z_config_drop(z_config_move(&mut copy.0));
            assert_eq!(z_config_clone(&mut copy.0, z_config_loan(&config.0)), Z_OK);
        }
        assert!(!held(&copy));

        let long = value_of(caps::CONFIG_TEXT_BYTES, b'a');
        assert_eq!(
            config.insert(Z_CONFIG_LISTEN_KEY, &long),
            Z_ERR_CONFIG_FAILED_INSERT
        );
        assert!(!held(&config));

        assert_eq!(config.insert(Z_CONFIG_LISTEN_KEY, "tcp/[::]:7447"), Z_OK);
        // SAFETY: as above, the copy null since.
        unsafe {
            assert_eq!(z_config_clone(&mut copy.0, z_config_loan(&config.0)), Z_OK);
        }
        for config in [&config, &copy] {
            assert!(held(config));
            assert_eq!(
                config.text(Z_CONFIG_LISTEN_KEY).as_deref(),
                Some("tcp/[::]:7447")
            );
            for (key, _) in PICO_DEFAULTS {
                assert_eq!(config.text(key), None, "{key:#x}");
            }
        }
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
        assert_eq!(code, Z_EINVAL);
        assert!(config.get(0).is_null());
    }

    /// With the process pools, a config and its clone are each a slot of them, not the heap's.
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

    /// A value written as the pieces it names, each through its own `write_str`.
    #[cfg(feature = "config-document")]
    struct Pieces(&'static [&'static str]);

    #[cfg(feature = "config-document")]
    impl ValueText for Pieces {
        fn write_text(&self, out: &mut dyn core::fmt::Write) -> core::fmt::Result {
            self.0.iter().try_for_each(|piece| out.write_str(piece))
        }
    }

    /// A value whose writer refuses after its first piece.
    #[cfg(feature = "config-document")]
    struct Failing;

    #[cfg(feature = "config-document")]
    impl ValueText for Failing {
        fn write_text(&self, out: &mut dyn core::fmt::Write) -> core::fmt::Result {
            out.write_str("tcp/")?;
            Err(core::fmt::Error)
        }
    }

    /// The values of one call are kept together, read back as the pieces they were written in,
    /// and a call one of whose writers fails keeps none of its values. Turned red by a write that
    /// places a value in its row before every value of the call is written.
    #[cfg(feature = "config-document")]
    #[test]
    fn the_values_of_one_call_are_kept_together_or_none_is() {
        let mut entries = ConfigEntries::default();
        let mode = Pieces(&["pe", "er"]);
        let listen = Pieces(&["tcp/", "127.0.0.1:7447"]);
        let both: [(u8, &dyn ValueText); 2] =
            [(Z_CONFIG_MODE_KEY, &mode), (Z_CONFIG_LISTEN_KEY, &listen)];
        assert_eq!(entries.insert_each(&both.into_iter()), Z_OK);
        assert_eq!(entries.get(Z_CONFIG_MODE_KEY), Some("peer"));
        assert_eq!(entries.get(Z_CONFIG_LISTEN_KEY), Some("tcp/127.0.0.1:7447"));
        let client = Pieces(&["client"]);
        let refused: [(u8, &dyn ValueText); 2] = [
            (Z_CONFIG_MODE_KEY, &client),
            (Z_CONFIG_CONNECT_KEY, &Failing),
        ];
        assert_eq!(
            entries.insert_each(&refused.into_iter()),
            Z_ERR_CONFIG_FAILED_INSERT
        );
        assert_eq!(entries.get(Z_CONFIG_MODE_KEY), Some("peer"));
        assert_eq!(entries.get(Z_CONFIG_CONNECT_KEY), None);
        let wide = Pieces(&["\u{e9}", "\u{65e5}"]);
        assert_eq!(
            entries.insert_each(&[(Z_CONFIG_SESSION_ZID_KEY, &wide)].into_iter()),
            Z_OK
        );
        assert_eq!(
            entries.get(Z_CONFIG_SESSION_ZID_KEY),
            Some("\u{e9}\u{65e5}")
        );
        assert_eq!(entries.get(Z_CONFIG_LISTEN_KEY), Some("tcp/127.0.0.1:7447"));
    }

    /// A value its key holds already takes no text and keeps the place a borrow of it reads, so a
    /// full text still takes it; a changed value finds no room and the call keeps the old one.
    /// Turned red by a call that writes a held value again.
    #[cfg(feature = "config-document")]
    #[test]
    fn a_value_held_already_is_not_written_again() {
        let mut config = Config::new();
        assert_eq!(config.insert(Z_CONFIG_MODE_KEY, "peer"), Z_OK);
        let lent = config.get(Z_CONFIG_MODE_KEY);
        let rest = value_of(caps::CONFIG_TEXT_BYTES - "peer".len() - 2, b'c');
        assert_eq!(config.insert(Z_CONFIG_CONNECT_KEY, &rest), Z_OK);
        // SAFETY: the config is live, holds a `ConfigState` and is borrowed nowhere else.
        let state = unsafe { &mut *(config.0.handle as *mut ConfigState) };
        let same = Pieces(&["pe", "er"]);
        assert_eq!(
            state.insert_each(&[(Z_CONFIG_MODE_KEY, &same)].into_iter()),
            Z_OK
        );
        assert_eq!(config.get(Z_CONFIG_MODE_KEY), lent);
        // SAFETY: as above.
        let state = unsafe { &mut *(config.0.handle as *mut ConfigState) };
        let changed = Pieces(&["client"]);
        assert_eq!(
            state.insert_each(&[(Z_CONFIG_MODE_KEY, &changed)].into_iter()),
            Z_ERR_CONFIG_FAILED_INSERT
        );
        assert_eq!(config.text(Z_CONFIG_MODE_KEY).as_deref(), Some("peer"));
    }

    /// New keys past the config's rows refuse the whole call: a held key named in it keeps its
    /// value. Turned red by a call that writes the keys that fit.
    #[cfg(feature = "config-document")]
    #[test]
    fn new_keys_past_the_rows_refuse_the_whole_call() {
        let mut entries = ConfigEntries::default();
        let keys = u8::try_from(caps::CONFIG_ENTRIES).expect("rows fit the key space");
        for key in 0..keys - 1 {
            assert_eq!(entries.insert(key, ""), Z_OK, "key {key}");
        }
        let (x, y, z) = (Pieces(&["x"]), Pieces(&["y"]), Pieces(&["z"]));
        assert_eq!(
            entries.insert_each(&[(0, &x), (keys - 1, &y), (keys, &z)].into_iter()),
            Z_ERR_CONFIG_FAILED_INSERT
        );
        assert_eq!(entries.get(0), Some(""));
        assert_eq!(entries.get(keys - 1), None);
        assert_eq!(
            entries.insert_each(&[(0, &x), (keys - 1, &y)].into_iter()),
            Z_OK
        );
        assert_eq!(entries.get(0), Some("x"));
        assert_eq!(entries.get(keys - 1), Some("y"));
    }

    /// A value that holds a NUL is refused, and the call keeps nothing. Turned red by a call that
    /// lends a value cut at its NUL.
    #[cfg(feature = "config-document")]
    #[test]
    fn a_value_with_a_nul_is_refused() {
        let mut entries = ConfigEntries::default();
        let (peer, nul) = (Pieces(&["peer"]), Pieces(&["tcp/", "\0"]));
        assert_eq!(
            entries.insert_each(
                &[(Z_CONFIG_MODE_KEY, &peer), (Z_CONFIG_LISTEN_KEY, &nul)].into_iter()
            ),
            Z_ERR_CONFIG_FAILED_INSERT
        );
        assert_eq!(entries.get(Z_CONFIG_MODE_KEY), None);
        assert_eq!(entries.get(Z_CONFIG_LISTEN_KEY), None);
    }

    /// The values named for one key replace every value it holds, the first named read first, as
    /// zenoh-pico's open reads the value pushed last first; a key not named keeps its row, and the
    /// same values handed again are not written again. Turned red by a call that keeps a value the
    /// key held, holds the values so the last named is read first, or writes held values again.
    #[cfg(feature = "config-document")]
    #[test]
    fn the_values_named_for_a_key_replace_every_value_it_holds() {
        let mut entries = ConfigEntries::default();
        assert_eq!(entries.push(Z_CONFIG_CONNECT_KEY, "tcp/old-1"), Z_OK);
        assert_eq!(entries.insert(Z_CONFIG_MODE_KEY, "peer"), Z_OK);
        assert_eq!(entries.push(Z_CONFIG_CONNECT_KEY, "tcp/old-2"), Z_OK);
        let (a, b) = (Pieces(&["tcp/", "a"]), Pieces(&["tcp/b"]));
        let named = [(Z_CONFIG_CONNECT_KEY, &a), (Z_CONFIG_CONNECT_KEY, &b)];
        assert_eq!(entries.insert_each(&named.into_iter()), Z_OK);
        let connect = |entries: &ConfigEntries| {
            entries
                .values(Z_CONFIG_CONNECT_KEY)
                .map(String::from)
                .collect::<Vec<_>>()
        };
        assert_eq!(connect(&entries), ["tcp/a", "tcp/b"]);
        assert_eq!(entries.get(Z_CONFIG_CONNECT_KEY), Some("tcp/a"));
        assert_eq!(entries.get(Z_CONFIG_MODE_KEY), Some("peer"));
        let lent = entries.get(Z_CONFIG_CONNECT_KEY).map(str::as_ptr);
        assert_eq!(entries.insert_each(&named.into_iter()), Z_OK);
        assert_eq!(entries.get(Z_CONFIG_CONNECT_KEY).map(str::as_ptr), lent);
        let reversed = [(Z_CONFIG_CONNECT_KEY, &b), (Z_CONFIG_CONNECT_KEY, &a)];
        assert_eq!(entries.insert_each(&reversed.into_iter()), Z_OK);
        assert_eq!(connect(&entries), ["tcp/b", "tcp/a"]);
        let one = Pieces(&["tcp/c"]);
        assert_eq!(
            entries.insert_each(&[(Z_CONFIG_CONNECT_KEY, &one)].into_iter()),
            Z_OK
        );
        assert_eq!(connect(&entries), ["tcp/c"]);
        assert_eq!(entries.get(Z_CONFIG_MODE_KEY), Some("peer"));
    }

    /// Only the key zenoh-pico's insert pushes takes several values in one call; any other key
    /// named twice is refused and the config keeps nothing. Turned red by a call that keeps the
    /// last value of a key named twice.
    #[cfg(feature = "config-document")]
    #[test]
    fn only_the_pushed_key_takes_several_values_in_one_call() {
        let config = Config::new();
        // SAFETY: the config is live, holds a `ConfigState` and is borrowed nowhere else.
        let state = unsafe { &mut *(config.0.handle as *mut ConfigState) };
        let (peer, client) = (Pieces(&["peer"]), Pieces(&["client"]));
        assert_eq!(
            state.insert_each(
                &[(Z_CONFIG_MODE_KEY, &peer), (Z_CONFIG_MODE_KEY, &client)].into_iter()
            ),
            Z_ERR_CONFIG_FAILED_INSERT
        );
        assert_eq!(state.get(Z_CONFIG_MODE_KEY), None);
        let (a, b) = (Pieces(&["tcp/a"]), Pieces(&["tcp/b"]));
        assert_eq!(
            state
                .insert_each(&[(Z_CONFIG_CONNECT_KEY, &a), (Z_CONFIG_CONNECT_KEY, &b)].into_iter()),
            Z_OK
        );
        assert_eq!(
            state
                .values(Z_CONFIG_CONNECT_KEY)
                .iter()
                .collect::<Vec<_>>(),
            ["tcp/a", "tcp/b"]
        );
    }

    /// The limits key, whose value its insert judges, is refused by the call that writes several
    /// keys, and the config keeps what it held. Turned red by a call that records it unjudged.
    #[cfg(all(feature = "config-document", feature = "config-limits"))]
    #[test]
    fn the_limits_key_is_refused_by_the_call_of_several_keys() {
        use crate::config_limits::ZEXT_CONFIG_LIMITS_KEY as LIMITS;
        use crate::result::Z_ERR_CONFIG_INVALID_VALUE;
        let config = Config::new();
        // SAFETY: the config is live, holds a `ConfigState` and is borrowed nowhere else.
        let state = unsafe { &mut *(config.0.handle as *mut ConfigState) };
        let (peer, limits) = (Pieces(&["peer"]), Pieces(&["MAX_SUBSCRIPTIONS=1"]));
        assert_eq!(
            state.insert_each(&[(Z_CONFIG_MODE_KEY, &peer), (LIMITS, &limits)].into_iter()),
            Z_ERR_CONFIG_INVALID_VALUE
        );
        assert_eq!(config.text(Z_CONFIG_MODE_KEY).as_deref(), Some("client"));
        assert!(config.get(LIMITS).is_null());
    }
}
