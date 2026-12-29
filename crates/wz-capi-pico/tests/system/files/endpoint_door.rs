// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The number the host refuses a dial by, asked of the session through its door
//! (`zext_session_get_endpoint`). What the door says of each endpoint is held in the simulated world
//! (`files::endpoint_door` of `it`); the number is the kernel's own, so it is read off its sockets.

use wz_capi_pico::link_cause::ZEXT_LINK_CAUSE_REFUSED;
use wz_capi_pico::session_endpoint::{zext_endpoint_facts_t, zext_session_get_endpoint};
use wz_capi_pico::{
    Z_CONFIG_CONNECT_EXIT_ON_FAILURE_KEY, Z_CONFIG_CONNECT_KEY, Z_CONFIG_LISTEN_KEY,
    Z_CONFIG_MODE_KEY, Z_OK,
};
use wz_host_test_support::kept_port::KeptPort;
use wz_host_test_support::stall::until;

use crate::links::program_time::ProgramTime;
use crate::links::session::{config, value, Opened};

/// A dial of a port no socket listens on is told as refused with the kernel's number. Turned red by
/// a dial whose error number is let go of where the host's stream reads it
/// (`StreamSocket::open_refused`).
#[test]
fn a_refused_connect_is_told_with_the_kernels_number() {
    let _program = crate::programs::admit();
    let time = ProgramTime::new();
    // Bound and never listened on, so the kernel answers its dials with a reset.
    let refuses = KeptPort::take();
    let listens = KeptPort::take();
    let at = |port: &KeptPort| value(&format!("tcp/127.0.0.1:{}", port.port()));
    let session = Opened::of(
        config(
            &time,
            &[
                (Z_CONFIG_MODE_KEY, value("peer")),
                (Z_CONFIG_LISTEN_KEY, at(&listens)),
                (Z_CONFIG_CONNECT_KEY, at(&refuses)),
                (Z_CONFIG_CONNECT_EXIT_ON_FAILURE_KEY, value("false")),
            ],
        ),
        "a peer whose port listens",
    );
    let told = until("the refused dial", || {
        time.advance_ms(10);
        // SAFETY: plain words, for which zero is a value.
        let mut out: zext_endpoint_facts_t = unsafe { std::mem::zeroed() };
        out.struct_size = size_of::<zext_endpoint_facts_t>();
        // The one endpoint it dials is in row 0.
        // SAFETY: a session of this test's and a local struct.
        let code = unsafe { zext_session_get_endpoint(session.loan(), 0, &mut out) };
        assert_eq!(code, Z_OK);
        (out.failed > 0).then_some(out)
    });
    assert_eq!(
        (told.kind, told.native, told.up),
        (ZEXT_LINK_CAUSE_REFUSED, libc::ECONNREFUSED, false)
    );
}
