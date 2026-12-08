// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! `multicast-address-collision`: no two tests join the same multicast `(group, port)`.
//!
//! The gate Layer C0 of `scripts/run-ci.sh` runs, as `scripts/wz-verify.sh
//! multicast_address_collision_gate`. It is the port of the script of the same name, whose output
//! it gave byte for byte; that script is deleted, and the rule is this file's. The population is
//! every integration-test source of the workspace (`pylib::test_sources::workspace_files`), read
//! through the corpus.
//!
//! # The rule
//!
//! No two tests join the same multicast `(group, port)`: a datagram sent to a group reaches every
//! socket on the host that joined it, and cargo runs tests and test binaries concurrently. The
//! population is every integration-test source of the workspace; an address two tests join is a
//! finding.
//!
//! # Differences from the script
//! 1. The test sources are the corpus's (`pylib::test_sources`, difference 1).

use std::collections::BTreeMap;
use std::sync::LazyLock;

use wz_corpus::py;
use wz_corpus::pyre::{self, Caps, Re};
use wz_corpus::Corpus;

use crate::gate::{Context, Gate, Origin, Reads, Report};
use crate::pylib::test_sources;

/// What a run reads, which a plan keys the run by (PORTING.md, "Wiring a ported gate", 5).
pub const READS: Reads = Reads {
    graph: false,
    paths: &[""],
    env: &[],
    outside: &[],
};

/// What a run of the selftest alone reads (`Gate::selftest_reads`), as its run over this
/// repository traces it.
pub const SELFTEST_READS: Reads = Reads {
    graph: false,
    paths: &[],
    env: &[],
    outside: &[],
};

static BIND: LazyLock<Re> = LazyLock::new(|| {
    Re::new(
        r"bind_multicast\(\s*([A-Za-z_][\w:]*|Ipv4Addr::new\([^)]*\))\s*,\s*([A-Za-z_]\w*|\d+)\s*,",
        pyre::NONE,
    )
});
static FN: LazyLock<Re> =
    LazyLock::new(|| Re::new(r"^\s*(?:pub\s+)?(?:async\s+)?fn\s+(\w+)", pyre::NONE));
static MOD: LazyLock<Re> = LazyLock::new(|| Re::new(r"^\s*(?:pub\s+)?mod\s+\w+\s*\{", pyre::NONE));
static CONST_IP: LazyLock<Re> = LazyLock::new(|| {
    Re::new(
        r"const\s+(\w+)\s*:\s*Ipv4Addr\s*=\s*Ipv4Addr::new\(\s*(\d+)\s*,\s*(\d+)\s*,\s*(\d+)\s*,\s*(\d+)\s*\)",
        pyre::NONE,
    )
});
static CONST_U16: LazyLock<Re> =
    LazyLock::new(|| Re::new(r"const\s+(\w+)\s*:\s*u16\s*=\s*(\d+)", pyre::NONE));
static IP_LITERAL: LazyLock<Re> = LazyLock::new(|| {
    Re::new(
        r"Ipv4Addr::new\(\s*(\d+)\s*,\s*(\d+)\s*,\s*(\d+)\s*,\s*(\d+)\s*\)",
        pyre::NONE,
    )
});

/// Which constant a name is resolved against.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Ip,
    Port,
}

fn dotted(m: &Caps) -> String {
    [m.g(1), m.g(2), m.g(3), m.g(4)].join(".")
}

