// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What a gate is, what it is handed and what it gives back.

use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use wz_corpus::{Corpus, Error};

use crate::text::fnmatch;

/// A static gate: the port of one Python gate script. Each lives in `src/gates/<module>.rs`,
/// where `<module>` is the Python module's name, and exposes `pub const GATE: &dyn Gate`;
/// `build.rs` finds it there, so adding a gate edits no list.
pub trait Gate: Sync {
    /// The script it ports, relative to the root (`scripts/lib/policy_read_gate.py`).
    fn python(&self) -> &'static str;

    /// The Python module's name (the script's file stem): the gate's name on the command line
    /// and its module's file name.
    fn name(&self) -> &'static str {
        let python = self.python();
        let file = python.rsplit('/').next().unwrap_or(python);
        file.strip_suffix(".py").unwrap_or(file)
    }

    /// The arguments `scripts/run-ci.sh` and `.githooks/pre-push` run the script with, which
    /// `run` and `parity --all` run the gate with.
    fn check_args(&self) -> &'static [&'static str] {
        &["--check"]
    }

    /// Whether it takes `--list`.
    fn lists(&self) -> bool {
        false
    }

    /// Whether every hook, lane and script runs this gate in place of its script, through
    /// `scripts/wz-verify.sh` (PORTING.md, "Wiring a ported gate"). The script of a wired gate is
    /// no longer a gate: what is left of it serves only the modules that import it, so `parity`
    /// has nothing to compare the gate with.
    fn wired(&self) -> bool {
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

    /// The script's `main` over its own argv (without the program name): what it prints and its
    /// exit code. The default mirrors the argparse of a gate that takes `--check`, `--selftest`
    /// and, when it [`Gate::lists`], `--list [NAME]`; a gate with options of its own overrides
    /// it.
    fn main(&self, cx: &Context, argv: &[String]) -> Report {
        standard_main(self, cx, argv)
    }
}

/// What a gate prints, and its exit code.
#[derive(Debug, Default)]
pub struct Report {
    pub stdout: String,
    pub stderr: String,
    /// The exit code, as the script's `sys.exit` gives it: 0 passes, 1 fails, 2 is a usage
    /// error, and a gate may give others.
    pub code: u8,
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

    /// A gate that could not judge: `message` on stderr, exit 1.
    pub fn refused(message: impl AsRef<str>) -> Report {
        let mut report = Report {
            code: 1,
            ..Report::default()
        };
        report.err(message);
        report
    }

    /// What `ArgumentParser.error` prints: the usage line and `<prog>: error: <message>` on
    /// stderr, exit 2.
    pub fn usage_error(usage: &str, prog: &str, message: &str) -> Report {
        let mut report = Report {
            code: 2,
            ..Report::default()
        };
        report.err(usage);
        report.err(format!("{prog}: error: {message}"));
        report
    }
}

/// The program name argparse gives a script: its file name.
pub fn prog<G: Gate + ?Sized>(gate: &G) -> &'static str {
    let python = gate.python();
    python.rsplit('/').next().unwrap_or(python)
}

/// The `main` of a gate that takes `--check`, `--selftest` and maybe `--list [NAME]`, as its
/// argparse reads the argv: an option may be abbreviated to a unique prefix, `--list` takes the
/// next argument unless it starts with `-`, every argument it does not know is named in one
/// error. `--selftest` wins over `--list`, `--list` over `--check`.
pub fn standard_main<G: Gate + ?Sized>(gate: &G, cx: &Context, argv: &[String]) -> Report {
    let prog = prog(gate);
    let options: &[&str] = if gate.lists() {
        &["--check", "--selftest", "--list", "--help"]
    } else {
        &["--check", "--selftest", "--help"]
    };
    let usage = if gate.lists() {
        format!("usage: {prog} [-h] [--check] [--selftest] [--list [LIMIT]]")
    } else {
        format!("usage: {prog} [-h] [--check] [--selftest]")
    };
    // argparse sorts every argument into an option or not before it acts on any, so an ambiguous
    // abbreviation is refused even after a -h.
    for arg in argv {
        let flag = arg.split_once('=').map_or(arg.as_str(), |(flag, _)| flag);
        if let Err(message) = resolve_option(flag, options) {
            return Report::usage_error(&usage, prog, &message);
        }
    }
    let (mut check, mut selftest, mut list) = (false, false, None);
    let mut unknown: Vec<&str> = Vec::new();
    let mut i = 0;
    while i < argv.len() {
        let arg = argv[i].as_str();
        let (flag, attached) = match arg.split_once('=') {
            Some((flag, value)) if arg.starts_with("--") => (flag, Some(value)),
            _ => (arg, None),
        };
        let resolved = if flag == "-h" {
            Ok(Some("--help"))
        } else {
            resolve_option(flag, options)
        };
        match resolved {
            Err(message) => return Report::usage_error(&usage, prog, &message),
            Ok(Some("--help")) if attached.is_none() => {
                let mut report = Report::default();
                report.out(&usage);
                return report;
            }
            Ok(Some("--list")) => match attached {
                Some(value) => list = Some(value.to_string()),
                None => match argv.get(i + 1) {
                    Some(next) if !next.starts_with('-') => {
                        list = Some(next.clone());
                        i += 1;
                    }
                    _ => list = Some(String::new()),
                },
            },
            Ok(Some(name)) if attached.is_some() => {
                let name = if name == "--help" { "-h/--help" } else { name };
                let value = attached.unwrap_or_default();
                return Report::usage_error(
                    &usage,
                    prog,
                    &format!("argument {name}: ignored explicit argument '{value}'"),
                );
            }
            Ok(Some("--check")) => check = true,
            Ok(Some("--selftest")) => selftest = true,
            _ => unknown.push(arg),
        }
        i += 1;
    }
    if !unknown.is_empty() {
        return Report::usage_error(
            &usage,
            prog,
            &format!("unrecognized arguments: {}", unknown.join(" ")),
        );
    }
    if selftest {
        return gate.selftest(cx);
    }
    if let Some(which) = list {
        return gate.list(cx, &which);
    }
    if !check {
        let wanted = if gate.lists() {
            "state --check, --selftest or --list"
        } else {
            "state --check or --selftest"
        };
        return Report::usage_error(&usage, prog, wanted);
    }
    gate.check(cx)
}

