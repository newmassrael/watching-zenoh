// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The doors of a table: a session opened from one (`zext_open_from`), a config written into one
//! (`zext_open_table_from_config`), and one told as text (`zext_open_table_to_text`).
//!
//! An open from a table states the table of a config of its own and hands that config to
//! `zext_open`: from there on there is one open, one judge and one session.

use core::ffi::c_void;

use super::frame::{Table, ASKS_TRANSPORT, DIGEST_AT, FLAGS_AT, HEAD_BYTES, NO_TABLE};
use super::taken;
pub use super::values::zext_open_value_t;
use super::values::Values;
use crate::abi::{z_loaned_config_t, z_moved_config_t, z_owned_config_t};
use crate::config::{ConfigState, Z_CONFIG_SESSION_ZID_KEY};
use crate::open_declared::{forgo_open, zext_open, zext_open_options_t};
use crate::result::{
    ZResult, ZEXT_ERR_UNSUPPORTED, Z_EINVAL, Z_ERR_CONFIG_INVALID_VALUE, Z_ERR_NULL, Z_OK,
};
use crate::session::{z_open_options_t, z_owned_session_t};
use crate::zid::z_id_t;

/// What a table's head says of it (`ZEXT_OPEN_TABLE_*`).
pub type zext_open_table_flags_t = u32;
/// Opened by the build it was made for alone.
pub const ZEXT_OPEN_TABLE_BOUND: zext_open_table_flags_t = super::frame::BOUND;
/// It waits for the program's transport.
pub const ZEXT_OPEN_TABLE_ASKS_TRANSPORT: zext_open_table_flags_t = ASKS_TRANSPORT;
/// It names values the device brings.
pub const ZEXT_OPEN_TABLE_ASKS_VALUES: zext_open_table_flags_t = super::frame::ASKS_VALUES;

/// The head of a table, all of it a program may read; the rest follows it.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct zext_open_table_t {
    /// The bytes of this struct.
    pub struct_size: usize,
    /// Zero: with it `struct_size` takes 8 bytes on every target; no byte on a 64-bit one.
    pub reserved_size: [u8; 8 - core::mem::size_of::<usize>()],
    /// How the bytes after it are laid out.
    pub table_format: u32,
    /// Every byte of the table, this struct's among them.
    pub table_size: u32,
    /// `ZEXT_OPEN_TABLE_*`.
    pub flags: zext_open_table_flags_t,
    /// The conformance digest of the library that made it.
    pub digest: [u8; 32],
    /// Zero.
    pub reserved: [u8; 4],
}

// The head as the codec reads it, the same on every target.
const _: () = {
    use core::mem::{offset_of, size_of};
    assert!(size_of::<zext_open_table_t>() == HEAD_BYTES);
    assert!(offset_of!(zext_open_table_t, table_format) == 8);
    assert!(offset_of!(zext_open_table_t, table_size) == 12);
    assert!(offset_of!(zext_open_table_t, flags) == FLAGS_AT);
    assert!(offset_of!(zext_open_table_t, digest) == DIGEST_AT);
};

/// What one device brings to an open from a table. Sized by the program (`crate::sized_in`); all
/// zero brings nothing.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct zext_open_device_t {
    /// The bytes of the struct the program was compiled with.
    pub struct_size: usize,
    /// The session's id, in place of the table's; or NULL.
    pub zid: *const z_id_t,
    /// A `zext_loaned_transport_t`, as `zext_config_set_transport` takes it; or NULL. A pointer of
    /// no type in every build, so one that has no such door refuses it by `ZEXT_ERR_UNSUPPORTED`.
    pub transport: *const c_void,
    /// A `zext_loaned_time_base_t`, likewise.
    pub time_base: *const c_void,
    /// A `zext_loaned_entropy_t`, likewise.
    pub entropy: *const c_void,
    /// The memory the session lies in, as `zext_config_set_session_region` takes it; or NULL.
    pub region: *mut c_void,
    /// Its bytes.
    pub region_len: usize,
    /// `value_count` values, in any order.
    pub values: *const zext_open_value_t,
    /// How many there are.
    pub value_count: usize,
    /// The node's own address, in place of the table's.
    pub owned_address: [u8; 16],
    /// 0 for none, 4 for one of IPv4 and 16 for one of IPv6.
    pub owned_address_len: u8,
    /// Zero.
    pub reserved: [u8; core::mem::size_of::<usize>() - 1],
}

