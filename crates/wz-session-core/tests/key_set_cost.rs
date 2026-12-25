// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What delivering a peer's message does on an open table and on a closed one (a closed one looks
//! the key up once and reaches the subscribers by the key's number): the same subscribers, the same
//! keys, the same samples, and only the gate differs. The deliveries and the heap allocations are
//! exact, the same number on every host and every run; what the two cost in time is
//! `benches/key_set_cost.rs`.
#![cfg(all(
    feature = "key-set-closed",
    feature = "alloc",
    feature = "keyexpr-wildcard-single",
    feature = "keyexpr-wildcard-double",
    feature = "keyexpr-dollar-star"
))]

// The generated table is a module of its own (`key_set`) that a file includes, as a node's
// generated `declared.rs` does.
mod fixture {
    include!("key_set_data/fixture.rs");
}
#[path = "key_set_data/traffic.rs"]
mod traffic;

use std::cell::Cell;
use std::rc::Rc;

use fixture::key_set::CATALOGUE;
use traffic::{allocations_here, orders, run, samples, table};

/// A closed table fires what an open one fires, over every key and over one, and takes nothing of
/// the heap to do it. The CONTROL is the open table over every key, whose match memory allocates
/// when it remembers a key, so the count sees a delivery's allocations. Turned red by a closed
/// delivery that drops a subscriber or allocates.
#[test]
fn a_closed_table_fires_what_an_open_one_does_and_takes_no_heap() {
    let samples = samples();
    let messages = 4 * CATALOGUE.key_count();
    for (name, order) in orders() {
        let [open, closed] = [false, true].map(|closed| {
            let delivered = Rc::new(Cell::new(0));
            let mut table = table(closed, &delivered);
            // Warm: the match memory remembers what it is going to remember.
            run(&mut table, &samples, &order, messages);
            delivered.set(0);
            let before = allocations_here();
            run(&mut table, &samples, &order, messages);
            (delivered.get(), allocations_here() - before)
        });
        assert!(open.0 > 0, "{name}: nothing was delivered");
        assert_eq!(closed, (open.0, 0), "{name}: fired and allocated");
        if name == "rotate" && wz_session_core::caps::MATCH_MEMO_SLOTS > 0 {
            assert!(open.1 > 0, "CONTROL: the open table's memory allocates");
        }
    }
}