/// The innermost binding of `name` visible at line `upto`: the enclosing function's body,
/// then the enclosing module's, then column-0 declarations of the file.
fn resolve(name: &str, lines: &[&str], upto: usize, fn_start: usize, kind: Kind) -> Option<String> {
    let pattern: &Re = match kind {
        Kind::Ip => &CONST_IP,
        Kind::Port => &CONST_U16,
    };
    let last_match = |lo: usize, hi: usize| {
        let mut found = None;
        for line in lines.iter().take(hi).skip(lo) {
            if let Some(m) = pattern.search(line) {
                if m.g(1) == name {
                    found = Some(m);
                }
            }
        }
        found
    };
    let mut found = last_match(fn_start, upto);
    if found.is_none() {
        let mut depth: i64 = 0;
        let mut mod_start: Option<usize> = None;
        for (i, s) in lines.iter().enumerate().take(upto) {
            if MOD.match_(s).is_some() && mod_start.is_none() {
                mod_start = Some(i);
                depth = 0;
            }
            if let Some(start) = mod_start {
                depth += s.matches('{').count() as i64 - s.matches('}').count() as i64;
                if depth <= 0 && i > start {
                    mod_start = None;
                }
            }
        }
        if let Some(start) = mod_start {
            found = last_match(start, upto);
        }
    }
    if found.is_none() {
        for line in lines.iter().take(upto) {
            if let Some(m) = pattern.search(line) {
                if m.g(1) == name && !line.starts_with([' ', '\t']) {
                    found = Some(m);
                }
            }
        }
    }
    let found = found?;
    Some(match kind {
        Kind::Ip => [found.g(2), found.g(3), found.g(4), found.g(5)].join("."),
        Kind::Port => found.g(2).to_string(),
    })
}

/// A bind resolved to (fn, group, port).
type Resolved = (String, String, String);
/// A bind deferred: (fn, why).
type Deferred = (String, String);

/// The reader over one file's text: (resolved, deferred).
fn binds_text(text: &str) -> (Vec<Resolved>, Vec<Deferred>) {
    let lines = py::splitlines(text);
    let fns: Vec<(usize, String)> = lines
        .iter()
        .enumerate()
        .filter_map(|(i, l)| FN.match_(l).map(|m| (i, m.g(1).to_string())))
        .collect();
    let mut resolved = Vec::new();
    let mut deferred = Vec::new();
    for (i, line) in lines.iter().enumerate() {
        let Some(m) = BIND.search(line) else {
            continue;
        };
        let (fn_start, owner) = fns
            .iter()
            .rev()
            .find(|(at, _)| *at < i)
            .cloned()
            .unwrap_or((0, "<file scope>".to_string()));
        let (graw, praw) = (m.g(1), m.g(2));
        let group = match IP_LITERAL.match_(graw) {
            Some(lit) => Some(dotted(&lit)),
            None => resolve(
                graw.rsplit("::").next().unwrap_or(graw),
                &lines,
                i,
                fn_start,
                Kind::Ip,
            ),
        };
        // The group is an identifier or `\d+`; `str.isdigit` tells the second.
        let numeric = praw
            .chars()
            .next()
            .is_some_and(|c| !(c.is_alphabetic() || c == '_'));
        let port = if numeric {
            Some(praw.to_string())
        } else {
            resolve(praw, &lines, i, fn_start, Kind::Port)
        };
        match (group, port) {
            (Some(group), Some(port)) => resolved.push((owner, group, port)),
            _ => deferred.push((
                owner,
                format!("{graw}/{praw} does not resolve to a literal"),
            )),
        }
    }
    (resolved, deferred)
}

