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
// derivative and a modified one: what is here are this crate's own tests of a session's
// declaration watch; upstream has no file of them, and none of them is upstream's.

//! The declaration watch (`declaration-watch`) on whichever engine the build runs: a session is told
//! what the node it is linked to declares and retracts, with the id, the key and the node.

use std::{
    sync::{mpsc, Mutex},
    time::Duration,
};

use super::*;
use crate::api::declaration_watch::{DeclarationEvent, DeclarationKind, DeclarationWatch};

const WAIT: Duration = Duration::from_secs(5);

/// A node that listens (the one that watches) and one that dials it (the one that declares).
fn pair(ids: (&str, &str)) -> (Session, Session) {
    let port = unautoselected_port();
    let on = |id: &str, listen: &str, connect: &str| {
        open(
            Config::from_json5(&format!(
                r#"{{ id: "{id}", mode: "peer",
                      listen: {{ endpoints: [{listen}] }},
                      connect: {{ endpoints: [{connect}] }},
                      scouting: {{ multicast: {{ enabled: false }} }} }}"#
            ))
            .expect("a configuration zenoh reads"),
        )
        .wait()
        .expect("opens")
    };
    let watcher = on(ids.0, &format!(r#""tcp/127.0.0.1:{port}""#), "");
    let declarer = on(ids.1, "", &format!(r#""tcp/127.0.0.1:{port}""#));
    assert_eq!(connected(&declarer, 1).1.len(), 1, "the nodes are linked");
    (watcher, declarer)
}

/// A watch of `kind` on `session`, narrowed to `key` where one is given, and what it is told.
fn watch(
    session: &Session,
    kind: DeclarationKind,
    key: Option<&str>,
) -> (DeclarationWatch<()>, mpsc::Receiver<DeclarationEvent>) {
    let (sender, told) = mpsc::channel();
    let sender = Mutex::new(sender);
    let builder = session.declare_declaration_watch(kind);
    let builder = match key {
        Some(key) => builder.key_expr(key.to_owned()),
        None => builder,
    };
    let watch = builder
        .callback(move |event| {
            let _ = sender
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .send(event);
        })
        .wait()
        .expect("a watch is declared");
    (watch, told)
}

/// The next event `told` that is about `key`, or about the declaration `id` where its retraction
/// names no key; what the node declares of its own beside the test's is passed over.
fn next_about(
    told: &mpsc::Receiver<DeclarationEvent>,
    key: &str,
    id: Option<u64>,
) -> DeclarationEvent {
    loop {
        let event = told
            .recv_timeout(WAIT)
            .unwrap_or_else(|_| panic!("the watch was told nothing about {key} within {WAIT:?}"));
        let about = match &event {
            DeclarationEvent::Declared { key_expr, .. } => key_expr == key,
            DeclarationEvent::Undeclared {
                id: retracted,
                key_expr,
                ..
            } => key_expr.as_deref() == Some(key) || Some(*retracted) == id,
            _ => false,
        };
        if about {
            return event;
        }
    }
}

/// The id, the node and the phase of a declaration the watch was told of `key`.
fn declared(event: DeclarationEvent, key: &str) -> (u64, Option<ZenohId>, bool) {
    match event {
        DeclarationEvent::Declared {
            id,
            key_expr,
            peer,
            initial,
        } => {
            assert_eq!(key_expr, key);
            (id, peer, initial)
        }
        other => panic!("told {other:?} where the declaration of {key} was owed"),
    }
}

/// The id and the node of a retraction the watch was told.
fn undeclared(event: DeclarationEvent) -> (u64, Option<String>, Option<ZenohId>) {
    match event {
        DeclarationEvent::Undeclared { id, key_expr, peer } => (id, key_expr, peer),
        other => panic!("told {other:?} where a retraction was owed"),
    }
}

/// A subscriber the dialling node declares is told to a watch of subscribers declared before it,
/// as a live declaration, and to one declared after it, as one the node held; its retraction is
/// told to both under the same id, with its key and the node. A watch narrowed to another key is
/// told none of it. Turned red by an event that names another id, key or node than the
/// declaration's, by a phase read the wrong way round, or by a narrowed watch told every key.
#[test]
fn a_watch_of_subscribers_is_told_each_one_a_node_declares_and_retracts() {
    let (watcher, declarer) = pair(("d3c1a1", "d3c1a2"));
    let (_live, live_told) = watch(&watcher, DeclarationKind::Subscriber, None);
    let (_other, other_told) = watch(
        &watcher,
        DeclarationKind::Subscriber,
        Some("demo/watch/other/**"),
    );
    let held = declarer
        .declare_subscriber("demo/watch/held")
        .wait()
        .expect("declares");
    let (id, peer, initial) = declared(
        next_about(&live_told, "demo/watch/held", None),
        "demo/watch/held",
    );
    assert_eq!(peer, Some(declarer.zid()));
    assert!(!initial, "a declaration made after the watch is a live one");

    let (_late, late_told) = watch(&watcher, DeclarationKind::Subscriber, None);
    let (late_id, late_peer, late_initial) = declared(
        next_about(&late_told, "demo/watch/held", None),
        "demo/watch/held",
    );
    assert_eq!((late_id, late_peer), (id, peer));
    assert!(
        late_initial,
        "a declaration the node held at the watch is an initial one"
    );

    held.undeclare().wait().expect("undeclares");
    for told in [&live_told, &late_told] {
        let (retracted, key, peer) = undeclared(next_about(told, "demo/watch/held", Some(id)));
        assert_eq!(retracted, id);
        assert_eq!(key.as_deref(), Some("demo/watch/held"));
        assert_eq!(peer, Some(declarer.zid()));
    }

    let _other_subscriber = declarer
        .declare_subscriber("demo/watch/other/x")
        .wait()
        .expect("declares");
    match other_told.recv_timeout(WAIT) {
        Ok(DeclarationEvent::Declared { key_expr, .. }) => assert_eq!(
            key_expr, "demo/watch/other/x",
            "the narrowed watch was told a key outside it first"
        ),
        other => panic!("the narrowed watch was told {other:?}"),
    }
}

/// A queryable the dialling node declares and retracts is told to a watch of queryables, and to
/// no watch of subscribers. Turned red by a watch told the entities of another kind than its own.
#[test]
fn a_watch_of_queryables_is_told_the_queryables_alone() {
    let (watcher, declarer) = pair(("d3c1b1", "d3c1b2"));
    let (_queryables, told) = watch(&watcher, DeclarationKind::Queryable, None);
    let (_subscribers, subscribers_told) =
        watch(&watcher, DeclarationKind::Subscriber, Some("demo/watch/q"));
    let queryable = declarer
        .declare_queryable("demo/watch/q")
        .wait()
        .expect("declares");
    let (id, peer, _) = declared(next_about(&told, "demo/watch/q", None), "demo/watch/q");
    assert_eq!(peer, Some(declarer.zid()));
    queryable.undeclare().wait().expect("undeclares");
    let (retracted, _, _) = undeclared(next_about(&told, "demo/watch/q", Some(id)));
    assert_eq!(retracted, id);
    assert!(
        subscribers_told.try_recv().is_err(),
        "a watch of subscribers was told a queryable"
    );
}

/// A token the dialling node declares and drops is told to a watch of tokens under the id it was
/// declared with, and its retraction under that id. Turned red by a retraction told under another
/// id than its declaration, which a program could not pair.
#[test]
fn a_watch_of_tokens_is_told_a_token_alive_and_gone_under_one_id() {
    let (watcher, declarer) = pair(("d3c1c1", "d3c1c2"));
    let (_tokens, told) = watch(&watcher, DeclarationKind::Token, None);
    let token = declarer
        .liveliness()
        .declare_token("demo/watch/token")
        .wait()
        .expect("declares");
    let (id, peer, _) = declared(
        next_about(&told, "demo/watch/token", None),
        "demo/watch/token",
    );
    assert_eq!(peer, Some(declarer.zid()));
    drop(token);
    let (retracted, _, retracted_by) = undeclared(next_about(&told, "demo/watch/token", Some(id)));
    assert_eq!((retracted, retracted_by), (id, peer));
}

/// A closed session refuses a watch as closed, and a watch it held is undeclared without an error
/// after the close let go of it; a key that is no key expression is refused before the engine is
/// asked. Turned red by a watch taken on a closed session, which would read as nodes that declare
/// nothing, or by an undeclaration after the close that fails.
#[test]
fn a_closed_session_refuses_a_watch_and_one_it_held_undeclares_quietly() {
    let session = open(peer("d3c1d1")).wait().expect("opens");
    let bad = session
        .declare_declaration_watch(DeclarationKind::Subscriber)
        .key_expr("demo//watch")
        .callback(|_| {})
        .wait();
    assert!(bad.is_err(), "a key that is no key expression was taken");
    let (held, _) = watch(&session, DeclarationKind::Token, None);
    session.close().wait().expect("closes");
    let refused = session
        .declare_declaration_watch(DeclarationKind::Subscriber)
        .callback(|_| {})
        .wait()
        .expect_err("a closed session took a watch");
    assert!(refused.to_string().contains("session closed"), "{refused}");
    held.undeclare().wait().expect("undeclared after the close");
}
