// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! `fuzz_seeds --selftest`: every fuzz target of `crates/wz-fuzz` has seeds, the targets that
//! read another's corpus derive that target's seeds, and the resolved packages' manifests
//! forward every feature under its own name, name each of those rows once in `default`, and
//! build their targets.
//!
//! The pre-push hook and `scripts/run-ci.sh` run this gate as `scripts/wz-verify.sh fuzz_seeds`, in
//! place of its script's pure modes. The seed writer and `--features-of`, which `scripts/fuzz.sh`
//! runs, stay with the script.
//!
//! The port of `scripts/lib/fuzz_seeds.py`'s `--selftest` only. The script is the fuzz lane's
//! seed generator: it writes each target's seeds into a directory (`write`), and
//! `--features-of` resolves the host profile through `verify_plan`. Those stay the
//! script's, to become a declared bx action; the selftest writes nothing and imports nothing,
//! so it is a gate of the tree. Its output is the script's selftest output, byte for byte.
//!
//! Deliberate differences:
//!
//! 1. Only `--selftest` is read. Any other argv ends with
//!    `fuzz_seeds: <argv> is the script's: this port runs only --selftest` on stderr, exit 2;
//!    the script lists, resolves or writes there, and prints its usage for a wrong count.
//! 2. The seeds read from the tree (the captures under `captures/`, their packets' payloads and
//!    units, the pinned reproducers, the `.proto` files, the synthetic catalog) are derived here
//!    as the script derives them. The seeds the script writes out of its own literals (texts,
//!    profiles, operations, the base64 reproducers) are counted, not built: the selftest reads
//!    only how many there are, and their bytes are the generator's. The reproducers are counted in
//!    the script's own table, which grows with every defect a target finds.
//! 3. A file the script reads and cannot (a pinned capture, the catalog, a capture, a manifest)
//!    ends with `fuzz_seeds: FAIL -- cannot read <path>: <why>` on stderr, exit 1, where the
//!    script ends with a traceback; so does a table the reader refuses where the selftest
//!    expects one.
//! 4. The captures are the corpus's files: tracked, and untracked but not ignored. The script
//!    walks the disk, so it also reads an ignored capture.

use std::collections::HashSet;

use wz_corpus::ast::K;
use wz_corpus::pyre::{self, Re};
use wz_corpus::{py, pyparse, Corpus};

use crate::gate::{Context, Gate, Origin, Reads, Report};
use crate::gates::retired_script_gate::{assigned, string_items};
use crate::text::{py_str, py_str_list};

/// What a run reads, which a plan keys the run by (PORTING.md, "Wiring a ported gate", 5).
pub const READS: Reads = Reads {
    graph: false,
    paths: &[""],
    env: &[],
    outside: &[],
};

const CAPTURES: &str = "captures/";
const PROTOS: &str = "crates/wz-capture/testdata/nanopb/";
const SYNTHETIC_CATALOG: &str = "crates/wz-app-frame/catalog/synthetic.json5";
const MAX_CAPTURE: usize = 64 * 1024;
const MAX_PAYLOADS: usize = 256;
const MAX_UNITS: usize = 64;
const MAX_STREAM: usize = 16 * 1024;

const INGRESS: [&str; 5] = [
    "ingress_frames",
    "codec_roundtrip",
    "session_unicast",
    "slot_session",
    "coop_read",
];
const PICO_EXT: [&str; 14] = [
    "pico_transport",
    "pico_config",
    "pico_e2e",
    "pico_instance_key",
    "pico_catalog",
    "pico_payload",
    "pico_stream_supervisor",
    "pico_node",
    "pico_statements",
    "pico_session",
    "pico_replies",
    "pico_tls",
    "pico_links",
    "pico_transfer",
];
const FIRST_TARGETS: [&str; 10] = [
    "pcap",
    "live",
    "transport",
    "text",
    "proto",
    "e2e",
    "replay",
    "config",
    "sender",
    "selector_term",
];

/// `TARGETS`, in the script's order.
fn targets() -> Vec<&'static str> {
    FIRST_TARGETS
        .iter()
        .chain(INGRESS.iter())
        .chain(PICO_EXT.iter())
        .copied()
        .collect()
}

/// `PACKAGES`: the target and the package of the fuzz workspace it is a binary of, in the
/// script's order.
fn packages() -> Vec<(&'static str, &'static str)> {
    let mut out = vec![
        ("session_unicast", "wz-fuzz-session-heap"),
        ("slot_session", "wz-fuzz-session-slot"),
        ("coop_read", "wz-fuzz-coop-engine"),
    ];
    out.extend(PICO_EXT.iter().map(|t| (*t, "wz-fuzz-pico-ext")));
    out
}

const RESOLVED_PACKAGES: [(&str, &str); 1] =
    [("wz-fuzz-pico-ext", "crates/wz-fuzz/pico-ext/Cargo.toml")];
const FORWARDED_TO: &str = "wz-capi-pico";

/// `INGRESS_HEADS`: the argument bytes in front of an ingress seed, taken in turn.
const INGRESS_HEADS: [(&str, &[&[u8]]); 6] = [
    ("ingress_frames", &[&[0, 0], &[0x07, 0x10], &[0x0D, 0]]),
    ("codec_roundtrip", &[&[0]]),
    ("session_unicast", &[&[0], &[5]]),
    ("slot_session", &[&[0], &[5]]),
    ("coop_read", &[&[0], &[5]]),
    ("pico_transport", &[&[0], &[1], &[7 << 1]]),
];

/// An empty reliable Frame, an empty best-effort Frame and a KeepAlive.
const SYNTHETIC_UNITS: [&[u8]; 3] = [&[0x25, 0x01], &[0x05, 0x01], &[0x04]];

const READS_CORPUS_OF: [(&str, &str); 1] = [("selector_term", "pcap")];

