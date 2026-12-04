// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What a gate is, what it is handed and what it gives back.

use std::path::PathBuf;
use std::sync::OnceLock;

use wz_corpus::{Corpus, Error};

use crate::text::fnmatch;

/// A static gate over the corpus. Each is one module; the command line and `run` know it by
/// [`Gate::name`].
pub trait Gate: Sync {
    /// The name its subcommand and `run` take, and the prefix of every line it prints.
    fn name(&self) -> &'static str;

    /// Whether it takes `--list`.
    fn lists(&self) -> bool {
        false
    }

    /// Hold the tree to the rule.
    fn check(&self, cx: &Context) -> Report;

    /// Drive every rule over fixtures, in both directions, and the gate's own lists over the
    /// tree.
    fn selftest(&self, cx: &Context) -> Report;

    /// Print what the gate finds, of `which` or of everything when it is empty. Only a gate
    /// that [`Gate::lists`] is asked.
    fn list(&self, _cx: &Context, _which: &str) -> Report {
        Report::default()
    }
}

/// What a gate prints, and whether it failed.
#[derive(Debug, Default)]
pub struct Report {
    pub stdout: String,
    pub stderr: String,
    pub failed: bool,
}

impl Report {
    pub fn out(&mut self, line: impl AsRef<str>) {
        self.stdout.push_str(line.as_ref());
        self.stdout.push('\n');
    }

    pub fn err(&mut self, line: impl AsRef<str>) {
        self.stderr.push_str(line.as_ref());
        self.stderr.push('\n');
    }

    /// A gate that could not judge: `message` on stderr, failed.
    pub fn refused(message: impl AsRef<str>) -> Report {
        let mut report = Report {
            failed: true,
            ..Report::default()
        };
        report.err(message);
        report
    }
}

/// What every gate of one process shares: the tree and its one corpus.
pub struct Context {
    root: PathBuf,
    corpus: OnceLock<Result<Corpus, Error>>,
}

impl Context {
    pub fn new(root: PathBuf) -> Self {
        Context {
            root,
            corpus: OnceLock::new(),
        }
    }

    /// The tree's work tree, read once for every gate of the process.
    pub fn corpus(&self) -> Result<&Corpus, Error> {
        self.corpus
            .get_or_init(|| Corpus::work_tree(&self.root))
            .as_ref()
            .map_err(Clone::clone)
    }
}

/// A site a gate allows: a file pattern (`fnmatch`), the innermost item (`*` for any) and the
/// reason.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Site {
    pub pattern: &'static str,
    pub item: &'static str,
    pub reason: &'static str,
}

impl Site {
    pub const fn new(pattern: &'static str, item: &'static str, reason: &'static str) -> Self {
        Site {
            pattern,
            item,
            reason,
        }
    }

    /// Whether the site allows a read at `path` in `item`.
    pub fn allows(&self, path: &str, item: &str) -> bool {
        fnmatch(self.pattern, path) && (self.item == "*" || self.item == item)
    }

    /// Whether the site names one place, and so is stale when nothing is read there.
    pub fn is_exact(&self) -> bool {
        !self.pattern.contains('*') && self.item != "*"
    }

    /// `(pattern, item)`, the key a list holds a site once by.
    pub fn key(&self) -> (&'static str, &'static str) {
        (self.pattern, self.item)
    }
}

/// The findings a list of sites earns on its own: a site that states no reason, a site listed
/// twice. `kind` names the list in the message (`allowed`, `own-snapshot`).
pub fn list_findings(kind: &str, sites: &[Site]) -> Vec<String> {
    let mut findings = Vec::new();
    let mut seen = std::collections::HashSet::new();
    for site in sites {
        if site.reason.trim().is_empty() {
            findings.push(format!(
                "the {kind} site {} :: {} states no reason",
                site.pattern, site.item
            ));
        }
        if !seen.insert(site.key()) {
            findings.push(format!(
                "the {kind} site {} :: {} is listed twice",
                site.pattern, site.item
            ));
        }
    }
    findings
}

/// The sites of a gate's list over the real tree: each exact pattern names a file the tree has,
/// and each states its item and its reason.
pub fn list_holds(corpus: &Corpus, kind: &str, sites: &[Site]) -> Vec<String> {
    let mut failures = Vec::new();
    for site in sites {
        if !site.pattern.contains('*') && corpus.file(site.pattern).is_none() {
            failures.push(format!(
                "{kind} names {}, which is not a file",
                site.pattern
            ));
        }
        if site.reason.trim().is_empty() || site.item.is_empty() {
            failures.push(format!(
                "{kind} entry {} :: {} is incomplete",
                site.pattern, site.item
            ));
        }
    }
    failures
}

#[cfg(test)]
mod tests {
    use super::{list_findings, Site};

    #[test]
    fn a_site_allows_its_file_and_item_and_a_family_any_item() {
        let one = Site::new("crates/a/src/lib.rs", "f", "r");
        assert!(one.allows("crates/a/src/lib.rs", "f"));
        assert!(!one.allows("crates/a/src/lib.rs", "g"));
        assert!(one.is_exact());
        let family = Site::new("crates/a/src/*.rs", "*", "r");
        assert!(family.allows("crates/a/src/x/y.rs", "anything"));
        assert!(!family.is_exact());
        assert!(!Site::new("crates/a/src/lib.rs", "*", "r").is_exact());
    }

    #[test]
    fn a_list_refuses_a_site_with_no_reason_and_a_site_listed_twice() {
        let sites = [
            Site::new("p", "a", " "),
            Site::new("p", "a", "twice"),
            Site::new("p", "b", "fine"),
        ];
        assert_eq!(
            list_findings("allowed", &sites),
            [
                "the allowed site p :: a states no reason",
                "the allowed site p :: a is listed twice"
            ]
        );
    }
}
