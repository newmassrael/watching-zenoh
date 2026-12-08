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
// src/api/session.rs (https://github.com/eclipse-zenoh/zenoh, tag 1.10.2). This is a partial
// derivative and a modified one: what is here are this crate's own tests of the levels a session's
// handshake offers and of the axes it settled, on the cooperative engine; upstream has no file of
// them, and none of them is upstream's.

//! The levels a test has a session's InitSyn announce (`Config::state_handshake_offer`) and the
//! axes each face's handshake settled (`Session::negotiated_axes`): a dialler that lowers its
//! patch level and its request-id resolution settles both ends of the link on them, and one that
//! states nothing settles both on wz's own.

use std::time::{Duration, Instant};

use wz_session_core::extpatch::{CURRENT_PATCH, NO_PATCH};
use wz_session_core::handshake_axes::{HandshakeOffer, NegotiatedAxes};
use zenoh_config::wrappers::ZenohId;
use zenoh_core::Wait;

use super::free_port;
use crate::api::config::Config;

/// A peer that looks for nobody and listens on `endpoint`.
fn listener(endpoint: &str) -> Config {
    Config::from_json5(&format!(
        r#"{{ mode: "peer", listen: {{ endpoints: [{endpoint}] }},
              scouting: {{ multicast: {{ enabled: false }} }} }}"#
    ))
    .expect("a configuration zenoh reads")
}

/// A client that dials `endpoint` once.
fn client(endpoint: &str) -> Config {
    Config::from_json5(&format!(
        r#"{{ mode: "client", connect: {{ endpoints: [{endpoint}] }},
              scouting: {{ multicast: {{ enabled: false }} }} }}"#
    ))
    .expect("a configuration zenoh reads")
}

/// The axes `session` lists for the peer `peer`, waited for while its link comes up.
fn axes_with(session: &crate::Session, peer: ZenohId) -> NegotiatedAxes {
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        if let Some((_, axes)) = session
            .negotiated_axes()
            .into_iter()
            .find(|(zid, _)| *zid == peer)
        {
            return axes;
        }
        assert!(
            Instant::now() < deadline,
            "no axes listed for the peer within 5 s"
        );
        std::thread::sleep(Duration::from_millis(10));
    }
}

/// A dialler that states no offer settles its link on wz's own levels, at both ends; one that
/// lowers its patch level and its request-id resolution settles both ends on the lowered ones,
/// the listener answering the lower of its own and the dialler's. A session that holds no link
/// lists no axes. Turned red by an open that drops the offer before the transport (both ends read
/// the CONTROL's levels), and by a record of the session's own levels in place of the settled ones.
#[test]
fn a_dialled_offer_settles_both_ends_on_its_levels() {
    let endpoint = format!(r#""tcp/127.0.0.1:{}""#, free_port());
    let listening = crate::open(listener(&endpoint))
        .wait()
        .expect("a peer that listens opens");
    assert!(
        listening.negotiated_axes().is_empty(),
        "a session that holds no link lists no axes"
    );

    let plain = crate::open(client(&endpoint))
        .wait()
        .expect("CONTROL: a client that states no offer opens");
    let own = axes_with(&plain, listening.zid());
    assert!(
        own.patch_was_negotiated(),
        "CONTROL: the dialler read an InitAck"
    );
    assert_eq!(
        own.negotiated_patch(),
        CURRENT_PATCH,
        "CONTROL: wz's own level"
    );
    assert_eq!(own.init_ack_params().req_id_res, 2, "CONTROL: wz's own");
    assert_eq!(
        axes_with(&listening, plain.zid()),
        own,
        "CONTROL: both ends"
    );
    plain.close().wait().expect("the CONTROL closes");

    let mut offering = client(&endpoint);
    offering.state_handshake_offer(
        HandshakeOffer::new()
            .with_patch(NO_PATCH)
            .and_then(|offer| offer.with_req_id_res(1))
            .expect("levels the build carries"),
    );
    let lowered = crate::open(offering)
        .wait()
        .expect("a client that lowers its levels opens");
    let dialled = axes_with(&lowered, listening.zid());
    assert!(dialled.patch_was_negotiated());
    assert_eq!(dialled.negotiated_patch(), NO_PATCH);
    assert_eq!(dialled.init_ack_params().req_id_res, 1);
    let taken = axes_with(&listening, lowered.zid());
    assert!(taken.patch_was_negotiated());
    assert_eq!(
        taken.negotiated_patch(),
        NO_PATCH,
        "the listener answers the lower of the two levels"
    );
    assert_eq!(taken.init_ack_params().req_id_res, 1);
}