/// The option `flag` names among `options`: itself, or the one option it is a prefix of; none
/// for an argument that is no option. Two options it is a prefix of is argparse's ambiguity
/// error.
fn resolve_option(flag: &str, options: &[&'static str]) -> Result<Option<&'static str>, String> {
    if !flag.starts_with("--") || flag == "--" {
        return Ok(None);
    }
    if let Some(exact) = options.iter().find(|option| **option == flag) {
        return Ok(Some(exact));
    }
    let matches: Vec<&'static str> = options
        .iter()
        .copied()
        .filter(|option| option.starts_with(flag))
        .collect();
    match matches.as_slice() {
        [] => Ok(None),
        [one] => Ok(Some(one)),
        many => Err(format!(
            "ambiguous option: {flag} could match {}",
            many.join(", ")
        )),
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

    /// The top level of the tree.
    pub fn root(&self) -> &Path {
        &self.root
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
    use super::{list_findings, Context, Gate, Report, Site};
    use std::path::PathBuf;

    /// A gate whose every mode says which it is.
    struct Probe {
        lists: bool,
    }

    impl Gate for Probe {
        fn python(&self) -> &'static str {
            "scripts/lib/probe_gate.py"
        }

        fn lists(&self) -> bool {
            self.lists
        }

        fn check(&self, _cx: &Context) -> Report {
            let mut report = Report::default();
            report.out("check");
            report
        }

        fn selftest(&self, _cx: &Context) -> Report {
            let mut report = Report::default();
            report.out("selftest");
            report
        }

        fn list(&self, _cx: &Context, which: &str) -> Report {
            let mut report = Report::default();
            report.out(format!("list [{which}]"));
            report
        }
    }

    fn main(lists: bool, argv: &[&str]) -> Report {
        let cx = Context::new(PathBuf::from("/nonexistent"));
        let argv: Vec<String> = argv.iter().map(|arg| arg.to_string()).collect();
        Probe { lists }.main(&cx, &argv)
    }

    #[test]
    fn a_gate_is_named_by_its_python_module() {
        assert_eq!(Probe { lists: false }.name(), "probe_gate");
        assert_eq!(super::prog(&Probe { lists: false }), "probe_gate.py");
        assert_eq!(Probe { lists: false }.check_args(), ["--check"]);
    }

    #[test]
    fn the_standard_main_runs_the_mode_argparse_would() {
        assert_eq!(main(false, &["--check"]).stdout, "check\n");
        assert_eq!(main(false, &["--check", "--selftest"]).stdout, "selftest\n");
        assert_eq!(main(false, &["--sel"]).stdout, "selftest\n");
        assert_eq!(main(true, &["--list"]).stdout, "list []\n");
        assert_eq!(main(true, &["--list", "X", "--check"]).stdout, "list [X]\n");
        assert_eq!(main(true, &["--list", "--check"]).stdout, "list []\n");
        assert_eq!(main(true, &["--li=Y"]).stdout, "list [Y]\n");
        assert_eq!(main(true, &["--selftest", "--list"]).stdout, "selftest\n");
        let help = main(true, &["-h", "--bogus"]);
        assert_eq!(
            (help.code, help.stdout.as_str()),
            (
                0,
                "usage: probe_gate.py [-h] [--check] [--selftest] [--list [LIMIT]]\n"
            )
        );
    }

    #[test]
    fn the_standard_main_refuses_as_argparse_does() {
        let none = main(true, &[]);
        assert_eq!(none.code, 2);
        assert_eq!(
            none.stderr,
            "usage: probe_gate.py [-h] [--check] [--selftest] [--list [LIMIT]]\n\
             probe_gate.py: error: state --check, --selftest or --list\n"
        );
        let unknown = main(false, &["--check", "a", "--list", "-x"]);
        assert_eq!(unknown.code, 2);
        assert!(unknown
            .stderr
            .ends_with("probe_gate.py: error: unrecognized arguments: a --list -x\n"));
        let explicit = main(false, &["--check=1"]);
        assert!(explicit
            .stderr
            .ends_with("error: argument --check: ignored explicit argument '1'\n"));
        assert_eq!(explicit.code, 2);
        assert_eq!(
            super::resolve_option("--l", &["--list", "--long"]),
            Err("ambiguous option: --l could match --list, --long".to_string())
        );
        assert_eq!(
            super::resolve_option("--long", &["--list", "--long"]),
            Ok(Some("--long"))
        );
        assert_eq!(super::resolve_option("-x", &["--list"]), Ok(None));
    }

    #[test]
    fn a_report_carries_its_exit_code() {
        assert_eq!(Report::default().code, 0);
        let refused = Report::refused("no");
        assert_eq!((refused.code, refused.stderr.as_str()), (1, "no\n"));
        let usage = Report::usage_error("usage: p", "p", "why");
        assert_eq!(
            (usage.code, usage.stderr.as_str()),
            (2, "usage: p\np: error: why\n")
        );
    }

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
