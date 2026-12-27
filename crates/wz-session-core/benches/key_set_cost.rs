// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What delivering a peer's message costs on an open table and on a closed one (a closed one
//! looks the key up once and reaches the subscribers by the key's number), measured in one
//! process and one condition: the same subscribers, the same keys, the same samples, and only the
//! gate differs. The traffic is `tests/key_set_data/traffic.rs`'s.
//!
//! It fails on no threshold: the times are read by a person on a quiet host.
//!
//! ```text
//! cargo bench -p wz-session-core --features <the bench's required-features> --bench key_set_cost
//! WZ_LIMIT_MATCH_MEMO_SLOTS=0 cargo bench ... (the same, with the memory left out)
//! WZ_KEYSET_N=2000000 ... (the same, with more messages)
//! ```

// The generated table is a module of its own (`key_set`) that a file includes, as a node's
// generated `declared.rs` does.
mod fixture {
    include!("../tests/key_set_data/fixture.rs");
}
#[path = "../tests/key_set_data/traffic.rs"]
mod traffic;

use std::cell::Cell;
use std::rc::Rc;
use std::time::{Duration, Instant};

use fixture::key_set::CATALOGUE;
use traffic::{allocations_here, orders, run, samples, table};

/// The timed runs, of which the least is printed.
const ROUNDS: usize = 7;

fn main() {
    let messages: usize = std::env::var("WZ_KEYSET_N")
        .ok()
        .and_then(|text| text.parse().ok())
        .unwrap_or(200_000);
    let samples = samples();
    println!(
        "key set cost: {} keys, {messages} messages a run, memo slots {}",
        CATALOGUE.key_count(),
        table(false, &Rc::new(Cell::new(0))).memo_slot_count(),
    );
    println!("  traffic   gate     ns/msg   allocs/msg   fired/run");
    for (name, order) in orders() {
        for (gate, closed) in [("open", false), ("closed", true)] {
            let delivered = Rc::new(Cell::new(0));
            let mut table = table(closed, &delivered);
            // Warm: the match memory remembers what it is going to remember.
            run(&mut table, &samples, &order, messages);
            let mut best = Duration::MAX;
            for _ in 0..ROUNDS {
                let start = Instant::now();
                run(&mut table, &samples, &order, messages);
                best = best.min(start.elapsed());
            }
            delivered.set(0);
            let before = allocations_here();
            run(&mut table, &samples, &order, messages);
            let allocations = allocations_here() - before;
            println!(
                "  {name:<8}  {gate:<6}  {:>7.1}  {:>11.3}  {:>10}",
                best.as_nanos() as f64 / messages as f64,
                allocations as f64 / messages as f64,
                delivered.get(),
            );
        }
    }
}