// The layout `zext.h` declares.
const _: () = {
    use core::mem::{offset_of, size_of};
    const WORD: usize = size_of::<usize>();
    assert!(offset_of!(zext_open_device_t, zid) == WORD);
    assert!(offset_of!(zext_open_device_t, transport) == 2 * WORD);
    assert!(offset_of!(zext_open_device_t, time_base) == 3 * WORD);
    assert!(offset_of!(zext_open_device_t, entropy) == 4 * WORD);
    assert!(offset_of!(zext_open_device_t, region) == 5 * WORD);
    assert!(offset_of!(zext_open_device_t, region_len) == 6 * WORD);
    assert!(offset_of!(zext_open_device_t, values) == 7 * WORD);
    assert!(offset_of!(zext_open_device_t, value_count) == 8 * WORD);
    assert!(offset_of!(zext_open_device_t, owned_address) == 9 * WORD);
    assert!(offset_of!(zext_open_device_t, owned_address_len) == 16 + 9 * WORD);
    assert!(offset_of!(zext_open_device_t, reserved) == 17 + 9 * WORD);
    assert!(size_of::<zext_open_device_t>() == 16 + 10 * WORD);
};

impl zext_open_device_t {
    /// Nothing brought.
    pub(crate) const NOTHING: Self = Self {
        struct_size: core::mem::size_of::<Self>(),
        zid: core::ptr::null(),
        transport: core::ptr::null(),
        time_base: core::ptr::null(),
        entropy: core::ptr::null(),
        region: core::ptr::null_mut(),
        region_len: 0,
        values: core::ptr::null(),
        value_count: 0,
        owned_address: [0; 16],
        owned_address_len: 0,
        reserved: [0; core::mem::size_of::<usize>() - 1],
    };
}

// SAFETY: `#[repr(C)]`, `struct_size` first, and all zero brings nothing.
crate::sized_in::sized_in!(unsafe zext_open_device_t, reserved: [reserved]);

/// The table the `len` bytes at `table` are, none read past them.
///
/// # Safety
/// `table` points to `len` bytes, readable and unchanged for `'static`.
pub(super) unsafe fn table_at(
    table: *const zext_open_table_t,
    len: usize,
) -> Result<Table<'static>, ZResult> {
    let words = table.cast::<u32>();
    if !words.is_aligned() {
        wz_session_core::diag_error!("an open table lies at a multiple of 4 bytes");
        return Err(NO_TABLE);
    }
    // No object is longer, and no table is a part of a word.
    if isize::try_from(len).is_err() || !len.is_multiple_of(4) {
        return Err(NO_TABLE);
    }
    // SAFETY: the caller's: as many readable bytes, which nothing writes.
    Table::of(unsafe { core::slice::from_raw_parts(words, len / 4) })
}

/// The text `Z_CONFIG_SESSION_ZID_KEY` names `zid` by, its bytes in the order written.
fn zid_text(zid: &z_id_t) -> [u8; 36] {
    // The zeros before the digits of the number are the buffer's own.
    let mut digits = [b'0'; 32];
    wz_session_core::text_out::hexadecimal(u128::from_be_bytes(zid.id), &mut digits);
    let mut digits = digits.into_iter();
    let mut text = [b'-'; 36];
    for (at, place) in text.iter_mut().enumerate() {
        if !matches!(at, 8 | 13 | 18 | 23) {
            *place = digits.next().unwrap_or(b'0');
        }
    }
    text
}

