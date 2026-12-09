// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! `tcp-tuning-seam`: a function that produces a TCP socket for a wz link reaches the per-link
//! TCP tuning.
//!
//! The gate Layer C0 of `scripts/run-ci.sh` runs, as `scripts/wz-verify.sh
//! tcp_tuning_seam_gate`. It is the port of the script of the same name, whose output it gave byte
//! for byte; that script is deleted, and the rule is this file's.
//!
//! # The rule
//!
//! A function that produces a TCP socket for a wz link reaches the per-link TCP tuning, as upstream
//! sets `TCP_NODELAY` in each link family's shared constructor
//! (`io/zenoh-links/zenoh-link-tcp/src/unicast.rs` @ `socket.set_nodelay(true)`). A producer, told
//! from a consumer by the discriminator the gate holds, must reach the tuning through a walk rooted
//! at `set_nodelay(`, or carry the per-item opt-out with its reason.
//!
//! # Differences from the script
//!
//! 1. The sources are the tracked files of the crate's `src`, where the script globs the disk:
//!    an untracked file is not read. A `--root` other than the context's is read as a work tree
//!    git lists, as every port with `--root` does.
//! 2. Offsets are bytes. The comment-blanked text (`solo_plane_page_lint::blank_noncode`) keeps
//!    one character for each, so an item's raw window is cut at the raw byte of the same
//!    character.
//! 3. The selftest's fixtures are files of an in-memory list rather than of a scratch directory;
//!    its lines are the script's.
//! 4. A source that cannot be read ends the run with `tcp-tuning-seam: FAIL -- <why>` on stderr,
//!    exit 1, where the script reads it with replacement characters.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::LazyLock;

use wz_corpus::argparse::{Arg, Cli};
use wz_corpus::py;
use wz_corpus::pyre::{self, Re};
use wz_corpus::Corpus;

use crate::gate::{prog, Context, Docstring, Gate, Origin, Reads, Report};
use crate::gates::solo_plane_page_lint::blank_noncode;

/// What a run reads, which a plan keys the run by (PORTING.md, "Wiring a ported gate", 5).
pub const READS: Reads = Reads {
    graph: false,
    paths: &[""],
    env: &[],
    outside: &["the location of the tree", "the tree --root names"],
};

/// What a run of the selftest alone reads (`Gate::selftest_reads`), as its run over this
/// repository traces it.
pub const SELFTEST_READS: Reads = Reads {
    graph: false,
    paths: &[],
    env: &[],
    outside: &[],
};

/// The script's docstring, its `--help` description.
const DOC: Docstring = r#"R2355 (no register item) — a function that PRODUCES a TCP socket for a wz
link must reach the per-link TCP tuning SSOT.

Closes no register item: the defect was found while closing the
`transport-link-ws` ATOM, by reading the upstream link families rather than by
working a register entry, and no entry named it.

THE DEFECT THIS EXISTS FOR, and why no test could have found it.

zenoh sets `TCP_NODELAY` inside each link family's SHARED dial+accept
constructor, so every TCP-backed zenoh link runs with Nagle off in both
directions -- `io/zenoh-links/zenoh-link-tcp/src/unicast.rs` @
`socket.set_nodelay(true)`, `io/zenoh-links/zenoh-link-tls/src/unicast.rs` @
`tcp_stream.set_nodelay(true)`, `io/zenoh-links/zenoh-link-ws/src/unicast.rs` @
`get_stream(&socket).set_nodelay(true)`.

Those are the pin's REPO paths, deliberately, and in the anchored form: this
file is TRACKED, so it sits inside the population the citation gate scans, and
the registry-layout paths written first (`zenoh-link-*-<version>/src/..`) match
none of the pin's top-level roots and so were graded by nothing at all.

wz applied the same tuning at each CALLER of its shared connect primitive
instead. Four production dials reach TCP through
`iface_bind::connect_tcp_bound`; TWO of them took the step (`dial_tcp`,
`dial_tcp_host`) and TWO did not (`dial_ws`, `dial_tls`). The accept half was
uniform, because tcp/ws/tls all accept through `accept_tcp_on`, which did tune
-- so the divergence was DIAL-ONLY and scheme-specific.

