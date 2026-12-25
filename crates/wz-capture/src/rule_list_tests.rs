// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The rule a key falls to, found through the tree of a [`RuleList`], held to
//! the scan it replaces: the first rule in the order declared whose pattern the
//! matcher says covers the key.
//!
//! **Equality.** Lists of random patterns, most of them wild, and random keys:
//! the rule found is the rule the scan finds, for every key and with a value
//! filter too, and the rules found covering a key are the ones the scan finds.
//!
//! **Work.** The steps a lookup takes are counted (a node walked, a pattern
//! matched), and not timed: they stay the same when a thousand rules the key
//! does not reach stand beside the one it does.

#[cfg(feature = "filter-wildcards")]
use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;

use wz_session_core::keyexpr_match::keyexpr_matches;

#[cfg(feature = "filter-wildcards")]
use crate::payload::formats::FormatMap;
#[cfg(feature = "filter-wildcards")]
use crate::rule_list::work;
use crate::rule_list::RuleList;

/// The scan: the first rule whose pattern covers `keyexpr` and whose value
/// `accept` takes.
fn scanned<T>(rules: &[(String, T)], keyexpr: &str, accept: impl Fn(&T) -> bool) -> Option<usize> {
    rules
        .iter()
        .position(|(pattern, value)| accept(value) && keyexpr_matches(pattern, keyexpr))
}

/// A small deterministic generator (xorshift64), so a failure names its seed.
pub(crate) struct Draw(pub(crate) u64);

impl Draw {
    pub(crate) fn below(&mut self, n: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 % n as u64) as usize
    }

    /// Between one and `most` chunks out of `chunks`, joined by `/`.
    pub(crate) fn key(&mut self, chunks: &[&str], most: usize) -> String {
        let count = 1 + self.below(most);
        let picked: Vec<&str> = (0..count)
            .map(|_| chunks[self.below(chunks.len())])
            .collect();
        picked.join("/")
    }
}

/// The chunks a pattern is drawn from: literals, a verbatim chunk, every
/// wildcard and two chunks that are neither literal nor whole wildcards.
pub(crate) const PATTERN_CHUNKS: [&str; 10] =
    ["a", "b", "c", "@v", "*", "**", "$*", "a$*", "$*b", "ab"];

/// The chunks a key is drawn from, a `*` among them, read as a literal.
pub(crate) const KEY_CHUNKS: [&str; 8] = ["a", "b", "c", "ab", "@v", "cb", "*", "a$b"];

#[test]
fn the_tree_finds_the_rule_the_scan_finds() {
    for seed in 1..=40u64 {
        let mut draw = Draw(seed.wrapping_mul(0x9e37_79b9_7f4a_7c15));
        let count = 1 + draw.below(60);
        let rules: Vec<(String, usize)> = (0..count)
            .map(|at| (draw.key(&PATTERN_CHUNKS, 4), at))
            .collect();
        let list: RuleList<usize> = rules.iter().cloned().collect();
        let mut keys: Vec<String> = (0..300).map(|_| draw.key(&KEY_CHUNKS, 5)).collect();
        // Text that is not a key: the matcher refuses it, and so must the tree.
        keys.extend(["", "a//b", "/a", "a/"].map(String::from));
        for key in &keys {
            assert_eq!(
                list.first_covering(key, |_| true),
                scanned(&rules, key, |_| true),
                "seed {seed}, key {key:?}, rules {rules:?}"
            );
            let odd = |at: &usize| !at.is_multiple_of(3);
            assert_eq!(
                list.first_covering(key, odd),
                scanned(&rules, key, odd),
                "seed {seed}, key {key:?} filtered, rules {rules:?}"
            );
            let mut every: Vec<usize> = list.covering(key).map(|(at, _)| at).collect();
            every.sort_unstable();
            let scan: Vec<usize> = (0..rules.len())
                .filter(|&at| keyexpr_matches(&rules[at].0, key))
                .collect();
            assert_eq!(
                every, scan,
                "seed {seed}, key {key:?} every, rules {rules:?}"
            );
        }
        for (pattern, _) in &rules {
            assert_eq!(
                list.first_spelled(pattern),
                rules.iter().position(|(p, _)| p == pattern),
                "seed {seed}, pattern {pattern:?}"
            );
        }
        assert_eq!(list.first_spelled("x/y"), None);
    }
}

