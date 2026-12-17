// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! An ordered list of rules by key expression pattern, and the rule a key
//! falls to: the first, in the order declared, whose pattern covers the key.
//!
//! The order decides between rules that overlap, and every published sample
//! asks, so trying the patterns one by one costs as many matches per sample as
//! there are rules: a message database of a thousand keys makes a thousand
//! matches of a sample on its last key. Beside the list there is a tree of the
//! patterns' chunks, the shape of zenoh's key expression trees and of the
//! router's `KeyexprIndex`
//! (`commons/zenoh-keyexpr/src/keyexpr_tree/mod.rs` @ `Key Expression Trees (KeTrees)`):
//! a key walks only the branches its own chunks can meet, and only the
//! patterns that end where the walk ends are matched.
//!
//! The tree is the filter of a filter and refine. It prunes only by what holds
//! in every build: a chunk with no `*` meets only the same chunk, any other
//! chunk is followed whatever the key's chunk is, and `**` may stand for any
//! number of chunks. Every pattern the walk reaches is then matched by the one
//! matcher (`keyexpr_matches`), so the exact rules (a verbatim `@` chunk,
//! `$*` within a chunk, a wildcard whose feature is off and which is then a
//! literal) decide as they did, and the rule found is the rule the scan found.
//!
//! The walk keeps the set of nodes the key's chunks so far lead to and steps it
//! once per chunk, so a `**` costs the key's depth, not a branch per way of
//! splitting the key. What it costs grows with the key's depth and with the
//! wildcard branches on its way, and not with the rules elsewhere in the tree.
//! The tree holds a node per distinct chunk path of the patterns, is built as
//! the rules are pushed and is dropped with them.
//!
//! The router's index is not used here: it is a persistent map, hashed under a
//! router's keys, for declarations that come and go, its crate needs a
//! third-party map this crate does not take, and it answers which expressions
//! intersect one, where a rule list asks which pattern covers a key.

use alloc::boxed::Box;
use alloc::collections::BTreeMap;
use alloc::string::String;
use alloc::vec::Vec;
use core::ops::Deref;

use wz_session_core::keyexpr_match::{is_wild, keyexpr_matches};

/// The chunk that stands for any number of chunks.
const ANY_CHUNKS: &str = "**";

/// Rules by pattern, in the order declared. See the module documentation.
///
/// Read as the slice of its rules; a rule is added only by [`Self::push`],
/// so the tree and the list cannot disagree.
#[derive(Debug, Clone)]
pub(crate) struct RuleList<T> {
    rules: Vec<(String, T)>,
    /// The tree; the root is the first node. Empty while no rule is.
    nodes: Vec<Node>,
}

/// One chunk path of the patterns: the rules whose pattern ends here and the
/// chunks that follow it.
#[derive(Debug, Clone, Default)]
struct Node {
    /// The positions of the rules whose pattern ends here, ascending.
    ends: Vec<usize>,
    /// The children by a chunk with no `*`.
    literal: BTreeMap<Box<str>, usize>,
    /// The children by a chunk with a `*` in it.
    wild: BTreeMap<Box<str>, usize>,
    /// Whether this node's own chunk is `**`, which may go on over the key's
    /// next chunk too.
    stretches: bool,
}

impl<T> Default for RuleList<T> {
    fn default() -> Self {
        Self {
            rules: Vec::new(),
            nodes: Vec::new(),
        }
    }
}

impl<T> Deref for RuleList<T> {
    type Target = [(String, T)];

    fn deref(&self) -> &Self::Target {
        &self.rules
    }
}

impl<T> FromIterator<(String, T)> for RuleList<T> {
    fn from_iter<I: IntoIterator<Item = (String, T)>>(rules: I) -> Self {
        let mut list = Self::default();
        for (pattern, value) in rules {
            list.push(pattern, value);
        }
        list
    }
}

impl<T> RuleList<T> {
    /// Add a rule after every other.
    pub(crate) fn push(&mut self, pattern: String, value: T) {
        if self.nodes.is_empty() {
            self.nodes.push(Node::default());
        }
        let mut at = 0;
        for chunk in pattern.split('/') {
            let next = self.nodes.len();
            let node = &mut self.nodes[at];
            let children = if is_wild(chunk) {
                &mut node.wild
            } else {
                &mut node.literal
            };
            at = match children.get(chunk).copied() {
                Some(child) => child,
                None => {
                    children.insert(Box::from(chunk), next);
                    self.nodes.push(Node {
                        stretches: chunk == ANY_CHUNKS,
                        ..Node::default()
                    });
                    next
                }
            };
        }
        self.nodes[at].ends.push(self.rules.len());
        self.rules.push((pattern, value));
    }

