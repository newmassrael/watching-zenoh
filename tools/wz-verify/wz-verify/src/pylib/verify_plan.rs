// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The units of the verify lanes and the crates each lane tests, from
//! `scripts/lib/verify_plan.py`: its `UNITS` table, `units_of` and `crates_of`. The rest of
//! that script resolves each unit's features with `cargo tree` and drives the lanes; it is a
//! tool, and not ported.

/// The verify lanes.
pub const LANES: [&str; 4] = ["coverage", "tsan", "asan", "miri"];

/// The cooperative engine's planes with the read task of the multi-threaded arm.
pub const COOP_THREADS: &str = concat!(
    "os-host,peer,multi-thread,link-udp,query,queryable,liveliness,liveliness-get,",
    "advanced,unstable-api,connectivity,app-transport"
);
/// The lent records of the slot profile.
pub const LENT_RECORDS: &str = concat!(
    "alloc,no_std,session-unicast,session-unicast-open,session-unicast-accept,",
    "codec-init-body,codec-open-body,codec-close,codec-frame,codec-keep-alive,",
    "transport-keepalive,codec-push,pubsub-put,keyexpr-wildcard-single,",
    "keyexpr-wildcard-double,keyexpr-includes,codec-declare,codec-request,codec-response,",
    "codec-response-final,declare-subscriber,declare-queryable,query-queryable,",
    "liveliness-token,liveliness-subscriber,liveliness-get,session-slot"
);

const LIB: &[&str] = &["--lib"];
const LIB_TESTS: &[&str] = &["--lib", "--tests"];
const MEASURED: &[&str] = &["coverage", "tsan", "asan"];
const SAFETY: &[&str] = &["coverage", "asan"];
const MIRI: &[&str] = &["miri"];

/// One cargo test run: a crate, where its feature set comes from, its targets, the lanes that
/// run it, the interpreter's test name filters and the environment its build is run with.
#[derive(Clone, Copy, Debug)]
pub struct Unit {
    pub unit: &'static str,
    pub krate: &'static str,
    pub source: &'static str,
    pub args: &'static [&'static str],
    pub targets: &'static [&'static str],
    pub lanes: &'static [&'static str],
    pub filters: &'static [&'static str],
    pub env: &'static [&'static str],
}

const fn unit(unit: &'static str, krate: &'static str, source: &'static str) -> Unit {
    Unit {
        unit,
        krate,
        source,
        args: &[],
        targets: LIB,
        lanes: MEASURED,
        filters: &[],
        env: &[],
    }
}

impl Unit {
    const fn args(mut self, args: &'static [&'static str]) -> Unit {
        self.args = args;
        self
    }

    const fn targets(mut self, targets: &'static [&'static str]) -> Unit {
        self.targets = targets;
        self
    }

    const fn lanes(mut self, lanes: &'static [&'static str]) -> Unit {
        self.lanes = lanes;
        self
    }

    const fn filters(mut self, filters: &'static [&'static str]) -> Unit {
        self.filters = filters;
        self
    }

    const fn env(mut self, env: &'static [&'static str]) -> Unit {
        self.env = env;
        self
    }
}

