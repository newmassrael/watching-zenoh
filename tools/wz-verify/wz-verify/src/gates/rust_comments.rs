// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! `rust_comments`: the selftest of the one scanner that knows a Rust comment is not data.
//!
//! `scripts/run-ci.sh` runs this gate as `scripts/wz-verify.sh rust_comments`, in place of its
//! script. The script stays for the modules that import it (`atom_test_graph`, `count_guard_lint`,
//! `deepenable_audit`, `gate_reason_claims`, `guarded_count_gate`), until they are ported.
//!
//! The port of `scripts/lib/rust_comments.py`, whose docstring records the sweeps that read a
//! comment's text as code and why a single left-to-right scan replaced two regexes. The script is
//! a module other scripts import; run, it is its selftest and nothing else. `strip_comments`
//! is its scanner, as it is: comment text REMOVED (a block comment leaves its newlines, a line
//! comment its newline), not blanked to its length as `wz_corpus::strip` does, so a port whose
//! output depends on the script's own stripped text can take it from here.
//!
//! Deliberate differences:
//!
//! 1. The script ignores every argument and runs its selftest; so does the port's `main`, and
//!    its check is the selftest too.

use crate::gate::{Context, Gate, Origin, Reads, Report};

/// What a run reads, which a plan keys the run by (PORTING.md, "Wiring a ported gate", 5).
pub const READS: Reads = Reads {
    graph: false,
    paths: &[],
    env: &[],
    outside: &[],
};

/// Whether a raw string opens at `i`: its body's start and its terminator.
fn raw_string_open(text: &[char], i: usize) -> Option<(usize, String)> {
    let n = text.len();
    let mut j = i;
    if text[j] == 'b' {
        j += 1;
    }
    if j >= n || text[j] != 'r' {
        return None;
    }
    j += 1;
    let mut hashes = 0;
    while j < n && text[j] == '#' {
        hashes += 1;
        j += 1;
    }
    if j >= n || text[j] != '"' {
        return None;
    }
    let term: String = std::iter::once('"')
        .chain(std::iter::repeat_n('#', hashes))
        .collect();
    Some((j + 1, term))
}

/// Whether `i` begins a token: only there is a prefix letter a string prefix.
fn at_token_start(text: &[char], i: usize) -> bool {
    i == 0 || !(text[i - 1].is_ascii_alphanumeric() || text[i - 1] == '_')
}

/// Every character of `s` but a newline turned into a space.
fn blank(s: &[char]) -> String {
    s.iter()
        .map(|c| if *c == '\n' { '\n' } else { ' ' })
        .collect()
}

fn find(text: &[char], needle: &[char], from: usize) -> Option<usize> {
    if needle.is_empty() {
        return Some(from.min(text.len()));
    }
    (from..text.len()).find(|k| text[*k..].starts_with(needle))
}

/// `text` with comment bodies removed and every line still in place; with `blank_literals`,
/// the body of every string and character literal turned into spaces too, quotes and line
/// breaks kept.
pub(crate) fn strip_comments(text: &str, blank_literals: bool) -> String {
    let t: Vec<char> = text.chars().collect();
    let n = t.len();
    let starts = |i: usize, s: &str| s.chars().enumerate().all(|(k, c)| t.get(i + k) == Some(&c));
    let slice = |a: usize, b: usize| &t[a.min(n)..b.min(n).max(a.min(n))];
    let mut out = String::new();
    let mut i = 0;
    while i < n {
        let c = t[i];
        // A line comment wins whenever it starts here: `//*` is a line comment.
        if c == '/' && starts(i, "//") {
            i = (i..n).find(|k| t[*k] == '\n').unwrap_or(n);
            continue;
        }
        // Block comments nest.
        if c == '/' && starts(i, "/*") {
            let mut depth = 1;
            i += 2;
            while i < n && depth > 0 {
                if starts(i, "/*") {
                    depth += 1;
                    i += 2;
                } else if starts(i, "*/") {
                    depth -= 1;
                    i += 2;
                } else {
                    if t[i] == '\n' {
                        out.push('\n');
                    }
                    i += 1;
                }
            }
            continue;
        }
        // A raw string has no escapes, so only its own terminator ends it.
        if (c == 'b' || c == 'r') && at_token_start(&t, i) {
            if let Some((body, term)) = raw_string_open(&t, i) {
                let term: Vec<char> = term.chars().collect();
                let end = find(&t, &term, body).map_or(n, |e| e + term.len());
                if blank_literals {
                    let inside = slice(body, end);
                    let close = if inside.ends_with(&term) {
                        end - term.len()
                    } else {
                        end
                    };
                    out.extend(slice(i, body));
                    out.push_str(&blank(slice(body, close)));
                    out.extend(slice(close, end));
                } else {
                    out.extend(slice(i, end));
                }
                i = end;
                continue;
            }
        }
        if c == '"' {
            out.push(c);
            i += 1;
            while i < n {
                if t[i] == '\\' {
                    let pair = slice(i, i + 2);
                    if blank_literals {
                        out.push_str(&blank(pair));
                    } else {
                        out.extend(pair);
                    }
                    i += 2;
                    continue;
                }
                let ch = t[i];
                i += 1;
                if ch == '"' {
                    out.push(ch);
                    break;
                }
                out.push(if blank_literals && ch != '\n' {
                    ' '
                } else {
                    ch
                });
            }
            continue;
        }
        // `'` is a character literal or a lifetime, decided by shape.
        if c == '\'' {
            let escaped = i + 1 < n && t[i + 1] == '\\';
            let single = i + 2 < n && t[i + 2] == '\'';
            if escaped || single {
                let mut j = i + 1;
                while j < n {
                    if t[j] == '\\' {
                        j += 2;
                        continue;
                    }
                    if t[j] == '\'' {
                        j += 1;
                        break;
                    }
                    j += 1;
                }
                if blank_literals && j - i >= 2 {
                    out.push('\'');
                    out.push_str(&blank(slice(i + 1, j - 1)));
                    out.push('\'');
                } else {
                    out.extend(slice(i, j));
                }
                i = j;
                continue;
            }
        }
        out.push(c);
        i += 1;
    }
    out
}

