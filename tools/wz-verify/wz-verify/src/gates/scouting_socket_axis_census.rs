// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! `scouting-socket-axis-census`: which axes of the scouting socket config can move, and which
//! of those are witnessed end-to-end between two wz nodes.
//!
//! The gate Layer C0 of `scripts/run-ci.sh` runs, as `scripts/wz-verify.sh
//! scouting_socket_axis_census`. It is the port of the script of the same name, whose output it
//! gave byte for byte; that script is deleted, and the rule is this file's.
//!
//! # The rule
//!
//! Which axes of the scouting socket config can move, and which of them are witnessed end to end
//! between two wz nodes. The axes are derived from the socket's surface: the leading scalar
//! parameters of `UdpDriver::bind_multicast` and the `pub` fields of `McastSocketConfig`; either
//! half yielding none is a failure. Every derived axis carries a verdict, covered with its witness
//! or skipped with its reason and nearest test, and a verdict naming an axis that is not derived is
//! a finding. Every anchor resolves to a real `fn` in the tree. The breakdown is printed per axis,
//! since a skip is a claim with a reason.
//!
//! # Differences from the script
//!
//! 1. The anchor files are the corpus's: the tracked files and the untracked ones git does not
//!    ignore, where the Python walks the three anchor roots.
//! 2. A file that is not UTF-8 is refused with a `FAIL --` line naming it, where the Python dies
//!    with a `UnicodeDecodeError` traceback (exit 1 in both).
//! 3. The script has no selftest and reads no argument; `--selftest` runs the check, and the
//!    named cargo tests drive the derivation and the ratchet over fixtures.

use std::collections::BTreeSet;
use std::sync::LazyLock;

use wz_corpus::pyre::{self, Re};
use wz_corpus::{py, Corpus};

use crate::gate::{Context, Gate, Origin, Reads, Report};

/// What a run reads, which a plan keys the run by (PORTING.md, "Wiring a ported gate", 5).
pub const READS: Reads = Reads {
    graph: false,
    paths: &[""],
    env: &[],
    outside: &[],
};

const LIB: &str = "crates/wz-runtime-tokio/src/lib.rs";
const ANCHOR_ROOTS: [&str; 4] = [
    "crates/wz-runtime-posix/src",
    "crates/wz-runtime-tokio/src",
    "crates/wz-runtime-tokio/tests",
    "crates/wz-integration-tests/tests",
];

/// How far an axis is witnessed.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Kind {
    /// Between two wz nodes.
    Both,
    /// Real, but only one end is wz.
    One,
    /// No end-to-end witness at all.
    NotE2e,
}

impl Kind {
    fn mark(self) -> &'static str {
        match self {
            Kind::Both => "BOTH-ENDED",
            Kind::One => "one-ended ",
            Kind::NotE2e => "NOT e2e   ",
        }
    }
}

struct Verdict {
    axis: &'static str,
    kind: Kind,
    anchor: &'static str,
    why: &'static str,
}

