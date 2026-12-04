// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! `text-owner`: the text of a final MCU image, told by who owns each symbol, held against the
//! rows of `deploy/text_budget.json`.
//!
//! The port of `scripts/lib/text_owner_gate.py`, whose docstring states what is held and who owns
//! a symbol. The static modes (`--selftest`, `--list`) print what the script prints; the owner
//! reader, the fold and the rule are ported whole, since the selftest drives them.
//!
//! Deliberate differences:
//!
//! 1. `--check KEY` and `--emit KEY` are drivers: their work is `nm -S -C` and `size` over an ELF
//!    a build made, which belongs to the lane that built it. The port answers what the script
//!    answers before it reaches the ELF (a missing `--elf`, a key with no row), and then refuses
//!    with exit 1, naming the script the lane keeps running.
//! 2. A size is read as hexadecimal ASCII digits, with the sign, `0x` prefix and single
//!    underscores Python's `int(s, 16)` accepts; Python also reads the other Unicode digits,
//!    which no `nm` listing holds.
//! 3. A budget the corpus cannot read as JSON ends `--list` with one line on stderr and exit 1,
//!    where the script ends with a traceback.
//! 4. `--help` prints the help text argparse formats for this parser at its default width of
//!    80 columns; the script's follows the terminal's width.

use std::collections::HashMap;
use std::sync::LazyLock;

use wz_corpus::py;
use wz_corpus::pyre::{self, Re};

use crate::gate::{Context, Gate, Report};
use crate::text::{py_str, py_str_list};

/// The committed rows, from the root.
pub const BUDGET: &str = "deploy/text_budget.json";

/// An owner below this is summed into the one [`SMALL`] row.
pub const MIN_OWNER_BYTES: i64 = 512;
pub const SMALL: &str = "(smaller owners)";
pub const NO_SYMBOL: &str = "(no symbol)";

const CODE_KINDS: [&str; 4] = ["T", "t", "W", "w"];
const READ_ONLY_KINDS: [&str; 4] = ["R", "r", "V", "v"];

static RUST_OWNER: LazyLock<Re> =
    LazyLock::new(|| Re::new(r"^<?(?:&(?:mut )?)?([a-z_][a-z0-9_]*)::", pyre::NONE));

/// C prefixes, longest first so that `_z_` is not read as `_`.
const C_PREFIXES: [&str; 10] = [
    "_z_", "zsock", "zvfs", "zp_", "z_", "sys_", "net_", "k_", "wz_", "__",
];

/// The owner of one demangled symbol name.
pub fn owner_of(name: &str) -> String {
    if let Some(found) = RUST_OWNER.match_(name) {
        return found.g(1).to_string();
    }
    if name.contains("::") {
        return "rust:other".to_string();
    }
    if let Some(prefix) = C_PREFIXES.iter().find(|p| name.starts_with(**p)) {
        return format!("c:{prefix}");
    }
    match name.split_once('_') {
        Some((head, _)) => format!("c:{head}"),
        None => "c:other".to_string(),
    }
}

/// Python's `int(s, 16)` over ASCII (difference 2).
fn int16(s: &str) -> Option<i64> {
    let s = py::strip(s);
    let (negative, s) = match s.as_bytes().first() {
        Some(b'-') => (true, &s[1..]),
        Some(b'+') => (false, &s[1..]),
        _ => (false, s),
    };
    let s = s
        .strip_prefix("0x")
        .or_else(|| s.strip_prefix("0X"))
        .map_or(s, |rest| rest.strip_prefix('_').unwrap_or(rest));
    if s.is_empty() || s.starts_with('_') || s.ends_with('_') || s.contains("__") {
        return None;
    }
    let digits: String = s.chars().filter(|c| *c != '_').collect();
    if !digits.chars().all(|c| c.is_ascii_hexdigit()) {
        return None;
    }
    let value = i64::from_str_radix(&digits, 16).ok()?;
    Some(if negative { -value } else { value })
}