/// What the device brings beside its values, stated of `config` through the doors a program states
/// it by.
///
/// # Safety
/// `config` is a live loaned config nothing else reads, and what `device` points to is as
/// [`zext_open_from`] requires.
unsafe fn state_device(
    config: *mut z_loaned_config_t,
    device: &zext_open_device_t,
) -> Result<(), ZResult> {
    let brought = [
        (device.transport, cfg!(feature = "app-transport")),
        (device.time_base, cfg!(feature = "time-base")),
        (device.entropy, cfg!(feature = "entropy-source")),
        (
            device.region.cast_const(),
            cfg!(feature = "object-pool-region"),
        ),
    ];
    if brought.iter().any(|(at, taken)| !at.is_null() && !taken) {
        return Err(ZEXT_ERR_UNSUPPORTED);
    }
    // One step of the open's, whichever door refuses.
    taken(crate::ffi::step(|| {
        let code = Z_OK;
        #[cfg(feature = "app-transport")]
        let code = match code {
            Z_OK if !device.transport.is_null() => {
                crate::app_transport::zext_config_set_transport(config, device.transport.cast())
            }
            code => code,
        };
        #[cfg(feature = "time-base")]
        let code = match code {
            Z_OK if !device.time_base.is_null() => {
                crate::time_base::zext_config_set_time_base(config, device.time_base.cast())
            }
            code => code,
        };
        #[cfg(feature = "entropy-source")]
        let code = match code {
            Z_OK if !device.entropy.is_null() => {
                crate::entropy::zext_config_set_entropy(config, device.entropy.cast())
            }
            code => code,
        };
        #[cfg(feature = "object-pool-region")]
        let code = match code {
            Z_OK if !device.region.is_null() => {
                crate::session_region::zext_config_set_session_region(
                    config,
                    device.region,
                    device.region_len,
                )
            }
            code => code,
        };
        code
    }))?;
    // SAFETY: the caller's: a live config nothing else reads.
    let state = unsafe { &mut *((*config).handle as *mut ConfigState) };
    if let Some(zid) = device.zid.as_ref() {
        let text = zid_text(zid);
        let text = core::str::from_utf8(&text).map_err(|_| Z_EINVAL)?;
        taken(state.insert(Z_CONFIG_SESSION_ZID_KEY, text))?;
    }
    if device.owned_address_len != 0 {
        let address = device
            .owned_address
            .get(..usize::from(device.owned_address_len))
            .ok_or(Z_EINVAL)?;
        state.policies.state_owned_address(address)?;
    }
    Ok(())
}

/// What `table` and `device` state, stated of a config made in `config`.
///
/// # Safety
/// As [`zext_open_from`]'s of `table` and `device`; `config` is a null config.
pub(super) unsafe fn state_open(
    config: &mut z_owned_config_t,
    table: *const zext_open_table_t,
    len: usize,
    device: *const zext_open_device_t,
) -> Result<(), ZResult> {
    if table.is_null() {
        return Err(Z_ERR_NULL);
    }
    let table = table_at(table, len)?;
    table.admit_build()?;
    let device = if device.is_null() {
        zext_open_device_t::NOTHING
    } else {
        crate::sized_in::read_in(device)?
    };
    if device.reserved != [0; core::mem::size_of::<usize>() - 1] {
        return Err(ZEXT_ERR_UNSUPPORTED);
    }
    if !matches!(device.owned_address_len, 0 | 4 | 16) {
        return Err(Z_EINVAL);
    }
    if table.flags & ASKS_TRANSPORT != 0 && device.transport.is_null() {
        wz_session_core::diag_error!(
            "zext_open_from: the table waits for the program's transport and is handed none"
        );
        return Err(Z_ERR_CONFIG_INVALID_VALUE);
    }
    let values = Values::of(device.values, device.value_count)?;
    taken(crate::ffi::step(|| crate::config::z_config_default(config)))?;
    let state = &mut *(config.handle as *mut ConfigState);
    super::state::state_config(state, &table, &values)?;
    state_device(core::ptr::from_mut(config).cast(), &device)
}

