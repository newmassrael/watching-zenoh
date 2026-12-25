// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
#![cfg(all(
    feature = "storage-mgr-multi-storage-host",
    feature = "query-get",
    feature = "query-reply",
    feature = "transport-unicast"
))]

//! The storage manager as a program outside this crate reaches it, through
//! `wz_runtime_tokio::storage_manager_service`: a [`RuntimeStorageManager`] hosts a named storage
//! on a session, the storage keeps what a peer puts and answers the peer's query with it, and the
//! manager ends it by name.
//!
//! The two sessions run over links that record what each writes, and the peer's frames are read
//! by the host's own drive loop, so nothing here waits. The module goes with this runtime's
//! manager, and this with it.

use std::sync::Arc;

use wz_runtime_tokio::observer::ApplicationLayerObserver;
use wz_runtime_tokio::runtime_impl::TokioTime;
use wz_runtime_tokio::session::{PublishOptions, QueryOptions, TokioSession};
use wz_runtime_tokio::session_glue::{SessionLinkActions, SessionZid};
use wz_runtime_tokio::storage_manager_service::RuntimeStorageManager;
use wz_runtime_tokio_test_support::{establish_pair_with_responder_engine, hand_responder};
use wz_session_core::reply_sink::ReplyRef;
use wz_storage::storage_config::StorageConfig;
use wz_storage::storage_volume::MemoryVolume;

const STORAGE: &str = "s1";
const DATA_KEY: &str = "demo/x";
const DATA_VALUE: &[u8] = b"value-x-put-by-the-peer";

/// A session over `actions`.
fn session_of(actions: &Arc<SessionLinkActions>) -> TokioSession {
    TokioSession::new(
        actions.clone(),
        Arc::new(wz_runtime_tokio::sync::PlainMutex::new(
            ApplicationLayerObserver::new(),
        )),
        Arc::new(TokioTime::new()),
    )
}

/// The CONTROL is the same query before the put and after the removal, which nothing answers with
/// the value. Turned red by a storage hosted on no session, or a removal that leaves it declared.
#[tokio::test]
async fn a_storage_the_manager_hosts_answers_a_peer_with_its_put_and_ends_by_name() {
    let (pair, mut engine) = establish_pair_with_responder_engine(0x0B, 0x0A).await;
    let (peer, host) = (
        session_of(&pair.init_actions),
        session_of(&pair.resp_actions),
    );
    let mut manager = RuntimeStorageManager::new();
    manager.register_volume("mem", Box::new(MemoryVolume));
    manager
        .add_storage(
            &host,
            &StorageConfig::new(STORAGE, "demo/**", "mem"),
            SessionZid::from([0x0A; 4]),
        )
        .expect("the manager hosts the storage on the memory volume");
    assert_eq!(manager.storage_names().collect::<Vec<_>>(), [STORAGE]);

    // Every query's handle is held, so none is ended before the host reads it.
    let mut asked = Vec::new();
    let mut answered = Vec::new();
    for step in ["before the put", "with the put", "after the removal"] {
        match step {
            "with the put" => {
                hand_responder(
                    &pair,
                    &mut engine,
                    |_| {
                        peer.publish(DATA_KEY, DATA_VALUE, PublishOptions::put())
                            .expect("the peer's put is accepted");
                    },
                    &mut |event| host.dispatch_iteration_event(event),
                )
                .await;
            }
            "after the removal" => {
                assert!(manager.remove_storage(STORAGE));
                assert!(!manager.remove_storage(STORAGE), "none is left to remove");
                assert!(manager.is_empty());
            }
            _ => {}
        }
        let written = pair.resp_driver.snapshot().sends.len();
        hand_responder(
            &pair,
            &mut engine,
            |_| {
                asked.push(
                    peer.query(DATA_KEY, QueryOptions::get(), |_: &ReplyRef<'_>| {}, |_| {})
                        .expect("the peer's query is accepted"),
                );
            },
            &mut |event| host.dispatch_iteration_event(event),
        )
        .await;
        let answers = pair.resp_driver.snapshot().sends[written..]
            .iter()
            .filter(|(bytes, _)| {
                bytes
                    .windows(DATA_VALUE.len())
                    .any(|window| window == DATA_VALUE)
            })
            .count();
        answered.push((step, answers));
    }
    assert_eq!(
        answered,
        [
            ("before the put", 0),
            ("with the put", 1),
            ("after the removal", 0)
        ]
    );
}