/// Bytes of code and read-only data by owner, in the order each owner is first seen, from
/// `nm -S -C` output.
pub fn owners(nm_output: &str) -> Vec<(String, i64)> {
    let mut total: Vec<(String, i64)> = Vec::new();
    for line in py::splitlines(nm_output) {
        let parts: Vec<&str> = line.trim_end_matches('\n').splitn(4, ' ').collect();
        if parts.len() < 4 {
            continue;
        }
        let Some(size) = int16(parts[1]) else {
            continue;
        };
        let (kind, name) = (parts[2], parts[3]);
        if !CODE_KINDS.contains(&kind) && !READ_ONLY_KINDS.contains(&kind) {
            continue;
        }
        let key = owner_of(name);
        match total.iter_mut().find(|(k, _)| *k == key) {
            Some(slot) => slot.1 += size,
            None => total.push((key, size)),
        }
    }
    total
}

/// The rows of an image: the owners over the floor, the rest summed, and what has no symbol,
/// largest first and then by name.
pub fn fold(owned: &[(String, i64)], image_text: i64) -> Vec<(String, i64)> {
    let mut rows: Vec<(String, i64)> = owned
        .iter()
        .filter(|(_, v)| *v >= MIN_OWNER_BYTES)
        .cloned()
        .collect();
    let small: i64 = owned
        .iter()
        .filter(|(_, v)| *v < MIN_OWNER_BYTES)
        .map(|(_, v)| v)
        .sum();
    let put = |rows: &mut Vec<(String, i64)>, key: &str, value: i64| match rows
        .iter_mut()
        .find(|(k, _)| k == key)
    {
        Some(slot) => slot.1 = value,
        None => rows.push((key.to_string(), value)),
    };
    if small != 0 {
        put(&mut rows, SMALL, small);
    }
    let unnamed = image_text - owned.iter().map(|(_, v)| v).sum::<i64>();
    if unnamed > 0 {
        put(&mut rows, NO_SYMBOL, unnamed);
    }
    rows.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    rows
}

/// One committed row of `deploy/text_budget.json`.
#[derive(Clone, Debug)]
pub struct Row {
    pub text_bytes: i64,
    pub text_tolerance_bytes: i64,
    pub owner_tolerance_bytes: i64,
    pub owners: Vec<(String, i64)>,
}

/// The findings of one image against its committed row (empty when it holds).
pub fn judge(row: &Row, image_text: i64, folded: &[(String, i64)]) -> Vec<String> {
    let mut findings = Vec::new();
    let (text_tolerance, owner_tolerance) = (row.text_tolerance_bytes, row.owner_tolerance_bytes);
    let committed_text = row.text_bytes;
    if (image_text - committed_text).abs() > text_tolerance {
        findings.push(format!(
            "the text is {image_text} bytes, the committed figure is {committed_text} (tolerance \
             {text_tolerance}); commit the new figure with its reason"
        ));
    }
    let now_of = |name: &str| {
        folded
            .iter()
            .find(|(k, _)| k == name)
            .map_or(0, |(_, v)| *v)
    };
    for (name, figure) in &row.owners {
        let now = now_of(name);
        if (now - figure).abs() > owner_tolerance {
            findings.push(format!(
                "owner {name}: {now} bytes, the committed figure is {figure} (tolerance \
                 {owner_tolerance})"
            ));
        }
    }
    for (name, now) in folded {
        if !row.owners.iter().any(|(k, _)| k == name) {
            findings.push(format!("owner {name}: {now} bytes and no committed row"));
        }
    }
    findings
}

/// A value the selftest compares, printed as Python's `repr` prints it.
#[derive(Debug, PartialEq)]
enum Seen {
    Str(String),
    Int(Option<i64>),
    Bool(bool),
    List(Vec<String>),
}

impl Seen {
    fn repr(&self) -> String {
        match self {
            Seen::Str(s) => py_str(s),
            Seen::Int(Some(n)) => n.to_string(),
            Seen::Int(None) => "None".to_string(),
            Seen::Bool(true) => "True".to_string(),
            Seen::Bool(false) => "False".to_string(),
            Seen::List(items) => py_str_list(items),
        }
    }
}

fn get(rows: &[(String, i64)], key: &str) -> Seen {
    Seen::Int(rows.iter().find(|(k, _)| k == key).map(|(_, v)| *v))
}