Nothing failed. A link with Nagle on carries every byte; it just pays an ack
round-trip on small frames. `cargo test` cannot fail on a socket option nobody
reads, which is this tree's recorded lesson that a missing step needs a gate
rather than a test. The registry entry for `transport-link-ws` did not name it
either -- it named the accept seam, which is who NOTICED, not the population.

THE POPULATION IS DERIVED, NOT LISTED.

A hand-written list of dial seams has exactly the property that failed here:
someone adds the fifth one and forgets. So the scan derives it from the
signatures:

  PRODUCER  = a fn whose RETURN type mentions `TcpStream` and whose parameter
              list does NOT. It makes the socket, so it owns the tuning.
  CONSUMER  = a fn that TAKES a `TcpStream`. It was handed an already-tuned
              socket (`accept_ws`, `accept_tls`, `wire_tcp_stream`), so
              requiring it to tune again would be wrong, not merely noisy.

That discriminator is the whole design. `dial_ws() -> io::Result<WebSocketStream<TcpStream>>`
and `dial_tls() -> io::Result<TlsStream<TcpStream>>` are producers by their own
return types, with no list naming them, which is what makes a sixth family
land here on the day it is written.

REACHABILITY, NOT A NAME LIST -- and this is where the first draft was wrong.

The obvious rule is "a producer must NAME the tuning SSOT in its body", with
`configure_tcp_stream` / `connect_tcp_bound` / `accept_tcp_on` as the accepted
names. That rule PASSES THE DEFECT. `dial_ws` and `dial_tls` both called
`connect_tcp_bound` all along; what did not tune was `connect_tcp_bound`
ITSELF. The break was one link deeper than the leaf, so a gate that stops at
the leaf could never see it -- it would have reported OK on the exact tree this
file exists because of.

So the chain is resolved, and its ROOT is derived from the syscall rather than
declared:

  root      = a fn whose body calls `set_nodelay(`. Nothing names it here; the
              tuning is whatever actually sets the option.
  reaching  = the least fixpoint of "a fn whose body mentions the name of a
              reaching fn". Delegation counts to any depth, so `accept_tcp` ->
              `accept_tcp_on` -> `configure_tcp_stream` -> `set_nodelay`
              resolves, and so would a fifth family added tomorrow.
  offender  = a producer that is not reaching.

Run against this tree BEFORE the fix, that rule names `dial_ws` and `dial_tls`
and nothing else -- the measured population of the defect, arrived at without
either name appearing in this file.

WHAT THIS IS NOT. Resolution is by NAME, not by import path, so two distinct
functions sharing a name would be conflated -- and that error direction is
towards PASSING, which is the wrong way for a gate to be wrong. It is accepted
because the population is one crate's link pipelines, and the floor below
catches the case where the reader stops matching the tree altogether.

Nor does it check every PATH through a body: an arm that called the primitive
and another that called `TcpStream::connect` would satisfy it. That hole is why
the two e2e assertions exist next to it (`ws_e2e.rs` /
`tls_e2e.rs::a_*_link_disables_nagle_on_both_the_dial_and_the_accept_half`),
which read `nodelay()` back off the real socket on both halves. The scan
answers "does this producer reach the tuning at all"; the tests answer "does
the shipped door actually deliver it". Neither subsumes the other, and closing
the defect needed both: the tests prove the two broken schemes are fixed, the
scan is what a seventh scheme trips over.
"#;

/// Where wz's link backends live; every TCP-backed link pipeline is in this one crate.
const CRATE_SRC: &str = "crates/wz-runtime-tokio/src";

/// The socket type whose tuning is at stake.
const TCP: &str = "TcpStream";

/// The root of the reachability walk: the call that sets the option, not a wz function name.
const TUNING_CALL: &str = "set_nodelay(";

/// The per-item opt-out, for a producer that makes a socket no wz link rides.
const EXEMPT: &str = "TCP-TUNING-NOT-A-LINK";