/// Open a session as `zext_open` does, on what the table of `len` bytes at `table` states in place of a
/// config, with what `device` brings; `device` NULL brings nothing. `options` and `ext` are
/// `zext_open`'s, and a refused open lets go of them as `zext_open` does of a config it refuses.
///
/// `Z_ERR_NULL` for a NULL session or table, or a value with no name or data. `ZEXT_ERR_UNSUPPORTED`
/// for a table of another layout than this library reads, for one bound to another build, for one that
/// states what this library does not have, the log naming it, for what `device` brings and this
/// library takes no such thing, for a reserved byte set, and for a 16-byte own address. `Z_EINVAL` for
/// a table that is not at a multiple of 4, for bytes that are no table, a table whose length is not
/// `len` among them, a `device` whose `struct_size` is short of the base, or an own address of
/// another length than 0, 4 and 16. `Z_ERR_CONFIG_INVALID_VALUE` for a value the table names and
/// `device` does not bring, one it does not name and one brought twice, and for a table that asks a
/// transport and is handed none. Every other answer is `zext_open`'s for the config the table was made
/// of.
///
/// # Safety
/// `session`, `options` and `ext` as `zext_open` requires. `table` is null or `len` bytes, readable
/// and unchanged until the session is dropped. `device` is null or holds its `struct_size` readable
/// bytes, each pointer in it null or as the door of its kind takes it, and its values as
/// `zext_open_value_t` says; all of it is read during the call alone.
#[no_mangle]
pub unsafe extern "C" fn zext_open_from(
    session: *mut z_owned_session_t,
    table: *const zext_open_table_t,
    len: usize,
    device: *const zext_open_device_t,
    options: *const z_open_options_t,
    ext: *const zext_open_options_t,
) -> ZResult {
    crate::ffi::guarded(|| {
        let _told = crate::ffi::HandsOn;
        let mut config = z_owned_config_t::null_value();
        let stated = state_open(&mut config, table, len, device);
        let config = core::ptr::from_mut(&mut config).cast::<z_moved_config_t>();
        match stated {
            Ok(()) => crate::ffi::step(|| zext_open(session, config, options, ext)),
            Err(code) => {
                forgo_open(session, config, ext);
                code
            }
        }
    })
}

/// Write what `config` states as a table into `table`, which owns the bytes; `config` is lent and
/// stays as it was. `flags` is 0 or `ZEXT_OPEN_TABLE_BOUND`.
///
/// `Z_OK`; `Z_ERR_NULL` for a NULL argument; `Z_EINVAL` for a flag only a table's own head holds, and
/// `ZEXT_ERR_UNSUPPORTED` for one this library does not name; `Z_ERR_CONFIG_INVALID_VALUE` for a config that states a secret, the log naming its key and never its
/// value; the code `z_open` refuses the config with. What only the device brings is judged at the open
/// alone: a config that names a value of a device's, one that waits for a transport it was not handed,
/// an own address it does not have, and the material of its TLS files. The slice is null on every
/// refusal.
///
/// # Safety
/// `table` is null or a writable slice that owns nothing; `config` is null or a live loaned config.
#[cfg(feature = "open-table-tool")]
#[no_mangle]
pub unsafe extern "C" fn zext_open_table_from_config(
    table: *mut crate::abi::z_owned_slice_t,
    config: *const z_loaned_config_t,
    flags: zext_open_table_flags_t,
) -> ZResult {
    crate::ffi::guarded(|| {
        let _told = crate::ffi::HandsOn;
        if table.is_null() {
            return Z_ERR_NULL;
        }
        crate::bytes::z_internal_slice_null(table);
        let Some(state) = crate::abi::handle_ref::<z_loaned_config_t, ConfigState>(config) else {
            return Z_ERR_NULL;
        };
        if flags & !super::frame::KNOWN_FLAGS != 0 {
            return ZEXT_ERR_UNSUPPORTED;
        }
        if flags & !ZEXT_OPEN_TABLE_BOUND != 0 {
            return Z_EINVAL;
        }
        match super::write::table_of(state, flags) {
            Ok(bytes) => crate::ffi::step(|| {
                crate::bytes::z_slice_copy_from_buf(table, bytes.as_ptr(), bytes.len())
            }),
            Err(code) => code,
        }
    })
}

