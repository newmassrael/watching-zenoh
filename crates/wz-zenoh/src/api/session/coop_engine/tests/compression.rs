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
// derivative and a modified one: what is here are this crate's own tests of a session's batch
// compression on the cooperative engine; upstream has no file of them, and none of them is
// upstream's.

//! The batch compression a document turns on for a session's links on the cooperative engine
//! (`transport/unicast/compression/enabled`), as upstream's default build runs it
//! (`io/zenoh-transport/src/unicast/establishment/ext/compression.rs` @
//! `pub(crate) struct CompressionFsm<'a> {`): a link both ends of which
//! offer it carries each batch compressed, and one whose other end does not offer it runs bare. The
//! sessions meet in the simulated world (`crate::api::sim_world`), under each seed of the run.

use wz_host_test_support::seeds::each_seed;
use zenoh_core::Wait;

use super::heard;
use super::two_peers::told;
use crate::api::sim_world::World;

/// A payload lz4 makes shorter, larger than one put's batch would be without it.
fn compressible() -> String {
    "a batch compresses this, ".repeat(400)
}

/// Two sessions that each offer compression open, and a put that compresses well crosses the link
/// between them whole, each way; so does one between a session that offers it and one that does
/// not, whose link runs bare. Turned red by a build whose cooperative engine carries no
/// compression, which refuses the document by the feature it lacks, or by ends that settle the
/// link's compression unlike each other, whose batches the reader cannot read.
#[test]
fn a_put_crosses_a_link_whether_one_or_both_ends_offer_compression() {
    let payload = compressible();
    let offering = |compressing: bool| {
        format!("transport: {{ unicast: {{ compression: {{ enabled: {compressing} }} }} }}")
    };
    each_seed(|seed| {
        for (listening, dialling) in [(true, true), (true, false), (false, true)] {
            let case = format!("listener {listening}, dialler {dialling}");
            let world = World::seeded(seed);
            let [listener, dialler] = world.two_peers([&offering(listening), &offering(dialling)]);
            for (from, to, key) in [
                (&dialler, &listener, "lab/coop/lz4/in"),
                (&listener, &dialler, "lab/coop/lz4/out"),
            ] {
                let (callback, received) = heard();
                let _subscriber = to
                    .declare_subscriber(key)
                    .callback(callback)
                    .wait()
                    .expect("declares");
                world.turns_to_rest();
                from.put(key, payload.as_str()).wait().expect("puts");
                world.turns_to_rest();
                assert_eq!(told(&received), [format!("{key} Put {payload}")], "{case}");
            }
        }
    });
}