/// Below this the scan read the wrong crate or resolved the wrong root.
const MIN_PRODUCERS: usize = 4;

/// A claim of the opt-out: a comment line that opens with the marker.
static EXEMPT_CLAIM: LazyLock<Re> = LazyLock::new(|| {
    Re::new(
        &format!(r"^\s*(?://[/!]?|\*)\s*{}\b", pyre::escape(EXEMPT)),
        pyre::M,
    )
});
/// `fn NAME(`; the match ends on the parenthesis that opens the parameters.
static FN: LazyLock<Re> = LazyLock::new(|| Re::new(r"\bfn\s+(\w+)\s*\(", pyre::NONE));
/// A call site: an identifier immediately followed by `(`.
static CALL: LazyLock<Re> = LazyLock::new(|| Re::new(r"\b(\w+)\s*\(", pyre::NONE));
static CFG_TEST: LazyLock<Re> = LazyLock::new(|| Re::new(r"#\[cfg\(test\)\]", pyre::NONE));

/// Just past the byte that closes the bracket at `open`, or none.
fn match_close(text: &str, open: usize, opener: u8, closer: u8) -> Option<usize> {
    let mut depth = 0i64;
    for (i, &b) in text.as_bytes().iter().enumerate().skip(open) {
        if b == opener {
            depth += 1;
        } else if b == closer {
            depth -= 1;
            if depth == 0 {
                return Some(i + 1);
            }
        }
    }
    None
}

/// The raw text one item's opt-out marker may live in: the item and the contiguous comment and
/// attribute block directly above it.
fn attribution_window(raw: &str, start: usize, end: usize) -> &str {
    let line_start = |at: usize| raw[..at].rfind('\n').map_or(0, |i| i + 1);
    let mut win = line_start(start);
    while win > 0 {
        let prev_end = win - 1;
        let prev_start = line_start(prev_end);
        let above = py::strip(&raw[prev_start..prev_end]);
        if above.starts_with("//") || above.starts_with("#[") {
            win = prev_start;
            continue;
        }
        break;
    }
    &raw[win..end]
}

/// Byte spans of `#[cfg(test)] mod ... { .. }`, which the scan skips.
fn test_spans(text: &str) -> Vec<(usize, usize)> {
    let mut spans = Vec::new();
    for m in CFG_TEST.finditer(text) {
        let Some(brace) = text[m.end()..].find('{').map(|i| i + m.end()) else {
            continue;
        };
        if !text[m.end()..brace].contains("mod ") {
            continue;
        }
        if let Some(end) = match_close(text, brace, b'{', b'}') {
            spans.push((m.start(), end));
        }
    }
    spans
}

/// One non-test fn of the crate.
struct Func {
    file: String,
    name: String,
    line: usize,
    args: String,
    ret: String,
    body: String,
    scope: String,
}

/// The byte of `raw` that holds the character at byte `at` of `blanked`, which holds one
/// character for each of `raw`'s.
fn raw_offset(blanked: &str, raw: &str, at: usize) -> usize {
    let index = blanked[..at].chars().count();
    raw.char_indices().nth(index).map_or(raw.len(), |(b, _)| b)
}

/// Every non-test fn of the sources, with its parameters, the text before its body and its body.
fn functions(sources: &[(String, String)]) -> Vec<Func> {
    let mut fns = Vec::new();
    for (path, raw) in sources {
        let text = blank_noncode(raw);
        let skip = test_spans(&text);
        for m in FN.finditer(&text) {
            if skip.iter().any(|(lo, hi)| (*lo..*hi).contains(&m.start())) {
                continue;
            }
            let rest = m.end() - 1;
            let Some(args_end) = match_close(&text, rest, b'(', b')') else {
                continue;
            };
            let Some(brace) = text[args_end..].find('{').map(|i| i + args_end) else {
                continue;
            };
            let Some(end) = match_close(&text, brace, b'{', b'}') else {
                continue;
            };
            let raw_start = raw_offset(&text, raw, m.start());
            let raw_end = raw_offset(&text, raw, end);
            fns.push(Func {
                file: path.clone(),
                name: m.g(1).to_string(),
                line: text[..m.start()].matches('\n').count() + 1,
                args: text[rest..args_end].to_string(),
                ret: text[args_end..brace].to_string(),
                body: text[brace..end].to_string(),
                scope: attribution_window(raw, raw_start, raw_end).to_string(),
            });
        }
    }
    fns
}