const VERDICTS: &[Verdict] = &[
    Verdict {
        axis: "group",
        kind: Kind::Both,
        anchor: "two_nodes_moved_onto_one_socket_find_each_other_and_a_lone_mover_finds_nothing",
        why: "R2142: two wz nodes both moved -> discovered; only the asker moved -> nothing.",
    },
    Verdict {
        axis: "port",
        kind: Kind::Both,
        anchor: "two_nodes_moved_onto_one_socket_find_each_other_and_a_lone_mover_finds_nothing",
        why: "R2142: same lane's control moves the PORT, which is the axis that isolates (see moving_only_the_group_leaves_a_responder_reachable_but_moving_the_port_does_not).",
    },
    Verdict {
        axis: "iface",
        kind: Kind::One,
        anchor: "a_multicast_iface_pin_decides_whether_the_group_datagram_arrives",
        why: "Real delivery A/B on a non-`lo` NIC, but ONE-ENDED: it drives two drivers, not two nodes. ON ONE HOST no cross-impl form can run, because a foreign peer shares the group and that membership hides the pin. R2586 ran it across a network namespace instead (wz_multicast_extra_join_pico_netns_interop: its unpinned arm stays silent), which is foreign but still not two wz NODES, so the verdict stays one-ended.",
    },
    Verdict {
        axis: "ttl",
        kind: Kind::One,
        anchor: "multicast_ttl_key_reaches_the_wire_as_zenohd_puts_it",
        why: "R2587: the IP header value on the wire, read by a libc IP_RECVTTL reader in a network namespace, is the same from wz as from zenohd with the key (5) and without it (1). One link does not decrement the field, so this needs no routed hop; that is only needed to observe REACH, which the key does not control. ONE-ENDED: zenohd and one wz node, not two wz nodes.",
    },
    Verdict {
        axis: "loopback",
        kind: Kind::One,
        anchor: "a_sender_whose_loopback_is_off_is_not_heard_by_a_member_on_its_host",
        why: "Real delivery A/B with a control: a send-only socket whose loopback is `off` is not heard by a group member on the same host, while a sender with `on` is, and the member's hearing the control is what shows it could have heard the first. ONE-ENDED, as `iface` is: it drives two drivers on one host, not two wz NODES. It is witnessed on Linux only: sender-side IP_MULTICAST_LOOP is not measured on macOS or Windows, so the hosted Platform lane does not run it there. Every scouting construction takes the build's value (upstream's `os-default` unless the build says otherwise), so the same-host scouting tests name `on` themselves.",
    },
    Verdict {
        axis: "extra_joins",
        kind: Kind::Both,
        anchor: "a_responder_answers_on_an_extra_joined_group_and_only_because_it_joined_it",
        why: "R2142: a wz responder given <g> in its `#join=` list (`crates/wz-runtime-tokio/tests/it/files/scouting_socket_move_loopback.rs` @ `extra_joins: joins,`) answers a Scout addressed to <g>, and the same responder without the list does not. The control is only meaningful because nothing else on the host holds <g> -- otherwise IP_MULTICAST_ALL, not the join, would deliver it.",
    },
    Verdict {
        axis: "bind",
        kind: Kind::NotE2e,
        anchor: "a_link_sender_leaves_by_the_address_it_binds",
        why: "R2792: NOT MOVABLE ON THE SCOUTING PLANE. Every scouting construction passes `None` by judgement (`ScoutSocketArgs::as_socket_config`, `scouting_fanout`), because upstream's scouting sockets belong to the orchestrator and read no link locator; `bind` arrives only on the data-plane multicast socket, from `--multicast-locator`. There its witness reads the bound local address back from the kernel on ONE socket -- proof the bind happened, not an exchange between two ends, so no end-to-end claim is made.",
    },
    Verdict {
        axis: "dscp",
        kind: Kind::NotE2e,
        anchor: "a_link_marks_what_it_sends_with_the_class_it_states",
        why: "R2792: NOT MOVABLE ON THE SCOUTING PLANE, for the reason `bind` gives. On a data-plane link's two sockets its witness reads `IP_TOS` back from the kernel, asked and unasked -- proof the mark is set on the sender and on it alone, but no datagram carrying it is observed on the wire, which is what a one-ended verdict would need (compare `ttl`'s IP_RECVTTL reader).",
    },
    Verdict {
        axis: "link_requires_iface",
        kind: Kind::NotE2e,
        anchor: "a_links_refusals_come_before_either_socket",
        why: "NOT MOVABLE ON THE SCOUTING PLANE: a scouting socket is not a link, so its fan-out builds the config with `false`, upstream's behaviour, whatever the snapshot says. On the data-plane link its witness sees a link with no interface refused where the config asks for one, before either of its sockets is made -- a decision on ONE node, not an exchange between two ends, so no end-to-end claim is made.",
    },
];

static CTOR: LazyLock<Re> =
    LazyLock::new(|| Re::new(r"pub async fn bind_multicast\s*\((.*?)\)\s*->", pyre::S));
