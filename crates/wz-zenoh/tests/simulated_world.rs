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
// tests/session.rs (https://github.com/eclipse-zenoh/zenoh, tag 1.10.2). This is a partial
// derivative and a modified one: the one scenario here is that file's put of one session heard by
// a subscriber of another, over a simulated world upstream has nothing of; none of its code is
// upstream's.

//! The simulated world as a crate above this one has it (`zenoh::test_support`, the feature
//! `test-support`): through the crate's public paths alone, with no `cfg(test)` of the crate.

#![cfg(all(feature = "test-support", not(feature = "engine-tokio")))]

use wz_test_panics as _;

mod from_outside {
    use std::sync::{Arc, Mutex};

    use wz_host_test_support::seeds::each_seed;
    use zenoh::{test_support::World, Wait};

    /// Two peers of a world opened from outside the crate share a link of the world, and a put of one
    /// reaches a subscriber of the other in the world's turns. Turned red by a feature that leaves out
    /// a part of the world the crate's own tests have, or by a node that is no session of the public
    /// API.
    #[test]
    fn two_peers_of_a_world_exchange_a_put() {
        each_seed(|seed| {
            let world = World::seeded(seed);
            let [listening, dialling] = world.two_peers(["", ""]);
            let heard = Arc::new(Mutex::new(Vec::new()));
            let _subscriber = listening
                .declare_subscriber("lab/outside")
                .callback({
                    let heard = Arc::clone(&heard);
                    move |sample| {
                        let payload = sample.payload().to_bytes().into_owned();
                        heard.lock().expect("no callback panicked").push(payload);
                    }
                })
                .wait()
                .expect("the subscriber declares");
            world.turns_to_rest();
            assert!(
                heard.lock().expect("no callback panicked").is_empty(),
                "CONTROL: nothing is heard before the put"
            );
            dialling
                .put("lab/outside", "carried")
                .wait()
                .expect("the put is taken");
            world.turns_to_rest();
            assert_eq!(
                *heard.lock().expect("no callback panicked"),
                [b"carried".to_vec()]
            );
        });
    }
}