/// `PINNED`: the captures under `captures/` each target is also seeded with.
const PINNED: [(&str, &[&str]); 1] = [(
    "live",
    &[
        "corpus/zenoh-v1-10-0-tcp-full.pcap",
        "corpus/busylan-ntp.pcap",
    ],
)];

/// The seed generator, whose module-level [`LITERAL`] holds the inputs that once failed: one table,
/// which this port counts and the generator writes, and `retired_script_gate` declares as the
/// script's data, so a reproducer is added in one place.
const SCRIPT: &str = "scripts/lib/fuzz_seeds.py";
/// The script's table of base64 reproducers by target.
const LITERAL: &str = "LITERAL";

/// How many seeds `derived` writes out of the script's own literals for each target that reads
/// nothing of the tree: `TEXTS`, the e2e profiles, the replay mutations, `CONFIGS`,
/// `SENDERS` and each pico door's own list.
const WRITTEN: [(&str, usize); 18] = [
    ("text", 18),
    ("e2e", 4),
    ("replay", 5),
    ("config", 8),
    ("sender", 6),
    ("pico_config", 4),
    ("pico_e2e", 6),
    ("pico_instance_key", 3),
    ("pico_catalog", 5),
    ("pico_payload", 6),
    ("pico_stream_supervisor", 4),
    ("pico_node", 3),
    ("pico_statements", 3),
    ("pico_session", 3),
    ("pico_replies", 3),
    ("pico_tls", 6),
    ("pico_links", 4),
    ("pico_transfer", 9),
];

/// How many base64 reproducers the script's `LITERAL` has for each target.
fn literals(tree: &dyn Tree) -> Result<Vec<(String, usize)>, String> {
    let source = String::from_utf8_lossy(must_read(tree, SCRIPT)?);
    let script = pyparse::parse(&source).map_err(|e| format!("{SCRIPT} does not parse ({e})"))?;
    let unread = || format!("{SCRIPT}: {LITERAL} is no module-level dict of tuples of strings");
    let K::Dict { keys, values } = script.kind(assigned(&script, LITERAL).ok_or_else(unread)?)
    else {
        return Err(unread());
    };
    keys.iter()
        .zip(values)
        .map(|(key, value)| {
            let target = key.and_then(|key| script.const_str(key));
            let inputs = string_items(&script, *value);
            target
                .zip(inputs)
                .map(|(target, inputs)| (target.to_string(), inputs.len()))
        })
        .collect::<Option<Vec<_>>>()
        .ok_or_else(unread)
}

fn lookup<T: Copy>(table: &[(&str, T)], key: &str) -> Option<T> {
    table.iter().find(|(k, _)| *k == key).map(|(_, v)| *v)
}

/// The files the selftest reads: a corpus, or a fixture's bytes.
trait Tree {
    fn paths(&self) -> Vec<&str>;
    fn read(&self, path: &str) -> Result<Option<&[u8]>, String>;
}

impl Tree for Corpus {
    fn paths(&self) -> Vec<&str> {
        self.entries()
            .iter()
            .filter(|(_, entry)| entry.is_blob())
            .map(|(path, _)| path.as_str())
            .collect()
    }

    fn read(&self, path: &str) -> Result<Option<&[u8]>, String> {
        Corpus::read(self, path).map_err(|e| e.to_string())
    }
}

fn must_read<'t>(tree: &'t dyn Tree, path: &str) -> Result<&'t [u8], String> {
    match tree.read(path) {
        Ok(Some(bytes)) => Ok(bytes),
        Ok(None) => Err(format!(
            "cannot read {path}: [Errno 2] No such file or directory"
        )),
        Err(e) => Err(format!("cannot read {path}: {e}")),
    }
}

/// Python's `PurePath.suffix` of the last part of `path`.
fn suffix(path: &str) -> &str {
    let name = path.rsplit('/').next().unwrap_or(path);
    match name.rfind('.') {
        Some(at) if at > 0 && at < name.len() - 1 => &name[at..],
        _ => "",
    }
}

/// The captures of `captures/`, smallest first, each once.
fn captures(tree: &dyn Tree) -> Result<Vec<&[u8]>, String> {
    let mut paths: Vec<&str> = tree
        .paths()
        .into_iter()
        .filter(|p| p.starts_with(CAPTURES) && matches!(suffix(p), ".pcap" | ".pcapng"))
        .collect();
    paths.sort_by(|a, b| a.split('/').cmp(b.split('/')));
    let mut seen: HashSet<&[u8]> = HashSet::new();
    let mut out: Vec<&[u8]> = Vec::new();
    for path in paths {
        let data = must_read(tree, path)?;
        if data.len() <= MAX_CAPTURE && seen.insert(data) {
            out.push(data);
        }
    }
    out.sort_by_key(|data| data.len());
    Ok(out)
}

/// The (link type, bytes) of each record of a classic pcap; none for any other container.
fn classic_packets(data: &[u8]) -> Vec<(u32, &[u8])> {
    if data.len() < 24 {
        return Vec::new();
    }
    let little = match data[..4] {
        [0xd4, 0xc3, 0xb2, 0xa1] | [0x4d, 0x3c, 0xb2, 0xa1] => true,
        [0xa1, 0xb2, 0xc3, 0xd4] | [0xa1, 0xb2, 0x3c, 0x4d] => false,
        _ => return Vec::new(),
    };
    let word = |at: usize| {
        let bytes = [data[at], data[at + 1], data[at + 2], data[at + 3]];
        if little {
            u32::from_le_bytes(bytes)
        } else {
            u32::from_be_bytes(bytes)
        }
    };
    let link = word(20) & 0x0FFF_FFFF;
    let mut out = Vec::new();
    let mut at: usize = 24;
    while at.saturating_add(16) <= data.len() {
        let incl = word(at + 8) as usize;
        let start = at + 16;
        let end = start.saturating_add(incl).min(data.len());
        out.push((link, &data[start..end]));
        at = start.saturating_add(incl);
    }
    out
}