/// The script's `UNITS`, row for row.
pub const UNITS: &[Unit] = &[
    unit("library", "wz-capi-pico", "library").targets(LIB_TESTS),
    unit("library", "wz-capi-coop", "library"),
    unit("library", "wz-runtime-coop", "library"),
    unit("library", "wz-session-core", "library").lanes(SAFETY),
    unit("coop-threads", "wz-capi-pico", "args")
        .args(&["--no-default-features", "--features", COOP_THREADS])
        .targets(LIB_TESTS),
    unit("kit-client", "wz-session-mcu", "kit:client-fixed-get").lanes(SAFETY),
    unit("kit-client", "wz-runtime-coop", "kit:client-fixed-get").lanes(SAFETY),
    unit("kit-client", "wz-session-core", "kit:client-fixed-get").lanes(SAFETY),
    unit("kit-pico", "wz-runtime-coop", "kit:pico-abi").lanes(SAFETY),
    unit("kit-pico", "wz-session-core", "kit:pico-abi").lanes(SAFETY),
    unit("arena-cells", "wz-session-core", "args")
        .args(&[
            "--features",
            "codec-push,codec-request,codec-response,codec-response-final",
        ])
        .lanes(MIRI)
        .filters(&[
            "key_arena::",
            "bounded::",
            "lent_control::",
            "lent_push::",
            "lent_request::",
            "lent_response::",
            "test_axes::",
        ]),
    unit("arena-cells-fixed", "wz-session-core", "args")
        .args(&[
            "--no-default-features",
            "--features",
            "alloc,bounded-heapless",
        ])
        .lanes(MIRI)
        .filters(&["key_arena::", "bounded::"]),
    unit("lent-records", "wz-session-core", "args")
        .args(&["--no-default-features", "--features", LENT_RECORDS])
        .lanes(MIRI)
        .filters(&["lent_tests"]),
    unit("lane-arena", "wz-capi-coop", "args")
        .lanes(MIRI)
        .filters(&["tests::lane::", "tests::arena::"]),
    unit("lane-arena-one-lock", "wz-capi-coop", "args")
        .args(&["--features", "threads"])
        .lanes(MIRI)
        .filters(&["tests::arena::"])
        .env(&["WZ_COOP_VALUE_LOCKS=off"]),
    unit("link-records", "wz-session-core", "args")
        .args(&["--features", "session-unicast,session-unicast-accept"])
        .lanes(MIRI)
        .filters(&["link::records::"]),
    unit("erased-socket", "wz-runtime-coop", "args")
        .args(&["--features", "session-unicast,alloc,session-unicast-accept"])
        .lanes(MIRI)
        .filters(&["erased_socket::"]),
    unit("host-os", "wz-platform", "args")
        .lanes(MIRI)
        .filters(&["os::"]),
    unit("held-by-threads", "wz-runtime-coop", "args")
        .args(&["--features", "alloc,session-unicast,std"])
        .lanes(MIRI)
        .filters(&["sync::held_by_threads_interpreted::"]),
    unit("raw-lock", "wz-host-sync", "args")
        .lanes(MIRI)
        .filters(&[
            "tests::a_contended_release_hands_the_lock_to_its_sleeper",
            "tests::a_holder_that_takes_again_at_once_waits_behind_its_sleeper",
            "tests::a_sleeper_counts_itself_on_the_lock_and_its_release_wakes_it",
            "tests::an_uncontended_release_frees_the_word",
            "tests::a_waiter_wakes_on_the_notification_and_sees_the_write",
            "in_place::tests::a_waiter_on_a_typed_lock_is_counted_and_the_guard_wakes_it",
        ]),
    unit("seat", "wz-capi-coop", "args")
        .lanes(MIRI)
        .filters(&["seat::"]),
    unit("seat-one-thread", "wz-capi-coop", "args")
        .args(&["--no-default-features", "--features", "std"])
        .lanes(MIRI)
        .filters(&["seat::"]),
    unit("answer-heads", "wz-capi-coop", "args")
        .args(&["--features", "queryable"])
        .lanes(MIRI)
        .filters(&["engine::query::answering::"]),
    unit("time-base-watch", "wz-node-time", "args")
        .args(&["--features", "time-base"])
        .lanes(MIRI)
        .filters(&[
            "time_base::tests::an_unwatch_",
            "time_base::tests::a_watch_dropped_",
        ]),
];

/// The units a lane runs, or the script's refusal of a lane it does not have.
pub fn units_of(lane: &str, units: &[Unit]) -> Result<Vec<Unit>, String> {
    if !LANES.contains(&lane) {
        return Err(format!(
            "no lane {}: the lanes are {}",
            crate::text::py_str(lane),
            LANES.join(", ")
        ));
    }
    Ok(units
        .iter()
        .filter(|u| u.lanes.contains(&lane))
        .copied()
        .collect())
}

/// The crates the lane's units test, in the order first named.
pub fn crates_of(lane: &str, units: &[Unit]) -> Result<Vec<&'static str>, String> {
    let mut out: Vec<&'static str> = Vec::new();
    for u in units_of(lane, units)? {
        if !out.contains(&u.krate) {
            out.push(u.krate);
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn verify_plan_names_each_lanes_crates_in_first_order() {
        assert_eq!(
            crates_of("coverage", UNITS),
            Ok(vec![
                "wz-capi-pico",
                "wz-capi-coop",
                "wz-runtime-coop",
                "wz-session-core",
                "wz-session-mcu",
            ])
        );
        assert_eq!(
            crates_of("tsan", UNITS),
            Ok(vec!["wz-capi-pico", "wz-capi-coop", "wz-runtime-coop"])
        );
        assert_eq!(
            crates_of("miri", UNITS),
            Ok(vec![
                "wz-session-core",
                "wz-capi-coop",
                "wz-runtime-coop",
                "wz-platform",
                "wz-host-sync",
                "wz-node-time",
            ])
        );
        assert_eq!(
            crates_of("lint", UNITS),
            Err("no lane 'lint': the lanes are coverage, tsan, asan, miri".to_string())
        );
        assert_eq!(UNITS.len(), 23);
    }
}
