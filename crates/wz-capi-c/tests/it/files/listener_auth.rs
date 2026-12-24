// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
//
//! A config whose authentication or access control a node cannot hold fails its `z_open`, driven
//! as a C program would, where the alternative is a node that believes it is protected and is not:
//!
//!   * a usrpwd dictionary that cannot be read;
//!   * a pubkey identity whose key files cannot be read, and, in a build without `auth_pubkey`,
//!     any config that states the keys at all;
//!   * a credential stated by half (a user with no password);
//!   * an access control policy that cannot be compiled, or, in a build without `interceptors`,
//!     any that is enabled.
//!
//! zenoh-c answers every refusal of `zenoh::open` with `Z_ENETWORK` (`src/session.rs` @
//! `result::Z_ENETWORK`), and its open refuses the material it cannot load and the policy it
//! cannot compile there, so these do too. What only a build of wz refuses, a mechanism the build
//! lacks or a credential stated by half, which upstream opens without, is `Z_EINVAL`, a setting
//! the open cannot honour.
//!
//! Every open here is refused before a link of it is, so no endpoint it names is bound or dialled.
//! That a node whose policy compiles opens is `coop_engine/tests/interceptors.rs`'s.
//!
//! What a node that DOES hold its credential or identity admits and presents is judged against a
//! stock zenohd in `listener_auth_zenohd_interop`: the peer on the other end of each leg is
//! upstream's, so a defect shared by wz's two ends cannot pass.

#![cfg(feature = "peer")]

use crate::opened::Opened;
use std::ffi::CString;

use wz_capi_c::abi::{z_moved_config_t, z_owned_config_t, z_owned_session_t};
use wz_capi_c::config::{z_config_default, z_config_loan_mut, zc_config_insert_json5};
use wz_capi_c::result::{Z_EINVAL, Z_ENETWORK, Z_OK};
use wz_capi_c::session::{z_close, z_open, z_session_loan_mut};

const USER: &str = "alice";

/// An endpoint no open here reaches.
const ENDPOINTS: &str = "[\"tcp/127.0.0.1:7447\"]";

unsafe fn open_with(entries: &[(&str, String)]) -> (i8, Opened) {
    let mut cfg: z_owned_config_t = std::mem::zeroed();
    assert_eq!(z_config_default(&mut cfg), Z_OK);
    for (key, value) in entries {
        let key = CString::new(*key).unwrap();
        let value = CString::new(value.as_str()).unwrap();
        assert_eq!(
            zc_config_insert_json5(z_config_loan_mut(&mut cfg), key.as_ptr(), value.as_ptr()),
            Z_OK
        );
    }
    let mut session: z_owned_session_t = std::mem::zeroed();
    let rc = z_open(
        &mut session,
        (&mut cfg as *mut z_owned_config_t).cast::<z_moved_config_t>(),
        std::ptr::null(),
    );
    (rc, Opened::new(session))
}

unsafe fn close_session(mut session: Opened) {
    let _ = z_close(z_session_loan_mut(&mut *session), std::ptr::null_mut());
    drop(session);
}

