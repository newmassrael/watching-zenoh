// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! `cookie-carrier`: wz's accept cookie carries every field upstream's `Cookie` struct does.
//!
//! The gate Layers C0 and Z of `scripts/run-ci.sh` run, as
//! `scripts/wz-verify.sh cookie_carrier_gate`. It is the port of the script of the same name, whose
//! output it gave byte for byte; that script is deleted, and the rule is this file's. The selftest
//! runs first in every mode; without a checkout the grade DEFERS, and with `--require` that is a
//! FAIL.
//!
//! # The rule
//!
//! wz's accept cookie carries every field upstream's `Cookie` struct does
//! (`io/zenoh-transport/src/unicast/establishment/cookie.rs` @ `pub(crate) struct Cookie {`). Both
//! sides are parsed: the upstream fields at the pinned checkout, and the fields of wz's
//! `AcceptCookieState` and its `NegotiatedExtensions` group. [`CARRIED`] maps each upstream field
//! to the wz member that carries it, and both of its ends are checked: a row whose field or member
//! is gone, an upstream field no row names, or a wz member no row uses is a finding. A member of
//! wz's own, one upstream has no field for, is a row of [`OWN`] and stands under that row's feature,
//! so a build without the feature carries what upstream's does. Without a checkout the grade
//! defers, and with `--require` that is a failure.
//!
//! # Differences from the script
//!
//! 1. Comments are blanked by [`wz_corpus::strip`], where the script's scanner removes them; a
//!    struct's fields are read the same either way.
//! 2. wz's two files are read through the corpus; one the corpus does not hold is refused with
//!    one line, where the script dies on the exception.

use std::collections::BTreeSet;

use wz_corpus::py::{decode_replace, universal_newlines};
use wz_corpus::pyre::{self, Re};
use wz_corpus::{Corpus, Literals};

use crate::gate::{Context, Gate, Origin, Reads, Report};
use crate::gates::upstream_citation_anchor_gate::pinned;
use crate::text::py_str_list;

/// What a run reads, which a plan keys the run by (PORTING.md, "Wiring a ported gate", 5).
pub const READS: Reads = Reads {
    graph: false,
    paths: &[
        "crates/wz-session-core/src/accept_cookie.rs",
        "crates/wz-session-core/src/accept_state.rs",
        "scripts/lib/upstream_feature_census.py",
    ],
    env: &[
        "CARGO_HOME",
        "HOME",
        "WZ_ARTIFACT_ROOT",
        "WZ_ORACLE_STORE",
        "XDG_CACHE_HOME",
        "ZENOHD_SRC",
    ],
    outside: &["the location of the tree", "the pinned upstream checkout"],
};

const LABEL: &str = "cookie-carrier";

/// Upstream's cookie file under the checkout, composed from segments as the script composes
/// it: spelled whole it would be a bare citation.
fn upstream_rel() -> String {
    [
        "io",
        "zenoh-transport",
        "src",
        "unicast",
        "establishment",
        "cookie.rs",
    ]
    .join("/")
}

const WZ_COOKIE_REL: &str = "crates/wz-session-core/src/accept_cookie.rs";
const WZ_GROUP_REL: &str = "crates/wz-session-core/src/accept_state.rs";

/// Upstream `Cookie` field -> the wz member that carries it; a member inside the fixed-width
/// group is spelled `negotiated.NAME`.
pub const CARRIED: [(&str, &str); 13] = [
    ("zid", "peer_zid"),
    ("whatami", "peer_whatami"),
    ("resolution", "sn_res"),
    ("batch_size", "batch_size"),
    ("nonce", "nonce"),
    ("ext_qos", "negotiated.qos"),
    ("ext_mlink", "multilink"),
    ("ext_shm", "negotiated.shm"),
    ("ext_auth", "negotiated.auth"),
    ("ext_lowlatency", "negotiated.lowlatency"),
    ("ext_compression", "negotiated.compression"),
    ("ext_patch", "negotiated.patch"),
    ("ext_region_name", "negotiated.region"),
];

