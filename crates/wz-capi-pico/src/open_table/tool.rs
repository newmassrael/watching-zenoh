// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What makes a table and tells one as text, for the library of the host that does it
//! (`wz-capi-open-table`). It is Rust's and not a door: no library a device runs exports a name of
//! it, and what it takes and answers is a document, bytes and a code.

use alloc::string::String;
use alloc::vec::Vec;
use core::ffi::CStr;

pub use super::door::ZEXT_OPEN_TABLE_BOUND as BOUND;
use crate::abi::{z_loaned_config_t, z_owned_config_t};
use crate::config::ConfigState;
use crate::result::{ZResult, ZEXT_ERR_UNSUPPORTED, Z_EINVAL, Z_ERR_NULL, Z_OK};

/// What `config` states as a table's bytes; `config` is lent and stays as it was. `flags` is 0 or
/// [`BOUND`].
///
/// `Z_ERR_NULL` for a NULL config; `Z_EINVAL` for a flag only a table's own head holds, and
/// `ZEXT_ERR_UNSUPPORTED` for one this library does not name; `Z_ERR_CONFIG_INVALID_VALUE` for a
/// config that states a secret, the log naming its key and never its value; the code `z_open`
/// refuses the config with. What only the device brings is judged at the open alone.
///
/// # Safety
/// `config` is null or a live loaned config.
pub unsafe fn table_of_config(
    config: *const z_loaned_config_t,
    flags: u32,
) -> Result<Vec<u8>, ZResult> {
    let mut made = Err(Z_EINVAL);
    let code = crate::ffi::step(|| {
        crate::ffi::guarded(|| {
            let _told = crate::ffi::HandsOn;
            let Some(state) = crate::abi::handle_ref::<z_loaned_config_t, ConfigState>(config)
            else {
                return Z_ERR_NULL;
            };
            if flags & !super::frame::KNOWN_FLAGS != 0 {
                return ZEXT_ERR_UNSUPPORTED;
            }
            if flags & !BOUND != 0 {
                return Z_EINVAL;
            }
            made = super::write::table_of(state, flags);
            Z_OK
        })
    });
    match code {
        Z_OK => made,
        refused => Err(refused),
    }
}

/// [`table_of_config`] of the config `document` states, as `zext_config_apply_document` reads it, and
/// that door's code where it refuses the document.
pub fn table_of_document(document: &CStr, flags: u32) -> Result<Vec<u8>, ZResult> {
    let mut config = z_owned_config_t::null_value();
    // SAFETY: a config of this frame, made, stated and dropped here, and a C string.
    unsafe {
        let code = crate::ffi::step(|| crate::config::z_config_default(&mut config));
        if code != Z_OK {
            return Err(code);
        }
        let loaned = crate::config::z_config_loan_mut(&mut config);
        let code = crate::ffi::step(|| {
            crate::config_policy::zext_config_apply_document(loaned, document.as_ptr())
        });
        let made = match code {
            Z_OK => table_of_config(crate::config::z_config_loan(&config), flags),
            refused => Err(refused),
        };
        crate::config::z_config_drop(crate::config::z_config_move(&mut config));
        made
    }
}

/// What the table `bytes` are states as text for a person to read, and what it leaves unsaid with the
/// value this library gives it. `bytes` may lie at any address. A secret is told by its length.
///
/// `ZEXT_ERR_UNSUPPORTED` for a table of another layout; `Z_EINVAL` for bytes that are no table;
/// `Z_ERR_SYSTEM_OUT_OF_MEMORY` for a heap with no room.
pub fn text_of(bytes: &[u8]) -> Result<String, ZResult> {
    let mut told = Err(Z_EINVAL);
    let code = crate::ffi::step(|| {
        crate::ffi::guarded(|| {
            let _told = crate::ffi::HandsOn;
            told = super::text::text_of(bytes);
            Z_OK
        })
    });
    match code {
        Z_OK => told,
        refused => Err(refused),
    }
}