/// The IP protocol and the UDP or TCP payload of an Ethernet/IPv4 frame, if it is one.
fn ip_payload(link: u32, frame: &[u8]) -> Option<(u8, &[u8])> {
    if link != 1 || frame.len() < 14 || frame[12..14] != [0x08, 0x00] {
        return None;
    }
    let ip = &frame[14..];
    if ip.len() < 20 || ip[0] >> 4 != 4 {
        return None;
    }
    let ihl = usize::from(ip[0] & 0x0F) * 4;
    let (proto, body) = (ip[9], &ip[ihl.min(ip.len())..]);
    if proto == 17 && body.len() > 8 {
        return Some((proto, &body[8..]));
    }
    if proto == 6 && body.len() >= 20 {
        let offset = usize::from(body[12] >> 4) * 4;
        let payload = &body[offset.min(body.len())..];
        return (!payload.is_empty()).then_some((proto, payload));
    }
    None
}

/// The units a session reads off one datagram or segment.
fn link_units(proto: u8, payload: &[u8]) -> Vec<&[u8]> {
    if proto == 17 {
        return vec![payload];
    }
    let mut units = Vec::new();
    let mut at = 0;
    while at + 2 <= payload.len() {
        let size = usize::from(u16::from_le_bytes([payload[at], payload[at + 1]]));
        if size == 0 || at + 2 + size > payload.len() {
            break;
        }
        units.push(&payload[at + 2..at + 2 + size]);
        at += 2 + size;
    }
    units
}

/// `units` each behind its two-byte little-endian length.
fn unit_stream(units: &[&[u8]]) -> Vec<u8> {
    let mut out = Vec::new();
    for unit in units {
        if let Ok(size) = u16::try_from(unit.len()) {
            out.extend_from_slice(&size.to_le_bytes());
            out.extend_from_slice(unit);
        }
    }
    out
}

/// The unit stream of each capture that holds any, each once, after the synthetic one.
fn ingress_streams(captures: &[&[u8]]) -> Vec<Vec<u8>> {
    let mut out = vec![unit_stream(&SYNTHETIC_UNITS)];
    for capture in captures {
        let mut units: Vec<&[u8]> = Vec::new();
        for (link, frame) in classic_packets(capture) {
            if let Some((proto, payload)) = ip_payload(link, frame) {
                units.extend(link_units(proto, payload));
            }
        }
        let mut stream = unit_stream(&units[..units.len().min(MAX_UNITS)]);
        stream.truncate(MAX_STREAM);
        if !stream.is_empty() && !out.contains(&stream) {
            out.push(stream);
        }
    }
    out
}

/// The distinct UDP or TCP payloads of the captures' packets, in the order they came.
fn transport_payloads<'c>(captures: &[&'c [u8]]) -> Vec<&'c [u8]> {
    let mut seen: HashSet<&[u8]> = HashSet::new();
    let mut out = Vec::new();
    for &capture in captures {
        for (link, frame) in classic_packets(capture) {
            if let Some((_, payload)) = ip_payload(link, frame) {
                if seen.insert(payload) {
                    out.push(payload);
                }
            }
        }
    }
    out
}

fn joined(head: &[u8], tail: &[u8]) -> Vec<u8> {
    let mut out = head.to_vec();
    out.extend_from_slice(tail);
    out
}

/// The seeds of the targets that derive them from the tree, as the script builds them; none
/// for a target that writes its own.
fn derived(target: &str, captures: &[&[u8]]) -> Option<Vec<Vec<u8>>> {
    const HEADS: [[u8; 8]; 3] = [[0; 8], [1, 4, 1, 0, 0, 1, 1, 0], [0, 255, 3, 0, 1, 2, 2, 0]];
    const CONTEXT: &[u8] = b"{\"negotiated\":true,\"lowlatency\":false}";
    if target == "pcap" || target == "selector_term" {
        return Some(
            captures
                .iter()
                .enumerate()
                .map(|(n, c)| joined(&HEADS[n % HEADS.len()], c))
                .collect(),
        );
    }
    if target == "live" {
        return Some(
            captures
                .iter()
                .enumerate()
                .map(|(n, c)| {
                    let declaration = (1 + n / 6 % 7) as u8;
                    joined(
                        &[
                            (n % 2) as u8,
                            (n % 6) as u8,
                            0,
                            128,
                            1,
                            declaration,
                            0,
                            0x44,
                        ],
                        c,
                    )
                })
                .collect(),
        );
    }
    if let Some(heads) = lookup(&INGRESS_HEADS, target) {
        return Some(
            ingress_streams(captures)
                .iter()
                .enumerate()
                .map(|(n, stream)| joined(heads[n % heads.len()], stream))
                .collect(),
        );
    }
    if target == "transport" {
        let mut out = Vec::new();
        for payload in transport_payloads(captures).into_iter().take(MAX_PAYLOADS) {
            for (args, ring) in [
                ([0u8, 2, 0, 0], &b"32bit\0"[..]),
                ([1, 4, 0, 0], &b"\0"[..]),
            ] {
                let mut seed = joined(&args, CONTEXT);
                seed.push(0);
                seed.extend_from_slice(ring);
                seed.extend_from_slice(payload);
                out.push(seed);
            }
        }
        return Some(out);
    }
    None
}