/// The wz members upstream's cookie has no field for, each with the feature of wz's own that its
/// declaration stands under: a build that does not ask for the feature carries upstream's fields
/// and nothing else.
pub const OWN: [(&str, &str); 1] = [
    // Whether the peer announced this build's table of key ids.
    ("negotiated.key_table", "static-key-ids"),
];

/// Whether `member` is declared in `wz_cookie` or `wz_group` right under a `cfg` of `feature`.
fn gated(member: &str, feature: &str, wz_cookie: &str, wz_group: &str) -> bool {
    let (name, text) = match member.strip_prefix("negotiated.") {
        Some(name) => (name, wz_group),
        None => (member, wz_cookie),
    };
    Re::new(
        &format!(
            r#"#\[cfg\(feature = "{}"\)\]\s*pub\s+{}\s*:"#,
            pyre::escape(feature),
            pyre::escape(name)
        ),
        pyre::NONE,
    )
    .is_match(text)
}

/// The carrier's own structure rather than a carried state.
const CONTAINERS: [&str; 1] = ["negotiated"];

/// Field names declared with `vis` in the body of the struct `opener` opens, comments and
/// literals blanked first.
pub fn struct_fields(text: &str, opener: &str, vis: &str) -> Vec<String> {
    let clean = wz_corpus::strip(text, Literals::Blank);
    let Some(at) = clean.find(opener) else {
        return Vec::new();
    };
    let Some(start) = clean[at..].find('{').map(|i| i + at) else {
        return Vec::new();
    };
    let mut depth = 0;
    let mut end = start;
    for (i, b) in clean.bytes().enumerate().skip(start) {
        match b {
            b'{' => depth += 1,
            b'}' => {
                depth -= 1;
                if depth == 0 {
                    end = i;
                    break;
                }
            }
            _ => {}
        }
    }
    let body = clean.get(start + 1..end).unwrap_or_default();
    let pat = Re::new(
        &format!(r"^\s*{}\s+([A-Za-z_]\w*)\s*:", pyre::escape(vis)),
        pyre::M,
    );
    pat.finditer(body)
        .iter()
        .map(|m| m.g(1).to_string())
        .collect()
}

const UP_OPENER: &str = "struct Cookie {";
const COOKIE_OPENER: &str = "pub struct AcceptCookieState {";
const GROUP_OPENER: &str = "pub struct NegotiatedExtensions {";

/// The findings over the three sources' text against `carried` and `own`.
fn grade(
    upstream: &str,
    wz_cookie: &str,
    wz_group: &str,
    carried: &[(&str, &str)],
    own: &[(&str, &str)],
) -> Vec<String> {
    let up = struct_fields(upstream, UP_OPENER, "pub(crate)");
    let cookie = struct_fields(wz_cookie, COOKIE_OPENER, "pub");
    let group = struct_fields(wz_group, GROUP_OPENER, "pub");
    let wz: BTreeSet<String> = cookie
        .iter()
        .cloned()
        .chain(group.iter().map(|g| format!("negotiated.{g}")))
        .collect();
    let mut findings = Vec::new();
    if up.is_empty() {
        findings
            .push("upstream's `struct Cookie` yielded no field -- nothing was graded".to_string());
    }
    if cookie.is_empty() || group.is_empty() {
        findings.push("wz's carrier yielded no field -- nothing was graded".to_string());
    }
    if !findings.is_empty() {
        return findings;
    }
    for field in &up {
        if !carried.iter().any(|(f, _)| f == field) {
            findings.push(format!(
                "upstream's cookie carries `{field}` and no row says which wz member carries it: \
                 either wz's cookie does not, or this table is behind"
            ));
        }
    }
    for (field, member) in carried {
        if !up.iter().any(|f| f == field) {
            findings.push(format!(
                "row `{field}`: upstream's cookie has no such field any more"
            ));
        }
        if !wz.contains(*member) {
            findings.push(format!(
                "row `{field}` -> `{member}`: wz's carrier has no such member"
            ));
        }
    }
    for (member, feature) in own {
        if !wz.contains(*member) {
            findings.push(format!(
                "own row `{member}`: wz's carrier has no such member"
            ));
        } else if !gated(member, feature, wz_cookie, wz_group) {
            findings.push(format!(
                "own row `{member}`: its declaration is not under the feature `{feature}`, so a \
                 build without it carries what upstream's cookie does not"
            ));
        }
    }
    for member in &wz {
        if CONTAINERS.contains(&member.as_str())
            || carried.iter().any(|(_, m)| m == member)
            || own.iter().any(|(m, _)| m == member)
        {
            continue;
        }
        findings.push(format!(
            "wz's carrier has `{member}` and no upstream field maps to it"
        ));
    }
    findings
}

