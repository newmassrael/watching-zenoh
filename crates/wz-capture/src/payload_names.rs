// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The declared field names of a [`crate::payload::formats::FormatMap`], found by
//! the key and the path of a decoded field.
//!
//! The order names are declared in decides between them (the first that covers
//! the key and is for the path), and it is their place in the map's id space, so
//! the list keeps it. Every field of every decoded payload asks, and a message
//! database declares tens of thousands of names over hundreds of keys, of which
//! one key's are wanted: so beside the list the patterns names are declared under
//! stand in a [`RuleList`], each with its names by path. A key reaches only the
//! patterns its own chunks can meet, wild or not, and of each only the name for
//! the path is looked up.

use alloc::borrow::ToOwned;
use alloc::string::String;
use alloc::vec::Vec;

use crate::rule_list::RuleList;

/// One declared name.
pub(crate) struct FieldName {
    /// The key expression it was declared under.
    pub(crate) pattern: String,
    /// The field's path.
    pub(crate) path: String,
    /// What the field is called.
    pub(crate) name: String,
}

/// The names declared under one pattern: for each path the position in the list
/// of the first name declared for it, in the order of the paths' text.
#[derive(Default)]
struct ByPath(Vec<usize>);

/// Every declared name, in the order declared. See the module documentation.
#[derive(Default)]
pub(crate) struct FieldNames {
    declared: Vec<FieldName>,
    /// Each pattern a name was declared under, once, in the order first
    /// declared.
    patterns: RuleList<ByPath>,
}

impl FieldNames {
    pub(crate) fn len(&self) -> usize {
        self.declared.len()
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.declared.is_empty()
    }

    pub(crate) fn iter(&self) -> impl Iterator<Item = &FieldName> {
        self.declared.iter()
    }

    /// The name at `at`, a position [`Self::first`] gave.
    pub(crate) fn at(&self, at: usize) -> &str {
        &self.declared[at].name
    }

    /// Declare a name after every other. `pattern` is a key expression.
    pub(crate) fn push(&mut self, pattern: &str, path: &str, name: &str) {
        let at = match self.patterns.first_spelled(pattern) {
            Some(at) => at,
            None => {
                self.patterns.push(pattern.to_owned(), ByPath::default());
                self.patterns.len() - 1
            }
        };
        let under = self.patterns.value_mut(at);
        // A path already declared under the pattern keeps its first name: the
        // later one can never be the first that covers a key.
        if let Err(place) = under
            .0
            .binary_search_by(|&at| self.declared[at].path.as_str().cmp(path))
        {
            under.0.insert(place, self.declared.len());
        }
        self.declared.push(FieldName {
            pattern: pattern.to_owned(),
            path: path.to_owned(),
            name: name.to_owned(),
        });
    }

    /// The position of the first name declared for `path` under a pattern that
    /// covers `keyexpr`.
    pub(crate) fn first(&self, keyexpr: &str, path: &str) -> Option<usize> {
        self.patterns
            .covering(keyexpr)
            .filter_map(|(_, names)| {
                let found = names
                    .0
                    .binary_search_by(|&at| self.declared[at].path.as_str().cmp(path))
                    .ok()?;
                Some(names.0[found])
            })
            .min()
    }

    /// Whether a pattern that covers `keyexpr` has a name for a path UNDER
    /// `path`: `path`, a dot, and more.
    pub(crate) fn any_under(&self, keyexpr: &str, path: &str) -> bool {
        self.patterns.covering(keyexpr).any(|(_, names)| {
            // The paths under `path` stand together, from the first that is not
            // before `path` and a dot.
            let start = names.0.partition_point(|&at| {
                let under = path.bytes().chain(core::iter::once(b'.'));
                self.declared[at].path.bytes().lt(under)
            });
            names.0.get(start).is_some_and(|&at| {
                self.declared[at]
                    .path
                    .strip_prefix(path)
                    .is_some_and(|rest| rest.starts_with('.'))
            })
        })
    }
}

#[cfg(test)]
mod tests {
    use super::FieldNames;
    use crate::rule_list::work;
    use crate::rule_list_tests::{Draw, KEY_CHUNKS, PATTERN_CHUNKS};
    use alloc::format;
    use alloc::string::String;
    use alloc::vec::Vec;
    use wz_session_core::keyexpr_match::keyexpr_matches;

    /// Names under keys and wildcards, in an order that puts each kind before and
    /// after the other, with a path declared twice under one pattern and under
    /// two that overlap, and paths whose text order is not their number order.
    const NAMES: &[(&str, &str, &str)] = &[
        ("demo/a", "10", "a-ten"),
        ("demo/*", "1", "star-one"),
        ("demo/a", "1", "a-one"),
        ("demo/a", "1", "a-one-again"),
        ("demo/b", "2", "b-two"),
        ("demo/b", "2.3", "b-two-three"),
        ("demo/**", "2", "deep-two"),
        ("demo/**", "2.1.4", "deep-nested"),
        ("demo/a/c", "1", "c-one"),
        ("demo/a", "3-x.1", "dash"),
        ("demo/a", "3", "a-three"),
        ("demo/$*b", "7", "dsl-seven"),
    ];

