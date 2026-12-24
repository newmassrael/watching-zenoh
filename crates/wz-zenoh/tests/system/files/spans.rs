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
// the spans a session's threads run in;
// upstream has no file of them, and none of them is upstream's.

//! `tracing-instrument` carries the span an open and a close are called in onto the threads they run
//! on, on either engine. The threads are the host's, and the recorder is the one of its process.

use zenoh::{Config, Wait};

use super::{listening, matched, opened};

#[path = "../../../src/api/session/span_witness.rs"]
mod span_witness;

use span_witness::{
    installed_recorder, recorded_nodes, recorded_within, CALLED_BACK, CLOSE_SESSION,
};

/// A peer opened inside `opener` dials a peer opened outside it and subscribes; the other peer's put
/// has the subscriber's callback, which the engine calls on a thread of its own, emit an event, and the
/// event is inside `opener` exactly when the feature is on. Without it, which is the same test in a
/// build without the feature, it is not, because the opener's span was never entered on that thread.
/// The dialler is then closed inside `closer`, and upstream's `close session` event is inside
/// `closer` exactly when the feature is on. Turned red by a thread of either engine started outside its
/// caller's span, or a close the facade moves to a thread without it.
#[test]
fn a_session_opened_in_a_span_calls_back_and_closes_in_it_exactly_when_the_feature_is_on() {
    let recorded = installed_recorder();
    let (listener, at) = listening();
    let opener = tracing::info_span!("opener");
    assert!(opener.id().is_some(), "the recorder gives spans ids");
    let config = Config::from_json5(&format!(
        r#"{{ id: "5ba7c4", mode: "peer", connect: {{ endpoints: [{at:?}] }},
              listen: {{ endpoints: [] }},
              scouting: {{ multicast: {{ enabled: false }} }} }}"#
    ));
    let dialler = opener.in_scope(|| opened(config.expect("a configuration zenoh reads")));
    let zid = dialler.zid().to_string();
    let (told, called) = std::sync::mpsc::channel();
    let told = std::sync::Mutex::new(told);
    let subscriber = {
        let zid = zid.clone();
        dialler
            .declare_subscriber("caller/span/called")
            .callback(move |_| {
                tracing::info!(zid = %zid, "{CALLED_BACK}");
                let _ = told.lock().expect("no callback panicked").send(());
            })
            .wait()
            .expect("declares")
    };
    let publisher = listener.declare_publisher("caller/span/called").wait();
    let publisher = publisher.expect("declares");
    matched(&publisher);
    publisher.put("v").wait().expect("puts");
    called.recv().expect("the subscriber stands");
    let carried = cfg!(feature = "tracing-instrument");
    assert_eq!(
        recorded_within(&recorded, CALLED_BACK, &zid, "opener"),
        [carried],
        "the dialler's callback runs in the span the dialler was opened in exactly when the feature is \
         on ({carried}); nodes seen: {:?}",
        recorded_nodes(&recorded)
    );
    drop(subscriber);
    tracing::info_span!("closer").in_scope(|| dialler.close().wait().expect("closes"));
    assert_eq!(
        recorded_within(&recorded, CLOSE_SESSION, &zid, "closer"),
        [carried],
        "the one close of the dialler is recorded inside the span its close was called in exactly \
         when the feature is on ({carried})"
    );
}
