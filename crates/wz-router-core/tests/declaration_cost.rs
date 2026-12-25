// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

#![cfg(feature = "routing-peer")]

//! What the store of the clients' declarations costs an operation, by the shape of its keys, in
//! instructions under callgrind.
//!
//! The shapes tell the two things a key costs apart, its bytes and its chunks: `short` (3 chunks,
//! 13 bytes), `long` (3 chunks, 164 bytes) and `deep` (16 chunks, 37 bytes). The store
//! holds 512 of them, eight faces declaring 64 each, their last chunk telling them apart. The
//! operations are the ones a declaration and a route cache's miss ask of it: `find` (a key that is
//! declared), `miss` (one that is not and shares all but its last chunk), `value` (what one face
//! holds on a key), `turn` (a declaration made and withdrawn) and `meet` (the keys a literal key
//! intersects). Of the last, `meet-asked` asks with the chunk before the last a `*`, `meet-any` with
//! a `**` for all before the last, and `meet-held` asks with the literal key of a store whose keys
//! have that `*`: the last chunk is then followed from a path that is not the text asked with.
//!
//! One operation on one shape a run, `WZ_DECL_N` times over; the difference of two counts over
//! the difference of their `WZ_DECL_N` is one operation's instructions, the set-up cancelling:
//!
//! ```text
//! WZ_DECL_SHAPE=deep WZ_DECL_OP=find WZ_DECL_N=<0 or 4096> \
//!     cargo test --release -p wz-router-core --features routing-peer \
//!     --test declaration_cost declaration_cost
//! ```
//!
//! Run with none of them set, it does every operation on every shape and asserts what each
//! answers, as a counted run does: a store that found nothing cannot read as a cheap one.

use wz_test_panics as _;

use std::hint::black_box;

use wz_router_core::client_store::ClientSubStore;
use wz_router_core::face::FaceId;
use wz_router_core::hash::RemoteKeyHasher;
use wz_router_core::key_tree::KeyTree;

const FACES: u64 = 8;
const KEYS_A_FACE: u64 = 64;
const KEYS: u64 = FACES * KEYS_A_FACE;
const SHAPES: [&str; 3] = ["short", "long", "deep"];
const OPERATIONS: [&str; 8] = [
    "find",
    "miss",
    "value",
    "turn",
    "meet",
    "meet-asked",
    "meet-any",
    "meet-held",
];

/// Key `n` of a shape: every key of it but the last chunk is the same.
fn key(shape: &str, n: u64) -> String {
    match shape {
        "short" => format!("demo/abc/{n:04}"),
        "long" => format!("{}/{}/{n:04}", "d".repeat(79), "e".repeat(79)),
        "deep" => format!("{}demo/{n:04}", "a/".repeat(14)),
        other => panic!("WZ_DECL_SHAPE names no shape: {other}"),
    }
}

/// `key` with the chunk before its last a `*`.
fn with_a_wild_chunk(key: &str) -> String {
    let mut chunks: Vec<&str> = key.split('/').collect();
    let before_last = chunks.len() - 2;
    chunks[before_last] = "*";
    chunks.join("/")
}

fn store(names: &[String]) -> (ClientSubStore, KeyTree) {
    let mut keys = KeyTree::new(RemoteKeyHasher::new(0x6465_636c, 0x636f_7374));
    let mut store = ClientSubStore::new(&mut keys);
    for (n, name) in (0..).zip(names) {
        store.insert(&mut keys, FaceId(n / KEYS_A_FACE), n, name, ());
    }
    (store, keys)
}

/// Do `operation` `times` over the keys of `shape` in turn, and return how many of them answered
/// what the store holds.
fn run(shape: &str, operation: &str, times: u64) -> u64 {
    let held: Vec<String> = (0..KEYS).map(|n| key(shape, n)).collect();
    let wild: Vec<String> = held.iter().map(|key| with_a_wild_chunk(key)).collect();
    let any: Vec<String> = (0..KEYS).map(|n| format!("**/{n:04}")).collect();
    let (mut store, mut keys) = store(if operation == "meet-held" {
        &wild
    } else {
        &held
    });
    let absent: Vec<String> = (KEYS..2 * KEYS).map(|n| key(shape, n)).collect();
    let mut answered = 0;
    for turn in 0..times {
        let n = turn % KEYS;
        let (held, absent, wild) = (&held[n as usize], &absent[n as usize], &wild[n as usize]);
        let any = &any[n as usize];
        let face = FaceId(n / KEYS_A_FACE);
        let right = match operation {
            "find" => store.on(&keys).names_key(black_box(held)),
            "miss" => !store.on(&keys).names_key(black_box(absent)),
            "value" => store.on(&keys).face_value(face, black_box(held)).is_some(),
            "turn" => {
                let displaced = store.insert(&mut keys, face, KEYS, black_box(absent), ());
                displaced.is_none() && store.remove_id(&mut keys, face, KEYS).is_some()
            }
            "meet" | "meet-held" => store.on(&keys).keys_intersecting(black_box(held)).len() == 1,
            "meet-asked" => store.on(&keys).keys_intersecting(black_box(wild)).len() == 1,
            "meet-any" => store.on(&keys).keys_intersecting(black_box(any)).len() == 1,
            other => panic!("WZ_DECL_OP names no operation: {other}"),
        };
        answered += u64::from(right);
    }
    assert_eq!(store.declarations() as u64, KEYS);
    answered
}

/// Turned red by a store that finds a key it does not hold or misses one it does, and by a
/// withdrawal that leaves its declaration.
#[test]
fn declaration_cost() {
    let asked = |name: &str| std::env::var(name).ok();
    let times = asked("WZ_DECL_N").map_or(KEYS, |n| n.parse().expect("WZ_DECL_N is a number"));
    let (shape, operation) = (asked("WZ_DECL_SHAPE"), asked("WZ_DECL_OP"));
    let shapes = shape.as_deref().map_or(SHAPES.to_vec(), |one| vec![one]);
    let operations = operation
        .as_deref()
        .map_or(OPERATIONS.to_vec(), |one| vec![one]);
    for shape in shapes {
        for &operation in &operations {
            assert_eq!(
                run(shape, operation, times),
                times,
                "{operation} on {shape}"
            );
        }
    }
}
