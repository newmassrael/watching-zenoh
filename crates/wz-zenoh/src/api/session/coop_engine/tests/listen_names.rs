//
// Copyright (c) 2023 ZettaScale Technology
//
// This program and the accompanying materials are made available under the
// terms of the Eclipse Public License 2.0 which is available at
// http://www.eclipse.org/legal/epl-2.0, or the Apache License, Version 2.0
// which is available at https://www.apache.org/licenses/LICENSE-2.0.
//
// SPDX-License-Identifier: EPL-2.0 OR Apache-2.0
//
// Contributors:
//   ZettaScale Zenoh Team, <zenoh@zettascale.tech>
//
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
// Modified by newmassrael in 2026 for watching-zenoh. Derived from zenoh 1.10.2, file
// zenoh/tests/liveliness.rs (https://github.com/eclipse-zenoh/zenoh, tag 1.10.2). This is a partial
// derivative and a modified one: what is here are this crate's own tests of an endpoint to listen on that names its host
// on the cooperative engine, over the cases of upstream's file.

//! An endpoint to listen on that names its host by name is bound on an address of the host, on the
//! cooperative engine, as upstream's tests listen on `tcp/localhost:0`.

use zenoh_core::Wait;

use super::{heard, peer, put_until_heard};

/// A peer listens on `tcp/localhost:0`, says the address and the port it was bound on, and another
/// that dials it there hears its put. Turned red by a listener that reads an address alone
/// (`TransportState::listen_row`), or one that says the name it was asked for and not its address.
#[test]
fn a_peer_that_listens_on_a_host_by_name_is_reached_where_it_says_it_is() {
    let listener = crate::open(peer(r#""tcp/localhost:0""#, ""))
        .wait()
        .expect("the peer listens on a name");
    let at = listener
        .info()
        .locators()
        .wait()
        .into_iter()
        .map(|locator| locator.to_string())
        .next()
        .expect("where it listens");
    assert!(!at.contains("localhost") && !at.ends_with(":0"), "{at}");
    let dialler = crate::open(peer("", &format!("{at:?}")))
        .wait()
        .expect("the other peer dials it");
    let (callback, received) = heard();
    let _subscriber = dialler
        .declare_subscriber("lab/coop/named")
        .callback(callback)
        .wait()
        .expect("declares");
    assert!(put_until_heard(&listener, "lab/coop/named", "p", &received).is_some());
}

/// A name no resolver answers (RFC 6761 section 6.4) refuses the open. Turned red by an endpoint
/// passed over, which leaves a peer that listens nowhere.
#[test]
fn a_peer_told_to_listen_on_a_name_of_no_host_does_not_open() {
    assert!(crate::open(peer(r#""tcp/wz-no-host.invalid:0""#, ""))
        .wait()
        .is_err());
}