/// `len(seeds(target))`, `literals` the script's reproducers by target.
fn seed_count(
    tree: &dyn Tree,
    target: &str,
    captures: &[&[u8]],
    literals: &[(String, usize)],
) -> Result<usize, String> {
    let mut count = 0;
    for path in lookup(&PINNED, target).unwrap_or(&[]) {
        must_read(tree, &format!("{CAPTURES}{path}"))?;
        count += 1;
    }
    count += literals
        .iter()
        .find(|(of, _)| of == target)
        .map_or(0, |(_, inputs)| *inputs);
    if let Some(seeds) = derived(target, captures) {
        return Ok(count + seeds.len());
    }
    if target == "proto" {
        let protos = tree
            .paths()
            .into_iter()
            .filter(|p| {
                p.strip_prefix(PROTOS)
                    .is_some_and(|name| !name.contains('/') && name.ends_with(".proto"))
            })
            .collect::<Vec<_>>();
        for path in &protos {
            must_read(tree, path)?;
        }
        return Ok(count + 2 + protos.len());
    }
    if target == "pico_catalog" {
        must_read(tree, SYNTHETIC_CATALOG)?;
    }
    Ok(count + lookup(&WRITTEN, target).unwrap_or(0))
}

/// A `[features]` table: each feature and the names it lists, in the manifest's order.
type Features = Vec<(String, Vec<String>)>;