/// The selftest's failures, as the script prints them; empty when every case holds.
fn selftest_failures() -> Vec<String> {
    let mut failures = Vec::new();
    let mut expect = |what: &str, got: Seen, want: Seen| {
        if got != want {
            failures.push(format!(
                "{what}: got {}, wanted {}",
                got.repr(),
                want.repr()
            ));
        }
    };
    let owner = |name: &str| Seen::Str(owner_of(name));
    let s = |v: &str| Seen::Str(v.to_string());
    expect(
        "a crate path",
        owner("wz_session_core::query::dispatch"),
        s("wz_session_core"),
    );
    expect(
        "a trait impl",
        owner("<wz_codecs::response::Response as core::fmt::Debug>::fmt"),
        s("wz_codecs"),
    );
    expect(
        "a reference",
        owner("<&mut sce_rust_runtime::Sink as T>::f"),
        s("sce_rust_runtime"),
    );
    expect("a pico prefix", owner("_z_session_open"), s("c:_z_"));
    expect("an ambiguous prefix", owner("z_impl_k_sleep"), s("c:z_"));
    expect("an unprefixed C name", owner("memcpy"), s("c:other"));
    expect(
        "an underscored C name",
        owner("ethernet_init"),
        s("c:ethernet"),
    );

    let listing = [
        "00000000 00000400 T wz_session_core::a",
        "00000400 00000400 t wz_session_core::b",
        "00000800 00000100 R wz_codecs::TABLE",
        "00000900 00000100 t wz_codecs::c",
        "00000a00 00000200 B wz_session_core::STATE",
        "00000c00 00000010 T _z_tiny",
    ]
    .join("\n");
    let got = owners(&listing);
    expect(
        "owners sum code and read-only data",
        get(&got, "wz_session_core"),
        Seen::Int(Some(0x800)),
    );
    expect(
        "a bss symbol is not text",
        Seen::Bool(got.iter().any(|(k, _)| k == "STATE")),
        Seen::Bool(false),
    );
    expect(
        "owners below the floor",
        get(&got, "c:_z_"),
        Seen::Int(Some(0x10)),
    );
    let folded = fold(&got, 0x800 + 0x200 + 0x10 + 0x40);
    expect(
        "a small owner is summed",
        get(&folded, SMALL),
        Seen::Int(Some(0x10)),
    );
    expect(
        "what has no symbol",
        get(&folded, NO_SYMBOL),
        Seen::Int(Some(0x40)),
    );

    let row = Row {
        text_bytes: 3000,
        text_tolerance_bytes: 100,
        owner_tolerance_bytes: 100,
        owners: vec![
            ("wz_session_core".to_string(), 2048),
            ("wz_codecs".to_string(), 512),
            (SMALL.to_string(), 16),
            (NO_SYMBOL.to_string(), 64),
        ],
    };
    let count = |findings: Vec<String>| Seen::Int(Some(findings.len() as i64));
    expect(
        "a row that holds",
        Seen::List(judge(&row, 3050, &folded)),
        Seen::List(Vec::new()),
    );
    expect(
        "a text that moved",
        count(judge(&row, 3200, &folded)),
        Seen::Int(Some(1)),
    );
    let mut moved = folded.clone();
    if let Some(slot) = moved.iter_mut().find(|(k, _)| k == "wz_session_core") {
        slot.1 = 4096;
    }
    expect(
        "an owner that moved",
        count(judge(&row, 3050, &moved)),
        Seen::Int(Some(1)),
    );
    let mut moved = folded.clone();
    moved.push(("keccak".to_string(), 2164));
    expect(
        "an owner with no row",
        count(judge(&row, 3050, &moved)),
        Seen::Int(Some(1)),
    );
    failures
}

/// The keys of the budget's images, in the file's order.
fn image_keys(cx: &Context) -> Result<Vec<String>, String> {
    let corpus = cx.corpus().map_err(|e| e.to_string())?;
    let budget = corpus
        .json(BUDGET)
        .map_err(|e| e.to_string())?
        .ok_or_else(|| {
            let shown = cx.root().join(BUDGET).display().to_string();
            format!(
                "FileNotFoundError: [Errno 2] No such file or directory: {}",
                py_str(&shown)
            )
        })?;
    let images = budget
        .get("images")
        .and_then(|images| images.as_object())
        .ok_or_else(|| format!("text-owner: {BUDGET} has no object `images`"))?;
    Ok(images.keys().cloned().collect())
}

/// `--check KEY` up to the ELF, which is the driver's (difference 1).
fn check(cx: &Context, key: &str) -> Report {
    let keys = match image_keys(cx) {
        Ok(keys) => keys,
        Err(message) => return Report::refused(message),
    };
    if !keys.iter().any(|k| k == key) {
        let mut report = Report::default();
        report.out(format!(
            "text-owner: FAIL {key}: no row in {BUDGET}; run --emit and commit it"
        ));
        report.code = 1;
        return report;
    }
    driver(key, "--check")
}

