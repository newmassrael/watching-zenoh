// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What a gate is, what it is handed and what it gives back.

use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use wz_corpus::{Corpus, Error};

use crate::text::fnmatch;

pub use wz_corpus::argparse::{Arg, Cli, Exit};

/// Every workflow whose steps wire a lane, the push gate first: `runci_plan.HOSTED_WORKFLOWS` of
/// the scripts, read by every gate that reads a lane's hosted job.
pub const HOSTED_WORKFLOWS: [&str; 3] = [
    ".github/workflows/ci.yml",
    ".github/workflows/nightly.yml",
    ".github/workflows/mutation.yml",
];

/// A script's module docstring, which its port carries as a constant because Rust has no
/// `__doc__`: prose about the gate, as the docstring was, and so no table of the gate
/// (`gate_reason_claims` reads a port's tables, and a constant of this type is not one).
pub type Docstring = &'static str;

/// What a run of a gate reads of the tree beside the sources of the binary, as its port declares it
/// in `const READS` (returned by [`Gate::reads`]), so a plan keeps what a captured run printed by
/// the digest of what it reads. `scripts/lib/lane_digest.py` and `wz-plan` read the declaration
/// from the port's file, in the form rustfmt writes and with the fields in this order; the
/// binary's sources are what `scripts/wz-verify.sh` builds, which no port lists.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Reads {
    /// Whether it asks cargo about the graph of a workspace (`cargo metadata`, `cargo tree`).
    pub graph: bool,
    /// The files and directories of the tree it reads, from the root.
    pub paths: &'static [&'static str],
}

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

    /// What a run reads, where the port declares it (`const READS`, see [`Reads`]). None leaves
    /// every run of the gate whose output a lane captures unkeyed, run again by every plan.
    fn reads(&self) -> Option<Reads> {
        None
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

    /// The script's argparse, as a table: by default [`STANDARD_LISTING`] when the gate
    /// [`Gate::lists`], else [`STANDARD`]. A port states its own to print the script's
    /// description and help strings.
    fn cli(&self) -> Cli {
        if self.lists() {
            STANDARD_LISTING
        } else {
            STANDARD
        }
    }

    /// The script's `main` over its own argv (without the program name): what it prints and its
    /// exit code. The default is [`standard_main`]; a gate with options of its own overrides it.
    fn main(&self, cx: &Context, argv: &[String]) -> Report {
        standard_main(self, cx, argv)
    }
}

impl From<Exit> for Report {
    fn from(exit: Exit) -> Report {
        Report {
            stdout: exit.stdout,
            stderr: exit.stderr,
            code: exit.code,
        }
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
}

/// The program name argparse gives a script: its file name.
pub fn prog<G: Gate + ?Sized>(gate: &G) -> &'static str {
    let python = gate.python();
    python.rsplit('/').next().unwrap_or(python)
}

/// The argparse of a gate that takes `--check` and `--selftest`, with no description or help
/// strings: what a gate is read with until its port states its own.
pub const STANDARD: Cli = Cli {
    description: None,
    args: &[
        Arg::flag(&["--check"], "check"),
        Arg::flag(&["--selftest"], "selftest"),
    ],
    groups: &[],
    epilog: None,
    add_help: true,
    raw_description: false,
};

/// [`STANDARD`] and `--list [LIMIT]` (`nargs="?"`, `const=""`).
pub const STANDARD_LISTING: Cli = Cli {
    description: None,
    args: &[
        Arg::flag(&["--check"], "check"),
        Arg::flag(&["--selftest"], "selftest"),
        Arg::optional(&["--list"], "list", Some("")).metavar("LIMIT"),
    ],
    groups: &[],
    epilog: None,
    add_help: true,
    raw_description: false,
};

/// The `main` of a gate that takes `--check`, `--selftest` and maybe `--list [LIMIT]`: its argv
/// read by [`Gate::cli`], then `--selftest` before `--list` before `--check`, and
/// `ap.error` when none is given.
pub fn standard_main<G: Gate + ?Sized>(gate: &G, cx: &Context, argv: &[String]) -> Report {
    let prog = prog(gate);
    let cli = gate.cli();
    let args = match cli.parse(prog, argv) {
        Ok(args) => args,
        Err(stop) => return stop.into(),
    };
    if args.flag("selftest") {
        return gate.selftest(cx);
    }
    if gate.lists() {
        if let Some(which) = args.value("list") {
            return gate.list(cx, which);
        }
    }
    if !args.flag("check") {
        let wanted = if gate.lists() {
            "state --check, --selftest or --list"
        } else {
            "state --check or --selftest"
        };
        return cli.error(prog, wanted).into();
    }
    gate.check(cx)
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

    /// The tree, read once for every gate of the process: the work tree when the root is a
    /// checkout's top level, else the files on the disk under it, as an unpacked archive of a
    /// commit holds them ([`Corpus::directory`]).
    pub fn corpus(&self) -> Result<&Corpus, Error> {
        self.corpus
            .get_or_init(|| Corpus::directory(&self.root))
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

/// `(pattern, item)`, the key a list holds a site once by.
pub type SiteKey = (&'static str, &'static str);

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

    /// The key a list holds the site once by.
    pub fn key(&self) -> SiteKey {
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
        let help = main(true, &["--bogus", "-h"]);
        assert_eq!(
            (help.code, help.stdout.as_str()),
            (
                0,
                "usage: probe_gate.py [-h] [--check] [--selftest] [--list [LIMIT]]\n\n\
                 options:\n  \
                 -h, --help      show this help message and exit\n  \
                 --check\n  \
                 --selftest\n  \
                 --list [LIMIT]\n"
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
    }

    #[test]
    fn a_report_carries_its_exit_code() {
        assert_eq!(Report::default().code, 0);
        let refused = Report::refused("no");
        assert_eq!((refused.code, refused.stderr.as_str()), (1, "no\n"));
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

    #[test]
    fn a_context_over_a_plain_directory_reads_its_files() {
        let dir = wz_corpus::scratch::TempDir::new("wz-verify-context-").expect("a directory");
        std::fs::create_dir_all(dir.path.join("scripts")).expect("mkdir");
        std::fs::write(dir.path.join("scripts/run-ci.sh"), "echo\n").expect("write");
        std::fs::write(dir.path.join("README"), "r\n").expect("write");
        let cx = Context::new(dir.path.clone());
        let corpus = cx
            .corpus()
            .expect("a directory git does not hold is read from the disk");
        let paths: Vec<&str> = corpus.files().iter().map(|f| f.path()).collect();
        assert_eq!(paths, ["README", "scripts/run-ci.sh"]);
        assert_eq!(corpus.text("scripts/run-ci.sh").unwrap(), Some("echo\n"));
        assert!(Context::new(dir.path.join("absent")).corpus().is_err());
    }
}