/// Write what the table of `len` bytes at `table` states as text for a person to read, and what it
/// leaves unsaid with the value this library gives it, into `text`. `table` may lie at any address. A
/// secret is told by its length.
///
/// `Z_OK`; `Z_ERR_NULL` for a NULL argument; `ZEXT_ERR_UNSUPPORTED` for a table of another layout;
/// `Z_EINVAL` for bytes that are no table; `Z_ERR_SYSTEM_OUT_OF_MEMORY` for a heap with no room. The
/// string is null on every refusal.
///
/// # Safety
/// `text` is null or a writable string that owns nothing; `table` is null or `len` readable bytes.
#[cfg(feature = "open-table-tool")]
#[no_mangle]
pub unsafe extern "C" fn zext_open_table_to_text(
    text: *mut crate::abi::z_owned_string_t,
    table: *const c_void,
    len: usize,
) -> ZResult {
    crate::ffi::guarded(|| {
        let _told = crate::ffi::HandsOn;
        if text.is_null() {
            return Z_ERR_NULL;
        }
        crate::bytes::z_internal_string_null(text);
        if table.is_null() {
            return Z_ERR_NULL;
        }
        // Longer than any object, which no slice may be.
        if isize::try_from(len).is_err() {
            return NO_TABLE;
        }
        // SAFETY: the caller's: as many readable bytes.
        match super::text::text_of(core::slice::from_raw_parts(table.cast(), len)) {
            Ok(told) => crate::ffi::step(|| {
                crate::bytes::z_string_copy_from_substr(text, told.as_ptr().cast(), told.len())
            }),
            Err(code) => code,
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config_policy::tests::Config;
    use crate::open_table::format_2;
    use crate::open_table::frame::{FORMAT, OWN_DIGEST};
    use crate::open_table::tests::{
        bringing, bytes_of, stated, table, table_as, value, words, FLAGS, LAYOUT, LEN,
    };

    /// The other words of a head.
    const SIZE: usize = 0;
    const SIZE_PAST: usize = 1;
    const RESERVED: usize = 13;

    /// A length that is not the table's is refused with no byte past it read, one no object has among
    /// them. Turned red by a table read as far as its head says.
    #[test]
    fn a_length_that_is_not_the_tables_is_refused() {
        let whole = core::mem::size_of_val(&format_2::TABLE);
        let read = |len: usize| {
            // SAFETY: as many bytes of a table, or fewer. The length no object has is refused unread, and
            // so is every other for what it is.
            unsafe { table_at(format_2::TABLE.as_ptr().cast(), len) }.err()
        };
        assert_eq!(read(whole), None, "CONTROL");
        for len in [
            0,
            1,
            4,
            15,
            HEAD_BYTES - 1,
            HEAD_BYTES,
            whole - 4,
            whole - 1,
        ] {
            assert_eq!(read(len), Some(NO_TABLE), "{len}");
        }
        assert_eq!(read(usize::MAX), Some(NO_TABLE));
        assert_eq!(read(usize::MAX - 3), Some(NO_TABLE));
        let mut longer = format_2::TABLE.to_vec();
        longer.push(0);
        let read = stated(&longer, &bringing(&[value(c"router", b"192.0.2.1")]));
        assert_eq!(read.err(), Some(NO_TABLE), "a word past the table");
    }

    /// A head that is none, one at no multiple of 4 and one of another layout are each refused by the
    /// code the header names, before anything of the table is read. Turned red by another layout read as
    /// this one's, or by an address taken as it is.
    #[test]
    fn a_head_this_library_does_not_read_is_refused() {
        let read = |table: &[u32]| stated(table, &zext_open_device_t::NOTHING).err();
        let with = |at: usize, number: u32| {
            let mut table = table(&[]);
            table[at] = number.to_le();
            table
        };
        assert_eq!(
            read(&table(&[])),
            None,
            "CONTROL: a table that states nothing"
        );
        assert_eq!(read(&with(LAYOUT, 0)), Some(Z_EINVAL), "the layout 0");
        for other in [FORMAT - 1, FORMAT + 1] {
            let code = read(&with(LAYOUT, other));
            assert_eq!(code, Some(ZEXT_ERR_UNSUPPORTED), "the layout {other}");
        }
        assert_eq!(
            read(&with(SIZE, 52)),
            Some(Z_EINVAL),
            "a head short of this one"
        );
        assert_eq!(
            read(&with(SIZE, 54)),
            Some(Z_EINVAL),
            "a head of no whole words"
        );
        assert_eq!(
            read(&with(SIZE, 60)),
            Some(Z_EINVAL),
            "no room for the head"
        );
        for (at, says) in [
            (SIZE_PAST, "the bytes the size leaves on a 32-bit target"),
            (FLAGS, "a flag"),
            (RESERVED, "a reserved byte"),
        ] {
            assert_eq!(
                read(&with(at, 1 << 7)),
                Some(ZEXT_ERR_UNSUPPORTED),
                "{says}"
            );
        }
        // A later head, longer: what it says past this one's is none or is refused.
        for (more, answer) in [(0, None), (1, Some(ZEXT_ERR_UNSUPPORTED))] {
            let mut longer = table(&[]);
            longer.push(more);
            longer[SIZE] = 60u32.to_le();
            longer[LEN] = 60u32.to_le();
            assert_eq!(read(&longer), answer);
        }
        let shifted = words([[0; 2].as_slice(), &bytes_of(&table(&[])), &[0; 2]].concat());
        let at = shifted.as_ptr().cast::<u8>().wrapping_add(2);
        // SAFETY: the bytes of a table, at no multiple of 4.
        let read = unsafe { table_at(at.cast(), HEAD_BYTES) };
        assert_eq!(read.err(), Some(Z_EINVAL));
    }

    /// The device is read as every struct a program sizes. Turned red by a member read past the size the
    /// program states.
    #[test]
    fn a_device_is_read_as_far_as_its_program_sized_it() {
        let table = table(&[]);
        crate::sized_in::the_size_rule_holds::<zext_open_device_t>(
            &zext_open_device_t::NOTHING,
            Z_OK,
            |device| {
                let mut config = Config(z_owned_config_t::null_value());
                // SAFETY: a live table, and a device of the bytes its size says.
                let read =
                    unsafe { state_open(&mut config.0, table.as_ptr().cast(), HEAD_BYTES, device) };
                read.err().unwrap_or(Z_OK)
            },
        );
    }

    /// The options of the open are read as every struct a program sizes, whether the table is one the open
    /// takes or refuses: that one's own code is the answer then, whatever the options. No session is asked
    /// for, so an open that takes both goes no further. Turned red by options read whole, whatever their
    /// size.
    #[test]
    fn the_options_of_an_open_from_a_table_are_read_as_far_as_their_program_sized_them() {
        let later = table_as(FORMAT + 1, OWN_DIGEST, 0, &[]);
        let from = |table: &[u32], ext: *const zext_open_options_t| {
            let (none, at) = (core::ptr::null(), table.as_ptr().cast());
            let len = core::mem::size_of_val(table);
            // SAFETY: a table of as many bytes, and options of the bytes their size says.
            unsafe { zext_open_from(core::ptr::null_mut(), at, len, none, core::ptr::null(), ext) }
        };
        let taken = table(&[]);
        crate::sized_in::the_size_rule_holds(&zext_open_options_t::DEFAULT, Z_ERR_NULL, |ext| {
            assert_eq!(from(&later, ext), ZEXT_ERR_UNSUPPORTED);
            from(&taken, ext)
        });
    }
}