/// The selftest's failures over synthetic structs.
fn selftest() -> Vec<String> {
    let up = concat!(
        "#[derive(Debug)]\npub(crate) struct Cookie {\n",
        "    pub(crate) zid: Z,\n    // Extensions\n",
        "    #[cfg(feature = \"x\")]\n    pub(crate) ext_qos: Q,\n}\n",
    );
    let cookie = concat!(
        "pub struct AcceptCookieState {\n    /// the zid `pub fake: u8,`\n",
        "    pub peer_zid: Vec<u8>,\n    pub negotiated: N,\n}\n",
    );
    let group = "pub struct NegotiatedExtensions {\n    pub qos: Q,\n}\n";
    let table = [("zid", "peer_zid"), ("ext_qos", "negotiated.qos")];
    let cases: [(&str, String, String, String, usize); 7] = [
        (
            "a complete table over matching structs",
            up.to_string(),
            cookie.to_string(),
            group.to_string(),
            0,
        ),
        (
            "a row whose wz member is gone",
            up.to_string(),
            cookie.to_string(),
            group.replace("pub qos:", "pub qos2:"),
            2,
        ),
        (
            "an upstream field no row names",
            up.replace(
                "pub(crate) ext_qos: Q,",
                "pub(crate) ext_qos: Q,\n    pub(crate) ext_new: R,",
            ),
            cookie.to_string(),
            group.to_string(),
            1,
        ),
        (
            "a wz member no row names",
            up.to_string(),
            cookie.replace(
                "pub negotiated: N,",
                "pub negotiated: N,\n    pub extra: u8,",
            ),
            group.to_string(),
            1,
        ),
        (
            "a row whose upstream field is gone",
            up.replace("pub(crate) zid: Z,", ""),
            cookie.to_string(),
            group.to_string(),
            1,
        ),
        (
            "an empty upstream population",
            String::new(),
            cookie.to_string(),
            group.to_string(),
            1,
        ),
        (
            "an empty wz population",
            up.to_string(),
            String::new(),
            group.to_string(),
            1,
        ),
    ];
    let mut bad = Vec::new();
    for (name, u, c, g, want) in &cases {
        let got = grade(u, c, g, &table, &[]).len();
        if got != *want {
            bad.push(format!("{name}: {got} finding(s), want {want}"));
        }
    }
    let own = [("negotiated.ids", "own-ids")];
    let with = |line: &str| group.replace("pub qos: Q,", &format!("pub qos: Q,\n    {line}"));
    for (name, line, want) in [
        (
            "a wz member under its feature",
            "#[cfg(feature = \"own-ids\")]\n    pub ids: I,",
            0,
        ),
        ("a wz member under no feature", "pub ids: I,", 1),
        (
            "a wz member under another feature",
            "#[cfg(feature = \"other\")]\n    pub ids: I,",
            1,
        ),
        ("an own row whose member is gone", "", 1),
    ] {
        let got = grade(up, cookie, &with(line), &table, &own).len();
        if got != want {
            bad.push(format!("{name}: {got} finding(s), want {want}"));
        }
    }
    if struct_fields(cookie, COOKIE_OPENER, "pub")
        .iter()
        .any(|f| f == "fake")
    {
        bad.push("a field-shaped phrase in a doc comment was read as a field".to_string());
    }
    if struct_fields(up, UP_OPENER, "pub(crate)") != ["zid", "ext_qos"] {
        bad.push("a cfg-gated upstream field must still be a member".to_string());
    }
    bad
}