/// The least fixpoint of "calls a name, defined once, that reaches the tuning".
fn reaching(fns: &[Func]) -> BTreeSet<String> {
    let mut defs: BTreeMap<&str, usize> = BTreeMap::new();
    for f in fns {
        *defs.entry(f.name.as_str()).or_default() += 1;
    }
    let calls: Vec<BTreeSet<&str>> = fns
        .iter()
        .map(|f| {
            CALL.finditer(&f.body)
                .iter()
                .map(|m| m.g(1))
                .filter(|name| defs.get(name) == Some(&1))
                .collect()
        })
        .collect();
    let mut reaching: BTreeSet<String> = fns
        .iter()
        .filter(|f| f.body.contains(TUNING_CALL))
        .map(|f| f.name.clone())
        .collect();
    let mut changed = true;
    while changed {
        changed = false;
        for (f, called) in fns.iter().zip(&calls) {
            if reaching.contains(&f.name) {
                continue;
            }
            if called.iter().any(|name| reaching.contains(*name)) {
                reaching.insert(f.name.clone());
                changed = true;
            }
        }
    }
    reaching
}

/// A producer: where it is and its name.
struct Entry {
    file: String,
    name: String,
    line: usize,
}

/// The producers: offenders, satisfied and exempted.
#[derive(Default)]
struct Producers {
    offenders: Vec<Entry>,
    satisfied: Vec<Entry>,
    exempted: Vec<Entry>,
}

impl Producers {
    fn total(&self) -> usize {
        self.offenders.len() + self.satisfied.len() + self.exempted.len()
    }

    fn counts(&self) -> (usize, usize, usize) {
        (
            self.offenders.len(),
            self.satisfied.len(),
            self.exempted.len(),
        )
    }
}

fn producers(sources: &[(String, String)]) -> Producers {
    let fns = functions(sources);
    let reaching = reaching(&fns);
    let mut out = Producers::default();
    for f in &fns {
        if !f.ret.contains(TCP) || f.args.contains(TCP) {
            continue;
        }
        let entry = Entry {
            file: f.file.clone(),
            name: f.name.clone(),
            line: f.line,
        };
        // Reaching is asked first: a claim of the opt-out never downgrades a producer that tunes.
        if reaching.contains(&f.name) {
            out.satisfied.push(entry);
        } else if EXEMPT_CLAIM.search(&f.scope).is_some() {
            out.exempted.push(entry);
        } else {
            out.offenders.push(entry);
        }
    }
    out
}

/// The crate's tracked sources, in the order of the script's sorted paths.
fn sources(corpus: &Corpus) -> Result<Vec<(String, String)>, String> {
    let prefix = format!("{CRATE_SRC}/");
    let mut found: Vec<(String, String)> = Vec::new();
    for file in corpus.files() {
        let path = file.path();
        if !path.starts_with(&prefix) || !path.ends_with(".rs") {
            continue;
        }
        let text = file.text().map_err(|e| format!("{path}: {e}"))?;
        found.push((path.to_string(), text.to_string()));
    }
    found.sort_by(|a, b| a.0.split('/').cmp(b.0.split('/')));
    Ok(found)
}