/// The refusal of a mode whose work is reading a built ELF (difference 1).
fn driver(key: &str, mode: &str) -> Report {
    Report::refused(format!(
        "text-owner: {key}: {mode} reads a built ELF through nm and size, the work of the lane \
         that built it; run scripts/lib/text_owner_gate.py {mode} {key} there"
    ))
}

const PROG: &str = "text_owner_gate.py";

const USAGE: &str = "usage: text_owner_gate.py [-h]
                          (--check KEY | --emit KEY | --selftest | --list)
                          [--elf ELF] [--nm NM] [--size SIZE]";

const HELP: &str = "

R3821 (no register item) -- the text of a final MCU image, told by who owns
it, held against

options:
  -h, --help     show this help message and exit
  --check KEY    judge one built image
  --emit KEY     print the row of one built image
  --selftest     drive the reader and the rule
  --list         print the image keys
  --elf ELF      the built ELF
  --nm NM        the nm of the toolchain that linked the ELF
  --size SIZE    the size of the toolchain that linked the ELF";

/// The script's options after `-h`, in the order it adds them, and whether each takes a value.
const OPTIONS: &[(&str, bool)] = &[
    ("--check", true),
    ("--emit", true),
    ("--selftest", false),
    ("--list", false),
    ("--elf", true),
    ("--nm", true),
    ("--size", true),
];

/// The mutually exclusive group, one of which is required.
const MODES: [&str; 4] = ["--check", "--emit", "--selftest", "--list"];

/// What argparse makes of an argv: the help, an error message, or each option's value.
enum Parsed {
    Help,
    Error(String),
    Args(HashMap<&'static str, String>),
}

/// An argument as argparse reads it: an option it knows (with a value attached by `=`), an
/// argument that is no option, or one that looks like an option no flag names.
enum Kind {
    Known(&'static str, Option<String>),
    Plain,
    Unknown,
}

fn classify(arg: &str) -> Result<Kind, String> {
    let all: Vec<&'static str> = ["-h", "--help"]
        .into_iter()
        .chain(OPTIONS.iter().map(|(flag, _)| *flag))
        .collect();
    if !arg.starts_with('-') || arg.len() == 1 {
        return Ok(Kind::Plain);
    }
    if let Some(exact) = all.iter().find(|f| **f == arg) {
        return Ok(Kind::Known(exact, None));
    }
    if let Some((flag, value)) = arg.split_once('=') {
        if let Some(exact) = all.iter().find(|f| **f == flag) {
            return Ok(Kind::Known(exact, Some(value.to_string())));
        }
    }
    if arg.starts_with("--") {
        let (prefix, value) = match arg.split_once('=') {
            Some((prefix, value)) => (prefix, Some(value.to_string())),
            None => (arg, None),
        };
        let matches: Vec<&'static str> = all
            .iter()
            .copied()
            .filter(|f| f.starts_with(prefix))
            .collect();
        match matches.as_slice() {
            [one] => return Ok(Kind::Known(one, value)),
            [] => {}
            many => {
                return Err(format!(
                    "ambiguous option: {arg} could match {}",
                    many.join(", ")
                ))
            }
        }
    }
    let digits = &arg[1..];
    let number = digits.chars().all(|c| c.is_ascii_digit() || c == '.')
        && digits.chars().any(|c| c.is_ascii_digit())
        && digits.matches('.').count() <= 1;
    if number || arg.contains(' ') {
        return Ok(Kind::Plain);
    }
    Ok(Kind::Unknown)
}

/// The script's `ArgumentParser` over `argv`.
fn parse(argv: &[String]) -> Parsed {
    let mut kinds = Vec::new();
    let mut dashes = false;
    for arg in argv {
        if dashes {
            kinds.push(Some(Kind::Plain));
        } else if arg == "--" {
            dashes = true;
            kinds.push(None);
        } else {
            match classify(arg) {
                Ok(kind) => kinds.push(Some(kind)),
                Err(message) => return Parsed::Error(message),
            }
        }
    }
    let mut values: HashMap<&'static str, String> = HashMap::new();
    let mut extras: Vec<&str> = Vec::new();
    let mut i = 0;
    while i < argv.len() {
        let kind = &kinds[i];
        i += 1;
        let (flag, attached) = match kind {
            None => continue,
            Some(Kind::Plain) | Some(Kind::Unknown) => {
                extras.push(&argv[i - 1]);
                continue;
            }
            Some(Kind::Known(flag, attached)) => (*flag, attached.clone()),
        };
        if flag == "-h" || flag == "--help" {
            if let Some(value) = attached {
                return Parsed::Error(format!(
                    "argument -h/--help: ignored explicit argument {}",
                    py_str(&value)
                ));
            }
            return Parsed::Help;
        }
        let takes = OPTIONS.iter().any(|(f, takes)| *f == flag && *takes);
        let value = match (takes, attached) {
            (false, Some(value)) => {
                return Parsed::Error(format!(
                    "argument {flag}: ignored explicit argument {}",
                    py_str(&value)
                ))
            }
            (false, None) => String::new(),
            (true, Some(value)) => value,
            (true, None) => match kinds.get(i) {
                Some(Some(Kind::Plain)) => {
                    i += 1;
                    argv[i - 1].clone()
                }
                _ => return Parsed::Error(format!("argument {flag}: expected one argument")),
            },
        };
        if MODES.contains(&flag) {
            if let Some(other) = MODES
                .iter()
                .find(|m| **m != flag && values.contains_key(*m))
            {
                return Parsed::Error(format!(
                    "argument {flag}: not allowed with argument {other}"
                ));
            }
        }
        values.insert(flag, value);
    }
    if !MODES.iter().any(|m| values.contains_key(m)) {
        return Parsed::Error(format!(
            "one of the arguments {} is required",
            MODES.join(" ")
        ));
    }
    if !extras.is_empty() {
        return Parsed::Error(format!("unrecognized arguments: {}", extras.join(" ")));
    }
    Parsed::Args(values)
}

/// The gate.
pub struct TextOwner;

/// The gate, as the registry finds it.
pub const GATE: &dyn Gate = &TextOwner;

impl Gate for TextOwner {
    fn python(&self) -> &'static str {
        "scripts/lib/text_owner_gate.py"
    }

