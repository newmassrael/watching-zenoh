// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! `upstream-feature-census`: the upstream `zenoh` crate's capability features as a denominator,
//! and the wz cargo feature that answers each one as the numerator.
//!
//! The pre-push hook and `scripts/run-ci.sh` run this gate as `scripts/wz-verify.sh
//! upstream_feature_census`, in place of its script. The script stays for `--upstream`, which reads
//! a machine's provisioned upstream, and for the modules that import it
//! (`scripts/host-bench/ap_matrix`, `family_notice_gate`, `rust_api_surface`,
//! `upstream_citation_anchor_gate`, `z8_upstream_suite`), until they are ported.
//!
//! The port of `scripts/lib/upstream_feature_census.py`, whose docstring states the gap (an
//! upstream capability that grew is invisible from a wz atom), the two arms and why they are
//! separate invocations. In its default mode (the shape arm and the pin arm, what Layer C0 and the
//! pre-push hook run) and in `--selftest` its output is that script's, byte for byte, on a tree
//! where the two readers agree.
//!
//! Deliberate differences:
//!
//! 1. `--upstream` is refused with exit 2 and one line naming the script, which keeps serving it.
//!    That arm reads a machine's provisioned upstream answer (the `ZENOHD_SRC` override, the
//!    metadata installed beside a zenohd, the oracle store, the cargo checkouts under `$HOME`), and
//!    its zenoh-defaults half reads the validated declaration (`wz_config.load_decl`), which no
//!    port gives yet.
//! 2. The pin deriver (`upstream_release_distance.submodule_pins` and `script_pins`) reads the
//!    corpus: the tracked paths are git's listing, where the script splits `git ls-files` on
//!    whitespace (a path with a space in it is two words there). A submodule whose URL is the zenoh
//!    repository would need `git describe --tags` of its checkout, which the corpus does not give;
//!    such a submodule, with no script pinning the same URL, fails the pin arm here by name. The
//!    tree has none (`.gitmodules`).
//! 3. A `cargo metadata` whose output is not JSON, or has no `packages` array, is an INPUT fault
//!    (exit 2) here, where the script dies with a traceback (exit 1).
//! 4. `--selftest` drives the upstream arm, the anchor choice and the unusable denominators over
//!    values in memory, where the script writes them to temporary files and points
//!    `WZ_UPSTREAM_FEATURE_METADATA` at them; the cases and what they print are the script's.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::sync::LazyLock;

use serde_json::{json, Map, Value};
use wz_corpus::pyre::{self, Re};
use wz_corpus::{py, Corpus};

use crate::gate::{prog, Arg, Cli, Context, Gate, Origin, Reads, Report};
use crate::gates::gate_reason_claims::{pin_file_sources, UPSTREAM_SOURCES};
use crate::text::py_str_list;

/// What a run reads, which a plan keys the run by (PORTING.md, "Wiring a ported gate", 5).
pub const READS: Reads = Reads {
    graph: true,
    paths: &[""],
    env: &[],
    outside: &["the location of the tree"],
};

/// What a run of the selftest alone reads (`Gate::selftest_reads`), as its run over this
/// repository traces it.
pub const SELFTEST_READS: Reads = Reads {
    graph: false,
    paths: &[],
    env: &[],
    outside: &[],
};

/// The upstream this census grades, keyed as the pin deriver keys it.
pub const UPSTREAM_URL: &str = "https://github.com/eclipse-zenoh/zenoh";
pub const UPSTREAM_PACKAGE: &str = "zenoh";
/// The pinned upstream; the pin arm holds it to the tree's pin.
pub const UPSTREAM_VERSION: &str = "1.10.2";
const WORKSPACE_MANIFEST: &str = "crates/Cargo.toml";