static CONFIG: LazyLock<Re> = LazyLock::new(|| {
    Re::new(
        r"pub struct McastSocketConfig<[^>]*>\s*\{(.*?)\n\}",
        pyre::S,
    )
});
static FIELD: LazyLock<Re> =
    LazyLock::new(|| Re::new(r"^\s*pub\s+([A-Za-z_][A-Za-z0-9_]*)\s*:", pyre::M));
static FN_NAME: LazyLock<Re> =
    LazyLock::new(|| Re::new(r"\bfn\s+([A-Za-z_][A-Za-z0-9_]*)", pyre::NONE));

/// Python's `str.isidentifier`, for the names a parameter list holds.
fn is_identifier(name: &str) -> bool {
    let mut chars = name.chars();
    chars.next().is_some_and(|c| c == '_' || c.is_alphabetic())
        && chars.all(|c| c == '_' || c.is_alphanumeric())
}

/// The scalar parameters `bind_multicast` takes before its config struct.
pub fn derive_ctor_axes(src: &str) -> Vec<String> {
    let Some(m) = CTOR.search(src) else {
        return Vec::new();
    };
    let mut axes = Vec::new();
    for raw in m.g(1).split(',') {
        let raw = py::strip(raw);
        if raw.is_empty() || raw.starts_with("//") {
            continue;
        }
        let (name, ty) = raw.split_once(':').unwrap_or((raw, ""));
        let (name, ty) = (py::strip(name), py::strip(ty));
        if ty.contains("McastSocketConfig") {
            continue;
        }
        if is_identifier(name) {
            axes.push(name.to_string());
        }
    }
    axes
}

/// The `pub` fields of `struct McastSocketConfig`.
pub fn derive_config_axes(src: &str) -> Vec<String> {
    CONFIG
        .search(src)
        .map_or_else(Vec::new, |m| FIELD.findall(m.g(1)))
}

/// A file's text as strict `read_text` gives it.
fn read_strict(corpus: &Corpus, path: &str) -> Result<Option<String>, String> {
    match corpus.read(path) {
        Ok(Some(bytes)) => std::str::from_utf8(bytes)
            .map(|t| Some(py::universal_newlines(t)))
            .map_err(|e| format!("{path} is not UTF-8 ({e})")),
        Ok(None) => Ok(None),
        Err(e) => Err(e.to_string()),
    }
}

/// Every `fn` name declared anywhere an anchor may live.
fn anchors_present(corpus: &Corpus) -> Result<BTreeSet<String>, String> {
    let mut names = BTreeSet::new();
    for (path, _) in corpus.entries_in(&ANCHOR_ROOTS.map(|root| format!("{root}/**/*.rs"))) {
        let under = ANCHOR_ROOTS
            .iter()
            .any(|root| path.starts_with(&format!("{root}/")));
        if !under || !path.ends_with(".rs") {
            continue;
        }
        if let Some(text) = read_strict(corpus, path)? {
            names.extend(FN_NAME.findall(&text));
        }
    }
    Ok(names)
}