    /// The position of the first rule whose pattern covers `keyexpr` and whose
    /// value `accept` takes: the rule the key falls to among those `accept`
    /// leaves in the running.
    pub(crate) fn first_covering(
        &self,
        keyexpr: &str,
        mut accept: impl FnMut(&T) -> bool,
    ) -> Option<usize> {
        let mut first: Option<usize> = None;
        for node in self.reached(keyexpr) {
            for &at in &self.nodes[node].ends {
                if first.is_some_and(|first| at >= first) {
                    break;
                }
                #[cfg(test)]
                work::one_more();
                let (pattern, value) = &self.rules[at];
                if accept(value) && keyexpr_matches(pattern, keyexpr) {
                    first = Some(at);
                    break;
                }
            }
        }
        first
    }

    /// Every rule whose pattern covers `keyexpr`, with its value, in no set
    /// order: for a caller that weighs every covering rule and not only the
    /// first.
    pub(crate) fn covering<'s>(
        &'s self,
        keyexpr: &'s str,
    ) -> impl Iterator<Item = (usize, &'s T)> + 's {
        self.reached(keyexpr)
            .into_iter()
            .flat_map(move |node| self.nodes[node].ends.iter().copied())
            .filter(move |&at| {
                #[cfg(test)]
                work::one_more();
                keyexpr_matches(&self.rules[at].0, keyexpr)
            })
            .map(move |at| (at, &self.rules[at].1))
    }

    /// The value of the rule at `at`, to change; its pattern stays.
    pub(crate) fn value_mut(&mut self, at: usize) -> &mut T {
        &mut self.rules[at].1
    }

    /// The position of the first rule whose pattern is `pattern`, as text.
    pub(crate) fn first_spelled(&self, pattern: &str) -> Option<usize> {
        let mut at = 0;
        for chunk in pattern.split('/') {
            let node = self.nodes.get(at)?;
            let children = if is_wild(chunk) {
                &node.wild
            } else {
                &node.literal
            };
            at = *children.get(chunk)?;
        }
        self.nodes.get(at)?.ends.first().copied()
    }

    /// The nodes a pattern covering `keyexpr` may end at: those its chunks
    /// lead to, read as the module documentation says.
    fn reached(&self, keyexpr: &str) -> Vec<usize> {
        if self.nodes.is_empty() {
            return Vec::new();
        }
        let mut now = alloc::vec![0];
        self.stretch(&mut now);
        let mut next = Vec::new();
        for chunk in keyexpr.split('/') {
            next.clear();
            for &at in &now {
                #[cfg(test)]
                work::one_more();
                let node = &self.nodes[at];
                if node.stretches {
                    next.push(at);
                }
                if let Some(&child) = node.literal.get(chunk) {
                    next.push(child);
                }
                next.extend(node.wild.values().copied());
            }
            self.stretch(&mut next);
            core::mem::swap(&mut now, &mut next);
            if now.is_empty() {
                break;
            }
        }
        now
    }

    /// Add to `nodes` the `**` children of each, which stand for no chunk
    /// there, and keep each node once.
    fn stretch(&self, nodes: &mut Vec<usize>) {
        let mut seen = 0;
        while let Some(&at) = nodes.get(seen) {
            if let Some(&child) = self.nodes[at].wild.get(ANY_CHUNKS) {
                nodes.push(child);
            }
            seen += 1;
        }
        nodes.sort_unstable();
        nodes.dedup();
    }
}

/// How many steps this thread's walks and matches have taken: a node visited
/// or a pattern matched, each one step.
#[cfg(test)]
pub(crate) mod work {
    use core::cell::Cell;

    std::thread_local! {
        static STEPS: Cell<u64> = const { Cell::new(0) };
    }

    pub(super) fn one_more() {
        STEPS.set(STEPS.get() + 1);
    }

    /// The steps `work` took.
    pub(crate) fn during(work: impl FnOnce()) -> u64 {
        let before = STEPS.get();
        work();
        STEPS.get() - before
    }
}