    /// The static lane runs `--selftest`; `--check KEY` judges a built image.
    fn check_args(&self) -> &'static [&'static str] {
        &["--selftest"]
    }

    fn lists(&self) -> bool {
        true
    }

    fn check(&self, cx: &Context) -> Report {
        self.selftest(cx)
    }

    fn selftest(&self, _cx: &Context) -> Report {
        let failures = selftest_failures();
        let mut report = Report::default();
        if failures.is_empty() {
            report.out(
                "text-owner: selftest OK -- reads crate paths, trait impls and C prefixes, sums \
                 code and read-only data and not bss, folds the small owners, and judges a moved \
                 text, a moved owner and an owner with no row",
            );
        } else {
            report.code = 1;
            for failure in failures {
                report.out(format!("text-owner: selftest FAIL -- {failure}"));
            }
        }
        report
    }

    fn list(&self, cx: &Context, _which: &str) -> Report {
        match image_keys(cx) {
            Ok(keys) => {
                let mut report = Report::default();
                report.out(keys.join("\n"));
                report
            }
            Err(message) => Report::refused(message),
        }
    }

    fn main(&self, cx: &Context, argv: &[String]) -> Report {
        let values = match parse(argv) {
            Parsed::Help => {
                let mut report = Report::default();
                report.out(format!("{USAGE}{HELP}"));
                return report;
            }
            Parsed::Error(message) => return Report::usage_error(USAGE, PROG, &message),
            Parsed::Args(values) => values,
        };
        if values.contains_key("--selftest") {
            return self.selftest(cx);
        }
        if values.contains_key("--list") {
            return self.list(cx, "");
        }
        if values.get("--elf").is_none_or(String::is_empty) {
            return Report::usage_error(USAGE, PROG, "--check and --emit need --elf");
        }
        // An empty `--emit` value is falsy in the script, which then takes the `--check` arm.
        match values.get("--emit").filter(|key| !key.is_empty()) {
            Some(key) => driver(key, "--emit"),
            None => check(cx, values.get("--check").map_or("", String::as_str)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{
        fold, judge, owner_of, owners, parse, selftest_failures, Parsed, Row, TextOwner, NO_SYMBOL,
        SMALL,
    };
    use crate::gate::{Context, Gate};
    use std::path::PathBuf;

    fn argv(args: &[&str]) -> Vec<String> {
        args.iter().map(|s| s.to_string()).collect()
    }

    fn error_of(args: &[&str]) -> String {
        match parse(&argv(args)) {
            Parsed::Error(message) => message,
            _ => panic!("{args:?} parsed"),
        }
    }

    #[test]
    fn text_owner_gate_selftest_holds() {
        assert_eq!(selftest_failures(), Vec::<String>::new());
    }

    #[test]
    fn text_owner_gate_tells_rust_and_c_owners() {
        assert_eq!(
            owner_of("wz_session_core::query::dispatch"),
            "wz_session_core"
        );
        assert_eq!(
            owner_of("<wz_codecs::R as core::fmt::Debug>::fmt"),
            "wz_codecs"
        );
        assert_eq!(
            owner_of("<&mut sce_rust_runtime::Sink as T>::f"),
            "sce_rust_runtime"
        );
        assert_eq!(owner_of("<[u8] as Debug>::fmt"), "rust:other");
        assert_eq!(owner_of("_z_session_open"), "c:_z_");
        assert_eq!(owner_of("z_impl_k_sleep"), "c:z_");
        assert_eq!(owner_of("memcpy"), "c:other");
        assert_eq!(owner_of("ethernet_init"), "c:ethernet");
    }

    #[test]
    fn text_owner_gate_sums_text_and_folds_small_owners() {
        let got = owners("0 00000100 T a::x\n0 0x100 r a::y\n0 zz T a::bad\n0 10 B a::bss\nshort line\n0 00000010 T _z_t\n");
        assert_eq!(got, [("a".to_string(), 0x200), ("c:_z_".to_string(), 0x10)]);
        let folded = fold(&got, 0x200 + 0x10 + 0x8);
        assert_eq!(
            folded,
            [
                ("a".to_string(), 0x200),
                (SMALL.to_string(), 0x10),
                (NO_SYMBOL.to_string(), 0x8),
            ]
        );
        let folded = fold(&[("b".to_string(), 600), ("a".to_string(), 600)], 1200);
        assert_eq!(folded, [("a".to_string(), 600), ("b".to_string(), 600)]);
    }

    #[test]
    fn text_owner_gate_judges_a_row() {
        let row = Row {
            text_bytes: 1000,
            text_tolerance_bytes: 10,
            owner_tolerance_bytes: 10,
            owners: vec![("a".to_string(), 900)],
        };
        assert!(judge(&row, 1005, &[("a".to_string(), 905)]).is_empty());
        assert_eq!(
            judge(&row, 1100, &[("b".to_string(), 600)]),
            [
                "the text is 1100 bytes, the committed figure is 1000 (tolerance 10); commit the new figure with its reason",
                "owner a: 0 bytes, the committed figure is 900 (tolerance 10)",
                "owner b: 600 bytes and no committed row",
            ]
        );
    }

    #[test]
    fn text_owner_gate_parses_as_its_argparse_does() {
        assert!(matches!(parse(&argv(&["--selftest"])), Parsed::Args(_)));
        assert!(matches!(parse(&argv(&["--he"])), Parsed::Help));
        assert_eq!(
            error_of(&[]),
            "one of the arguments --check --emit --selftest --list is required"
        );
        assert_eq!(
            error_of(&["--list", "--selftest"]),
            "argument --selftest: not allowed with argument --list"
        );
        assert_eq!(
            error_of(&["--check"]),
            "argument --check: expected one argument"
        );
        assert_eq!(error_of(&["--list", "x"]), "unrecognized arguments: x");
        assert_eq!(
            error_of(&["--s"]),
            "ambiguous option: --s could match --selftest, --size"
        );
    }

    #[test]
    fn text_owner_gate_check_answers_up_to_the_elf() {
        let cx = Context::new(PathBuf::from("/nonexistent-root"));
        let report = TextOwner.main(&cx, &argv(&["--check", "frt"]));
        assert_eq!(report.code, 2);
        assert!(report
            .stderr
            .ends_with("error: --check and --emit need --elf\n"));
        let report = TextOwner.main(&cx, &argv(&["--emit", "frt", "--elf", "x.elf"]));
        assert_eq!(report.code, 1);
        assert!(report
            .stderr
            .starts_with("text-owner: frt: --emit reads a built ELF"));
    }
}