/// The config of a listening peer that states `more`.
fn listening(more: &[(&'static str, &str)]) -> Vec<(&'static str, String)> {
    let mut entries = vec![
        ("scouting/multicast/enabled", "false".to_owned()),
        ("mode", "\"peer\"".to_owned()),
        ("listen/endpoints", ENDPOINTS.to_owned()),
    ];
    entries.extend(more.iter().map(|&(key, value)| (key, value.to_owned())));
    entries
}

/// The code of an open under `entries`, its session let go of.
fn code_of(entries: &[(&str, String)]) -> i8 {
    // SAFETY: a fresh config and session, and a gravestone drops as a no-op.
    unsafe {
        let (rc, session) = open_with(entries);
        close_session(session);
        rc
    }
}

/// Upstream reads the dictionary as its transport manager is built, inside its open
/// (`io/zenoh-transport/src/unicast/establishment/ext/auth/usrpwd.rs` @
/// `.map_err(|e| zerror!("{S} Invalid user-password dictionary file: {}.", e))?;`).
#[test]
fn a_dictionary_that_cannot_be_read_fails_the_open() {
    let rc = code_of(&listening(&[(
        "transport/auth/usrpwd/dictionary_file",
        "\"/nonexistent/wz-usrpwd-dictionary\"",
    )]));
    // A build without the method refuses the setting before it reads anything.
    let expected = if cfg!(feature = "auth_usrpwd") {
        Z_ENETWORK
    } else {
        Z_EINVAL
    };
    assert_eq!(
        rc, expected,
        "a node told to demand credentials from a dictionary it cannot read opened anyway"
    );
}

/// Upstream loads the identity as its transport manager is built, inside its open.
#[test]
fn a_config_whose_pubkey_identity_cannot_be_held_fails_the_open() {
    let rc = code_of(&listening(&[
        (
            "transport/auth/pubkey/public_key_file",
            "\"/nonexistent/pub.pem\"",
        ),
        (
            "transport/auth/pubkey/private_key_file",
            "\"/nonexistent/priv.pem\"",
        ),
    ]));
    let expected = if cfg!(feature = "auth_pubkey") {
        Z_ENETWORK
    } else {
        Z_EINVAL
    };
    assert_eq!(
        rc, expected,
        "a config stating a pubkey identity that cannot be loaded opened a node without it"
    );
}

/// A config that states only half of a credential is a mistake, and the open refuses it rather
/// than dialling with half. Upstream opens it and presents no credential
/// (`io/zenoh-transport/src/unicast/establishment/ext/auth/usrpwd.rs` @
/// `if let Some(password) = config.password() {`): the refusal is wz's own, by the setting.
#[test]
fn a_config_that_states_a_user_without_a_password_fails_the_open() {
    let rc = code_of(&[
        ("scouting/multicast/enabled", "false".to_owned()),
        ("mode", "\"client\"".to_owned()),
        ("connect/endpoints", ENDPOINTS.to_owned()),
        ("transport/auth/usrpwd/user", format!("\"{USER}\"")),
    ]);
    assert_eq!(rc, Z_EINVAL, "a user with no password opened a session");
}

/// The code of an open of a listening peer that states `access_control` as enabled, with
/// `policies` verbatim.
fn opened_under(policies: &str) -> i8 {
    code_of(&listening(&[
        ("access_control/enabled", "true"),
        ("access_control/default_permission", "\"allow\""),
        ("access_control/policies", policies),
    ]))
}

/// Access control a node cannot compile is not one it may start without: zenoh refuses to start
/// on a policy that names a rule or subject that does not exist, and so does this open, where
/// the alternative is a node its operator believes protected and that is not.
/// Upstream's open fails as its interceptors are made
/// (`zenoh/src/net/routing/interceptor/mod.rs` @
/// `res.extend(acl_interceptor_factories(config.access_control())?);`).
#[cfg(feature = "interceptors")]
#[test]
fn an_access_control_policy_that_cannot_be_compiled_fails_the_open() {
    assert_eq!(
        opened_under(r#"[{ rules: ["no_such_rule"], subjects: ["no_such_subject"] }]"#),
        Z_ENETWORK,
        "a policy naming a rule that does not exist opened a node that cannot enforce it"
    );
}

/// A build without the interceptors that enforce access control refuses a config that enables it
/// by its key, even one whose policy is empty, rather than start a node its operator believes
/// protected. Turned red by an open that drops the setting.
#[cfg(not(feature = "interceptors"))]
#[test]
fn access_control_is_refused_by_a_build_without_it() {
    assert_eq!(
        opened_under("[]"),
        Z_EINVAL,
        "access control was enabled in a build that cannot enforce it"
    );
}
