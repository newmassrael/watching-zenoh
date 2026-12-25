// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
//
//! A pico session that holds a node clock (its advanced publisher and `z_timestamp_new` stamp with
//! it: a registrable clock's build, or a session whose `advanced-node-clock` policy is on, as the
//! open here states) takes the clock's bound from its program and none from the environment, as
//! zenoh-pico reads no environment: `UHLC_MAX_DELTA_MS` stating what is no bound leaves the open
//! as it is, and `zext_runtime_limits_apply_document` states `CLOCK_MAX_FORWARD_STEP_MS`, refused
//! by the door where it is no bound the build allows. The bound the clock then runs under is
//! `coop_node_clock_ask`'s, asked by its own tests. The open runs in a child process of this test
//! binary, because the variable and the runtime's limits are the process's.
//!
//! An executable of its own and no file of `it/files/`: that one reserves its pools before `main`,
//! which is the process's first object, and in a build with `event-ring` or `clock-source` the first
//! object takes the runtime's limits, so its tests state none.
#![cfg(feature = "link-tcp")]
#![cfg(all(
    feature = "peer",
    any(
        all(
            feature = "advanced",
            feature = "advanced-node-clock",
            feature = "config-policy"
        ),
        feature = "clock-source"
    )
))]

use wz_test_panics as _;

use std::ffi::CString;

#[cfg(feature = "config-document")]
use wz_capi_pico::result::Z_ERR_CONFIG_INVALID_VALUE;
use wz_capi_pico::result::Z_OK;
use wz_capi_pico::{
    z_config_default, z_config_loan_mut, z_config_move, z_internal_session_check, z_open,
    z_owned_config_t, z_owned_session_t, z_session_drop, z_session_move, zp_config_insert,
    Z_CONFIG_LISTEN_KEY,
};
use wz_host_test_support::free_port;

/// Set on the child process: it opens and prints what came of it.
const CHILD: &str = "WZ_CAPI_PICO_CLOCK_BOUND_CHILD";

const NAME: &str = "a_program_states_the_clocks_bound_and_the_environment_none";

/// A peer listening on a port of its own: what `z_open` answered, and whether a session was made.
fn open_alone() -> (i8, bool) {
    let endpoint = CString::new(format!("tcp/127.0.0.1:{}", free_port())).unwrap();
    // SAFETY: live locals, handed to the doors as they document.
    unsafe {
        let mut cfg: z_owned_config_t = std::mem::zeroed();
        assert_eq!(z_config_default(&mut cfg), Z_OK);
        #[cfg(all(
            feature = "advanced",
            feature = "advanced-node-clock",
            feature = "config-policy"
        ))]
        assert_eq!(
            wz_capi_pico::config_policy::zext_config_set_policy(
                z_config_loan_mut(&mut cfg),
                c"advanced-node-clock".as_ptr(),
                c"on".as_ptr()
            ),
            Z_OK
        );
        assert_eq!(
            zp_config_insert(
                z_config_loan_mut(&mut cfg),
                Z_CONFIG_LISTEN_KEY,
                endpoint.as_ptr()
            ),
            Z_OK
        );
        let mut session: z_owned_session_t = std::mem::zeroed();
        let code = z_open(&mut session, z_config_move(&mut cfg), std::ptr::null());
        let made = z_internal_session_check(&session);
        if made {
            z_session_drop(z_session_move(&mut session));
        }
        (code, made)
    }
}

/// The clock's bound, stated by the program for its runtime: a value that is no bound the build
/// allows is refused, and one it allows is taken.
#[cfg(feature = "config-document")]
fn state_the_bound() {
    use wz_session_core::limit_binding::{LimitSpec, LimitValue};
    use wz_session_core::limits::ClockMaxForwardStepMs;

    let state = |ms: &str| {
        let text = CString::new(format!(
            "{{ zext: {{ limits: {{ CLOCK_MAX_FORWARD_STEP_MS: {ms} }} }} }}"
        ))
        .unwrap();
        // SAFETY: a live string.
        unsafe { wz_capi_pico::config_policy::zext_runtime_limits_apply_document(text.as_ptr()) }
    };
    for refused in ["\"soon\"", "-1", "4294967296"] {
        assert_eq!(state(refused), Z_ERR_CONFIG_INVALID_VALUE, "{refused}");
    }
    let allowed = ClockMaxForwardStepMs::DOMAIN.contains(LimitValue::Integer(250));
    assert_eq!(
        state("250"),
        if allowed {
            Z_OK
        } else {
            Z_ERR_CONFIG_INVALID_VALUE
        }
    );
}

#[test]
fn a_program_states_the_clocks_bound_and_the_environment_none() {
    if std::env::var_os(CHILD).is_some() {
        // Before the process's first object, which takes the runtime's limits.
        #[cfg(feature = "config-document")]
        state_the_bound();
        let (code, made) = open_alone();
        println!("CLOCK-BOUND-OPEN {code} {made}");
        return;
    }
    let output = std::process::Command::new(std::env::current_exe().expect("this test binary"))
        .args(["--exact", NAME, "--nocapture", "--test-threads=1"])
        .env(CHILD, "1")
        .env("UHLC_MAX_DELTA_MS", "soon")
        .stdin(std::process::Stdio::null())
        .output()
        .expect("run the open in a process of its own");
    let stdout = String::from_utf8_lossy(&output.stdout).into_owned();
    assert!(
        output.status.success(),
        "the child failed:\n{stdout}\n{}",
        String::from_utf8_lossy(&output.stderr)
    );
    // The test harness prints the child's line after the test's own name on the same line, so the
    // mark is looked for anywhere in a line.
    let verdict = stdout.lines().find_map(|line| {
        line.split_once("CLOCK-BOUND-OPEN ")
            .map(|(_, verdict)| verdict)
    });
    assert_eq!(
        verdict,
        Some(format!("{Z_OK} true").as_str()),
        "a variable that is no bound refuses no open:\n{stdout}"
    );
}
