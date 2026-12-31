// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The NICs a link of the host's loopback names, read back by its row
//! (`Session::with_said_link`): what the host's stack names for the link's own end, read
//! when the link came up, while the link stands, and nothing once its peer closed it. Each session
//! is stepped by its read task, as an ABI's session is.

use std::net::{IpAddr, Ipv4Addr};
use std::time::{Duration, Instant};

use wz_capi_port::SessionDrive;
use wz_session_core::WhatAmI;

use super::{client_config, config_zid, open_with};
use crate::CoopConfig;

/// How long a wait may take before the test calls the run stalled: a guard, never a verdict.
const STALL: Duration = Duration::from_secs(20);

/// The NICs the host names for its loopback address, as its stack answers a socket bound there.
fn loopback_nics() -> Vec<String> {
    let mut names = Vec::new();
    assert!(
        wz_runtime_posix::interfaces::interface_names_of_address(
            IpAddr::V4(Ipv4Addr::LOCALHOST),
            &mut |name: &str| {
                if !names.iter().any(|held: &String| held == name) {
                    names.push(name.to_owned());
                }
            },
        ),
        "the host's interface list is read"
    );
    names
}

/// Wait until `done` holds, the sessions' read tasks running meanwhile.
fn wait_until(what: &str, done: impl Fn() -> bool) {
    let stalled = Instant::now() + STALL;
    while !done() {
        assert!(Instant::now() < stalled, "STALL: {what}");
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// A client that dials a listener over loopback reads, by the row of its link, the NICs the host
/// names for its loopback address; once the listener closed, the same row reads nothing. Turned
/// red by a record that keeps no NIC of its link (the first read is `Some(None)`), or by one read
/// past the link's end.
#[test]
fn a_link_over_loopback_names_the_loopback_nics_while_it_stands() {
    let loopback = loopback_nics();
    assert!(
        !loopback.is_empty(),
        "CONTROL: the host names a NIC for its loopback address"
    );
    let listener = open_with(
        client_config()
            .with(|config| CoopConfig {
                whatami: WhatAmI::Peer,
                ..config
            })
            .asking(|asks| crate::OpenAsks {
                zid: config_zid(0xa1),
                ..asks
            })
            .listen(vec!["tcp/127.0.0.1:0".to_owned()]),
    );
    SessionDrive::start_read_task(&*listener).expect("the read task starts");
    let endpoint = crate::tests::listened(&listener)
        .pop()
        .expect("one port is bound");
    let client = open_with(
        client_config()
            .asking(|asks| crate::OpenAsks {
                zid: config_zid(0xc1),
                ..asks
            })
            .dial(vec![endpoint]),
    );
    SessionDrive::start_read_task(&*client).expect("the read task starts");
    wait_until("the client's link to stand", || {
        client.face_link_at(0).is_some()
    });
    let (row, _) = client.face_link_at(0).expect("the client's link");
    let names = |said| {
        client.with_said_link(said, |said| {
            said.interfaces
                .map(|names| names.iter().map(str::to_owned).collect::<Vec<_>>())
        })
    };
    assert_eq!(names(row.said), Some(Some(loopback)), "the link stands");

    SessionDrive::close(&*listener);
    wait_until("the client's link to go", || {
        client.face_link_at(0).is_none()
    });
    assert_eq!(names(row.said), None, "the link went");
    SessionDrive::close(&*client);
}
