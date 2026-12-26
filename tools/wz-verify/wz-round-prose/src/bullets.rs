// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A file of a round's bullets holds one bullet a line (`--bullets`). The rule is said at the gate
//! `round_prose_shape`, which is these functions over its command line.

use wz_corpus::text::py_str;
use wz_corpus::{py, Report};

use crate::Of;

/// What a complete bullet ends with.
const CLOSERS: &[char] = &['.', ':', ';', '!', '?', ')', ']', '}', '"', '\'', '`'];

/// `(line number, why)` for each line that continues the previous one.
pub fn continuations(text: &str) -> Vec<(usize, &'static str)> {
    let mut found = Vec::new();
    let mut previous = "";
    for (number, raw) in py::splitlines(text).into_iter().enumerate() {
        let line = py::rstrip(raw);
        if py::strip(line).is_empty() {
            continue;
        }
        let body = py::lstrip(line);
        if line != body && !body.starts_with("- ") {
            found.push((number + 1, "an indented line that opens no bullet"));
        } else if !previous.is_empty()
            && body.chars().next().is_some_and(char::is_lowercase)
            && !previous.ends_with(CLOSERS)
        {
            found.push((
                number + 1,
                "a lower-case line after a line with no closing punctuation",
            ));
        }
        previous = body;
    }
    found
}

fn found_repr(found: &[(usize, &str)]) -> String {
    let items: Vec<String> = found
        .iter()
        .map(|(n, why)| format!("({n}, {})", py_str(why)))
        .collect();
    format!("[{}]", items.join(", "))
}

pub const CLEAN: &[&str] = &[
    "QUIC: per-class frame budget on the link driver.\nRuntime: Close deletes the transport.\n",
    "- first bullet\n- second bullet\n",
    "Open: interest ids (818); route_push stamping (741)\nThe register is updated after this lands.\n",
    "One bullet ending in a `symbol`\nwz-capi-c: a crate named lower-case after a closed line.\n",
    "\n\nA bullet after blank lines.\n",
];

pub const WRAPPED: &[(&str, &[usize])] = &[
    (
        "The gate reads every line of the file and\nrefuses the ones that continue a sentence.\n",
        &[2],
    ),
    ("- a list item whose text\n  hangs under the dash\n", &[2]),
    (
        "Changes in this round\nwere many and\nwrapped at a column.\n",
        &[2, 3],
    ),
];

/// The script's selftest assertions; the error is the failed assertion's message.
pub fn selftest_cases() -> Result<(), String> {
    for text in CLEAN {
        let found = continuations(text);
        if !found.is_empty() {
            return Err(format!(
                "selftest: refused {}: {}",
                py_str(text),
                found_repr(&found)
            ));
        }
    }
    for (text, lines) in WRAPPED {
        let got: Vec<usize> = continuations(text).iter().map(|(n, _)| *n).collect();
        if got != *lines {
            return Err(format!(
                "selftest: {} gave {got:?}, want {lines:?}",
                py_str(text)
            ));
        }
    }
    Ok(())
}

/// Python's text of an `OSError` from `open(path)`.
fn os_error(e: &std::io::Error, path: &str) -> String {
    let (name, errno, what) = match e.kind() {
        std::io::ErrorKind::NotFound => ("FileNotFoundError", 2, "No such file or directory"),
        std::io::ErrorKind::PermissionDenied => ("PermissionError", 13, "Permission denied"),
        _ if e.raw_os_error() == Some(21) => ("IsADirectoryError", 21, "Is a directory"),
        _ => {
            return format!("OSError: {e}: {}", py_str(path));
        }
    };
    format!("{name}: [Errno {errno}] {what}: {}", py_str(path))
}

/// The bullet files `--bullets` names, read from the disk.
const BULLETS: &str = "the bullet files --bullets names";

/// `--bullets`: each of `paths` holds one bullet a line. It first holds the selftest's assertions.
pub fn check(of: &Of, paths: &[String]) -> Report {
    if let Err(message) = selftest_cases() {
        return Report::refused(format!("AssertionError: {message}"));
    }
    let mut findings = Vec::new();
    let files = of.tracer.outside(BULLETS);
    for path in paths {
        let bytes = match files.read(of.root.join(path)) {
            Ok(bytes) => bytes,
            Err(e) => return Report::refused(os_error(&e, path)),
        };
        let text = py::universal_newlines(&py::decode_replace(&bytes));
        for (number, why) in continuations(&text) {
            findings.push(format!("{path}:{number}: {why}"));
        }
    }
    if !findings.is_empty() {
        let mut report = Report::refused(
            "round-prose-shape: FAIL -- a bullet file is hard-wrapped; each line becomes a bullet:",
        );
        for f in &findings {
            report.err(format!("  - {f}"));
        }
        report.err("  Write one bullet per line, unwrapped, and end each with its punctuation.");
        return report;
    }
    let mut report = Report::default();
    report.out(format!(
        "  round-prose-shape: {} bullet file(s), one bullet per line",
        paths.len()
    ));
    report
}