/// The census over a tree.
pub fn census(corpus: &Corpus) -> Report {
    let mut report = Report::default();
    let fail = |message: String| {
        Report::refused(format!("  scouting-socket-axis-census: FAIL -- {message}"))
    };
    let src = match read_strict(corpus, LIB) {
        Ok(Some(src)) => src,
        Ok(None) => {
            return Report::refused(format!(
                "scouting-socket-axis-census: FAIL -- {} is not a file",
                root_path(corpus, LIB)
            ))
        }
        Err(e) => return fail(e),
    };
    let ctor = derive_ctor_axes(&src);
    let cfg = derive_config_axes(&src);
    let mut failures: Vec<String> = Vec::new();
    if ctor.is_empty() {
        failures.push("derived 0 axes from `bind_multicast`'s signature -- the parse found nothing, so this gate read no population at all".to_string());
    }
    if cfg.is_empty() {
        failures.push("derived 0 axes from `struct McastSocketConfig` -- same: an empty population is a broken reader, not a clean tree".to_string());
    }
    let mut origin: Vec<(String, &str)> = Vec::new();
    for a in ctor {
        match origin.iter_mut().find(|(x, _)| *x == a) {
            Some(slot) => slot.1 = "bind_multicast param",
            None => origin.push((a, "bind_multicast param")),
        }
    }
    for a in cfg {
        if !origin.iter().any(|(x, _)| *x == a) {
            origin.push((a, "McastSocketConfig field"));
        }
    }
    if !failures.is_empty() {
        report.code = 1;
        for f in failures {
            report.err(format!("  scouting-socket-axis-census: FAIL -- {f}"));
        }
        return report;
    }
    let present = match anchors_present(corpus) {
        Ok(present) => present,
        Err(e) => return fail(e),
    };
    let origin_of = |axis: &str| origin.iter().find(|(x, _)| x == axis).map(|(_, o)| *o);
    let verdict_of = |axis: &str| VERDICTS.iter().find(|v| v.axis == axis);
    let mut rows: Vec<(&str, &str, &Verdict)> = Vec::new();
    for (axis, org) in &origin {
        let Some(v) = verdict_of(axis.as_str()) else {
            continue;
        };
        if !v.anchor.is_empty() && !present.contains(v.anchor) {
            failures.push(format!(
                "axis `{axis}` cites `{}`, which is not a fn anywhere under the anchor roots -- the witness was renamed or removed and this verdict now points at nothing",
                v.anchor
            ));
        }
        rows.push((axis.as_str(), *org, v));
    }
    for (axis, org) in &origin {
        if verdict_of(axis.as_str()).is_none() {
            failures.push(format!(
                "axis `{axis}` ({org}) is DERIVED but carries no verdict -- a new movable axis arrives unjudged and must be judged, not inherited"
            ));
        }
    }
    for v in VERDICTS {
        if origin_of(v.axis).is_none() {
            failures.push(format!(
                "verdict for `{}` names an axis the source no longer has -- the table has outlived the struct",
                v.axis
            ));
        }
    }
    let covered = rows.iter().filter(|r| r.2.kind == Kind::Both).count();
    report.out(format!(
        "  scouting-socket-axis-census: {} movable axis(es) derived from the socket's own surface; {covered} witnessed BOTH-ENDED",
        origin.len()
    ));
    let width = rows.iter().map(|r| r.0.chars().count()).max().unwrap_or(4);
    let pad = " ".repeat(width);
    for (axis, org, v) in &rows {
        let anchor = if v.anchor.is_empty() { "--" } else { v.anchor };
        report.out(format!("    {axis:<width$}  {}  ({org})", v.kind.mark()));
        report.out(format!("    {pad}    witness: {anchor}"));
        report.out(format!("    {pad}    {}", v.why));
    }
    let not_both: Vec<&str> = rows
        .iter()
        .filter(|r| r.2.kind != Kind::Both)
        .map(|r| r.0)
        .collect();
    if !not_both.is_empty() {
        report.out(format!(
            "    -- {} axis(es) are NOT both-ended, each with its reason above: {}",
            not_both.len(),
            not_both.join(", ")
        ));
    }
    if !failures.is_empty() {
        report.code = 1;
        for f in failures {
            report.err(format!("  scouting-socket-axis-census: FAIL -- {f}"));
        }
    }
    report
}

fn root_path(corpus: &Corpus, path: &str) -> String {
    corpus
        .root()
        .map_or(path.to_string(), |r| r.join(path).display().to_string())
}

/// The gate.
pub struct ScoutingSocketAxisCensus;

/// The gate, as the registry finds it.
pub const GATE: &dyn Gate = &ScoutingSocketAxisCensus;

impl Gate for ScoutingSocketAxisCensus {
    fn origin(&self) -> Origin {
        Origin::Retired("wz-verify scouting_socket_axis_census")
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
        match cx.corpus() {
            Ok(corpus) => census(corpus),
            Err(e) => Report::refused(format!("scouting-socket-axis-census: FAIL -- {e}")),
        }
    }

    fn selftest(&self, cx: &Context) -> Report {
        self.check(cx)
    }