    #[test]
    fn every_key_and_path_is_answered_as_a_walk_of_the_list_answers_it() {
        let mut names = FieldNames::default();
        for (pattern, path, name) in NAMES {
            names.push(pattern, path, name);
        }
        assert_eq!(names.len(), NAMES.len());
        assert!(names
            .iter()
            .map(|n| (n.pattern.as_str(), n.path.as_str(), n.name.as_str()))
            .eq(NAMES.iter().copied()));

        let mut found = 0;
        let mut under = 0;
        for key in [
            "demo/a", "demo/b", "demo/a/c", "demo", "demo/*", "other", "",
        ] {
            for path in [
                "1", "10", "2", "2.1", "2.3", "2.1.4", "3", "3-x", "7", "", "9",
            ] {
                let want = NAMES
                    .iter()
                    .position(|(p, at, _)| *at == path && keyexpr_matches(p, key));
                assert_eq!(names.first(key, path), want, "{key} {path}");
                found += usize::from(want.is_some());
                let want = NAMES.iter().any(|(p, at, _)| {
                    at.strip_prefix(path)
                        .is_some_and(|rest| rest.starts_with('.'))
                        && keyexpr_matches(p, key)
                });
                assert_eq!(names.any_under(key, path), want, "{key} under {path}");
                under += usize::from(want);
            }
        }
        // Both answers were given both ways, so agreement says something. A
        // build without wildcards answers from the names under a key alone.
        let wild = cfg!(feature = "filter-wildcards");
        let least = if wild { 5 } else { 1 };
        assert!(found > least && under > least, "{found} {under}");
        assert_eq!(
            names.first("demo/a", "1").map(|at| names.at(at)),
            Some(if wild { "star-one" } else { "a-one" })
        );
    }

    /// `keys` keys with two names each and `wild` wildcard patterns with one,
    /// none of which covers `db/key7`, beside `db/**`.
    fn many(keys: usize, wild: usize) -> FieldNames {
        let mut names = FieldNames::default();
        names.push("db/**", "1", "any");
        for i in 0..keys {
            names.push(&format!("db/key{i}"), "1", "one");
            names.push(&format!("db/key{i}"), "2", "two");
        }
        for i in 0..wild {
            names.push(&format!("db/*/w{i}"), "1", "wild");
        }
        names
    }

    #[test]
    fn a_key_is_asked_of_its_own_names_and_not_of_every_other_keys() {
        let names = many(1000, 1000);
        assert_eq!(names.first("db/key7", "2"), Some(1 + 2 * 7 + 1));
        // The wildcard is declared first, and is no name of the key where the
        // build matches none.
        let first = if cfg!(feature = "filter-wildcards") {
            0
        } else {
            1 + 2 * 7
        };
        assert_eq!(names.first("db/key7", "1"), Some(first));
        // The steps a key's name takes are the same beside ten keys and ten
        // wildcards as beside a thousand of each.
        let steps = |names: &FieldNames| {
            work::during(|| {
                assert!(names.first("db/key7", "2").is_some());
                assert!(!names.any_under("db/key7", "2"));
            })
        };
        let few = steps(&many(10, 10));
        assert!(few > 0);
        assert_eq!(steps(&names), few);
    }

    /// Random names under random patterns, most of them wild, asked for random
    /// keys and paths: the answers are the walk of the list's.
    #[test]
    fn random_names_are_answered_as_a_walk_of_the_list_answers_them() {
        const PATHS: [&str; 6] = ["1", "2", "1.2", "1.3", "2.1.4", "10"];
        for seed in 1..=30u64 {
            let mut draw = Draw(seed.wrapping_mul(0x2545_f491_4f6c_dd1d));
            let count = 1 + draw.below(80);
            let declared: Vec<(String, &str, String)> = (0..count)
                .map(|at| {
                    let pattern = draw.key(&PATTERN_CHUNKS, 3);
                    (pattern, PATHS[draw.below(PATHS.len())], format!("n{at}"))
                })
                .collect();
            let mut names = FieldNames::default();
            for (pattern, path, name) in &declared {
                names.push(pattern, path, name);
            }
            for _ in 0..200 {
                let key = draw.key(&KEY_CHUNKS, 4);
                for path in PATHS.iter().copied().chain(["", "3"]) {
                    let want = declared
                        .iter()
                        .position(|(p, at, _)| *at == path && keyexpr_matches(p, &key));
                    assert_eq!(names.first(&key, path), want, "seed {seed}: {key} {path}");
                    let want = declared.iter().any(|(p, at, _)| {
                        at.strip_prefix(path)
                            .is_some_and(|rest| rest.starts_with('.'))
                            && keyexpr_matches(p, &key)
                    });
                    assert_eq!(
                        names.any_under(&key, path),
                        want,
                        "seed {seed}: {key} under {path}"
                    );
                }
            }
        }
    }
}