fn run(corpus: &Corpus) -> Report {
    let mut report = Report::default();
    let mut claims: Vec<((String, String), Vec<String>)> = Vec::new();
    let mut deferred_all = Vec::new();
    let mut n_files = 0;
    for rel in test_sources::workspace_files(corpus) {
        let text = match corpus.text(&rel) {
            Ok(Some(text)) => text,
            Ok(None) => continue,
            Err(e) => return Report::refused(format!("multicast-address-collision: {rel}: {e}")),
        };
        let (resolved, deferred) = binds_text(text);
        if resolved.is_empty() && deferred.is_empty() {
            continue;
        }
        n_files += 1;
        for (owner, group, port) in resolved {
            let key = (group, port);
            let site = format!("{rel}::{owner}");
            match claims.iter_mut().find(|(k, _)| *k == key) {
                Some((_, owners)) => owners.push(site),
                None => claims.push((key, vec![site])),
            }
        }
        for (owner, why) in deferred {
            deferred_all.push(format!("{rel}::{owner} -- {why}"));
        }
    }
    let total: usize = claims.iter().map(|(_, v)| v.len()).sum();
    report.out(format!(
        "multicast-address-collision: {total} bind(s) across {n_files} test file(s); \
         {} distinct (group, port); {} unresolved",
        claims.len(),
        deferred_all.len()
    ));
    for d in &deferred_all {
        report.out(format!("  UNRESOLVED  {d}"));
    }
    if total == 0 {
        report.out(
            "multicast-address-collision: FAIL -- population is ZERO; the reader \
             found no multicast bind at all, so it graded nothing",
        );
        report.code = 1;
        return report;
    }
    let collisions: BTreeMap<(String, String), Vec<String>> = claims
        .into_iter()
        .filter_map(|(addr, owners)| {
            let mut owners = owners;
            owners.sort();
            owners.dedup();
            (owners.len() > 1).then_some((addr, owners))
        })
        .collect();
    if !collisions.is_empty() {
        report.out("multicast-address-collision: FAIL");
        for ((group, port), owners) in &collisions {
            report.out(format!(
                "  {group}:{port} is bound by {} test(s):",
                owners.len()
            ));
            for o in owners {
                report.out(format!("      {o}"));
            }
        }
        report.out(
            "  A multicast group is machine-wide, so these tests read each \
             other's datagrams whenever the scheduler overlaps them. Give each \
             test an address no other test binds -- and leave the compiled-in \
             default to whichever test is actually ABOUT the default.",
        );
        report.code = 1;
        return report;
    }
    report.out(
        "multicast-address-collision: OK -- every test binds an address no \
         other test binds",
    );
    report
}

/// The scope fixture: file, local and module scope, a local that must not leak forward, and an
/// unresolvable bind.
const SELFTEST_SRC: &str = "\
const GROUP: Ipv4Addr = Ipv4Addr::new(224, 0, 0, 224);
const PORT: u16 = 7446;

async fn uses_file_scope() {
    let d = UdpDriver::bind_multicast(GROUP, PORT, cfg).await;
}

async fn shadows_it_locally() {
    const PORT: u16 = 7450;
    let d = UdpDriver::bind_multicast(GROUP, PORT, cfg).await;
}

async fn must_not_inherit_the_previous_local() {
    let d = UdpDriver::bind_multicast(GROUP, PORT, cfg).await;
}

mod inner {
    const PORT: u16 = 7448;

    async fn uses_module_scope() {
        let d = UdpDriver::bind_multicast(GROUP, PORT, cfg).await;
    }
}

async fn unresolvable(port: u16) {
    let d = UdpDriver::bind_multicast(GROUP, port, cfg).await;
}
";

const WANT: [(&str, &str); 4] = [
    ("uses_file_scope", "224.0.0.224:7446"),
    ("shadows_it_locally", "224.0.0.224:7450"),
    ("must_not_inherit_the_previous_local", "224.0.0.224:7446"),
    ("uses_module_scope", "224.0.0.224:7448"),
];

/// The selftest's failure lines.
fn selftest_failures() -> Vec<String> {
    let (resolved, deferred) = binds_text(SELFTEST_SRC);
    let mut got: BTreeMap<&str, String> = BTreeMap::new();
    for (owner, group, port) in &resolved {
        got.insert(owner.as_str(), format!("{group}:{port}"));
    }
    let mut bad = Vec::new();
    for (fn_name, want) in WANT {
        let act = got.get(fn_name);
        if act.map(String::as_str) != Some(want) {
            let act = act.map_or_else(|| "None".to_string(), Clone::clone);
            bad.push(format!(
                "selftest FAIL: {fn_name} resolved {act}, expected {want}"
            ));
        }
    }
    let names: Vec<&str> = deferred.iter().map(|(f, _)| f.as_str()).collect();
    if names != ["unresolvable"] {
        bad.push(format!(
            "selftest FAIL: deferred set is {}, expected exactly ['unresolvable']",
            crate::text::py_str_list(&names)
        ));
    }
    bad
}

/// The gate.
pub struct MulticastAddressCollision;

/// The gate, as the registry finds it.
pub const GATE: &dyn Gate = &MulticastAddressCollision;

impl Gate for MulticastAddressCollision {
    fn origin(&self) -> Origin {
        Origin::Retired("wz-verify multicast_address_collision_gate")
    }

