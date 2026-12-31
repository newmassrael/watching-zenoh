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
// derivative and a modified one: what is here are this crate's own tests of
// a plugin started on a session of the cooperative engine;
// upstream has no file of them, and none of them is upstream's.

//! A plugin started on a peer of the cooperative engine checks each write of its configuration that
//! comes by the runtime admin space. The peer runs in the simulated world (`crate::api::sim_world`),
//! each test under each seed of the run, so each write is over once the world rests.

use std::sync::{Arc, Mutex};

use wz_host_test_support::seeds::each_seed;
use zenoh_core::Wait;
use zenoh_util::ffi::JsonKeyValueMap;

use super::peer_admin::{admin_peer, held};
use crate::api::sim_world::World;

/// What each write a plugin was asked about was: the path below the plugin, and the volume the
/// document it makes names.
type Asked = Arc<Mutex<Vec<(String, String)>>>;

/// A plugin that refuses a configuration whose volume is `refused`.
struct Volumes(Asked);

impl crate::internal::plugins::PluginControl for Volumes {}

impl crate::internal::plugins::RunningPluginTrait for Volumes {
    fn plugin_version(&self) -> &'static str {
        "0.0.1"
    }

    fn plugin_long_version(&self) -> &'static str {
        "v0.0.1"
    }

    fn config_checker(
        &self,
        path: &str,
        _current: &JsonKeyValueMap,
        new: &JsonKeyValueMap,
    ) -> zenoh_result::ZResult<Option<JsonKeyValueMap>> {
        let new: serde_json::Map<String, serde_json::Value> = new.into();
        let volume = new
            .get("volume")
            .map(ToString::to_string)
            .unwrap_or_default();
        self.0
            .lock()
            .unwrap()
            .push((path.to_owned(), volume.clone()));
        if volume == r#""refused""# {
            zenoh_result::bail!("no such volume");
        }
        Ok(None)
    }
}

/// A plugin started on a peer whose document enables the runtime admin space is put each write under
/// `config/plugins/<name>` before it lands, with the path below the plugin and the document the write
/// makes, and a write it refuses does not land; a plugin of another name is not asked (the CONTROL).
/// Turned red by an admin space that does not hang the check on the node's configuration, by a refused
/// write that lands, or by a check put to another plugin.
#[test]
fn a_started_plugin_is_put_each_write_of_its_configuration_through_the_admin_space() {
    each_seed(|seed| {
        let world = World::seeded(seed);
        let session = admin_peer(&world, true, true, true);
        let (asked, other): (Asked, Asked) = Default::default();
        session.start_plugin("volumes", Box::new(Volumes(asked.clone())));
        session.start_plugin("other", Box::new(Volumes(other.clone())));
        let at = format!("@/{}/peer/config/plugins/volumes/volume", session.zid());
        for volume in [r#""mem""#, r#""refused""#] {
            session.put(&at, volume).wait().expect("puts");
            world.turns_to_rest();
            assert_eq!(
                *asked.lock().unwrap().last().expect("the plugin is asked"),
                ("volume".to_owned(), volume.to_owned())
            );
            let held = held(&session, "plugins/volumes/volume");
            assert_eq!(held.as_deref(), Some(r#""mem""#), "after {volume}");
        }
        assert_eq!(asked.lock().unwrap().len(), 2, "asked once for each write");
        assert!(other.lock().unwrap().is_empty());
    });
}