fn run(sources: &[(String, String)]) -> Report {
    let found = producers(sources);
    let total = found.total();
    let mut report = Report::default();
    report.out(format!(
        "tcp-tuning-seam: {total} producer(s) in {} file(s) -- {} reach the tuning SSOT, {} exempt, \
         {} do not",
        sources.len(),
        found.satisfied.len(),
        found.exempted.len(),
        found.offenders.len()
    ));
    for e in &found.satisfied {
        report.out(format!("  ok   {}:{}  {}", e.file, e.line, e.name));
    }
    for e in &found.exempted {
        report.out(format!(
            "  skip {}:{}  {}  ({EXEMPT})",
            e.file, e.line, e.name
        ));
    }
    if total < MIN_PRODUCERS {
        report.out(format!(
            "FAIL: only {total} TCP-socket producer(s) found, expected at least {MIN_PRODUCERS}.\n      \
             This scan reports on what it DERIVED; a population that collapsed means the reader \
             stopped matching the tree, not that the tree stopped making sockets."
        ));
        report.code = 1;
        return report;
    }
    if !found.offenders.is_empty() {
        report.out(format!(
            "FAIL: {} function(s) produce a TcpStream for a wz link without reaching the per-link \
             TCP tuning:",
            found.offenders.len()
        ));
        for e in &found.offenders {
            report.out(format!("    - {}:{}  {}", e.file, e.line, e.name));
        }
        report.out(format!(
            "      Route the socket through `iface_bind::connect_tcp_bound` (dial)\n      or \
             `link_pipeline::accept_tcp_on` (accept), which apply\n      \
             `configure_tcp_stream`. zenoh sets TCP_NODELAY in every link\n      family's shared \
             dial+accept constructor; a wz dial that skips\n      it runs with Nagle ON and no \
             test can observe the difference.\n      If the socket genuinely backs no wz link, say \
             so in the body\n      with the `{EXEMPT}` marker."
        ));
        report.code = 1;
        return report;
    }
    report.out("tcp-tuning-seam OK");
    report
}

/// The shape this tree has: a plain fn whose body calls the option setter.
const TUNE: &str =
    "fn configure_tcp_stream(stream: &TcpStream) {\n    let _ = stream.set_nodelay(true);\n}\n";
/// The intermediate link, the one a leaf-only rule cannot see past.
const PRIM_OK: &str = concat!(
    "async fn connect_tcp_bound(addr: SocketAddr) -> io::Result<TcpStream> {\n",
    "    let s = TcpStream::connect(addr).await?;\n",
    "    configure_tcp_stream(&s);\n    Ok(s)\n}\n"
);
const PRIM_BROKEN: &str = concat!(
    "async fn connect_tcp_bound(addr: SocketAddr) -> io::Result<TcpStream> {\n",
    "    TcpStream::connect(addr).await\n}\n"
);