/// Features that are upstream capability toggles by shape but not by meaning, with the reason.
pub const PINNED_NON_CAPABILITY: [(&str, &str); 3] = [
    ("internal", r#"widens the VISIBILITY of zenoh-internal items to other zenoh crates (zenoh-keyexpr's, `commons/zenoh-keyexpr/src/key_expr/borrowed.rs` @ `#[cfg(feature = "internal")]`, et al). It gates no capability an operator can deploy -- a node built with and without it speaks the same wire"#),
    ("internal_config", "un-hides config-struct internals to zenoh's own crates. Same shape as `internal`, one crate narrower"),
    ("test", r#"R2230: ARRIVED in 1.10.0. It exposes zenoh-transport's own test scaffolding -- its helpers module (`io/zenoh-transport/src/unicast/mod.rs` @ `pub mod test_helpers;`), the transport manager builder's test constructor (`io/zenoh-transport/src/manager.rs` @ `pub fn build_test(self, handler: Arc<dyn TransportEventHandler>)`), and the auth unit tests (`io/zenoh-transport/src/unicast/establishment/ext/auth/pubkey.rs` @ `#[cfg(all(test, feature = "test"))]`). Same class as `internal`: a visibility toggle over items upstream wrote for its own suite, gating no capability an operator can deploy, and a node built with and without it speaks the same wire"#),
];

/// One row of the census: the upstream feature, the wz feature that answers it (none when
/// UNANSWERED) and the note.
pub type Answer<'a> = (&'a str, Option<&'a str>, &'a str);

/// The census proper: one row per upstream capability feature.
pub const ANSWERS: [Answer<'static>; 21] = [
    (
        "auth_pubkey",
        Some("access-extauth-pubkey"),
        "the RSA-keypair handshake extension; wz drives it against a real zenohd in pubkey_zenohd_interop",
    ),
    (
        "auth_usrpwd",
        Some("access-extauth-usrpwd"),
        "the user/password handshake extension",
    ),
    (
        "plugins",
        Some("plugin-host-trait"),
        "the compiled-in plugin HOST surface -- upstream's `zenoh::api::plugins` (PluginControl / PluginStatus) behind the same toggle",
    ),
    (
        "runtime_plugins",
        Some("adminspace-config-hotreload"),
        "the config-diff-driven runtime plugin lifecycle -- upstream gates its `PluginDiff` adminspace legs on this, and wz's hot-reload feature is the same surface over its own registry",
    ),
    (
        "shared-memory",
        Some("transport-shm"),
        "the SHM buffer plane; `session-extshm` composes it for the establishment extension",
    ),
    (
        "stats",
        Some("transport-stats"),
        "per-transport counters",
    ),
    (
        "transport_multilink",
        Some("transport-multilink"),
        "several links per session",
    ),
    (
        "transport_compression",
        Some("transport-compression"),
        "the batch compression codec",
    ),
    (
        "transport_quic",
        Some("transport-link-quic"),
        "the QUIC stream link",
    ),
    (
        "transport_quic_datagram",
        Some("transport-link-quic-datagram"),
        "the QUIC DATAGRAM link -- upstream added it after 1.0, which is the kind of arrival only this direction can see",
    ),
    (
        "transport_serial",
        Some("transport-link-serial"),
        "the serial link",
    ),
    (
        "transport_unixpipe",
        Some("transport-link-unixpipe"),
        "the named-pipe link",
    ),
    (
        "transport_tcp",
        Some("transport-link-tcp"),
        "the TCP link",
    ),
    (
        "transport_tls",
        Some("transport-link-tls"),
        "the TLS link",
    ),
    (
        "transport_udp",
        Some("transport-link-udp"),
        "the UDP link",
    ),
    (
        "transport_unixsock-stream",
        Some("transport-link-unixsock"),
        "the unix-domain stream link",
    ),
    (
        "transport_ws",
        Some("transport-link-ws"),
        "the WebSocket link",
    ),
    (
        "transport_vsock",
        Some("transport-link-vsock"),
        "the AF_VSOCK link",
    ),
    (
        "tracing-instrument",
        Some("tracing-instrument"),
        r#"the facade's forwarding feature, to zenoh-runtime's (`commons/zenoh-runtime/src/lib.rs` @ `#[cfg(feature = "tracing-instrument")]`), zenoh-task's (`commons/zenoh-task/src/lib.rs` @ `#[cfg(feature = "tracing-instrument")]`) and the engine's (`wz-capi-core`, `wz-runtime-tokio`): the caller's tracing span rides onto the runtime a future is spawned on, for every spawn of the family's pool, of a `TaskController` or `TerminatableTask`, and of the engine, whose drive takes the span current at `open` (or at a scout, or at a close) onto the threads and local tasks it does that work on (`caller_span::CallerSpan`) and whose runtime spawns carry it on (`runtime_pool::in_caller_span`), as upstream's `open` spawns its transport tasks and runs its close in the caller's context. An instrumentation axis, not a protocol capability: each of those crates' tests runs a spawn with the feature on and off, and the facade's opens a session inside a span and closes it inside another, and finds its faces' spans and its close under them exactly when the feature is on"#,
    ),
    (
        "unstable",
        Some("unstable"),
        "the facade's `unstable`, which opens the unstable half of the zenoh crate's public API and forwards to the config, keyexpr and protocol crates' own. R3406 had it UNANSWERED until the compatibility crate (open-debt item 910) existed; the surface gate (`rust_api_surface.py`) now holds the facade's `unstable` arm to upstream's line for line, as it does the default arm",
    ),
    (
        "uring",
        Some("runtime-tokio-uring"),
        "the io_uring fixed-buffer read adapter (`uring.rs`) and the reactor that drives it (`uring_reactor.rs`); on Linux a TCP, unix-domain stream, unixpipe or vsock link picks the ring body when the feature is on (`StreamReadDriver::choose_ring`), and so does a dialed, connected UDP link (`UdpReadDriver`), as upstream's dispatch (`io/zenoh-transport/src/unicast/universal/link.rs` @ `async fn rx_task_uring(`) picks it for a link whose descriptor answers (`io/zenoh-transport/src/unicast/universal/link.rs` @ `link.link.get_fd()?`) (`link_ring_fd.rs` holds the table row by row). The reactor cuts a stream link's completions by its length prefixes and hands a datagram link's up one datagram per frame, upstream's two ring reads (`io/zenoh-transport/src/unicast/universal/link.rs` @ `r.setup_fragmented_read(link.link.get_fd()?, ring_cb)` and `io/zenoh-transport/src/unicast/universal/link.rs` @ `r.setup_read(link.link.get_fd()?, ring_cb)`); an unconnected UDP socket stays off the ring on both sides. ARRIVED in 1.10.0 and was judged UNANSWERED at R2230 on the belief that wz had no io_uring path and that `uring.rs` shared only a name with it; both were wrong, and the module headers that said no link selects it were stale too. It adds no link scheme and moves no byte on the wire, so it is a row and not an exclusion on this table's own precedent: `stats` and `tracing-instrument` are rows though neither touches the wire, while every PINNED_NON_CAPABILITY entry is a VISIBILITY toggle",
    ),
];

/// The rows whose wz feature answers part of the upstream capability, and what is owed.
pub const PARTIAL: [(&str, &str); 0] = [];

/// The shape a note must have to hand a row's residue to the register.
const DEBT_CITATION: &str = "open-debt item ";

/// What `--upstream` is told: that arm reads a machine's provisioned upstream.
const UPSTREAM_SERVED_BY: &str = "--upstream is served by scripts/lib/upstream_feature_census.py";

const CLI: Cli = Cli::new(&[
    Arg::flag(&["--upstream"], "upstream")
        .help("also compare the table against a pinned zenoh source tree"),
    Arg::flag(&["--selftest"], "selftest")
        .help("drive both directions of the upstream arm against fixtures"),
])
.description("upstream zenoh capability census");

static GITMODULES_BLOCK: LazyLock<Re> = LazyLock::new(|| Re::new(r"^\[submodule ", pyre::M));
static SUBMODULE_PATH: LazyLock<Re> = LazyLock::new(|| Re::new(r"path\s*=\s*(\S+)", pyre::NONE));
static SUBMODULE_URL: LazyLock<Re> = LazyLock::new(|| Re::new(r"url\s*=\s*(\S+)", pyre::NONE));
static PIN_GET: LazyLock<Re> = LazyLock::new(|| Re::new(r"\$\(pin_get (\w+)\)", pyre::NONE));
static PIN_FILE: LazyLock<Re> =
    LazyLock::new(|| Re::new(r#"^PIN_FILE=.*?/([\w.-]+\.pin)""#, pyre::M));
static SHELL_DEFAULT: LazyLock<Re> =
    LazyLock::new(|| Re::new(r#"(\w+)="\$\{\1:-([^}"]+)\}""#, pyre::NONE));
static YAML_DEFAULT: LazyLock<Re> =
    LazyLock::new(|| Re::new(r"^\s*(\w+):\s*([0-9a-zA-Z._-]+)\s*$", pyre::M));
static GIT_CLONE: LazyLock<Re> = LazyLock::new(|| Re::new(r"git\s+clone[^\n]*", pyre::NONE));
static CLONE_URL: LazyLock<Re> = LazyLock::new(|| Re::new(r"(?:https://|git@)\S+", pyre::NONE));
static BRANCH: LazyLock<Re> =
    LazyLock::new(|| Re::new(r#"--branch\s+"?\$\{?(\w+)\}?"?"#, pyre::NONE));
static CHECKOUT: LazyLock<Re> =
    LazyLock::new(|| Re::new(r#"checkout\s+"?\$\{?(\w+)\}?"?"#, pyre::NONE));
static MANIFEST_VERSION: LazyLock<Re> =
    LazyLock::new(|| Re::new(r#"^version\s*=\s*"([^"]+)""#, pyre::M));

/// The features every workspace member declares, by name: the numerator's anchors. An error is
/// the INPUT fault the script raises (exit 2).
pub fn workspace_features(corpus: &Corpus, root: &Path) -> Result<BTreeSet<String>, String> {
    let manifest = root.join(WORKSPACE_MANIFEST).display().to_string();
    let args = [
        "--format-version=1",
        "--no-deps",
        "--manifest-path",
        manifest.as_str(),
    ];
    let run = corpus
        .cargo_metadata("", &args)
        .map_err(|_| "cargo is not on PATH".to_string())?;
    if run.code != Some(0) {
        let stderr = py::strip(&run.stderr);
        return Err(format!(
            "`cargo metadata --manifest-path {manifest}` failed (rc={}): {}",
            run.code.unwrap_or(-1),
            if stderr.is_empty() {
                "<no stderr>"
            } else {
                stderr
            }
        ));
    }
    let md = run.json().map_err(|e| {
        format!("`cargo metadata --manifest-path {manifest}` printed no JSON ({e})")
    })?;
    let mut owners = BTreeSet::new();
    for pkg in md
        .get("packages")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
    {
        if let Some(features) = pkg.get("features").and_then(Value::as_object) {
            owners.extend(features.keys().cloned());
        }
    }
    if owners.is_empty() {
        return Err("the workspace declares NO cargo features -- a population of zero would report green about nothing".to_string());
    }
    Ok(owners)
}

/// Is the table well formed, and does every anchor it names exist in wz? The failures, and the
/// breakdown printed to `out` unless `quiet`.
pub fn shape_arm<'a>(
    owners: &BTreeSet<String>,
    answers: &[Answer<'a>],
    partial: &[(&str, &str)],
    quiet: bool,
    out: &mut Report,
) -> Vec<String> {
    let mut failures = Vec::new();
    if answers.is_empty() {
        failures.push(
            "ANSWERS is empty -- a census with no population reports green about nothing"
                .to_string(),
        );
    }
    let mut seen: BTreeMap<&str, usize> = BTreeMap::new();
    for &(upstream, wz, note) in answers {
        *seen.entry(upstream).or_default() += 1;
        match wz {
            None if !note.contains(DEBT_CITATION) => failures.push(format!(
                "`{upstream}` is UNANSWERED and its note cites no register item -- a gap with no owner is a gap nobody is carrying. Write `{DEBT_CITATION}<n>` into the note"
            )),
            Some(wz) if !owners.contains(wz) => failures.push(format!(
                "`{upstream}` is answered by wz feature `{wz}`, which NO workspace member declares -- the anchor was renamed or removed and this row now points at nothing"
            )),
            _ => {}
        }
    }
    for (upstream, n) in &seen {
        if *n > 1 {
            failures.push(format!(
                "`{upstream}` carries {n} rows -- two answers to one question"
            ));
        }
    }
    let overlap: Vec<&str> = seen
        .keys()
        .copied()
        .filter(|name| PINNED_NON_CAPABILITY.iter().any(|(p, _)| p == name))
        .collect();
    if !overlap.is_empty() {
        failures.push(format!(
            "judged as BOTH a capability and a non-capability: {} -- an excluded feature that also carries a row is two verdicts",
            py_str_list(&overlap)
        ));
    }
    let mut owed_sorted: Vec<&(&str, &str)> = partial.iter().collect();
    owed_sorted.sort();
    for &&(upstream, owed) in &owed_sorted {
        match answers.iter().rev().find(|row| row.0 == upstream) {
            None => failures.push(format!(
                "`{upstream}` is marked PARTIAL but no row judges it -- the mark outlived its row"
            )),
            Some((_, None, _)) => failures.push(format!(
                "`{upstream}` is marked PARTIAL but is UNANSWERED: a partial answer names the wz feature that gives the part, and a row with none is the other verdict"
            )),
            Some(_) => {}
        }
        if !owed.contains(DEBT_CITATION) {
            failures.push(format!(
                "`{upstream}` is PARTIAL and says what is not there without citing the register item that owns it -- a known gap with no owner. Write `{DEBT_CITATION}<n>` into it"
            ));
        }
    }
    let is_partial = |name: &str| partial.iter().any(|(p, _)| *p == name);
    let answered: Vec<&Answer> = answers.iter().filter(|r| r.1.is_some()).collect();
    if answered.is_empty() {
        failures.push("no row is ANSWERED -- the numerator emptied".to_string());
    }
    let unanswered: Vec<&Answer> = answers.iter().filter(|r| r.1.is_none()).collect();
    let partly: Vec<&&Answer> = answered.iter().filter(|r| is_partial(r.0)).collect();
    let in_full = answered.len() - partly.len();
    if quiet {
        return failures;
    }
    out.out(format!(
        "  upstream-feature-census: {} upstream capability feature(s) judged -- {in_full} answered by a wz feature, {} PARTIAL (a wz feature answers a named part), {} UNANSWERED",
        answers.len(),
        partly.len(),
        unanswered.len()
    ));
    let width = answers
        .iter()
        .map(|r| r.0.chars().count())
        .max()
        .unwrap_or(4);
    let pad = " ".repeat(width);
    for &(upstream, wz, note) in answers {
        let anchor = wz.filter(|w| !w.is_empty()).unwrap_or("-- none --");
        out.out(format!("    {upstream:<width$}  {anchor}"));
        out.out(format!("    {pad}    {note}"));
        if let Some((_, owed)) = partial.iter().find(|(p, _)| *p == upstream) {
            out.out(format!("    {pad}    PARTIAL: {owed}"));
        }
    }
    if !partly.is_empty() {
        let names: Vec<&str> = partly.iter().map(|r| r.0).collect();
        out.out(format!("    -- PARTIAL by name: {}", names.join(", ")));
    }
    if !unanswered.is_empty() {
        let names: Vec<&str> = unanswered.iter().map(|r| r.0).collect();
        out.out(format!("    -- UNANSWERED by name: {}", names.join(", ")));
    }
    failures
}

/// A tracked file's text as `read_text(errors="replace")` gives it; none when it is no file.
fn replaced(corpus: &Corpus, path: &str) -> Option<String> {
    match corpus.read(path) {
        Ok(Some(bytes)) => Some(py::universal_newlines(&String::from_utf8_lossy(bytes))),
        _ => None,
    }
}

/// `value` with a `$(pin_get KEY)` default resolved through the pin file the script names. An
/// error is a pin file that is not UTF-8, which the deriver cannot read.
fn pin_file_value(corpus: &Corpus, script: &str, text: &str, value: &str) -> Result<String, ()> {
    let (Some(got), Some(named)) = (PIN_GET.fullmatch(value), PIN_FILE.search(text)) else {
        return Ok(value.to_string());
    };
    let path = py::join(&py::dirname(script), named.g(1));
    let Some(bytes) = corpus.read(&path).ok().flatten() else {
        return Ok(value.to_string());
    };
    let pin_text = std::str::from_utf8(bytes).map_err(|_| ())?;
    let pin_text = py::universal_newlines(pin_text);
    let prefix = format!("{}=", got.g(1));
    for line in py::splitlines(&pin_text) {
        if let Some(rest) = line.strip_prefix(&prefix) {
            if !rest.is_empty() {
                return Ok(rest.to_string());
            }
        }
    }
    Ok(value.to_string())
}

/// `url -> pinned ref` from a `git clone` whose ref is a shell or YAML variable, or a pin file's
/// tag archive, over `paths` in their order (a later answer for one URL replaces an earlier).
pub fn script_pins(corpus: &Corpus, paths: &[&str]) -> Result<BTreeMap<String, String>, ()> {
    let mut pins = BTreeMap::new();
    for path in paths {
        if !UPSTREAM_SOURCES.iter().any(|s| path.starts_with(s)) || *path == ".gitmodules" {
            continue;
        }
        let Some(text) = replaced(corpus, path) else {
            continue;
        };
        if path.ends_with(".pin") {
            pins.extend(pin_file_sources(&text));
            continue;
        }
        let joined = text.replace("\\\n", " ");
        let mut defaults: Vec<(String, String)> = Vec::new();
        let mut put = |key: &str, value: &str| match defaults.iter_mut().find(|(k, _)| k == key) {
            Some(slot) => slot.1 = value.to_string(),
            None => defaults.push((key.to_string(), value.to_string())),
        };
        for m in SHELL_DEFAULT.finditer(&joined) {
            put(m.g(1), m.g(2));
        }
        for m in YAML_DEFAULT.finditer(&joined) {
            put(m.g(1), m.g(2));
        }
        let mut resolved: BTreeMap<String, String> = BTreeMap::new();
        for (key, value) in &defaults {
            resolved.insert(key.clone(), pin_file_value(corpus, path, &joined, value)?);
        }
        for clone in GIT_CLONE.findall(&joined) {
            let urls = CLONE_URL.findall(&clone);
            let Some(first) = urls.first() else {
                continue;
            };
            let url = py::strip_chars(first, "\"' \\").trim_end_matches('/');
            let names: Vec<String> = match BRANCH.search(&clone) {
                Some(branch) => vec![branch.g(1).to_string()],
                None => {
                    let after = joined.split_once(clone.as_str()).map_or("", |(_, a)| a);
                    let after: String = after.chars().take(400).collect();
                    CHECKOUT.findall(&after)
                }
            };
            if let Some(value) = names.iter().find_map(|name| resolved.get(name)) {
                pins.insert(url.to_string(), value.clone());
            }
        }
    }
    Ok(pins)
}

/// Why the zenoh pin cannot be read: the deriver failed (none), or a submodule at the zenoh URL
/// asks for `git describe`, which the corpus does not give.
enum Unread {
    Deriver,
    Describe(String),
}

/// What this tree pins zenoh at, from the deriver: the script pins over the submodule pins.
fn pinned_upstream(corpus: &Corpus) -> Result<Option<String>, Unread> {
    let gitmodules = replaced(corpus, ".gitmodules").ok_or(Unread::Deriver)?;
    let starts: Vec<(usize, usize)> = GITMODULES_BLOCK
        .finditer(&gitmodules)
        .iter()
        .map(|m| (m.start(), m.end()))
        .collect();
    let mut described: Option<String> = None;
    for (k, &(_, end)) in starts.iter().enumerate() {
        let stop = starts.get(k + 1).map_or(gitmodules.len(), |s| s.0);
        let block = &gitmodules[end..stop];
        let (Some(path), Some(url)) = (SUBMODULE_PATH.search(block), SUBMODULE_URL.search(block))
        else {
            continue;
        };
        if url.g(1).trim_end_matches('/') == UPSTREAM_URL {
            described = Some(path.g(1).to_string());
        }
    }
    let paths: Vec<&str> = corpus.entries().keys().map(String::as_str).collect();
    let pins = script_pins(corpus, &paths).map_err(|()| Unread::Deriver)?;
    match (pins.get(UPSTREAM_URL), described) {
        (Some(pin), _) => Ok(Some(pin.clone())),
        (None, Some(path)) => Err(Unread::Describe(path)),
        (None, None) => Ok(None),
    }
}

/// Is the constant this table is graded at still the tree's pin?
pub fn pin_arm(corpus: &Corpus) -> Vec<String> {
    let pinned = match pinned_upstream(corpus) {
        Ok(pinned) => pinned,
        Err(Unread::Describe(path)) => {
            return vec![format!(
                "the submodule {path} is the pin of {UPSTREAM_URL}, and its `git describe --tags` is no view this port reads"
            )]
        }
        Err(Unread::Deriver) => None,
    };
    match pinned {
        None => vec![format!(
            "the pin deriver could not name {UPSTREAM_URL}, so UPSTREAM_VERSION ({UPSTREAM_VERSION}) is compared against nothing. A binding whose other end cannot be read is not a binding"
        )],
        Some(pin) if pin != UPSTREAM_VERSION => vec![format!(
            "this table is graded at {UPSTREAM_VERSION} and the tree pins {pin}. Move UPSTREAM_VERSION in a round that RE-JUDGES the rows -- a surface carried across a pin bump is one nobody re-read"
        )],
        Some(_) => Vec::new(),
    }
}

/// The upstream `zenoh` package of a `cargo metadata` answer, shape-checked; an error is the
/// INPUT fault, naming `source`.
pub fn package_of<'m>(md: &'m Value, source: &str) -> Result<&'m Value, String> {
    let Some(packages) = md.get("packages").and_then(Value::as_array) else {
        return Err(format!(
            "{source} carries no `packages` array -- it parsed as JSON but is not `cargo metadata` output. Re-provision it with `bash scripts/build-zenohd.sh`"
        ));
    };
    let pkgs: Vec<&Value> = packages
        .iter()
        .filter(|p| p.get("name").and_then(Value::as_str) == Some(UPSTREAM_PACKAGE))
        .collect();
    if pkgs.len() != 1 {
        return Err(format!(
            "expected exactly one `{UPSTREAM_PACKAGE}` package in {source}, found {}",
            pkgs.len()
        ));
    }
    Ok(pkgs[0])
}

/// Upstream's features split into capabilities and derived non-capabilities (with why).
fn classify_upstream(pkg: &Value) -> (BTreeSet<String>, BTreeMap<String, String>) {
    let empty = Map::new();
    let features = pkg
        .get("features")
        .and_then(Value::as_object)
        .unwrap_or(&empty);
    let optional: BTreeSet<&str> = pkg
        .get("dependencies")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter(|d| d.get("optional").is_some_and(truthy))
        .filter_map(|d| d.get("name").and_then(Value::as_str))
        .collect();
    let mut derived: BTreeMap<String, String> = BTreeMap::new();
    for (name, body) in features {
        if name == "default" {
            derived.insert(
                name.clone(),
                "derived: cargo's `default` aggregate".to_string(),
            );
        } else if optional.contains(name.as_str()) && *body == json!([format!("dep:{name}")]) {
            derived.insert(
                name.clone(),
                format!("derived: cargo's implicit feature for the optional dependency `{name}`"),
            );
        }
    }
    for (name, why) in PINNED_NON_CAPABILITY {
        if features.contains_key(name) {
            derived.insert(name.to_string(), format!("pinned: {why}"));
        }
    }
    let capabilities = features
        .keys()
        .filter(|name| !derived.contains_key(*name))
        .cloned()
        .collect();
    (capabilities, derived)
}

/// Python's truth of a JSON value.
fn truthy(value: &Value) -> bool {
    match value {
        Value::Null => false,
        Value::Bool(b) => *b,
        Value::Number(n) => n.as_f64().is_some_and(|f| f != 0.0),
        Value::String(s) => !s.is_empty(),
        Value::Array(a) => !a.is_empty(),
        Value::Object(o) => !o.is_empty(),
    }
}

/// Python's `str()` of a JSON value read as `json.loads` reads it.
fn py_text(value: Option<&Value>) -> String {
    match value {
        Some(Value::String(s)) => s.clone(),
        Some(other) => py::py_str(Some(&py::J::from_serde(other))),
        None => "None".to_string(),
    }
}

/// Does the pinned surface still equal what upstream declares? The breakdown is printed to
/// `out` unless the version is not the pin.
pub fn upstream_arm(rows: &[Answer], pkg: &Value, out: &mut Report) -> Vec<String> {
    let mut failures = Vec::new();
    let version = py_text(pkg.get("version"));
    if pkg.get("version").and_then(Value::as_str) != Some(UPSTREAM_VERSION) {
        failures.push(format!(
            "the zenoh source tree is version {version}, not the pinned {UPSTREAM_VERSION} -- grading a surface against a different upstream is not the measurement this table records. Move UPSTREAM_VERSION in a round that RE-JUDGES the rows"
        ));
        return failures;
    }
    let (capabilities, derived) = classify_upstream(pkg);
    let judged: BTreeSet<&str> = rows.iter().map(|r| r.0).collect();
    for name in capabilities.iter().filter(|c| !judged.contains(c.as_str())) {
        failures.push(format!(
            "upstream declares capability feature `{name}`, which no row and no exclusion names -- a capability arrived UNJUDGED. Answer it with a wz feature, or record it UNANSWERED with the register item that owns it"
        ));
    }
    for name in judged.iter().filter(|j| !capabilities.contains(**j)) {
        let why = match derived.get(*name) {
            Some(why) => format!("no longer treats as a capability ({why})"),
            None => "no longer declares".to_string(),
        };
        failures.push(format!(
            "a row names `{name}`, which upstream {why} -- the table has outlived its subject"
        ));
    }
    let empty = Map::new();
    let features = pkg
        .get("features")
        .and_then(Value::as_object)
        .unwrap_or(&empty);
    let mut gone: Vec<&str> = PINNED_NON_CAPABILITY
        .iter()
        .map(|(name, _)| *name)
        .filter(|name| !features.contains_key(*name))
        .collect();
    gone.sort();
    for name in gone {
        failures.push(format!(
            "PINNED_NON_CAPABILITY names `{name}`, which upstream no longer declares -- an exclusion for a feature that is gone is as stale as a missing row"
        ));
    }
    out.out(format!(
        "  upstream-feature-census: upstream {UPSTREAM_PACKAGE} {version} declares {} feature(s); {} are capabilities, {} are not",
        features.len(),
        capabilities.len(),
        derived.len()
    ));
    for (name, why) in &derived {
        out.out(format!("    not a capability: {name} -- {why}"));
    }
    failures
}

/// `upstream_switch_map.rows_of`: the declaration's switch rows for `original`, as
/// `(switch, class, anchor)`.
fn rows_of<'d>(decl: &'d Value, original: &str) -> Vec<(&'d str, &'d str, Option<&'d str>)> {
    decl.get("switches")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter(|r| r.get("original").and_then(Value::as_str) == Some(original))
        .map(|r| {
            (
                r.get("switch").and_then(Value::as_str).unwrap_or(""),
                r.get("class").and_then(Value::as_str).unwrap_or(""),
                r.get("anchor").and_then(Value::as_str),
            )
        })
        .collect()
}

/// `upstream_switch_map.zenoh_c_expected`: the capabilities a zenoh-c `maps` row reaches, to
/// whether that feature is in the default set.
fn zenoh_c_expected(
    decl: &Value,
    rows: &[(&str, &str, Option<&str>)],
    default_features: &BTreeSet<String>,
) -> BTreeMap<String, bool> {
    let mut out = BTreeMap::new();
    for &(switch, class, anchor) in rows {
        let Some(cap_id) = anchor
            .filter(|_| class == "maps")
            .and_then(|a| a.strip_prefix("wz-capi-c/"))
        else {
            continue;
        };
        if decl.get("caps").and_then(|c| c.get(cap_id)).is_some() {
            out.insert(cap_id.to_string(), default_features.contains(switch));
        }
    }
    out
}

/// `wz_config.upstream_default`: whether `family`'s own default build has the capability.
fn upstream_default(cap: &Value, family: &str) -> Option<bool> {
    let names = |key: &str| {
        cap.get(key)
            .and_then(Value::as_array)
            .is_some_and(|list| list.iter().any(|f| f.as_str() == Some(family)))
    };
    if names("upstream_on") {
        Some(true)
    } else if names("upstream_off") {
        Some(false)
    } else {
        None
    }
}

/// `upstream_switch_map.upstream_default_arm`.
fn upstream_default_arm(
    original: &str,
    decl: &Value,
    expected: &BTreeMap<String, bool>,
) -> Vec<String> {
    let on_off = |b: bool| if b { "on" } else { "off" };
    let mut failures = Vec::new();
    for (cap_id, want) in expected {
        let cap = decl
            .get("caps")
            .and_then(|c| c.get(cap_id))
            .unwrap_or(&Value::Null);
        match upstream_default(cap, original) {
            None => failures.push(format!(
                "capability `{cap_id}` states no default for {original}, whose default build has it {}",
                on_off(*want)
            )),
            Some(got) if got != *want => failures.push(format!(
                "capability `{cap_id}` is declared {} in {original}'s default build, and the pinned source has it {}",
                on_off(got),
                on_off(*want)
            )),
            Some(_) => {}
        }
    }
    failures
}

/// Does each capability's declared default for the `zenoh` original equal what zenoh's own
/// default features have?
fn zenoh_defaults_arm(
    default_features: &BTreeSet<String>,
    decl: &Value,
    out: &mut Report,
) -> Vec<String> {
    let expected = zenoh_c_expected(decl, &rows_of(decl, "zenoh-c"), default_features);
    let failures = upstream_default_arm("zenoh", decl, &expected);
    out.out(format!(
        "    zenoh defaults: {} capability default(s) held to zenoh's `default` features",
        expected.len()
    ));
    failures
}

/// Whether the manifest at `path` belongs to a tree at version `want`: its own `version`, or its
/// workspace's two directories up.
fn manifest_declares(path: &str, want: &str, read: &dyn Fn(&str) -> Option<String>) -> bool {
    let workspace = py::join(&py::dirname(&py::dirname(path)), "Cargo.toml");
    for candidate in [path.to_string(), workspace] {
        let Some(text) = read(&candidate) else {
            continue;
        };
        if let Some(m) = MANIFEST_VERSION.search(&text) {
            return m.g(1) == want;
        }
    }
    false
}

/// The anchor the census reads: the first present one that IS the pin, else the first present.
pub fn pick_anchor<'t>(
    tried: &'t [(&'t str, String)],
    want: &str,
    read: &dyn Fn(&str) -> Option<String>,
) -> Option<&'t (&'t str, String)> {
    let present: Vec<&(&str, String)> = tried.iter().filter(|(_, p)| read(p).is_some()).collect();
    present
        .iter()
        .copied()
        .find(|(kind, path)| *kind == "metadata" || manifest_declares(path, want, read))
        .or_else(|| present.first().copied())
}

/// The default mode: the shape arm and the pin arm, the upstream arm deferred.
pub fn census(corpus: &Corpus, root: &Path) -> Report {
    let mut report = Report::default();
    let owners = match workspace_features(corpus, root) {
        Ok(owners) => owners,
        Err(e) => {
            report.err(format!("  upstream-feature-census: INPUT -- {e}"));
            report.code = 2;
            return report;
        }
    };
    let mut failures = shape_arm(&owners, &ANSWERS, &PARTIAL, false, &mut report);
    failures.extend(pin_arm(corpus));
    report.out("    -- upstream arm DEFERRED: run with --upstream where a pinned zenoh source tree is (Layer Z). Without it, a capability upstream GREW cannot be seen from here.");
    if !failures.is_empty() {
        for f in &failures {
            report.err(format!("  upstream-feature-census: FAIL -- {f}"));
        }
        report.code = 1;
    }
    report
}

/// A `cargo metadata` answer of one `zenoh` package with `features`.
fn metadata(features: &Map<String, Value>, version: &str) -> Value {
    json!({"packages": [{
        "name": UPSTREAM_PACKAGE,
        "version": version,
        "features": features,
        "dependencies": [{"name": "zenoh-shm", "optional": true}],
    }]})
}

fn pass_fail(ok: bool) -> &'static str {
    if ok {
        "pass"
    } else {
        "FAIL"
    }
}

/// The script's `--selftest`: both directions of the upstream arm, the shape arm's PARTIAL
/// rules, the anchor choice, the unusable denominators and the zenoh defaults arm.
pub fn selftest() -> Report {
    let mut report = Report::default();
    let judged: Vec<&str> = ANSWERS.iter().map(|r| r.0).collect();
    let mut faithful = Map::new();
    for name in &judged {
        faithful.insert(name.to_string(), json!([]));
    }
    faithful.insert("default".to_string(), json!(judged[..2]));
    faithful.insert("zenoh-shm".to_string(), json!(["dep:zenoh-shm"]));
    for (name, _) in PINNED_NON_CAPABILITY {
        faithful.insert(name.to_string(), json!([]));
    }
    let with = |key: &str, value: Value| {
        let mut m = faithful.clone();
        m.insert(key.to_string(), value);
        m
    };
    let without = |key: &str| {
        let mut m = faithful.clone();
        m.shift_remove(key);
        m
    };
    let cases: Vec<(&str, Value, bool)> = vec![
        (
            "a faithful surface passes",
            metadata(&faithful, UPSTREAM_VERSION),
            true,
        ),
        (
            "a capability upstream GREW is unjudged",
            metadata(&with("transport_zzz_new", json!([])), UPSTREAM_VERSION),
            false,
        ),
        (
            "a row whose feature upstream DROPPED is stale",
            metadata(&without(judged[0]), UPSTREAM_VERSION),
            false,
        ),
        (
            "an exclusion upstream DROPPED is stale",
            metadata(&without(PINNED_NON_CAPABILITY[0].0), UPSTREAM_VERSION),
            false,
        ),
        (
            "a different upstream VERSION is refused",
            metadata(&faithful, "9.9.9"),
            false,
        ),
        (
            "an optional-dep feature that does MORE than enable the dep is a capability",
            metadata(
                &with("zenoh-shm", json!(["dep:zenoh-shm", judged[0]])),
                UPSTREAM_VERSION,
            ),
            false,
        ),
    ];
    let source = "the injected WZ_UPSTREAM_FEATURE_METADATA fixture";
    let mut passed = 0;
    for (label, md, want_ok) in &cases {
        let pkg = match package_of(md, source) {
            Ok(pkg) => pkg,
            Err(e) => {
                report.err(format!("  selftest FAIL [{label}]: input error {e}"));
                report.code = 1;
                return report;
            }
        };
        let failures = upstream_arm(&ANSWERS, pkg, &mut report);
        let got_ok = failures.is_empty();
        if got_ok != *want_ok {
            report.err(format!(
                "  selftest FAIL [{label}]: expected {}, got {} {}",
                pass_fail(*want_ok),
                pass_fail(got_ok),
                py_str_list(&failures)
            ));
            report.code = 1;
            return report;
        }
        passed += 1;
    }

    let shape_owners: BTreeSet<String> = ["wz-a", "wz-c"].map(String::from).into();
    let shape_answers: [Answer; 3] = [
        ("a", Some("wz-a"), "answered"),
        ("b", None, "UNANSWERED -- open-debt item 1: nothing"),
        ("c", Some("wz-c"), "answered in part"),
    ];
    let unowned: Vec<Answer> = std::iter::once(("b", None, "UNANSWERED -- nobody owns this"))
        .chain(shape_answers[2..].iter().copied())
        .collect();
    let gone: Vec<Answer> = std::iter::once(("a", Some("wz-gone"), "answered"))
        .chain(shape_answers[1..].iter().copied())
        .collect();
    let owed = "open-debt item 2 owns the rest";
    /// A case's name, the answers, the owed reasons by feature and whether it must pass.
    type ShapeCase<'a> = (&'a str, &'a [Answer<'a>], Vec<(&'a str, &'a str)>, bool);
    let shape_cases: [ShapeCase<'_>; 6] = [
        (
            "a PARTIAL row that names its feature and its owner passes",
            &shape_answers,
            vec![("c", owed)],
            true,
        ),
        (
            "a PARTIAL mark on an UNANSWERED row is refused",
            &shape_answers,
            vec![("b", owed)],
            false,
        ),
        (
            "a PARTIAL mark on a feature no row judges is refused",
            &shape_answers,
            vec![("zzz", owed)],
            false,
        ),
        (
            "a PARTIAL row that cites no register item is refused",
            &shape_answers,
            vec![("c", "the rest is missing")],
            false,
        ),
        (
            "an UNANSWERED row that cites no register item is refused",
            &unowned,
            vec![],
            false,
        ),
        (
            "an answered row whose feature no member declares is refused",
            &gone,
            vec![],
            false,
        ),
    ];
    for (label, table, partial, want_ok) in &shape_cases {
        let failures = shape_arm(&shape_owners, table, partial, true, &mut report);
        if failures.is_empty() != *want_ok {
            report.err(format!(
                "  selftest FAIL [{label}]: expected {}, got {} {}",
                pass_fail(*want_ok),
                pass_fail(failures.is_empty()),
                py_str_list(&failures)
            ));
            report.code = 1;
            return report;
        }
        passed += 1;
    }

    let disk: BTreeMap<&str, &str> = [
        (
            "old/zenoh/Cargo.toml",
            "[package]\nversion = { workspace = true }\n",
        ),
        (
            "old/Cargo.toml",
            "[workspace.package]\nversion = \"9.9.1\"\n",
        ),
        (
            "new/zenoh/Cargo.toml",
            "[package]\nversion = { workspace = true }\n",
        ),
        (
            "new/Cargo.toml",
            "[workspace.package]\nversion = \"9.9.2\"\n",
        ),
        ("zenoh-cargo-metadata.json", "{}"),
    ]
    .into();
    let read = |path: &str| disk.get(path).map(|t| t.to_string());
    let old = ("manifest", "old/zenoh/Cargo.toml".to_string());
    let new = ("manifest", "new/zenoh/Cargo.toml".to_string());
    let meta = ("metadata", "zenoh-cargo-metadata.json".to_string());
    /// A case's name, the candidate trees in order and the one that must be chosen.
    type AnchorCase<'a> = (&'a str, Vec<(&'a str, String)>, Option<(&'a str, String)>);
    let anchor_cases: [AnchorCase<'_>; 4] = [
        (
            "the pin is chosen over an older tree listed before it",
            vec![old.clone(), new.clone()],
            Some(new.clone()),
        ),
        (
            "the only tree present is returned even when it is not the pin",
            vec![old.clone()],
            Some(old.clone()),
        ),
        (
            "nothing present answers none",
            vec![("manifest", "gone/Cargo.toml".to_string())],
            None,
        ),
        (
            "a recorded metadata answer listed first is kept",
            vec![meta.clone(), new.clone()],
            Some(meta.clone()),
        ),
    ];
    for (label, tried, want) in &anchor_cases {
        if pick_anchor(tried, "9.9.2", &read) != want.as_ref() {
            report.err(format!("  selftest FAIL [{label}]"));
            report.code = 1;
            return report;
        }
        passed += 1;
    }

    let unusable: [(&str, &str); 3] = [
        ("an empty file", ""),
        (
            "JSON that is not `cargo metadata`",
            r#"{"not_packages": 1}"#,
        ),
        ("a `packages` that is not an array", r#"{"packages": {}}"#),
    ];
    let mut input_faults = 0;
    for (label, text) in unusable {
        let refused = match py::json_loads(text.as_bytes()) {
            Err(_) => true,
            Ok(md) => package_of(&md, source).is_err(),
        };
        if !refused {
            report.err(format!(
                "  selftest FAIL [{label}]: ACCEPTED as a denominator"
            ));
            report.code = 1;
            return report;
        }
        input_faults += 1;
    }

    let decl = json!({
        "caps": {"transport_tls": {"id": "transport_tls", "upstream_on": ["zenoh"]}},
        "switches": [{"original": "zenoh-c", "switch": "transport_tls", "class": "maps",
                      "anchor": "wz-capi-c/transport_tls", "note": "x"}],
    });
    let on: BTreeSet<String> = ["transport_tls".to_string()].into();
    if !zenoh_defaults_arm(&on, &decl, &mut report).is_empty()
        || zenoh_defaults_arm(&BTreeSet::new(), &decl, &mut report).is_empty()
    {
        report.err("  selftest FAIL [zenoh's defaults held to the declaration]");
        report.code = 1;
        return report;
    }

    report.out(format!(
        "  upstream-feature-census: selftest {passed}/{} comparison case(s) + {input_faults}/{} unusable-denominator case(s) pass",
        cases.len() + shape_cases.len() + anchor_cases.len(),
        unusable.len()
    ));
    report
}

/// The gate.
pub struct UpstreamFeatureCensus;

/// The gate, as the registry finds it.
pub const GATE: &dyn Gate = &UpstreamFeatureCensus;

impl Gate for UpstreamFeatureCensus {
    fn origin(&self) -> Origin {
        Origin::Script("scripts/lib/upstream_feature_census.py")
    }

    fn wired(&self) -> bool {
        true
    }

    fn reads(&self) -> Option<Reads> {
        Some(READS)
    }

    fn selftest_reads(&self) -> Option<Reads> {
        Some(SELFTEST_READS)
    }

    /// The upstream arm, which a lane asks for and the port refuses.
    #[cfg(test)]
    fn lane_forms(&self) -> &'static [&'static [&'static str]] {
        &[&["--upstream"]]
    }

    fn check_args(&self) -> &'static [&'static str] {
        &[]
    }

    fn cli(&self) -> Cli {
        CLI
    }

    fn check(&self, cx: &Context) -> Report {
        match cx.corpus() {
            Ok(corpus) => census(corpus, cx.root()),
            Err(e) => {
                let mut report = Report::default();
                report.err(format!("  upstream-feature-census: INPUT -- {e}"));
                report.code = 2;
                report
            }
        }
    }

    fn selftest(&self, _cx: &Context) -> Report {
        selftest()
    }

    fn main(&self, cx: &Context, argv: &[String]) -> Report {
        let prog = prog(self);
        let args = match CLI.parse(prog, argv) {
            Ok(args) => args,
            Err(stop) => return stop.into(),
        };
        if args.flag("selftest") {
            return selftest();
        }
        if args.flag("upstream") {
            let mut report = Report::default();
            report.err(format!("{prog}: error: {UPSTREAM_SERVED_BY}"));
            report.code = 2;
            return report;
        }
        self.check(cx)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_gate_is_wired_so_parity_has_no_script_to_compare() {
        assert!(super::GATE.wired());
        assert_eq!(super::GATE.name(), "upstream_feature_census");
    }

    fn owners() -> BTreeSet<String> {
        ANSWERS
            .iter()
            .filter_map(|r| r.1)
            .map(String::from)
            .collect()
    }

    #[test]
    fn upstream_feature_census_selftest_passes_every_case() {
        let report = selftest();
        assert_eq!(report.code, 0, "{}", report.stderr);
        assert!(report.stdout.ends_with(
            "  upstream-feature-census: selftest 16/16 comparison case(s) + 3/3 unusable-denominator case(s) pass\n"
        ));
        assert_eq!(
            report
                .stdout
                .matches("    zenoh defaults: 1 capability default(s) held to zenoh's `default` features\n")
                .count(),
            2
        );
    }

    #[test]
    fn upstream_feature_census_shape_arm_prints_the_breakdown_of_a_well_formed_table() {
        let mut report = Report::default();
        let failures = shape_arm(&owners(), &ANSWERS, &PARTIAL, false, &mut report);
        assert!(failures.is_empty(), "{failures:?}");
        assert!(report.stdout.starts_with(&format!(
            "  upstream-feature-census: {} upstream capability feature(s) judged -- {} answered by a wz feature, 0 PARTIAL",
            ANSWERS.len(),
            ANSWERS.len()
        )));
        assert!(report
            .stdout
            .contains("\n    auth_pubkey                access-extauth-pubkey\n"));
    }

    #[test]
    fn upstream_feature_census_shape_arm_refuses_an_anchor_no_member_declares() {
        let mut gone = owners();
        gone.remove("transport-link-tcp");
        let failures = shape_arm(&gone, &ANSWERS, &PARTIAL, true, &mut Report::default());
        assert_eq!(
            failures,
            ["`transport_tcp` is answered by wz feature `transport-link-tcp`, which NO workspace member declares -- the anchor was renamed or removed and this row now points at nothing"]
        );
        let twice = [ANSWERS[0], ANSWERS[0], ("internal", Some("x"), "n")];
        let all: BTreeSet<String> = ["access-extauth-pubkey", "x"].map(String::from).into();
        let failures = shape_arm(&all, &twice, &[], true, &mut Report::default());
        assert_eq!(
            failures,
            [
                "`auth_pubkey` carries 2 rows -- two answers to one question",
                "judged as BOTH a capability and a non-capability: ['internal'] -- an excluded feature that also carries a row is two verdicts"
            ]
        );
    }

    #[test]
    fn upstream_feature_census_upstream_arm_names_a_grown_and_a_dropped_feature() {
        let mut features = Map::new();
        for row in &ANSWERS[1..] {
            features.insert(row.0.to_string(), json!([]));
        }
        features.insert("transport_zzz_new".to_string(), json!([]));
        let md = metadata(&features, UPSTREAM_VERSION);
        let pkg = package_of(&md, "f").expect("one zenoh package");
        let mut report = Report::default();
        let failures = upstream_arm(&ANSWERS, pkg, &mut report);
        assert!(failures[0].starts_with("upstream declares capability feature `transport_zzz_new`"));
        assert!(
            failures[1].starts_with("a row names `auth_pubkey`, which upstream no longer declares")
        );
        assert_eq!(failures.len(), 2 + PINNED_NON_CAPABILITY.len());
        assert!(report
            .stdout
            .starts_with("  upstream-feature-census: upstream zenoh 1.10.2 declares 21 feature(s); 21 are capabilities, 0 are not\n"));
    }

    #[test]
    fn upstream_feature_census_derives_the_zenoh_pin_from_a_clone_script() {
        let script = concat!(
            "ZENOH_VERSION=\"${ZENOH_VERSION:-1.10.2}\"\n",
            "git clone --depth 1 --branch \"$ZENOH_VERSION\" \\\n",
            "  https://github.com/eclipse-zenoh/zenoh \"$dir\"\n"
        );
        let corpus = Corpus::in_memory([
            (
                ".gitmodules",
                "[submodule \"vendor/x\"]\n\tpath = vendor/x\n\turl = https://example.org/x\n",
            ),
            ("scripts/build-zenohd.sh", script),
        ]);
        assert!(pin_arm(&corpus).is_empty());
        let moved = Corpus::in_memory([
            (".gitmodules", ""),
            (
                "scripts/build-zenohd.sh",
                &*script.replace("1.10.2", "1.11.0"),
            ),
        ]);
        assert_eq!(
            pin_arm(&moved),
            ["this table is graded at 1.10.2 and the tree pins 1.11.0. Move UPSTREAM_VERSION in a round that RE-JUDGES the rows -- a surface carried across a pin bump is one nobody re-read"]
        );
        let unread = Corpus::in_memory([("scripts/build-zenohd.sh", script)]);
        assert!(pin_arm(&unread)[0].starts_with("the pin deriver could not name"));
    }

    #[test]
    fn upstream_feature_census_resolves_a_pin_get_default_through_its_pin_file() {
        let script = concat!(
            "PIN_FILE=\"$here/zenoh.pin\"\n",
            "V=\"${V:-$(pin_get ZENOH)}\"\n",
            "git clone https://github.com/eclipse-zenoh/zenoh src\n",
            "git -C src checkout \"$V\"\n"
        );
        let corpus = Corpus::in_memory([
            ("scripts/get.sh", script),
            ("scripts/zenoh.pin", "ZENOH=1.10.2\n"),
        ]);
        let pins =
            script_pins(&corpus, &["scripts/get.sh", "scripts/zenoh.pin"]).expect("readable");
        assert_eq!(pins.get(UPSTREAM_URL).map(String::as_str), Some("1.10.2"));
    }

    #[test]
    fn upstream_feature_census_leaves_the_upstream_arm_to_the_script() {
        let cx = Context::new(std::path::PathBuf::from("/nonexistent"));
        let report = GATE.main(&cx, &["--upstream".to_string()]);
        assert_eq!(report.code, 2);
        assert_eq!(
            report.stderr,
            "upstream_feature_census.py: error: --upstream is served by scripts/lib/upstream_feature_census.py\n"
        );
    }
}
