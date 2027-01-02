// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! No block a config's secret lay in is given back holding it: replaced, copied or dropped, and
//! stated as a leaf or in an object. The allocator that looks is this executable's own, which is
//! why the file is an executable of its own.

use wz_test_panics as _;

use std::ffi::{CStr, CString};

#[path = "../../wz-platform/tests/support/freed_secret.rs"]
mod freed_secret;

use freed_secret::{left_by, FreedSecrets};
use wz_capi_c::abi::{z_moved_config_t, z_owned_config_t};
use wz_capi_c::config::{
    z_config_clone, z_config_default, z_config_drop, z_config_loan, z_config_loan_mut,
    zc_config_from_file, zc_config_insert_json5,
};
use wz_capi_c::result::Z_OK;

#[global_allocator]
static GLOBAL: FreedSecrets = FreedSecrets;

const SECRETS: &[&[u8]] = &[b"0badc0de-key", b"0badc0de-word"];

/// A place no config is written in yet.
fn place() -> z_owned_config_t {
    // SAFETY: a config's place is plain bytes, and all zeros is one of no config.
    unsafe { std::mem::zeroed() }
}

fn insert(config: &mut z_owned_config_t, key: &CStr, value: &CStr) {
    // SAFETY: a live config, and two NUL-terminated texts.
    let code =
        unsafe { zc_config_insert_json5(z_config_loan_mut(config), key.as_ptr(), value.as_ptr()) };
    assert_eq!(code, Z_OK, "{key:?}");
}

fn end(mut config: z_owned_config_t) {
    // SAFETY: a config this test owns, dropped once.
    unsafe { z_config_drop((&mut config as *mut z_owned_config_t).cast::<z_moved_config_t>()) };
}

/// The document this library writes of a config to read it itself, at an open and at a validation,
/// and the file one is read from. Turned red by either text dropped as it is
/// (`ConfigDocument::read_nested`, `read_file_text`), by the document read of them
/// (`install_parsed`), or by a statement the config refuses.
#[test]
fn a_config_read_whole_leaves_no_secret() {
    let path = std::env::temp_dir().join(format!("wz-config-secret-{}", std::process::id()));
    let document = "{ connect: { endpoints: ['tls/h:1#connect_private_key_raw=0badc0de-key'] } }";
    std::fs::write(&path, document).expect("a file");
    let named = CString::new(path.to_str().expect("a UTF-8 directory")).expect("no NUL");
    let left = left_by(SECRETS, || {
        let mut config = place();
        // SAFETY: a place for one config, and a NUL-terminated path.
        assert_eq!(
            unsafe { zc_config_from_file(&mut config, named.as_ptr()) },
            Z_OK
        );
        #[cfg(feature = "config-verdict")]
        {
            use wz_capi_c::config_verdict_rows::{
                wz_capi_c_config_validate, wz_capi_c_config_verdict_drop,
                wz_capi_c_owned_config_verdict_t,
            };
            // SAFETY: a verdict's place is plain bytes, and all zeros is one of no verdict.
            let mut verdict: wz_capi_c_owned_config_verdict_t = unsafe { std::mem::zeroed() };
            // SAFETY: a live config, and a place for one verdict.
            let _ = unsafe { wz_capi_c_config_validate(z_config_loan(&config), &mut verdict) };
            // SAFETY: a verdict this test owns, dropped once.
            unsafe {
                wz_capi_c_config_verdict_drop(
                    (&mut verdict as *mut wz_capi_c_owned_config_verdict_t).cast(),
                )
            };
        }
        // An id no session has is refused, stored nowhere.
        // SAFETY: a live config, and C strings.
        let refused = unsafe {
            zc_config_insert_json5(
                z_config_loan_mut(&mut config),
                c"id".as_ptr(),
                c"'0badc0de-word'".as_ptr(),
            )
        };
        assert_ne!(refused, Z_OK);
        end(config);
    });
    std::fs::remove_file(&path).expect("the file is this test's");
    assert_eq!(left, 0);
}

/// Turned red by a config with no `Drop`, or by an insert that drops the value it replaces, or
/// the object it was stated in, as it is (`try_insert_value`, `put`).
#[test]
fn a_config_leaves_no_secret() {
    let left = left_by(SECRETS, || {
        let mut config = place();
        // SAFETY: a place for one config.
        assert_eq!(unsafe { z_config_default(&mut config) }, Z_OK);
        let connect = c"connect/endpoints";
        insert(
            &mut config,
            connect,
            c"['tls/h:1#connect_private_key_raw=0badc0de-key']",
        );
        let password = c"{ user: 'u', password: '0badc0de-word' }";
        insert(&mut config, c"transport/auth/usrpwd", password);
        let mut copy = place();
        // SAFETY: a place for one config, and a live one.
        unsafe { z_config_clone(&mut copy, z_config_loan(&config)) };
        insert(&mut config, connect, c"['tcp/h:2']");
        insert(
            &mut config,
            c"transport/auth/usrpwd",
            c"{ user: 'u', password: 'w' }",
        );
        end(config);
        end(copy);
    });
    assert_eq!(left, 0);
}