    fn wired(&self) -> bool {
        true
    }

    fn reads(&self) -> Option<Reads> {
        Some(READS)
    }

    fn selftest_reads(&self) -> Option<Reads> {
        Some(SELFTEST_READS)
    }

    fn check_args(&self) -> &'static [&'static str] {
        &[]
    }

    /// Only the first argument is read: `--selftest`, `--check`, or a refusal of anything else.
    fn main(&self, cx: &Context, argv: &[String]) -> Report {
        match argv.first().map(String::as_str) {
            Some("--selftest") => self.selftest(cx),
            Some(arg) if arg != "--check" => {
                let mut report = Report {
                    code: 2,
                    ..Report::default()
                };
                report.out(format!(
                    "multicast_address_collision_gate: unknown argument {}",
                    py::py_repr_str(arg)
                ));
                report
            }
            _ => self.check(cx),
        }
    }

    fn check(&self, cx: &Context) -> Report {
        match cx.corpus() {
            Ok(corpus) => run(corpus),
            Err(e) => Report::refused(format!("multicast-address-collision: {e}")),
        }
    }

    fn selftest(&self, _cx: &Context) -> Report {
        let bad = selftest_failures();
        let mut report = Report::default();
        for line in &bad {
            report.out(line);
        }
        if !bad.is_empty() {
            report.code = 1;
            return report;
        }
        report.out(
            "multicast-address-collision selftest OK -- file, local and module \
             scope each resolve, a local does not leak forward, and an \
             unresolvable bind is deferred rather than counted safe",
        );
        report
    }
}

#[cfg(test)]
mod tests {
    use super::{binds_text, run, selftest_failures, SELFTEST_SRC};
    use wz_corpus::Corpus;

    #[test]
    fn the_gate_is_wired_so_parity_has_no_script_to_compare() {
        assert!(super::GATE.wired());
        assert_eq!(super::GATE.name(), "multicast_address_collision_gate");
    }

    #[test]
    fn multicast_address_collision_resolves_each_scope() {
        assert_eq!(selftest_failures(), Vec::<String>::new());
        let (resolved, deferred) = binds_text(SELFTEST_SRC);
        assert_eq!(resolved.len(), 4);
        assert_eq!(deferred[0].1, "GROUP/port does not resolve to a literal");
    }

    #[test]
    fn multicast_address_collision_refuses_two_tests_on_one_address() {
        let a = "fn a() {\n    bind_multicast(Ipv4Addr::new(224, 0, 0, 1), 7000, c);\n}\n";
        let b = "fn b() {\n    bind_multicast(Ipv4Addr::new(224, 0, 0, 1), 7000, c);\n}\n";
        let corpus = Corpus::in_memory([("crates/x/tests/a.rs", a), ("crates/y/tests/b.rs", b)]);
        let report = run(&corpus);
        assert_eq!(report.code, 1);
        assert_eq!(
            report.stdout.lines().take(5).collect::<Vec<_>>(),
            [
                "multicast-address-collision: 2 bind(s) across 2 test file(s); 1 distinct (group, port); 0 unresolved",
                "multicast-address-collision: FAIL",
                "  224.0.0.1:7000 is bound by 2 test(s):",
                "      crates/x/tests/a.rs::a",
                "      crates/y/tests/b.rs::b",
            ]
        );
    }

    #[test]
    fn multicast_address_collision_passes_distinct_addresses_and_refuses_none() {
        let a = "fn a() {\n    bind_multicast(Ipv4Addr::new(224, 0, 0, 1), 7000, c);\n}\n";
        let b = "fn b() {\n    bind_multicast(Ipv4Addr::new(224, 0, 0, 1), 7001, c);\n}\n";
        let corpus = Corpus::in_memory([("crates/x/tests/a.rs", a), ("crates/x/tests/b.rs", b)]);
        assert_eq!(run(&corpus).code, 0);
        let empty = Corpus::in_memory([("crates/x/tests/a.rs", "fn a() {}\n")]);
        let report = run(&empty);
        assert_eq!(report.code, 1);
        assert!(report.stdout.contains("population is ZERO"));
    }
}