static QUOTED: std::sync::LazyLock<Re> =
    std::sync::LazyLock::new(|| Re::new(r#""([^"]*)""#, pyre::NONE));
static BIN_NAME: std::sync::LazyLock<Re> =
    std::sync::LazyLock::new(|| Re::new(r#"^name = "([^"]+)""#, pyre::M));

/// The `[features]` table of a manifest's text: a row's list on its own line, or one name a line
/// up to the line that closes it, as `default` is; the script's `FeatureError` as the error.
fn forwarded(manifest: &str) -> Result<Features, String> {
    let mut out: Features = Vec::new();
    let mut inside = false;
    let mut open_row: Option<(String, String)> = None;
    for line in py::splitlines(manifest) {
        let stripped = py::strip(line);
        if let Some((name, value)) = open_row.as_mut() {
            if stripped.is_empty() || stripped.starts_with('#') {
                continue;
            }
            if stripped.starts_with('[') || stripped.contains('=') {
                return Err(format!(
                    "the [features] row `{name}` is not closed before: {line}"
                ));
            }
            value.push(' ');
            value.push_str(stripped);
            if stripped.ends_with(']') {
                let names = QUOTED.findall(value);
                let name = std::mem::take(name);
                open_row = None;
                set_row(&mut out, name, names);
            }
            continue;
        }
        if stripped.starts_with('[') {
            inside = stripped == "[features]";
            continue;
        }
        if !inside || stripped.is_empty() || stripped.starts_with('#') {
            continue;
        }
        let (name, value) = match stripped.split_once('=') {
            Some((name, value)) if py::strip(value).starts_with('[') => {
                (py::strip(name).to_string(), py::strip(value))
            }
            _ => {
                return Err(format!(
                    "a [features] row that is not `name = [...]`: {line}"
                ))
            }
        };
        if value.ends_with(']') {
            set_row(&mut out, name, QUOTED.findall(value));
        } else {
            open_row = Some((name, value.to_string()));
        }
    }
    if let Some((name, _)) = open_row {
        return Err(format!("the [features] row `{name}` is not closed"));
    }
    Ok(out)
}

/// A row written again replaces the names of the first, in its place, as a `dict` does.
fn set_row(out: &mut Features, name: String, names: Vec<String>) {
    match out.iter_mut().find(|(n, _)| *n == name) {
        Some(row) => row.1 = names,
        None => out.push((name, names)),
    }
}

/// The rows of a resolved package's `[features]` that do not forward their own name, and a
/// `default` that does not name each of them once: a plain build of the package names no
/// system and none of the doors its targets call, and the library refuses such a build by name.
fn forwarding_findings(table: &Features) -> Vec<String> {
    let rows: Vec<&(String, Vec<String>)> =
        table.iter().filter(|(name, _)| name != "default").collect();
    if rows.is_empty() {
        return vec!["the manifest forwards no feature".to_string()];
    }
    let mut findings: Vec<String> = rows
        .iter()
        .filter(|(name, names)| *names != [format!("{FORWARDED_TO}/{name}")])
        .map(|(name, names)| {
            format!(
                "`{name}` names {}, not [\"{FORWARDED_TO}/{name}\"]",
                py_str_list(names)
            )
        })
        .collect();
    let Some((_, default)) = table.iter().find(|(name, _)| name == "default") else {
        findings.push(
            "no `default` row: write one naming every row, so a plain build compiles".to_string(),
        );
        return findings;
    };
    for (name, _) in &rows {
        if !default.contains(name) {
            findings.push(format!("`default` does not name `{name}`"));
        }
    }
    let mut named: Vec<&str> = Vec::new();
    for name in default {
        if !named.contains(&name.as_str()) {
            named.push(name);
        }
    }
    for name in &named {
        if !rows.iter().any(|(row, _)| row == name) {
            findings.push(format!("`default` names `{name}`, which is no row"));
        }
    }
    for name in &named {
        if default.iter().filter(|d| d == name).count() > 1 {
            findings.push(format!("`default` names `{name}` twice"));
        }
    }
    findings
}

/// What is wrong with the resolved packages' manifests.
fn resolved_findings(tree: &dyn Tree) -> Result<Vec<String>, String> {
    let mut findings = Vec::new();
    for (package, manifest) in RESOLVED_PACKAGES {
        let Some(bytes) = tree
            .read(manifest)
            .map_err(|e| format!("cannot read {manifest}: {e}"))?
        else {
            findings.push(format!("{package}: {manifest} does not exist"));
            continue;
        };
        let text = String::from_utf8_lossy(bytes);
        match forwarded(&text) {
            Ok(table) => findings.extend(
                forwarding_findings(&table)
                    .into_iter()
                    .map(|f| format!("{manifest}: {f}")),
            ),
            Err(error) => findings.push(format!("{manifest}: {error}")),
        }
        let bins = BIN_NAME.findall(&text);
        for (target, owner) in packages() {
            if owner == package && !bins.iter().any(|b| b == target) {
                findings.push(format!("{manifest}: builds no target `{target}`"));
            }
        }
    }
    Ok(findings)
}

/// Python's `repr` of a `[features]` table.
fn table_repr(table: &Features) -> String {
    let rows: Vec<String> = table
        .iter()
        .map(|(name, names)| format!("{}: {}", py_str(name), py_str_list(names)))
        .collect();
    format!("{{{}}}", rows.join(", "))
}

fn fail(report: &mut Report, line: impl AsRef<str>) {
    report.code = 1;
    report.err(format!("fuzz_seeds: FAIL -- {}", line.as_ref()));
}

/// The script's `selftest`: it stops at its first failure.
fn selftest(tree: &dyn Tree) -> Report {
    let mut report = Report::default();
    if let Err(why) = selftest_into(tree, &mut report) {
        fail(&mut report, why);
    }
    report
}

/// The checks in the script's order; a failure the script reports is written into `report`
/// and ends the run with `Ok`; one the script ends with a traceback is the `Err`.
fn selftest_into(tree: &dyn Tree, report: &mut Report) -> Result<(), String> {
    let targets = targets();
    let named = packages()
        .into_iter()
        .map(|(t, _)| t)
        .chain(INGRESS_HEADS.iter().map(|(t, _)| *t));
    for target in named {
        if !targets.contains(&target) {
            fail(
                report,
                format!("`{target}` is named in PACKAGES or INGRESS_HEADS and is no target"),
            );
            return Ok(());
        }
    }
    let captures = captures(tree)?;
    for (reader, read) in READS_CORPUS_OF {
        if !targets.contains(&reader) || !targets.contains(&read) || reader == read {
            fail(
                report,
                format!(
                    "`{reader}` reads the corpus of `{read}`, and both must be distinct targets"
                ),
            );
            return Ok(());
        }
        if derived(reader, &captures) != derived(read, &captures) {
            fail(
                report,
                format!(
                    "`{reader}` reads the corpus of `{read}` and its seeds are not that \
                     target's: their layouts have parted"
                ),
            );
            return Ok(());
        }
    }
    let literals = literals(tree)?;
    for target in &targets {
        let count = seed_count(tree, target, &captures, &literals)?;
        if count == 0 {
            fail(report, format!("target `{target}` has no seed"));
            return Ok(());
        }
        report.out(format!("fuzz_seeds: {target}: {count} seed(s)"));
    }
    let findings = resolved_findings(tree)?;
    for finding in &findings {
        fail(report, finding);
    }
    if !findings.is_empty() {
        return Ok(());
    }
    let refused = [
        ("[features]\nx = [\n  \"y\",\n", "`x` is not closed"),
        (
            "[features]\nx = [\n  \"y\",\nz = [\"w\"]\n",
            "`x` is not closed before",
        ),
        ("[features]\nx = \"y\"\n", "not `name = [...]`"),
    ];
    for (text, needle) in refused {
        match forwarded(text) {
            Err(error) if error.contains(needle) => {}
            Err(error) => {
                fail(
                    report,
                    format!(
                        "{} was refused as {error}, not by {}",
                        py_str(text),
                        py_str(needle)
                    ),
                );
                return Ok(());
            }
            Ok(_) => {
                fail(
                    report,
                    format!("the [features] reader read {}", py_str(text)),
                );
                return Ok(());
            }
        }
    }
    let table = forwarded(
        "[package]\nname = \"p\"\n[features]\n# a note\ndefault = [\n    \"a\",\n    # b too\n\
         \x20   \"b\",\n]\na = [\"wz-capi-pico/a\"]\nb = [\"wz-capi-pico/c\"]\n[dependencies]\n\
         d = \"1\"\n",
    )?;
    let want: Features = vec![
        (
            "default".to_string(),
            vec!["a".to_string(), "b".to_string()],
        ),
        ("a".to_string(), vec!["wz-capi-pico/a".to_string()]),
        ("b".to_string(), vec!["wz-capi-pico/c".to_string()]),
    ];
    if table != want || forwarding_findings(&table).len() != 1 {
        fail(
            report,
            format!("the [features] reader read {}", table_repr(&table)),
        );
        return Ok(());
    }
    let rows: Features = vec![
        ("a".to_string(), vec!["wz-capi-pico/a".to_string()]),
        ("b".to_string(), vec!["wz-capi-pico/b".to_string()]),
    ];
    let defaults: [(Option<&[&str]>, &[&str]); 6] = [
        (Some(&["a", "b"][..]), &[]),
        (Some(&["b", "a"][..]), &[]),
        (Some(&["a"][..]), &["`default` does not name `b`"]),
        (
            Some(&["a", "b", "c"][..]),
            &["`default` names `c`, which is no row"],
        ),
        (Some(&["a", "b", "a"][..]), &["`default` names `a` twice"]),
        (
            None,
            &["no `default` row: write one naming every row, so a plain build compiles"],
        ),
    ];
    for (default, want) in defaults {
        let mut table = rows.clone();
        if let Some(default) = default {
            table.push((
                "default".to_string(),
                default.iter().map(|name| name.to_string()).collect(),
            ));
        }
        let judged = forwarding_findings(&table);
        if judged != want {
            let default = match default {
                Some(default) => py_str_list(default),
                None => "None".to_string(),
            };
            fail(
                report,
                format!("a default of {default} was judged {}", py_str_list(&judged)),
            );
            return Ok(());
        }
    }
    report.out("fuzz_seeds: selftest OK");
    Ok(())
}

fn run(cx: &Context) -> Report {
    match cx.corpus() {
        Ok(corpus) => selftest(corpus),
        Err(e) => Report::refused(format!("fuzz_seeds: FAIL -- cannot read the tree: {e}")),
    }
}

/// The gate.
pub struct FuzzSeeds;

/// The gate, as the registry finds it.
pub const GATE: &dyn Gate = &FuzzSeeds;

impl Gate for FuzzSeeds {
    fn origin(&self) -> Origin {
        Origin::Script(SCRIPT)
    }

    fn wired(&self) -> bool {
        true
    }

    fn reads(&self) -> Option<Reads> {
        Some(READS)
    }

    fn check_args(&self) -> &'static [&'static str] {
        &["--selftest"]
    }

    /// The script's only run on the tree is its selftest.
    fn check(&self, cx: &Context) -> Report {
        run(cx)
    }

    fn selftest(&self, cx: &Context) -> Report {
        run(cx)
    }

    fn main(&self, cx: &Context, argv: &[String]) -> Report {
        if argv == ["--selftest"] {
            return run(cx);
        }
        let mut report = Report {
            code: 2,
            ..Report::default()
        };
        report.err(format!(
            "fuzz_seeds: {} is the script's: this port runs only --selftest",
            py_str_list(argv)
        ));
        report
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    #[test]
    fn the_gate_is_wired_so_parity_has_no_script_to_compare() {
        assert!(super::GATE.wired());
        assert_eq!(super::GATE.name(), "fuzz_seeds");
    }

    use super::*;

    impl Tree for BTreeMap<String, Vec<u8>> {
        fn paths(&self) -> Vec<&str> {
            self.keys().map(String::as_str).collect()
        }

        fn read(&self, path: &str) -> Result<Option<&[u8]>, String> {
            Ok(self.get(path).map(Vec::as_slice))
        }
    }

    /// A classic little-endian pcap of Ethernet frames, `second` the first record's seconds.
    fn pcap(second: u8, frames: &[Vec<u8>]) -> Vec<u8> {
        let mut out = vec![0xd4, 0xc3, 0xb2, 0xa1, 2, 0, 4, 0];
        out.extend_from_slice(&[0; 8]);
        out.extend_from_slice(&65535u32.to_le_bytes());
        out.extend_from_slice(&1u32.to_le_bytes());
        for frame in frames {
            out.extend_from_slice(&[second, 0, 0, 0, 0, 0, 0, 0]);
            let size = (frame.len() as u32).to_le_bytes();
            out.extend_from_slice(&size);
            out.extend_from_slice(&size);
            out.extend_from_slice(frame);
        }
        out
    }

    fn ipv4(proto: u8, l4: &[u8]) -> Vec<u8> {
        let mut out = vec![0; 12];
        out.extend_from_slice(&[0x08, 0x00, 0x45, 0, 0, 0, 0, 0, 0, 0, 64, proto]);
        out.extend_from_slice(&[0; 10]);
        out.extend_from_slice(l4);
        out
    }

    fn udp(payload: &[u8]) -> Vec<u8> {
        ipv4(17, &[&[0u8; 8][..], payload].concat())
    }

    fn tcp(payload: &[u8]) -> Vec<u8> {
        let mut header = vec![0u8; 20];
        header[12] = 0x50;
        ipv4(6, &[header.as_slice(), payload].concat())
    }

    const FRAMED: &[u8] = b"\x03\x00xyz\x02\x00pq";

    fn manifest(features: &str, bins: &[&str]) -> Vec<u8> {
        let mut text = format!("[package]\nname = \"wz-fuzz-pico-ext\"\n[features]\n{features}");
        for bin in bins {
            text.push_str(&format!("[[bin]]\nname = \"{bin}\"\n"));
        }
        text.into_bytes()
    }

    fn tree() -> BTreeMap<String, Vec<u8>> {
        let mixed = pcap(1, &[udp(b"abc"), tcp(FRAMED)]);
        let files: Vec<(&str, Vec<u8>)> = vec![
            ("captures/a.pcap", mixed.clone()),
            ("captures/copy/a.pcap", mixed),
            ("captures/b.pcapng", b"\x0a\x0d\x0d\x0a".repeat(7)),
            ("captures/README.md", b"not a capture".to_vec()),
            ("captures/.pcap", pcap(9, &[udp(b"hidden")])),
            ("captures/big.pcap", pcap(1, &[udp(&[7; MAX_CAPTURE])])),
            (
                "captures/corpus/zenoh-v1-10-0-tcp-full.pcap",
                pcap(2, &[udp(b"abc")]),
            ),
            ("captures/corpus/busylan-ntp.pcap", pcap(3, &[udp(b"abc")])),
            (
                "crates/wz-capture/testdata/nanopb/a.proto",
                b"syntax".to_vec(),
            ),
            (
                "crates/wz-capture/testdata/nanopb/b.proto",
                b"syntax".to_vec(),
            ),
            (
                "crates/wz-capture/testdata/nanopb/sub/c.proto",
                b"syntax".to_vec(),
            ),
            (SYNTHETIC_CATALOG, b"{}".to_vec()),
            (
                SCRIPT,
                b"LITERAL: dict[str, tuple[str, ...]] = {\n    \"replay\": (\"AA==\", \"AQ==\", \"Ag==\"),\n\
                  \x20   \"text\": (\"AA==\",),\n    \"pico_node\": (\"AA==\",),\n\
                  \x20   \"pico_links\": (\"AA==\", \"AQ==\"),\n    \"pico_session\": (\"AA==\",),\n\
                  \x20   # A note between two rows.\n    \"pico_statements\": (\n        \"AA==\",\n    ),\n\
                  \x20   \"selector_term\": (\"AA==\",),\n}\n"
                    .to_vec(),
            ),
            (
                RESOLVED_PACKAGES[0].1,
                manifest(
                    "default = [\"feat\"]\nfeat = [\"wz-capi-pico/feat\"]\n",
                    &PICO_EXT,
                ),
            ),
        ];
        files.into_iter().map(|(p, b)| (p.to_string(), b)).collect()
    }

    /// Each round of the six ways of opening a handle comes under the next declaration, the empty
    /// first one left out. Turned red by a head that names one declaration for every capture.
    #[test]
    fn fuzz_seeds_takes_the_live_declarations_in_turn() {
        let captures: [&[u8]; 48] = [b""; 48];
        let seeds = derived("live", &captures).unwrap();
        let named: Vec<u8> = seeds.iter().step_by(6).map(|seed| seed[5]).collect();
        assert_eq!(named, [1, 2, 3, 4, 5, 6, 7, 1]);
        assert_eq!(seeds[13], [1, 1, 0, 128, 1, 3, 0, 0x44]);
    }

    #[test]
    fn fuzz_seeds_counts_each_target_s_seeds() {
        let report = selftest(&tree());
        assert_eq!(report.code, 0, "{}", report.stderr);
        // Four captures once each: the mixed one, the pcapng and the two pinned ones; two
        // payloads (`abc` and the framed segment); three unit streams with the synthetic one.
        let want = "pcap 4\nlive 6\ntransport 4\ntext 19\nproto 4\ne2e 4\nreplay 8\nconfig 8\n\
                    sender 6\nselector_term 5\ningress_frames 3\ncodec_roundtrip 3\n\
                    session_unicast 3\nslot_session 3\ncoop_read 3\npico_transport 3\n\
                    pico_config 4\npico_e2e 6\npico_instance_key 3\npico_catalog 5\n\
                    pico_payload 6\npico_stream_supervisor 4\npico_node 4\npico_statements 4\n\
                    pico_session 4\npico_replies 3\npico_tls 6\npico_links 6\npico_transfer 9";
        let mut lines: Vec<String> = want
            .lines()
            .map(|l| {
                let (target, count) = l.split_once(' ').unwrap();
                format!("fuzz_seeds: {target}: {count} seed(s)\n")
            })
            .collect();
        lines.push("fuzz_seeds: selftest OK\n".to_string());
        assert_eq!(report.stdout, lines.concat());
    }

    #[test]
    fn fuzz_seeds_reads_captures_as_the_script_does() {
        let mixed = pcap(1, &[udp(b"abc"), tcp(FRAMED)]);
        let packets = classic_packets(&mixed);
        assert_eq!(packets.len(), 2);
        assert_eq!(
            ip_payload(packets[0].0, packets[0].1),
            Some((17, &b"abc"[..]))
        );
        let (proto, segment) = ip_payload(packets[1].0, packets[1].1).unwrap();
        assert_eq!(link_units(proto, segment), vec![&b"xyz"[..], &b"pq"[..]]);
        assert_eq!(
            ingress_streams(&[mixed.as_slice()]),
            vec![
                b"\x02\x00\x25\x01\x02\x00\x05\x01\x01\x00\x04".to_vec(),
                b"\x03\x00abc\x03\x00xyz\x02\x00pq".to_vec(),
            ]
        );
        let mut big_endian = mixed.clone();
        big_endian[..4].copy_from_slice(&[0xa1, 0xb2, 0xc3, 0xd4]);
        big_endian[20..24].copy_from_slice(&1u32.to_be_bytes());
        assert_eq!(
            classic_packets(&big_endian).len(),
            1,
            "the record sizes read big-endian"
        );
        assert_eq!(ip_payload(0, packets[0].1), None);
        assert_eq!(ip_payload(1, &tcp(b"")), None);
        assert_eq!(
            (suffix("captures/.pcap"), suffix("x/a.b.pcapng")),
            ("", ".pcapng")
        );
        let tree = tree();
        let caught = captures(&tree).unwrap();
        assert_eq!(caught.len(), 4);
        assert_eq!(derived("pcap", &caught), derived("selector_term", &caught));
    }

    #[test]
    fn fuzz_seeds_names_each_manifest_defect() {
        let mut tree = tree();
        tree.insert(
            RESOLVED_PACKAGES[0].1.to_string(),
            manifest(
                "default = [\"ok\", \"renamed\"]\nok = [\"wz-capi-pico/ok\"]\n\
                 renamed = [\"wz-capi-pico/other\", \"x\"]\n",
                &PICO_EXT[1..],
            ),
        );
        let report = selftest(&tree);
        assert_eq!(report.code, 1);
        assert_eq!(
            report.stderr,
            "fuzz_seeds: FAIL -- crates/wz-fuzz/pico-ext/Cargo.toml: `renamed` names \
             ['wz-capi-pico/other', 'x'], not [\"wz-capi-pico/renamed\"]\n\
             fuzz_seeds: FAIL -- crates/wz-fuzz/pico-ext/Cargo.toml: builds no target \
             `pico_transport`\n"
        );
        tree.insert(
            RESOLVED_PACKAGES[0].1.to_string(),
            manifest("x = [\n", &PICO_EXT),
        );
        assert_eq!(
            resolved_findings(&tree).unwrap(),
            vec![
                "crates/wz-fuzz/pico-ext/Cargo.toml: the [features] row `x` is not closed \
                 before: [[bin]]"
                    .to_string()
            ]
        );
        tree.insert(RESOLVED_PACKAGES[0].1.to_string(), manifest("", &PICO_EXT));
        assert_eq!(
            resolved_findings(&tree).unwrap(),
            vec![
                "crates/wz-fuzz/pico-ext/Cargo.toml: the manifest forwards no feature".to_string()
            ]
        );
        tree.remove(RESOLVED_PACKAGES[0].1);
        assert_eq!(
            resolved_findings(&tree).unwrap(),
            vec!["wz-fuzz-pico-ext: crates/wz-fuzz/pico-ext/Cargo.toml does not exist".to_string()]
        );
    }

    #[test]
    fn fuzz_seeds_counts_the_reproducers_of_the_script_and_refuses_a_table_it_cannot_read() {
        let mut tree = tree();
        let mut counted = |text: &str| {
            tree.insert(SCRIPT.to_string(), text.as_bytes().to_vec());
            literals(&tree)
        };
        assert_eq!(
            counted("LITERAL: dict = {\"text\": (\"AA==\", \"AQ==\"), \"live\": ()}\n"),
            Ok(vec![("text".to_string(), 2), ("live".to_string(), 0)])
        );
        let unread = "scripts/lib/fuzz_seeds.py: LITERAL is no module-level dict of tuples of \
                      strings";
        for text in [
            "OTHER = {}\n",
            "LITERAL = (\"AA==\",)\n",
            "LITERAL = {\"text\": 1}\n",
            "LITERAL = {\"text\": (1,)}\n",
            "LITERAL = {**OTHER}\n",
        ] {
            assert_eq!(counted(text), Err(unread.to_string()), "{text}");
        }
        assert!(counted("LITERAL = {\n")
            .unwrap_err()
            .contains("does not parse"));
        tree.remove(SCRIPT);
        assert!(selftest(&tree)
            .stderr
            .starts_with("fuzz_seeds: FAIL -- cannot read scripts/lib/fuzz_seeds.py: "));
    }

    #[test]
    fn fuzz_seeds_refuses_a_missing_pinned_capture() {
        let mut tree = tree();
        tree.remove("captures/corpus/busylan-ntp.pcap");
        let report = selftest(&tree);
        assert_eq!(report.code, 1);
        assert!(report.stdout.ends_with("fuzz_seeds: pcap: 3 seed(s)\n"));
        assert_eq!(
            report.stderr,
            "fuzz_seeds: FAIL -- cannot read captures/corpus/busylan-ntp.pcap: [Errno 2] No such \
             file or directory\n"
        );
    }

    #[test]
    fn fuzz_seeds_reads_a_features_table() {
        let table = forwarded("[features]\na = [\"p/a\"]\na = [\"p/b\"]\nb = []\n").unwrap();
        assert_eq!(table_repr(&table), "{'a': ['p/b'], 'b': []}");
    }

    #[test]
    fn fuzz_seeds_reads_a_row_on_several_lines() {
        let table = forwarded(
            "[features]\ndefault = [\n    \"a\",\n\n    # b too\n    \"b\", \"c\"\n]\n\
             a = [\"p/a\"]\n[dependencies]\nd = [\n",
        )
        .unwrap();
        assert_eq!(
            table_repr(&table),
            "{'default': ['a', 'b', 'c'], 'a': ['p/a']}"
        );
        assert_eq!(
            forwarded("[features]\nx = [\n  \"y\",\n").unwrap_err(),
            "the [features] row `x` is not closed"
        );
        assert_eq!(
            forwarded("[features]\nx = [\n  \"y\",\nz = [\"w\"]\n").unwrap_err(),
            "the [features] row `x` is not closed before: z = [\"w\"]"
        );
        assert_eq!(
            forwarded("[features]\nx = [\n\"y\",\n[dependencies]\n").unwrap_err(),
            "the [features] row `x` is not closed before: [dependencies]"
        );
        assert_eq!(
            forwarded("[features]\nx = \"y\"\n").unwrap_err(),
            "a [features] row that is not `name = [...]`: x = \"y\""
        );
        assert_eq!(
            forwarded("[features]\nx\n").unwrap_err(),
            "a [features] row that is not `name = [...]`: x"
        );
    }

    #[test]
    fn fuzz_seeds_refuses_a_default_that_drifts() {
        let row = |name: &str, names: &[&str]| {
            (
                name.to_string(),
                names.iter().map(|n| n.to_string()).collect::<Vec<_>>(),
            )
        };
        let rows = vec![row("a", &["wz-capi-pico/a"]), row("b", &["wz-capi-pico/b"])];
        let judged = |default: Option<&[&str]>| {
            let mut table = rows.clone();
            table.extend(default.map(|names| row("default", names)));
            forwarding_findings(&table)
        };
        assert!(judged(Some(&["b", "a"][..])).is_empty());
        assert_eq!(judged(Some(&["a"][..])), ["`default` does not name `b`"]);
        assert_eq!(
            judged(Some(&["a", "b", "c", "c"][..])),
            [
                "`default` names `c`, which is no row",
                "`default` names `c` twice"
            ]
        );
        assert_eq!(
            judged(Some(&["a", "b", "a"][..])),
            ["`default` names `a` twice"]
        );
        assert_eq!(
            judged(None),
            ["no `default` row: write one naming every row, so a plain build compiles"]
        );
        assert_eq!(
            forwarding_findings(&vec![row("default", &["a"])]),
            ["the manifest forwards no feature"]
        );

        let mut tree = tree();
        tree.insert(
            RESOLVED_PACKAGES[0].1.to_string(),
            manifest(
                "default = [\n  \"feat\",\n]\nfeat = [\"wz-capi-pico/feat\"]\n",
                &PICO_EXT,
            ),
        );
        assert_eq!(
            selftest(&tree).code,
            0,
            "a default on several lines is read"
        );
        for (features, finding) in [
            (
                "feat = [\"wz-capi-pico/feat\"]\n",
                "no `default` row: write one naming every row, so a plain build compiles",
            ),
            (
                "default = []\nfeat = [\"wz-capi-pico/feat\"]\n",
                "`default` does not name `feat`",
            ),
        ] {
            tree.insert(
                RESOLVED_PACKAGES[0].1.to_string(),
                manifest(features, &PICO_EXT),
            );
            let report = selftest(&tree);
            assert_eq!(
                (report.code, report.stderr),
                (
                    1,
                    format!("fuzz_seeds: FAIL -- crates/wz-fuzz/pico-ext/Cargo.toml: {finding}\n")
                )
            );
        }
    }

    #[test]
    fn fuzz_seeds_runs_only_its_selftest() {
        let cx = Context::new(std::path::PathBuf::from("/nonexistent"));
        let argv = vec!["pcap".to_string(), "out".to_string()];
        let report = GATE.main(&cx, &argv);
        assert_eq!(
            (report.code, report.stderr.as_str()),
            (
                2,
                "fuzz_seeds: ['pcap', 'out'] is the script's: this port runs only --selftest\n"
            )
        );
        assert_eq!(GATE.check_args(), ["--selftest"]);
    }
}
