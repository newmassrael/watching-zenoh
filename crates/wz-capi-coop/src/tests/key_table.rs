// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The key table the build is made with (`static-key-ids`) on the engine's links, read off the
//! wire the router stand-in is sent. The stand-in is a session of this same build, so it holds
//! the same table and announces it in its InitAck: in a build given a table (the session core's
//! fixture, `WZ_STATIC_KEY_IDS=src/static_key_ids/fixture_generated.rs`) the link agrees it, and
//! in one given none the table is empty, nothing is announced and nothing agreed.

use wz_capi_port::WireKey;
use wz_session_core::locality::Locality;
use wz_session_core::named_key::NamedKey;
use wz_session_core::publish_options::PublishOptions;
use wz_session_core::wire_id::ExprId;

use super::{open, until, CatchAll, Router};

/// A key the session core's fixture lists, under the id it gives it.
const LISTED: (&str, ExprId) = ("built/rig", 60996);

/// A key no table of the tree lists.
const UNLISTED: &str = "demo/unlisted";

/// A put on `key`, named whole by the program, and how the router was sent its key: the id it
/// was named by and the text after it.
fn put(router: &Router, engine: &super::Engine, key: &str) -> (ExprId, Option<String>) {
    let pushes = router.seen(|s| s.pushes);
    engine
        .publish_on_wire_all(
            key,
            &WireKey::literal(),
            b"v",
            &PublishOptions::put().with_locality(Locality::Remote),
        )
        .expect("a put the link carries");
    until(engine, "the router to receive the put", || {
        router.seen(|s| s.pushes > pushes)
    });
    router.seen(|s| s.push_keys.last().cloned().expect("a push"))
}

/// On a link whose peer announced the build's table, a put's key the table lists goes as the
/// table's id alone, with no text and nothing declared for it; a key the table does not list goes
/// whole. In a build given no table the listed key goes whole too. The CONTROL is the table's
/// own answer for the key, which says which build this is. Turned red by a put that names its key
/// whole on an agreed link (`put_key_on_link` in the engine), or by one that names a table id
/// where nothing was agreed.
#[test]
fn a_put_names_a_listed_key_by_the_tables_id_on_a_link_that_agreed_the_table() {
    let router = Router::start(CatchAll::None);
    let engine = open(&router);
    assert_eq!(
        put(&router, &engine, UNLISTED),
        (0, Some(UNLISTED.to_owned())),
        "a key the table does not list goes whole"
    );
    let (key, id) = LISTED;
    // The environment that names the table to the build is the run's own (the leg's), so a run
    // that names one was built with it, and the leg given the fixture cannot pass on the branch
    // of a build given none.
    if std::env::var_os("WZ_STATIC_KEY_IDS").is_some() {
        assert!(
            NamedKey::by_key_table(key).is_some(),
            "CONTROL: a run that names a table was built with it"
        );
    }
    let sent = put(&router, &engine, key);
    match NamedKey::by_key_table(key) {
        Some(listed) => {
            assert_eq!(
                listed.wire().id(),
                id,
                "CONTROL: the build was given the fixture's table"
            );
            assert_eq!(sent, (id, None), "the table's id alone");
        }
        None => assert_eq!(
            sent,
            (0, Some(key.to_owned())),
            "a build given no table names the key whole"
        ),
    }
}