/// A file of the tree, as the script reads it.
fn tree_text(corpus: &Corpus, rel: &str) -> Result<String, String> {
    match corpus.file(rel).map(|f| f.bytes()) {
        Some(Ok(bytes)) => Ok(universal_newlines(&decode_replace(bytes))),
        _ => Err(format!("{LABEL}: {rel} cannot be read")),
    }
}

/// The modes past the selftest: grade against the checkout `upstream`, `(how it is named, the
/// text of its cookie file)`, or defer.
fn graded(cx: &Context, require: bool, report: &mut Report) -> u8 {
    let pin = match pinned(cx) {
        Ok(pin) => pin,
        Err(e) => {
            report.err(format!("{LABEL}: {e}"));
            return 1;
        }
    };
    let Some(pin) = pin else {
        let msg = format!(
            "{LABEL}: DEFERRED -- no pinned zenoh source tree, so upstream's cookie could not be \
             read; this is NOT a pass. Point ZENOHD_SRC at a checkout of the pin, or run the lane \
             that provisions one."
        );
        if require {
            report.err(msg.replace("DEFERRED", "FAIL"));
            return 1;
        }
        report.out(format!("  {msg}"));
        return 0;
    };
    let rel = upstream_rel();
    if !pin.is_file(&rel) {
        report.err(format!("{LABEL}: FAIL -- the pinned checkout has no {rel}"));
        return 1;
    }
    let up_text = pin.text(&rel);
    let wz = cx
        .corpus()
        .map_err(|e| format!("{LABEL}: {e}"))
        .and_then(|corpus| {
            Ok((
                tree_text(corpus, WZ_COOKIE_REL)?,
                tree_text(corpus, WZ_GROUP_REL)?,
            ))
        });
    let (cookie, group) = match wz {
        Ok(texts) => texts,
        Err(e) => {
            report.err(e);
            return 1;
        }
    };
    grade_report(&up_text, &cookie, &group, report)
}

/// The report of a grade over the three texts.
fn grade_report(up_text: &str, cookie: &str, group: &str, report: &mut Report) -> u8 {
    let findings = grade(up_text, cookie, group, &CARRIED, &OWN);
    let up_n = struct_fields(up_text, UP_OPENER, "pub(crate)").len();
    report.out(format!(
        "{LABEL}: upstream's cookie has {up_n} field(s); {} row(s)",
        CARRIED.len()
    ));
    for f in &findings {
        report.out(format!("  FAIL {f}"));
    }
    if !findings.is_empty() {
        report.out(format!("{LABEL}: FAIL -- {} finding(s)", findings.len()));
        return 1;
    }
    report.out(format!(
        "{LABEL}: ok -- every field upstream's cookie carries, wz's carries"
    ));
    0
}

fn run(cx: &Context, argv: &[String]) -> Report {
    let args: BTreeSet<&str> = argv.iter().map(String::as_str).collect();
    let unknown: Vec<&str> = args
        .iter()
        .copied()
        .filter(|a| !["--selftest", "--check", "--require"].contains(a))
        .collect();
    let mut report = Report::default();
    if !unknown.is_empty() {
        report.err(format!(
            "{LABEL}: unknown argument(s) {}",
            py_str_list(&unknown)
        ));
        report.code = 2;
        return report;
    }
    let bad = selftest();
    if !bad.is_empty() {
        for b in &bad {
            report.err(format!("  {LABEL}: selftest FAIL -- {b}"));
        }
        report.code = 1;
        return report;
    }
    if args.contains("--selftest") {
        report.out(format!("{LABEL}: selftest ok"));
        return report;
    }
    report.code = graded(cx, args.contains("--require"), &mut report);
    report
}

/// The gate.
pub struct CookieCarrier;

/// The gate, as the registry finds it.
pub const GATE: &dyn Gate = &CookieCarrier;