const CASES: &[(&str, &str, &str)] = &[
    ("line comment", "let a = 1; // #[test]\n", "#[test]"),
    (
        "doc comment",
        "//! #[test] #[ignore]\nfn real() {}\n",
        "#[test]",
    ),
    ("triple slash", "/// `wz_probe_name`\n", "wz_probe_name"),
    (
        "block comment",
        "/* fn hidden() { \"key\" } */\nfn real() {}\n",
        "hidden",
    ),
    (
        "nested block comment",
        "/* outer /* inner */ still_inside */\n",
        "still_inside",
    ),
];

/// Each built so the needle sits inside the span a two-pass stripper would have taken.
const SURVIVES: &[(&str, &str, &str)] = &[
    (
        "`/*` inside a line comment",
        "//! a `<ke>/@adv/pub/**` note\nfn real() {}\n//! and `**/@adv` closes it\n",
        "fn real() {}",
    ),
    (
        "`/*` inside a string literal",
        "let k = (\"a/b\", \"a/*\");\nfn real() {}\nlet j = (\"**/x\", \"y\");\n",
        "fn real() {}",
    ),
    (
        "a comment shape inside a raw string",
        "let s = r#\"/* opened\"#;\nfn real() {}\nlet t = r#\"*/ closed\"#;\n",
        "fn real() {}",
    ),
];

const LITERAL_SRC: &str = "let a = format!(\"{addr} }}\");\nlet b = '{';\nlet c = r#\"}\"{\"#;\nlet d = \"line one {\n  line two\";\nfn real() { inner() }\n";

/// What the selftest finds wrong, in the script's order.
fn selftest_findings() -> Vec<String> {
    let mut bad = Vec::new();
    for (name, src, needle) in CASES {
        let stripped = strip_comments(src, false);
        if stripped.contains(needle) {
            bad.push(format!("{name}: `{needle}` survived stripping"));
        }
        if stripped.matches('\n').count() != src.matches('\n').count() {
            bad.push(format!("{name}: stripping moved the line numbering"));
        }
    }
    let keep = strip_comments("fn real() {}\n// gone\n", false);
    if !keep.contains("fn real() {}") {
        bad.push("control: stripping removed code, not just comments".to_string());
    }
    if keep.contains("gone") {
        bad.push("control: a whole-line comment survived".to_string());
    }
    for (name, src, needle) in SURVIVES {
        if !strip_comments(src, false).contains(needle) {
            bad.push(format!(
                "{name}: `{needle}` was blanked by a phantom comment span"
            ));
        }
    }
    if !strip_comments("let s = r#\"// not a comment\"#;\n", false).contains("not a comment") {
        bad.push("raw string: its own body was stripped as a comment".to_string());
    }
    if !strip_comments("let s = r#\"\"#;\nfn real() {}\n", false).contains("fn real") {
        bad.push("raw string: the terminator was not honoured".to_string());
    }
    if strip_comments(
        "let q = '\"';\n// hidden by a quote\nlet r = \"x\";\n",
        false,
    )
    .contains("hidden by a quote")
    {
        bad.push("char literal: `'\"'` was read as a lifetime plus a string".to_string());
    }
    if strip_comments(
        "fn f<'a>(y: &'a str) -> &'a str {\n    // hidden by a lifetime\n    y\n}\n",
        false,
    )
    .contains("hidden by a lifetime")
    {
        bad.push("lifetime: `'a` was read as a character literal".to_string());
    }
    let blanked = strip_comments(LITERAL_SRC, true);
    let open = blanked.matches('{').count();
    let close = blanked.matches('}').count();
    if open != 1 || close != 1 {
        bad.push(format!(
            "blank_literals: a brace inside a literal survived, or the one pair outside was \
             taken ({open} open, {close} close, want 1 and 1)"
        ));
    }
    if !blanked.contains("fn real() { inner() }") {
        bad.push("blank_literals: code outside every literal was changed".to_string());
    }
    if blanked.matches('\n').count() != LITERAL_SRC.matches('\n').count() {
        bad.push("blank_literals: blanking moved the line numbering".to_string());
    }
    if !strip_comments(LITERAL_SRC, false).contains("{addr}") {
        bad.push("default: a literal's text was blanked without being asked".to_string());
    }
    bad
}