/// (name, source, offenders, satisfied, exempted)
type Case = (&'static str, String, usize, usize, usize);

fn cases() -> Vec<Case> {
    let ok = |rest: &str| format!("{TUNE}{PRIM_OK}{rest}");
    vec![
        (
            "bare producer delegating to a tuning primitive",
            ok(concat!(
                "pub async fn dial_tcp(addr: SocketAddr) -> io::Result<TcpStream> {\n",
                "    connect_tcp_bound(addr).await\n}\n"
            )),
            0,
            2,
            0,
        ),
        (
            "THE R2355 SHAPE: every leaf names the primitive, the primitive does not tune",
            format!(
                "{TUNE}{PRIM_BROKEN}{}",
                concat!(
                    "pub async fn dial_ws(addr: SocketAddr) -> io::Result<WebSocketStream<TcpStream>> {\n",
                    "    let tcp = connect_tcp_bound(addr).await?;\n",
                    "    Ok(client_async(tcp).await?)\n}\n",
                    "pub async fn dial_tcp(addr: SocketAddr) -> io::Result<TcpStream> {\n",
                    "    let s = connect_tcp_bound(addr).await?;\n",
                    "    configure_tcp_stream(&s);\n    Ok(s)\n}\n"
                )
            ),
            2,
            1,
            0,
        ),
        (
            "consumer handed a tuned socket is not a producer",
            ok(concat!(
                "pub async fn accept_ws(tcp: TcpStream) -> io::Result<WebSocketStream<TcpStream>> {\n",
                "    accept_async(tcp).await.map_err(io::Error::other)\n}\n"
            )),
            0,
            1,
            0,
        ),
        (
            "multi-line signature, the shape rustfmt produces",
            ok(concat!(
                "pub async fn dial_tls(\n",
                "    addr: SocketAddr,\n",
                "    config: Arc<ClientConfig>,\n",
                ") -> io::Result<TlsStream<TcpStream>> {\n",
                "    let tcp = connect_tcp_bound(addr).await?;\n",
                "    Ok(TlsStream::Client(tcp))\n}\n"
            )),
            0,
            2,
            0,
        ),
        (
            "delegation resolves transitively, not just one hop",
            ok(concat!(
                "async fn accept_tcp_on(l: &TcpListener) -> io::Result<TcpStream> {\n",
                "    let (s, _) = l.accept().await?;\n",
                "    configure_tcp_stream(&s);\n    Ok(s)\n}\n",
                "pub async fn accept_tcp(l: TcpListener) -> io::Result<TcpStream> {\n",
                "    accept_tcp_on(&l).await\n}\n"
            )),
            0,
            3,
            0,
        ),
        (
            "prose naming the primitive does not satisfy a body that skips it",
            ok(concat!(
                "/// Delegates to `connect_tcp_bound`, which applies `configure_tcp_stream`.\n",
                "pub async fn dial_rogue(addr: SocketAddr) -> io::Result<TcpStream> {\n",
                "    TcpStream::connect(addr).await\n}\n"
            )),
            1,
            1,
            0,
        ),
        (
            "a brace inside a string literal does not run the body walk off",
            ok(concat!(
                "pub async fn dial_braced(addr: SocketAddr) -> io::Result<TcpStream> {\n",
                "    log::info!(\"dial {{\");\n",
                "    connect_tcp_bound(addr).await\n}\n",
                "pub async fn dial_after(addr: SocketAddr) -> io::Result<TcpStream> {\n",
                "    TcpStream::connect(addr).await\n}\n"
            )),
            1,
            2,
            0,
        ),
        (
            "a producer inside #[cfg(test)] mod is not a link seam",
            ok(concat!(
                "#[cfg(test)]\nmod tests {\n",
                "    async fn probe(addr: SocketAddr) -> io::Result<TcpStream> {\n",
                "        TcpStream::connect(addr).await\n    }\n}\n"
            )),
            0,
            1,
            0,
        ),
        (
            "the marker exempts, and it lives in a comment",
            ok(concat!(
                "// TCP-TUNING-NOT-A-LINK: a bare probe socket, never a wz link.\n",
                "async fn probe(addr: SocketAddr) -> io::Result<TcpStream> {\n",
                "    TcpStream::connect(addr).await\n}\n"
            )),
            0,
            1,
            1,
        ),
        (
            "naming the marker mid-sentence does not claim it",
            ok(concat!(
                "// The TCP-TUNING-NOT-A-LINK hatch would be a false statement\n",
                "// here, so this socket is tuned rather than excused.\n",
                "async fn probe(addr: SocketAddr) -> io::Result<TcpStream> {\n",
                "    TcpStream::connect(addr).await\n}\n"
            )),
            1,
            1,
            0,
        ),
        (
            "a reaching producer is satisfied even when it claims the hatch",
            ok(concat!(
                "// TCP-TUNING-NOT-A-LINK: stale claim left on a tuned dial.\n",
                "pub async fn dial_tuned(addr: SocketAddr) -> io::Result<TcpStream> {\n",
                "    connect_tcp_bound(addr).await\n}\n"
            )),
            0,
            2,
            0,
        ),
        (
            "the marker does NOT reach the offender beside it",
            ok(concat!(
                "// TCP-TUNING-NOT-A-LINK: a bare probe socket, never a wz link.\n",
                "async fn probe(addr: SocketAddr) -> io::Result<TcpStream> {\n",
                "    TcpStream::connect(addr).await\n}\n",
                "pub async fn dial_rogue(addr: SocketAddr) -> io::Result<TcpStream> {\n",
                "    TcpStream::connect(addr).await\n}\n"
            )),
            1,
            1,
            1,
        ),
        (
            "deleting the tuning call empties the roots and offends everything",
            format!(
                "{PRIM_BROKEN}{}",
                concat!(
                    "pub async fn dial_tcp(addr: SocketAddr) -> io::Result<TcpStream> {\n",
                    "    connect_tcp_bound(addr).await\n}\n"
                )
            ),
            2,
            0,
            0,
        ),
    ]
}

fn selftest() -> Report {
    let mut report = Report::default();
    let mut failures = 0;
    for (i, (name, body, off, ok, ex)) in cases().into_iter().enumerate() {
        let source = [(format!("{CRATE_SRC}/case{i}.rs"), body)];
        let got = producers(&source).counts();
        if got != (off, ok, ex) {
            report.out(format!(
                "  selftest FAIL  {name}: got ({}, {}, {}), want ({off}, {ok}, {ex})",
                got.0, got.1, got.2
            ));
            failures += 1;
        } else {
            report.out(format!("  selftest ok    {name}"));
        }
    }
    let empty = [(
        format!("{CRATE_SRC}/empty.rs"),
        "// nothing here\n".to_string(),
    )];
    if producers(&empty).total() >= MIN_PRODUCERS {
        report.out("  selftest FAIL  an empty tree must not reach the floor");
        failures += 1;
    } else {
        report.out("  selftest ok    an empty tree is below the floor (would FAIL)");
    }
    if failures > 0 {
        report.out(format!("tcp-tuning-seam selftest: {failures} failure(s)"));
        report.code = 1;
        return report;
    }
    report.out("tcp-tuning-seam selftest OK");
    report
}

/// A tree `--root` names other than the context's, read whole outside it.
const OTHER_TREE: &str = "the tree --root names";

/// The scan of the tree at `root`: the context's corpus when it is the context's root.
fn check_at(cx: &Context, root: &Path) -> Report {
    let found = if root == cx.root() {
        cx.corpus().map_err(|e| e.to_string()).and_then(sources)
    } else {
        cx.tracer()
            .outside(OTHER_TREE)
            .work_tree(root)
            .map_err(|e| e.to_string())
            .and_then(|corpus| sources(&corpus))
    };
    match found {
        Ok(found) => run(&found),
        Err(e) => Report::refused(format!("tcp-tuning-seam: FAIL -- {e}")),
    }
}

const CLI: Cli = Cli::new(&[
    Arg::value(&["--root"], "root"),
    Arg::flag(&["--selftest"], "selftest")
        .help("drive the classifier over fixtures shaped like this tree"),
])
.description(DOC);

struct TcpTuningSeam;

pub const GATE: &dyn Gate = &TcpTuningSeam;

impl Gate for TcpTuningSeam {
    fn origin(&self) -> Origin {
        Origin::Retired("wz-verify tcp_tuning_seam_gate")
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

    fn check_args(&self) -> &'static [&'static str] {
        &[]
    }

    fn check(&self, cx: &Context) -> Report {
        check_at(cx, cx.root())
    }

    fn selftest(&self, _cx: &Context) -> Report {
        selftest()
    }

    fn cli(&self) -> Cli {
        CLI
    }

    fn main(&self, cx: &Context, argv: &[String]) -> Report {
        let args = match CLI.parse(prog(self), argv) {
            Ok(args) => args,
            Err(stop) => return stop.into(),
        };
        if args.flag("selftest") {
            return selftest();
        }
        let root = args
            .value("root")
            .map_or_else(|| cx.root().to_path_buf(), PathBuf::from);
        let root = if root.is_absolute() {
            root
        } else {
            cx.root().join(root)
        };
        check_at(cx, &root)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_gate_is_wired_so_parity_has_no_script_to_compare() {
        assert!(super::GATE.wired());
        assert_eq!(super::GATE.name(), "tcp_tuning_seam_gate");
    }

    fn tree(files: &[(&str, &str)]) -> Vec<(String, String)> {
        files
            .iter()
            .map(|(p, t)| ((*p).to_string(), (*t).to_string()))
            .collect()
    }

    #[test]
    fn tcp_tuning_seam_gate_selftest_holds() {
        let report = selftest();
        assert_eq!(report.code, 0, "{}", report.stdout);
        assert_eq!(report.stdout.lines().count(), 15);
        assert!(report.stdout.ends_with("tcp-tuning-seam selftest OK\n"));
    }

    #[test]
    fn tcp_tuning_seam_gate_reports_each_producer_and_the_floor() {
        let body = format!(
            "{TUNE}{PRIM_OK}{}",
            concat!(
                "pub async fn dial_tcp(addr: SocketAddr) -> io::Result<TcpStream> {\n",
                "    connect_tcp_bound(addr).await\n}\n",
                "// TCP-TUNING-NOT-A-LINK: a probe.\n",
                "async fn probe(addr: SocketAddr) -> io::Result<TcpStream> {\n",
                "    TcpStream::connect(addr).await\n}\n",
                "pub async fn dial_ws(addr: SocketAddr) -> io::Result<TcpStream> {\n",
                "    TcpStream::connect(addr).await\n}\n"
            )
        );
        let report = run(&tree(&[(
            concat!("crates/wz-runtime-tokio/src/a", ".rs"),
            body.as_str(),
        )]));
        assert_eq!(report.code, 1);
        let lines: Vec<&str> = report.stdout.lines().collect();
        assert_eq!(
            lines[0],
            "tcp-tuning-seam: 4 producer(s) in 1 file(s) -- 2 reach the tuning SSOT, 1 exempt, 1 do not"
        );
        assert_eq!(
            lines[1],
            concat!(
                "  ok   crates/wz-runtime-tokio/src/a",
                ".rs:4  connect_tcp_bound"
            )
        );
        assert_eq!(
            lines[2],
            concat!("  ok   crates/wz-runtime-tokio/src/a", ".rs:9  dial_tcp")
        );
        assert_eq!(
            lines[3],
            concat!(
                "  skip crates/wz-runtime-tokio/src/a",
                ".rs:13  probe  (TCP-TUNING-NOT-A-LINK)"
            )
        );
        assert_eq!(
            lines[4],
            "FAIL: 1 function(s) produce a TcpStream for a wz link without reaching the per-link TCP tuning:"
        );
        assert_eq!(
            lines[5],
            concat!("    - crates/wz-runtime-tokio/src/a", ".rs:16  dial_ws")
        );
        let short = run(&tree(&[(
            concat!("crates/wz-runtime-tokio/src/a", ".rs"),
            TUNE,
        )]));
        assert_eq!(short.code, 1);
        assert!(short
            .stdout
            .contains("FAIL: only 0 TCP-socket producer(s) found, expected at least 4.\n"));
    }

    #[test]
    fn tcp_tuning_seam_gate_window_survives_a_wide_character() {
        let body = format!(
            "{TUNE}{PRIM_OK}{}",
            concat!(
                "/// A probe \u{2014} never a wz link.\n",
                "// TCP-TUNING-NOT-A-LINK: a probe \u{2014} not a link.\n",
                "async fn probe(addr: SocketAddr) -> io::Result<TcpStream> {\n",
                "    TcpStream::connect(addr).await\n}\n"
            )
        );
        let found = producers(&tree(&[(
            "crates/wz-runtime-tokio/src/a.rs",
            body.as_str(),
        )]));
        assert_eq!(found.counts(), (0, 1, 1));
    }

    #[test]
    fn tcp_tuning_seam_gate_reads_files_in_path_part_order() {
        let corpus = Corpus::in_memory([
            ("crates/wz-runtime-tokio/src/a-b/x.rs", "fn one() {}\n"),
            ("crates/wz-runtime-tokio/src/a/x.rs", "fn two() {}\n"),
            ("crates/wz-runtime-tokio/src/notes.md", "x\n"),
        ]);
        let found = sources(&corpus).unwrap();
        let paths: Vec<&str> = found.iter().map(|(p, _)| p.as_str()).collect();
        assert_eq!(
            paths,
            [
                "crates/wz-runtime-tokio/src/a/x.rs",
                "crates/wz-runtime-tokio/src/a-b/x.rs"
            ]
        );
    }
}