impl Gate for CookieCarrier {
    fn origin(&self) -> Origin {
        Origin::Retired("wz-verify cookie_carrier_gate")
    }

    fn wired(&self) -> bool {
        true
    }

    fn reads(&self) -> Option<Reads> {
        Some(READS)
    }

    fn check(&self, cx: &Context) -> Report {
        run(cx, &["--check".to_string()])
    }

    fn selftest(&self, cx: &Context) -> Report {
        run(cx, &["--selftest".to_string()])
    }

    fn main(&self, cx: &Context, argv: &[String]) -> Report {
        run(cx, argv)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_gate_is_wired_so_parity_has_no_script_to_compare() {
        assert!(super::GATE.wired());
        assert_eq!(super::GATE.name(), "cookie_carrier_gate");
    }

    #[test]
    fn cookie_carrier_gate_selftest_cases_hold() {
        assert!(selftest().is_empty(), "{:?}", selftest());
        let cx = Context::new(std::path::PathBuf::from("/nonexistent"));
        let report = GATE.main(&cx, &["--selftest".to_string()]);
        assert_eq!(
            (report.code, report.stdout.as_str()),
            (0, "cookie-carrier: selftest ok\n")
        );
    }

    #[test]
    fn cookie_carrier_gate_refuses_an_unknown_argument_before_the_selftest() {
        let cx = Context::new(std::path::PathBuf::from("/nonexistent"));
        let argv = ["--x".to_string(), "--check".to_string(), "--a".to_string()];
        let report = GATE.main(&cx, &argv);
        assert_eq!(report.code, 2);
        assert_eq!(
            report.stderr,
            "cookie-carrier: unknown argument(s) ['--a', '--x']\n"
        );
        assert!(report.stdout.is_empty());
    }

    #[test]
    fn cookie_carrier_gate_reports_each_end_of_the_table() {
        let up =
            "pub(crate) struct Cookie {\n    pub(crate) zid: Z,\n    pub(crate) ext_new: R,\n}\n";
        let cookie = "pub struct AcceptCookieState {\n    pub peer_zid: Z,\n    pub negotiated: N,\n    pub extra: u8,\n}\n";
        let group = "pub struct NegotiatedExtensions {\n    pub qos: Q,\n}\n";
        let mut report = Report::default();
        assert_eq!(grade_report(up, cookie, group, &mut report), 1);
        let lines: Vec<&str> = report.stdout.lines().collect();
        assert_eq!(
            lines[0],
            "cookie-carrier: upstream's cookie has 2 field(s); 13 row(s)"
        );
        assert!(lines.contains(
            &"  FAIL upstream's cookie carries `ext_new` and no row says which wz member carries \
              it: either wz's cookie does not, or this table is behind"
        ));
        assert!(
            lines.contains(&"  FAIL row `whatami`: upstream's cookie has no such field any more")
        );
        assert!(lines
            .contains(&"  FAIL row `whatami` -> `peer_whatami`: wz's carrier has no such member"));
        assert!(lines.contains(&"  FAIL wz's carrier has `extra` and no upstream field maps to it"));
        assert!(lines
            .contains(&"  FAIL own row `negotiated.key_table`: wz's carrier has no such member"));
        assert_eq!(lines.last(), Some(&"cookie-carrier: FAIL -- 26 finding(s)"));
    }

    #[test]
    fn cookie_carrier_gate_reads_a_struct_body_only() {
        let text = "struct Other {\n    pub a: u8,\n}\npub struct AcceptCookieState {\n    pub b: \
                    u8,\n    pub inner: S { pub c: u8 },\n    pub d: &'static str, // pub e: u8,\n}\n\
                    pub f: u8,\n";
        assert_eq!(
            struct_fields(text, COOKIE_OPENER, "pub"),
            ["b", "inner", "d"]
        );
        assert!(struct_fields(
            "pub struct AcceptCookieState {\n    pub b: u8,\n",
            COOKIE_OPENER,
            "pub"
        )
        .is_empty());
    }
}