/// The gate.
pub struct RustComments;

/// The gate, as the registry finds it.
pub const GATE: &dyn Gate = &RustComments;

impl Gate for RustComments {
    fn origin(&self) -> Origin {
        Origin::Script("scripts/lib/rust_comments.py")
    }

    fn wired(&self) -> bool {
        true
    }

    fn reads(&self) -> Option<Reads> {
        Some(READS)
    }

    fn check_args(&self) -> &'static [&'static str] {
        &[]
    }

    fn check(&self, cx: &Context) -> Report {
        self.selftest(cx)
    }

    fn selftest(&self, _cx: &Context) -> Report {
        let mut report = Report::default();
        let bad = selftest_findings();
        for line in &bad {
            report.out(format!("  rust-comments FAIL -- {line}"));
        }
        if !bad.is_empty() {
            report.code = 1;
            return report;
        }
        report.out(format!(
            "  rust-comments: selftest ok ({} stripping case(s), {} survival case(s), plus the \
             controls)",
            CASES.len(),
            SURVIVES.len()
        ));
        report
    }

    fn main(&self, cx: &Context, _argv: &[String]) -> Report {
        self.selftest(cx)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_gate_is_wired_so_parity_has_no_script_to_compare() {
        assert!(super::GATE.wired());
        assert_eq!(super::GATE.name(), "rust_comments");
    }

    #[test]
    fn rust_comments_selftest_holds() {
        assert_eq!(selftest_findings(), Vec::<String>::new());
    }

    #[test]
    fn rust_comments_strips_every_comment_form_and_keeps_the_lines() {
        for (name, src, needle) in CASES {
            let stripped = strip_comments(src, false);
            assert!(!stripped.contains(needle), "{name}: {stripped:?}");
            assert_eq!(
                stripped.matches('\n').count(),
                src.matches('\n').count(),
                "{name}"
            );
        }
        assert_eq!(
            strip_comments("fn real() {}\n// gone\n", false),
            "fn real() {}\n\n"
        );
        assert_eq!(strip_comments("a /* x\ny */ b", false), "a \n b");
    }

    #[test]
    fn rust_comments_leaves_a_phantom_opener_alone() {
        for (name, src, needle) in SURVIVES {
            assert!(strip_comments(src, false).contains(needle), "{name}");
        }
        assert_eq!(
            strip_comments("let s = r#\"// not a comment\"#;\n", false),
            "let s = r#\"// not a comment\"#;\n"
        );
        assert!(strip_comments("let s = r#\"\"#;\nfn real() {}\n", false).contains("fn real"));
    }

    #[test]
    fn rust_comments_decides_a_quote_by_its_shape() {
        assert_eq!(
            strip_comments(
                "let q = '\"';\n// hidden by a quote\nlet r = \"x\";\n",
                false
            ),
            "let q = '\"';\n\nlet r = \"x\";\n"
        );
        assert!(!strip_comments(
            "fn f<'a>(y: &'a str) -> &'a str {\n    // hidden by a lifetime\n    y\n}\n",
            false
        )
        .contains("hidden"));
        // The `r` ending `for` opens no raw string.
        assert_eq!(strip_comments("for\"x\" // c", false), "for\"x\" ");
    }

    #[test]
    fn rust_comments_blanks_literal_bodies_on_request() {
        let blanked = strip_comments(LITERAL_SRC, true);
        assert_eq!(blanked.matches('{').count(), 1);
        assert_eq!(blanked.matches('}').count(), 1);
        assert!(blanked.contains("fn real() { inner() }"));
        assert_eq!(
            blanked.matches('\n').count(),
            LITERAL_SRC.matches('\n').count()
        );
        assert!(blanked.starts_with("let a = format!(\"         \");\nlet b = ' ';\n"));
        assert!(blanked.contains("let c = r#\"   \"#;\n"));
        assert!(strip_comments(LITERAL_SRC, false).contains("{addr}"));
    }

    #[test]
    fn rust_comments_runs_its_selftest_whatever_the_argv() {
        let cx = Context::new(std::path::PathBuf::from("/nonexistent"));
        let report = GATE.main(&cx, &["--check".to_string()]);
        assert_eq!(report.code, 0);
        assert_eq!(
            report.stdout,
            "  rust-comments: selftest ok (5 stripping case(s), 3 survival case(s), plus the \
             controls)\n"
        );
    }
}