#[test]
fn an_empty_list_covers_nothing_and_spells_nothing() {
    let list = RuleList::<()>::default();
    assert_eq!(list.first_covering("a/b", |_| true), None);
    assert_eq!(list.first_spelled("**"), None);
    assert!(list.is_empty());
}

/// The order declared decides between rules that overlap, and the tree takes
/// no rule for being closer to the key.
#[cfg(feature = "filter-wildcards")]
#[test]
fn the_first_declared_rule_wins_whatever_the_tree_meets_first() {
    let list: RuleList<()> = ["demo/**", "demo/a"]
        .into_iter()
        .map(|p| (String::from(p), ()))
        .collect();
    assert_eq!(list.first_covering("demo/a", |_| true), Some(0));
    let list: RuleList<()> = ["demo/a", "demo/**", "demo/*", "**"]
        .into_iter()
        .map(|p| (String::from(p), ()))
        .collect();
    assert_eq!(list.first_covering("demo/a", |_| true), Some(0));
    assert_eq!(list.first_covering("demo/b", |_| true), Some(1));
    // `**` covers no chunks, and is the rule of the key before it too.
    assert_eq!(list.first_covering("demo", |_| true), Some(1));
    assert_eq!(list.first_covering("other/a/b", |_| true), Some(3));
    // A verbatim chunk is reached only by itself: `**` does not cross it.
    let list: RuleList<()> = ["**", "@v/a", "@v/*"]
        .into_iter()
        .map(|p| (String::from(p), ()))
        .collect();
    assert_eq!(list.first_covering("@v/a", |_| true), Some(1));
    assert_eq!(list.first_covering("@v/b", |_| true), Some(2));
    // A value the caller leaves out hands the key to the next rule.
    let list: RuleList<bool> = [("demo/**", false), ("demo/a", true)]
        .into_iter()
        .map(|(p, v)| (String::from(p), v))
        .collect();
    assert_eq!(list.first_covering("demo/a", |taken| *taken), Some(1));
    assert_eq!(list.first_covering("demo/b", |taken| *taken), None);
}

/// The rules a test list holds before the one the key falls to: literal keys,
/// a wildcard over one chunk and a wildcard over many, each a family the key
/// meets no member of.
#[cfg(feature = "filter-wildcards")]
fn families(others: usize) -> [Vec<String>; 3] {
    let family = |shape: &dyn Fn(usize) -> String| {
        let mut rules: Vec<String> = (1..=others).map(shape).collect();
        rules.push(String::from("demo/e2e/**"));
        rules
    };
    [
        family(&|i| format!("demo/other/k{i}/value")),
        family(&|i| format!("demo/*/k{i}")),
        family(&|i| format!("**/k{i}")),
    ]
}

/// The steps finding the rule of `demo/e2e/x` takes in each family.
#[cfg(feature = "filter-wildcards")]
fn steps_in_each_family(others: usize) -> Vec<u64> {
    families(others)
        .iter()
        .map(|patterns| {
            let list: RuleList<()> = patterns.iter().map(|p| (p.clone(), ())).collect();
            let mut found = None;
            let steps = work::during(|| found = list.first_covering("demo/e2e/x", |_| true));
            assert_eq!(found, Some(others), "the last rule covers the key");
            steps
        })
        .collect()
}

#[cfg(feature = "filter-wildcards")]
#[test]
fn the_steps_to_a_keys_rule_do_not_grow_with_the_rules() {
    let one = steps_in_each_family(1);
    assert!(one.iter().all(|steps| *steps > 0), "{one:?}");
    for others in [99, 940] {
        assert_eq!(steps_in_each_family(others), one, "{others} rules beside");
    }
}

/// The declarations ask their list, so the rule of a key costs a format map the
/// steps it costs the list, however many rules there are.
#[cfg(feature = "filter-wildcards")]
#[test]
fn a_format_maps_rule_of_a_key_takes_the_same_steps_beside_many_rules() {
    let steps = |others: usize| {
        let mut text = String::new();
        for i in 1..=others {
            text.push_str(&format!("demo/other/k{i}/value=json\n"));
        }
        text.push_str("demo/e2e/**=json\n");
        let mut map = FormatMap::new();
        map.declare_all(&text).expect("declarations install");
        let mut found = None;
        let steps = work::during(|| {
            found = map.matching_rule("demo/e2e/x").map(|m| m.rule.index);
        });
        assert_eq!(found, Some(others));
        steps
    };
    let one = steps(0);
    assert!(one > 0);
    assert_eq!(steps(99), one);
    assert_eq!(steps(940), one);
}