    fn main(&self, cx: &Context, _argv: &[String]) -> Report {
        self.check(cx)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_gate_is_wired_so_parity_has_no_script_to_compare() {
        assert!(super::GATE.wired());
        assert_eq!(super::GATE.name(), "scouting_socket_axis_census");
    }

    const SURFACE: &str = "impl UdpDriver {\n    pub async fn bind_multicast(\n        group: Ipv4Addr,\n        port: u16,\n        // the rest\n        cfg: McastSocketConfig<'_>,\n    ) -> io::Result<Self> {\n        todo!()\n    }\n}\n\npub struct McastSocketConfig<'a> {\n    pub iface: Option<&'a str>,\n    pub ttl: u32,\n    pub loopback: bool,\n    pub extra_joins: &'a [Ipv4Addr],\n    pub bind: Option<SocketAddr>,\n    pub dscp: Option<u8>,\n    pub link_requires_iface: bool,\n    hidden: (),\n}\n";

    fn anchors() -> String {
        VERDICTS
            .iter()
            .map(|v| format!("fn {}() {{}}\n", v.anchor))
            .collect()
    }

    #[test]
    fn scouting_socket_axis_census_derives_both_halves_of_the_surface() {
        assert_eq!(derive_ctor_axes(SURFACE), ["group", "port"]);
        assert_eq!(
            derive_config_axes(SURFACE),
            [
                "iface",
                "ttl",
                "loopback",
                "extra_joins",
                "bind",
                "dscp",
                "link_requires_iface"
            ]
        );
        assert_eq!(derive_ctor_axes("fn other() {}"), Vec::<String>::new());
    }

    #[test]
    fn scouting_socket_axis_census_passes_a_surface_whose_every_axis_is_judged() {
        let anchors = anchors();
        let corpus = Corpus::in_memory([
            (LIB, SURFACE),
            ("crates/wz-integration-tests/tests/x.rs", anchors.as_str()),
        ]);
        let report = census(&corpus);
        assert_eq!((report.code, report.stderr.as_str()), (0, ""));
        assert!(report.stdout.starts_with(
            "  scouting-socket-axis-census: 9 movable axis(es) derived from the socket's own surface; 3 witnessed BOTH-ENDED\n    group                BOTH-ENDED  (bind_multicast param)\n"
        ));
        assert!(report.stdout.ends_with(
            "    -- 6 axis(es) are NOT both-ended, each with its reason above: iface, ttl, loopback, bind, dscp, link_requires_iface\n"
        ));
    }

    #[test]
    fn scouting_socket_axis_census_fails_an_unjudged_axis_a_stale_verdict_and_a_lost_anchor() {
        let surface = SURFACE.replace("pub dscp: Option<u8>", "pub tos: Option<u8>");
        let anchors = anchors().replace(
            "fn multicast_ttl_key_reaches_the_wire_as_zenohd_puts_it",
            "fn renamed",
        );
        let corpus = Corpus::in_memory([
            (LIB, surface.as_str()),
            ("crates/wz-runtime-tokio/tests/x.rs", anchors.as_str()),
        ]);
        let report = census(&corpus);
        assert_eq!(report.code, 1);
        let failures: Vec<&str> = report.stderr.lines().collect();
        assert_eq!(failures.len(), 3, "{failures:?}");
        assert!(failures[0].contains("axis `ttl` cites"));
        assert!(failures[1].contains("axis `tos` (McastSocketConfig field) is DERIVED"));
        assert!(failures[2].contains("verdict for `dscp` names an axis"));
    }

    #[test]
    fn scouting_socket_axis_census_refuses_an_empty_derivation() {
        let corpus = Corpus::in_memory([(LIB, "fn nothing() {}\n")]);
        let report = census(&corpus);
        assert_eq!(report.code, 1);
        assert_eq!(report.stdout, "");
        assert_eq!(report.stderr.lines().count(), 2);
    }

    #[test]
    fn scouting_socket_axis_census_refuses_a_missing_surface() {
        let report = census(&Corpus::in_memory([("x", "")]));
        assert_eq!(
            (report.code, report.stderr.as_str()),
            (1, "scouting-socket-axis-census: FAIL -- crates/wz-runtime-tokio/src/lib.rs is not a file\n")
        );
    }
}
