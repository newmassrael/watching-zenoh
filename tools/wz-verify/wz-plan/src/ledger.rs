// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
//! The author receipt store and the plan it answers (RFC 0001 stage M2): a port of
//! `scripts/lib/gate_ledger.py`, whose docstring says what a receipt is and what each plan
//! selects. The lane set and the digest are read through `Provider`, the one adapter; the
//! store is `<git common dir>/wz-receipts/<lane>/<d[0:2]>/<d>/<sha256 of the bytes>.json`.

use crate::digest::{hex, sha, Digester};
use crate::error::Error;
use indexmap::IndexMap;
use std::collections::{BTreeMap, BTreeSet};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::OnceLock;
use std::time::{SystemTime, UNIX_EPOCH};
use wz_corpus::py::{self, dumps, Dump, J};
use wz_corpus::pyre::{self, Re};
use wz_corpus::shell::{function_closure, parse_shell};

pub const STORE_DIR: &str = "wz-receipts";
pub const CLONE_ID: &str = "clone-id";
pub const SCHEMA: i64 = 1;
pub const MODES: [&str; 3] = ["changed", "only-red", "all"];
/// The tiers a plan may be made for; only `presubmit` leaves lanes out.
pub const TIERS: [&str; 2] = ["presubmit", "postsubmit"];
pub const CLASSES: [&str; 3] = ["D", "E", "S"];
/// The variables that pin git to one repository: every call here names its repository with `-C`.
const GIT_PINS: [&str; 7] = [
    "GIT_DIR",
    "GIT_WORK_TREE",
    "GIT_INDEX_FILE",
    "GIT_OBJECT_DIRECTORY",
    "GIT_ALTERNATE_OBJECT_DIRECTORIES",
    "GIT_COMMON_DIR",
    "GIT_PREFIX",
];
pub const REFUSAL_HEAD: &str = "verify-once: REFUSED --all:";

fn ledger(message: String) -> Error {
    Error::Ledger(message)
}

fn uncaught(kind: &str, err: impl std::fmt::Display) -> Error {
    Error::Uncaught(format!("{kind}: {err}"))
}

/// `git`: stdout of `git -C root args`; with `check`, a failure is a LedgerError.
pub fn git(root: &Path, args: &[&str], check: bool) -> Result<String, Error> {
    let mut cmd = Command::new("git");
    cmd.arg("-C").arg(root).args(args).stdin(Stdio::inherit());
    for key in GIT_PINS {
        cmd.env_remove(key);
    }
    let run = cmd.output().map_err(|e| uncaught("FileNotFoundError", e))?;
    let stdout = py::decode_replace(&run.stdout);
    if check && !run.status.success() {
        let stderr = py::decode_replace(&run.stderr);
        let said = if stderr.is_empty() { &stdout } else { &stderr };
        let rc = run.status.code().unwrap_or(-1);
        let said = match py::strip(said) {
            "" => format!("exit {rc}"),
            s => s.to_string(),
        };
        return Err(ledger(format!("git {} failed: {said}", args.join(" "))));
    }
    Ok(stdout)
}

pub fn resolve(root: &Path, rev: &str) -> Result<String, Error> {
    let sha = py::strip(&git(
        root,
        &[
            "rev-parse",
            "--verify",
            "--quiet",
            &format!("{rev}^{{commit}}"),
        ],
        false,
    )?)
    .to_string();
    if sha.is_empty() {
        return Err(ledger(format!("{} names no commit", py::py_repr_str(rev))));
    }
    Ok(sha)
}

pub fn merge_base(root: &Path, base: &str, head: &str) -> Result<String, Error> {
    let sha = py::strip(&git(root, &["merge-base", base, head], false)?).to_string();
    if sha.is_empty() {
        return Err(ledger(format!("{base} and {head} have no merge base")));
    }
    Ok(sha)
}

pub fn common_dir(root: &Path) -> Result<PathBuf, Error> {
    Ok(PathBuf::from(py::strip(&git(
        root,
        &["rev-parse", "--path-format=absolute", "--git-common-dir"],
        true,
    )?)))
}

pub fn tree_is_clean(root: &Path) -> Result<bool, Error> {
    Ok(py::strip(&git(root, &["status", "--porcelain"], true)?).is_empty())
}

/// The lane set G(t), each lane's class and unit, and D(L, t): what the plan reads of stage M1.
pub trait Provider {
    /// `judged` is false for a tree only compared with the judged one (`lane_digest.lanes`).
    fn lanes(&mut self, rev: &str, decls_from: Option<&str>, judged: bool)
        -> Result<Vec<J>, Error>;
    fn digest(
        &mut self,
        rev: &str,
        lane_id: &str,
        decls_from: Option<&str>,
    ) -> Result<String, Error>;
    /// None when the provider cannot say why.
    fn explain(&mut self, base: &str, head: &str, lane_id: &str) -> Result<Option<String>, Error>;
}

/// `LaneDigest`: the digest module, where a tree it cannot read is a plan that cannot be made
/// (exit 2, with the module's sentence).
pub struct LaneDigest {
    pub digester: Digester,
}

impl LaneDigest {
    pub fn new(root: &Path) -> LaneDigest {
        LaneDigest {
            digester: Digester::new(root),
        }
    }
}

fn read<T>(got: Result<T, Error>) -> Result<T, Error> {
    got.map_err(|err| match err {
        Error::Digest(m) | Error::Graph(m) | Error::Git(m) => Error::Ledger(m),
        other => other,
    })
}

impl Provider for LaneDigest {
    fn lanes(
        &mut self,
        rev: &str,
        decls_from: Option<&str>,
        judged: bool,
    ) -> Result<Vec<J>, Error> {
        read(
            self.digester
                .lanes(rev, &Default::default(), decls_from, judged),
        )
    }

    fn digest(
        &mut self,
        rev: &str,
        lane_id: &str,
        decls_from: Option<&str>,
    ) -> Result<String, Error> {
        read(self.digester.digest(rev, lane_id, None, decls_from))
    }

    fn explain(&mut self, base: &str, head: &str, lane_id: &str) -> Result<Option<String>, Error> {
        read(self.digester.explain(base, head, lane_id, None)).map(Some)
    }
}

/// The first `n` characters, as `s[:n]`.
fn head_chars(s: &str, n: usize) -> &str {
    s.char_indices().nth(n).map_or(s, |(i, _)| &s[..i])
}

fn classes_repr() -> String {
    format!(
        "({})",
        CLASSES
            .iter()
            .map(|c| py::py_repr_str(c))
            .collect::<Vec<_>>()
            .join(", ")
    )
}

fn repr_of(value: Option<&J>) -> String {
    value.map_or("None".to_string(), py::py_repr)
}

/// `lane_table`: G(rev) by lane id, each entry checked for the fields the plan reads; `judged`
/// is false for a tree only compared with the judged one.
pub fn lane_table(
    provider: &mut dyn Provider,
    rev: &str,
    decls_from: Option<&str>,
    judged: bool,
) -> Result<IndexMap<String, J>, Error> {
    let mut out: IndexMap<String, J> = IndexMap::new();
    for lane in provider.lanes(rev, decls_from, judged)? {
        let lane_id = match lane.get("id") {
            Some(J::Str(id)) if !id.is_empty() => id.clone(),
            _ => {
                return Err(ledger(format!(
                    "the lane set at {} holds an entry with no id: {}",
                    head_chars(rev, 12),
                    py::py_repr(&lane)
                )))
            }
        };
        let class = lane
            .get("class")
            .and_then(J::as_str)
            .filter(|c| CLASSES.contains(c));
        let Some(class) = class else {
            return Err(ledger(format!(
                "lane {lane_id}: class {} is none of {}",
                repr_of(lane.get("class")),
                classes_repr()
            )));
        };
        let named = lane
            .get("unit")
            .and_then(|u| u.get("name"))
            .and_then(J::as_str)
            == Some(lane_id.as_str());
        if class != "S" && !(matches!(lane.get("unit"), Some(J::Dict(_))) && named) {
            return Err(ledger(format!(
                "lane {lane_id}: its unit is not a plan line named {lane_id}"
            )));
        }
        if out.contains_key(&lane_id) {
            return Err(ledger(format!("lane {lane_id} is in the lane set twice")));
        }
        out.insert(lane_id, lane);
    }
    Ok(out)
}

pub fn split_id(lane_id: &str) -> (String, Option<String>) {
    crate::digest::split_id(lane_id)
}

/// The dispatch script, whose layers' guarded legs are read for their labels.
pub const RUNCI: &str = "scripts/run-ci.sh";
/// The test records (`scripts/lib/test_sets.py`): `<layer>.txt` and the pending files a run wrote.
pub const TEST_SETS: &str = "deploy/test-sets";

/// `_RECORD_PATH`: a record or a pending file, its layer in group 1 or 2.
fn record_path_re() -> &'static Re {
    static RE: OnceLock<Re> = OnceLock::new();
    RE.get_or_init(|| {
        Re::new(
            r"^deploy/test-sets/([A-Za-z0-9]+)\.txt$|^deploy/test-sets/pending/([A-Za-z0-9]+)\.[0-9a-f]+\.txt$",
            pyre::NONE,
        )
    })
}

/// `_RECORD_ROW`: a row of a record, its label (`label_key`) in group 1.
fn record_row_re() -> &'static Re {
    static RE: OnceLock<Re> = OnceLock::new();
    RE.get_or_init(|| Re::new(r#"^"([^"]*?) :: [^"]*" = ""#, pyre::NONE))
}

/// `_LEG_LABEL`: a guarded leg where a command starts, and its label as written.
fn leg_label_re() -> &'static Re {
    static RE: OnceLock<Re> = OnceLock::new();
    RE.get_or_init(|| {
        Re::new(
            r#"(?:^[ \t]*|[;&|(!][ \t]*|(?:^|[ \t])(?:then|do|else|if|--)[ \t]+)_runci_guarded_test[ \t]+("[^"\n]*"|'[^'\n]*'|[^\s;&|()<>"'`]+)"#,
            pyre::M,
        )
    })
}

/// A label as a record's row writes it (`test_legs.escape`).
pub fn label_key(label: &str) -> String {
    let mut out = String::new();
    for ch in label.chars() {
        if matches!(ch, '%' | '"' | '\\') || (ch as u32) < 0x20 || ch as u32 == 0x7F {
            out.push_str(&format!("%{:02X}", ch as u32));
        } else {
            out.push(ch);
        }
    }
    out.trim_matches(' ').to_string()
}

/// `leg_labels`: the labels of the guarded legs each layer of a dispatch script reaches through
/// the functions its own function names, as a record writes them. A label with an expansion is
/// left out: its name is known only when it runs, and `test_legs.py --verdict` holds it then.
pub fn leg_labels(text: &str) -> Result<BTreeMap<String, BTreeSet<String>>, Error> {
    let funcs = parse_shell(text)
        .map_err(|e| ledger(format!("{RUNCI} cannot be read for its legs: {}", e.0)))?
        .funcs;
    let mut out: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    for m in crate::runci_plan::dispatch_re().finditer(text) {
        let labels = out.entry(m.g(1).to_string()).or_default();
        for name in function_closure(&funcs, [m.g(2)]) {
            for leg in leg_label_re().finditer(&funcs[&name]) {
                let written = leg.g(1);
                let label = if written.starts_with(['"', '\'']) {
                    &written[1..written.len() - 1]
                } else {
                    written
                };
                if !label.is_empty() && !label.contains(['$', '`', '\\']) {
                    labels.insert(label_key(label));
                }
            }
        }
    }
    Ok(out)
}

/// `unrecorded_at`: the labels of each layer's guarded legs that no row of its record or of a
/// pending file holds at `rev`, by layer; a layer that has them all is left out. A record is
/// written only from what a verification run printed, so a leg with no row was never run there:
/// its lane is not verified, whatever receipt its digest holds.
pub fn unrecorded_at(root: &Path, rev: &str) -> Result<BTreeMap<String, Vec<String>>, Error> {
    let text = git(root, &["show", &format!("{rev}:{RUNCI}")], false)?;
    if text.is_empty() {
        return Ok(BTreeMap::new());
    }
    let labels = leg_labels(&text)?;
    let pattern = format!("{TEST_SETS}/*.txt");
    let found = git(
        root,
        &[
            "grep",
            "--full-name",
            "-I",
            "-e",
            "^\"",
            rev,
            "--",
            &pattern,
        ],
        false,
    )?;
    let prefix = format!("{rev}:");
    let mut recorded: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    for line in found.lines() {
        let line = line.strip_prefix(&prefix).unwrap_or(line);
        let Some((path, row)) = line.split_once(':') else {
            continue;
        };
        if let (Some(at), Some(got)) = (record_path_re().match_(path), record_row_re().match_(row))
        {
            let layer = at.get(1).or_else(|| at.get(2)).unwrap_or("");
            recorded
                .entry(layer.to_string())
                .or_default()
                .insert(got.g(1).to_string());
        }
    }
    let none = BTreeSet::new();
    Ok(labels
        .into_iter()
        .filter_map(|(layer, want)| {
            let have = recorded.get(&layer).unwrap_or(&none);
            let missing: Vec<String> = want.difference(have).cloned().collect();
            (!missing.is_empty()).then_some((layer, missing))
        })
        .collect())
}

pub fn store_root(root: &Path) -> Result<PathBuf, Error> {
    Ok(common_dir(root)?.join(STORE_DIR))
}

/// `safe`: a lane name as one path segment.
pub fn safe(name: &str) -> String {
    name.chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || "_.-".contains(c) {
                c
            } else {
                '_'
            }
        })
        .collect()
}

pub fn digest_dir(root: &Path, lane_id: &str, digest: &str) -> Result<PathBuf, Error> {
    Ok(digest_dir_in(&store_root(root)?, lane_id, digest))
}

fn digest_dir_in(store: &Path, lane_id: &str, digest: &str) -> PathBuf {
    let (lane, _) = split_id(lane_id);
    store
        .join(safe(&lane))
        .join(head_chars(digest, 2))
        .join(digest)
}

fn token_hex(n: usize) -> Result<String, Error> {
    let mut bytes = vec![0u8; n];
    std::fs::File::open("/dev/urandom")
        .and_then(|mut f| f.read_exact(&mut bytes))
        .map_err(|e| uncaught("OSError", e))?;
    Ok(hex(&bytes))
}

/// `publish`: write `data` at `path` by link(2) from a temporary name beside it; false when the
/// name already existed. An existing file is never replaced.
pub fn publish(path: &Path, data: &[u8]) -> Result<bool, Error> {
    let parent = path.parent().unwrap_or(Path::new("."));
    std::fs::create_dir_all(parent).map_err(|e| uncaught("OSError", e))?;
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let tmp = parent.join(format!(
        ".{name}.{}.{}.tmp",
        std::process::id(),
        token_hex(4)?
    ));
    std::fs::write(&tmp, data).map_err(|e| uncaught("OSError", e))?;
    let linked = std::fs::hard_link(&tmp, path);
    let removed = std::fs::remove_file(&tmp);
    let published = match linked {
        Ok(()) => true,
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => false,
        Err(e) => return Err(uncaught("OSError", e)),
    };
    removed.map_err(|e| uncaught("OSError", e))?;
    Ok(published)
}

/// `encode`: a receipt's bytes.
pub fn encode(record: &J) -> Vec<u8> {
    (dumps(record, Dump::SORTED_COMPACT) + "\n").into_bytes()
}

pub fn write_receipt(root: &Path, record: &J) -> Result<PathBuf, Error> {
    write_receipt_in(&store_root(root)?, record)
}

/// `write_receipt` into the receipt store `store`, which need not be a clone's.
pub fn write_receipt_in(store: &Path, record: &J) -> Result<PathBuf, Error> {
    let data = encode(record);
    let s = |k: &str| {
        record
            .get(k)
            .map(|v| py::py_str(Some(v)))
            .unwrap_or_default()
    };
    let path =
        digest_dir_in(store, &s("lane_id"), &s("digest")).join(format!("{}.json", sha(&data)));
    publish(&path, &data)?;
    Ok(path)
}

/// `int(x or 0)`, the order key of a receipt.
fn int_or_zero(value: Option<&J>) -> Result<i128, Error> {
    match value {
        None | Some(J::Null) | Some(J::Bool(false)) => Ok(0),
        Some(J::Bool(true)) => Ok(1),
        Some(J::Int(n)) => Ok(*n as i128),
        Some(J::Str(s)) if s.is_empty() => Ok(0),
        Some(J::Str(s)) => {
            let t = py::strip(s).replace('_', "");
            t.parse::<i128>().map_err(|_| {
                uncaught(
                    "ValueError",
                    format!(
                        "invalid literal for int() with base 10: {}",
                        py::py_repr_str(s)
                    ),
                )
            })
        }
        Some(J::List(v)) if v.is_empty() => Ok(0),
        Some(J::Dict(v)) if v.is_empty() => Ok(0),
        Some(other) => Err(uncaught(
            "TypeError",
            format!(
                "int() argument must be a string, a bytes-like object or a real number, not {}",
                py::py_repr(other)
            ),
        )),
    }
}

/// `receipts`: the sound receipts of one lane at one digest, oldest first. One whose bytes do not
/// hash to its name, or that names another lane or digest, is reported and left out.
pub fn receipts(root: &Path, lane_id: &str, digest: &str) -> Result<Vec<J>, Error> {
    sound_receipts(&digest_dir(root, lane_id, digest)?, lane_id, digest, None)
}

/// `receipts` of the receipt store `store`, which need not be a clone's.
pub fn receipts_in(store: &Path, lane_id: &str, digest: &str) -> Result<Vec<J>, Error> {
    sound_receipts(
        &digest_dir_in(store, lane_id, digest),
        lane_id,
        digest,
        None,
    )
}

/// The sound receipts of the directory `here` of one lane at one digest, oldest first. A sound
/// record of another lane id of the lane `kin` (another part of a parted lane) is left out
/// without a word: the parts share their lane's directory.
fn sound_receipts(
    here: &Path,
    lane_id: &str,
    digest: &str,
    kin: Option<&str>,
) -> Result<Vec<J>, Error> {
    if !here.is_dir() {
        return Ok(vec![]);
    }
    let mut names: Vec<String> = std::fs::read_dir(here)
        .map_err(|e| uncaught("OSError", e))?
        .filter_map(|entry| entry.ok())
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .filter(|name| name.ends_with(".json"))
        .collect();
    names.sort();
    let mut out: Vec<(i128, String, J)> = Vec::new();
    for name in names {
        let path = here.join(&name);
        let data = std::fs::read(&path).map_err(|e| uncaught("OSError", e))?;
        let record = serde_json::from_slice::<serde_json::Value>(&data)
            .ok()
            .map(|v| J::from_serde(&v));
        let stem = &name[..name.len() - ".json".len()];
        let sound = match &record {
            Some(r @ J::Dict(_)) => {
                sha(&data) == stem
                    && r.get("digest") == Some(&J::s(digest))
                    && r.get("lane_id") == Some(&J::s(lane_id))
            }
            _ => false,
        };
        let sibling = |r: &J| {
            kin.is_some_and(|lane| {
                sha(&data) == stem
                    && r.get("digest") == Some(&J::s(digest))
                    && r.get("lane_id")
                        .and_then(J::as_str)
                        .is_some_and(|other| split_id(other).0 == lane)
            })
        };
        if !sound && record.as_ref().is_some_and(sibling) {
            continue;
        }
        let Some(record) = record.filter(|_| sound) else {
            eprintln!(
                "gate-ledger: ignored receipt {}: its bytes, digest or lane are not its key",
                path.display()
            );
            continue;
        };
        let ns = int_or_zero(record.get("recorded_ns"))?;
        let ended = py::py_str(record.get("ended"));
        out.push((ns, ended, record));
    }
    out.sort_by(|a, b| (a.0, &a.1).cmp(&(b.0, &b.1)));
    Ok(out.into_iter().map(|(_, _, r)| r).collect())
}

fn verdict_of(record: &J) -> Option<&str> {
    record.get("verdict").and_then(J::as_str)
}

/// `latest_verdict`: the newest receipt with a verdict (pass or fail).
pub fn latest_verdict(root: &Path, lane_id: &str, digest: &str) -> Result<Option<J>, Error> {
    Ok(receipts(root, lane_id, digest)?
        .into_iter()
        .rfind(|r| matches!(verdict_of(r), Some("pass" | "fail"))))
}

/// `is_ancestor`: whether `commit` is `head` or one of its ancestors; false for a commit this
/// clone lacks.
pub fn is_ancestor(root: &Path, commit: &str, head: &str) -> Result<bool, Error> {
    let mut cmd = Command::new("git");
    cmd.arg("-C")
        .arg(root)
        .args(["merge-base", "--is-ancestor", commit, head])
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    for key in GIT_PINS {
        cmd.env_remove(key);
    }
    let run = cmd.status().map_err(|e| uncaught("FileNotFoundError", e))?;
    Ok(run.success())
}

/// `line_verdict`: the newest measured receipt of the lane, at any digest, judged on `head` or
/// an ancestor of it: what this line of history last said of the lane (only-red).
pub fn line_verdict(root: &Path, lane_id: &str, head: &str) -> Result<Option<J>, Error> {
    let (lane, _) = split_id(lane_id);
    let here = store_root(root)?.join(safe(&lane));
    if !here.is_dir() {
        return Ok(None);
    }
    let listed = |dir: &Path| -> Result<Vec<PathBuf>, Error> {
        let mut out: Vec<PathBuf> = std::fs::read_dir(dir)
            .map_err(|e| uncaught("OSError", e))?
            .filter_map(|entry| entry.ok())
            .map(|entry| entry.path())
            .filter(|p| p.is_dir())
            .collect();
        out.sort();
        Ok(out)
    };
    let mut found: Vec<(i128, String, J)> = Vec::new();
    for prefix in listed(&here)? {
        for directory in listed(&prefix)? {
            let digest = directory
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default();
            for rec in sound_receipts(&directory, lane_id, &digest, Some(&lane))? {
                if matches!(verdict_of(&rec), Some("pass" | "fail"))
                    && matches!(rec.get("commit"), Some(J::Str(_)))
                {
                    let ns = int_or_zero(rec.get("recorded_ns"))?;
                    let ended = py::py_str(rec.get("ended"));
                    found.push((ns, ended, rec));
                }
            }
        }
    }
    found.sort_by(|a, b| (a.0, &a.1).cmp(&(b.0, &b.1)));
    for (_, _, rec) in found.into_iter().rev() {
        let commit = py::py_str(rec.get("commit"));
        if is_ancestor(root, &commit, head)? {
            return Ok(Some(rec));
        }
    }
    Ok(None)
}

/// `verdicts_of`: the measured verdicts of one key's receipts, oldest first.
pub fn verdicts_of(recs: &[J]) -> Vec<String> {
    recs.iter()
        .filter_map(verdict_of)
        .filter(|v| matches!(*v, "pass" | "fail"))
        .map(str::to_string)
        .collect()
}

/// `standing`: what one key's verdicts say together; a key holding a pass and a fail is
/// "flaky" whichever came last, and a flaky key is never a pass.
pub fn standing(verdicts: &[String]) -> Option<&'static str> {
    let pass = verdicts.iter().any(|v| v == "pass");
    let fail = verdicts.iter().any(|v| v == "fail");
    match (pass, fail) {
        (true, true) => Some("flaky"),
        _ => verdicts
            .last()
            .map(|v| if v == "pass" { "pass" } else { "fail" }),
    }
}

/// `clone_id`: a random id for this clone, made once; it names no host, path or person.
pub fn clone_id(root: &Path) -> Result<String, Error> {
    let path = store_root(root)?.join(CLONE_ID);
    if !path.is_file() {
        publish(&path, format!("{}\n", token_hex(8)?).as_bytes())?;
    }
    let text = std::fs::read(&path).map_err(|e| uncaught("OSError", e))?;
    let text = String::from_utf8(text).map_err(|e| uncaught("UnicodeDecodeError", e))?;
    Ok(py::strip(&text).to_string())
}

static LAST_NS: AtomicU64 = AtomicU64::new(0);

/// `recorded_ns`: nanoseconds, strictly increasing within a process.
pub fn recorded_ns() -> u64 {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos() as u64);
    let mut last = LAST_NS.load(Ordering::SeqCst);
    loop {
        let next = now.max(last + 1);
        match LAST_NS.compare_exchange(last, next, Ordering::SeqCst, Ordering::SeqCst) {
            Ok(_) => return next,
            Err(seen) => last = seen,
        }
    }
}

/// `now`: UTC as `%Y-%m-%dT%H:%M:%SZ`.
pub fn now() -> String {
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs()) as i64;
    let (days, rem) = (secs.div_euclid(86_400), secs.rem_euclid(86_400));
    // Civil date of a day count (Howard Hinnant's days_from_civil, inverted).
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    format!(
        "{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}Z",
        rem / 3600,
        rem % 3600 / 60,
        rem % 60
    )
}

/// One lane of a plan; its state is run, inherited, unchanged, deferred or postsubmit.
#[derive(Clone, Debug)]
pub struct Row {
    pub lane: J,
    pub id: String,
    pub state: &'static str,
    pub digest: String,
    pub last: Option<J>,
    /// the entry of `deploy/quarantine.json` that holds the lane at this digest, if any
    pub quarantine: Option<J>,
    /// what the receipts at the digest say together (`standing`)
    pub stands: Option<&'static str>,
    /// the labels of the lane's legs its layer's test record holds no row of (`unrecorded_at`)
    pub unrecorded: Vec<String>,
    /// of an only-red row with no verdict at its digest, what this line last said of the lane at
    /// other inputs (`line_verdict`)
    pub line: Option<J>,
}

impl Row {
    fn new(lane: &J, state: &'static str, digest: &str, last: Option<J>) -> Row {
        let id = lane.get("id").and_then(J::as_str).unwrap_or("").to_string();
        Row {
            lane: lane.clone(),
            id,
            state,
            digest: digest.to_string(),
            last,
            quarantine: None,
            stands: None,
            unrecorded: Vec::new(),
            line: None,
        }
    }
}

#[derive(Clone, Debug)]
pub struct Plan {
    pub mode: String,
    /// the base as given (a ref), not the merge base the plan compares with
    pub base: String,
    pub head: String,
    pub rows: Vec<Row>,
    pub refused: bool,
    pub tier: Option<String>,
}

impl Plan {
    pub fn to_run(&self) -> Vec<String> {
        self.rows
            .iter()
            .filter(|r| r.state == "run")
            .map(|r| r.id.clone())
            .collect()
    }

    pub fn flaky(&self) -> Vec<String> {
        self.rows
            .iter()
            .filter(|r| r.state == "flaky")
            .map(|r| r.id.clone())
            .collect()
    }
}

fn class_of(lane: &J) -> &str {
    lane.get("class").and_then(J::as_str).unwrap_or("")
}

/// `held_by`: whether a plan made for `tier` runs this lane; a presubmit plan refuses a lane
/// the tier's checks refuse rather than guess which tier was meant.
pub fn held_by(lane: &J, tier: Option<&str>) -> Result<bool, Error> {
    if tier != Some("presubmit") {
        return Ok(true);
    }
    let id = lane.get("id").and_then(J::as_str).unwrap_or("");
    let declared = lane.get("tier").and_then(J::as_str).unwrap_or("");
    if !TIERS.contains(&declared) {
        return Err(ledger(format!(
            "lane {id} declares no tier in scripts/lib/lanes.toml (runci_plan.py --check refuses \
             it): one of {}",
            TIERS.join(", ")
        )));
    }
    if declared == "presubmit" && matches!(lane.get("opaque"), Some(J::Bool(true))) {
        return Err(ledger(format!(
            "lane {id} is declared presubmit and is opaque, so every change would select it \
             (the check of the lane digests refuses it)"
        )));
    }
    Ok(declared == "presubmit")
}

/// `make_plan`: the rows of one plan mode between a base and a head, for every tier.
pub fn make_plan(
    root: &Path,
    provider: &mut dyn Provider,
    mode: &str,
    base: &str,
    head: &str,
    reason: Option<&str>,
) -> Result<Plan, Error> {
    make_tier_plan(root, provider, mode, base, head, reason, None)
}

/// `quarantine_gate.QUARANTINE`: the quarantine list, read from the judged tree.
pub const QUARANTINE: &str = "deploy/quarantine.json";
/// `quarantine_gate.SCOPES`.
const QUARANTINE_SCOPES: [&str; 2] = ["digest", "lane"];

/// `today_utc`: the day of a plan or a record, as `YYYY-MM-DD`.
pub fn today_utc() -> String {
    now()[..10].to_string()
}

/// `quarantine_gate._date`: a value that is a real calendar day written `YYYY-MM-DD`.
fn iso_date(value: Option<&J>) -> Option<String> {
    let s = value?.as_str()?;
    let b = s.as_bytes();
    let shaped = b.len() == 10
        && b.iter().enumerate().all(|(i, c)| {
            if i == 4 || i == 7 {
                *c == b'-'
            } else {
                c.is_ascii_digit()
            }
        });
    if !shaped {
        return None;
    }
    let (y, m, d): (i64, u32, u32) = (
        s[..4].parse().ok()?,
        s[5..7].parse().ok()?,
        s[8..].parse().ok()?,
    );
    let leap = y % 4 == 0 && (y % 100 != 0 || y % 400 == 0);
    let days = match m {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 if leap => 29,
        2 => 28,
        _ => return None,
    };
    (y >= 1 && (1..=days).contains(&d)).then(|| s.to_string())
}

/// `quarantine_gate.expiry_of`: the day an entry lapses on, its last renewal's `until` else its
/// own `expires`.
pub fn expiry_of(entry: &J) -> Option<String> {
    if let Some(J::List(renewals)) = entry.get("renewals") {
        if let Some(last @ J::Dict(_)) = renewals.last() {
            return iso_date(last.get("until"));
        }
    }
    iso_date(entry.get("expires"))
}

/// `quarantine_gate.active`: the entry that holds lane `lane_id` (or the lane its part belongs
/// to) at `digest` on `today`, at that digest or at every one, and not lapsed.
pub fn active(entries: &[J], lane_id: &str, digest: &str, today: &str) -> Option<J> {
    let lane = lane_id.split(':').next().unwrap_or(lane_id);
    entries
        .iter()
        .find(|entry| {
            let Some(named) = entry.get("lane").and_then(J::as_str) else {
                return false;
            };
            if named != lane_id && named != lane {
                return false;
            }
            let scope = entry.get("scope").and_then(J::as_str);
            if scope == Some("digest") && entry.get("digest").and_then(J::as_str) != Some(digest) {
                return false;
            }
            if !scope.is_some_and(|s| QUARANTINE_SCOPES.contains(&s)) {
                return false;
            }
            expiry_of(entry).is_some_and(|lapse| today <= lapse.as_str())
        })
        .cloned()
}

/// `quarantine_at`: the entries of the quarantine list as the tree of `rev` holds it; none when
/// it holds no list, or one `quarantine_gate.load` cannot read (said on `err`).
pub fn quarantine_at(root: &Path, rev: &str, err: &mut dyn FnMut(&str)) -> Result<Vec<J>, Error> {
    let text = git(root, &["show", &format!("{rev}:{QUARANTINE}")], false)?;
    if text.is_empty() {
        return Ok(vec![]);
    }
    let shape = format!("FIELD {QUARANTINE}: an object with an `entries` list");
    let problem = match py::json_loads(text.as_bytes()) {
        Err(e) => format!("FIELD {QUARANTINE}: not JSON ({e})"),
        Ok(value) => match J::from_serde(&value) {
            doc @ J::Dict(_) => match doc.get("entries") {
                Some(J::List(items)) => {
                    return Ok(items
                        .iter()
                        .filter(|e| matches!(e, J::Dict(_)))
                        .cloned()
                        .collect())
                }
                _ => shape,
            },
            _ => shape,
        },
    };
    err(&format!(
        "gate-ledger: {problem}; no lane is quarantined at {}",
        head_chars(rev, 12)
    ));
    Ok(vec![])
}

/// `held_line`: the quarantine entry a lane is held by, as a plan and a record print it.
pub fn held_line(entry: &J) -> String {
    let expiry = expiry_of(entry).unwrap_or_else(|| "?".to_string());
    let at = if entry.get("scope").and_then(J::as_str) == Some("digest") {
        format!(
            "digest {}",
            head_chars(&py::py_str(entry.get("digest")), 12)
        )
    } else {
        "every digest".to_string()
    };
    format!(
        "quarantined by the entry of {} at {at} (debt {}), expires {expiry}; its verdict does not block",
        py::py_str(entry.get("lane")),
        py::py_str(entry.get("debt"))
    )
}

/// `make_plan` with its `tier`: a presubmit plan prints a postsubmit lane it would run as
/// `postsubmit` and does not run it.
pub fn make_tier_plan(
    root: &Path,
    provider: &mut dyn Provider,
    mode: &str,
    base: &str,
    head: &str,
    reason: Option<&str>,
    tier: Option<&str>,
) -> Result<Plan, Error> {
    make_plan_on(
        root,
        provider,
        mode,
        base,
        head,
        reason,
        tier,
        None,
        &mut |line| eprintln!("{line}"),
    )
}

/// `make_plan` with its `today` (none: `today_utc`) and the sink of what it says on stderr.
#[allow(clippy::too_many_arguments)]
pub fn make_plan_on(
    root: &Path,
    provider: &mut dyn Provider,
    mode: &str,
    base: &str,
    head: &str,
    reason: Option<&str>,
    tier: Option<&str>,
    today: Option<&str>,
    err: &mut dyn FnMut(&str),
) -> Result<Plan, Error> {
    if !MODES.contains(&mode) {
        return Err(ledger(format!(
            "mode {} is none of {}",
            py::py_repr_str(mode),
            MODES.join(", ")
        )));
    }
    if let Some(t) = tier.filter(|t| !TIERS.contains(t)) {
        return Err(ledger(format!(
            "tier {} is none of {}",
            py::py_repr_str(t),
            TIERS.join(", ")
        )));
    }
    let head_sha = resolve(root, head)?;
    let lanes = lane_table(provider, &head_sha, None, true)?;
    let base_sha = if mode == "changed" {
        merge_base(root, base, &head_sha)?
    } else {
        String::new()
    };
    let base_lanes = if base_sha.is_empty() {
        IndexMap::new()
    } else {
        lane_table(provider, &base_sha, Some(&head_sha), false)?
    };
    let entries = quarantine_at(root, &head_sha, err)?;
    let unrecorded = if mode == "changed" {
        unrecorded_at(root, &head_sha)?
    } else {
        BTreeMap::new()
    };
    let today = today.map_or_else(today_utc, str::to_string);
    let mut ids: Vec<&String> = lanes.keys().collect();
    ids.sort();
    let mut rows = Vec::new();
    for lane_id in ids {
        let lane = &lanes[lane_id];
        if class_of(lane) == "S" {
            if mode != "only-red" {
                rows.push(Row::new(lane, "deferred", "", None));
            }
            continue;
        }
        let held = held_by(lane, tier)?;
        let digest = provider.digest(&head_sha, lane_id, None)?;
        let measured: Vec<J> = receipts(root, lane_id, &digest)?
            .into_iter()
            .filter(|r| matches!(verdict_of(r), Some("pass" | "fail")))
            .collect();
        let stands = standing(&verdicts_of(&measured));
        let last = measured.last().cloned();
        let mut moved_from: Option<J> = None;
        let state = if mode == "all" {
            "run"
        } else if mode == "only-red" {
            match stands {
                Some("fail") => "run",
                Some("flaky") => "flaky",
                // No verdict at these inputs: red when this line judged the lane at other
                // inputs, since a repair moves the digest of what it repairs (and a later commit
                // that of a lane it passed). A lane this line never judged is the changed plan's.
                None => {
                    moved_from = line_verdict(root, lane_id, &head_sha)?;
                    if moved_from.is_none() {
                        continue;
                    }
                    "run"
                }
                _ => continue,
            }
        } else if base_lanes.contains_key(lane_id)
            && provider.digest(&base_sha, lane_id, Some(&head_sha))? == digest
        {
            "unchanged"
        } else if stands == Some("flaky") {
            "flaky"
        } else if stands == Some("pass") {
            "inherited"
        } else {
            "run"
        };
        // No verification run has printed these legs' tests, so neither the base's admission nor
        // a pass here verified them: the lane runs, and its run writes the record.
        let unrun = match unrecorded.get(&split_id(lane_id).0) {
            Some(labels) if matches!(state, "unchanged" | "inherited") => labels.clone(),
            _ => Vec::new(),
        };
        let state = if unrun.is_empty() { state } else { "run" };
        let state = if matches!(state, "run" | "flaky") && !held {
            "postsubmit"
        } else {
            state
        };
        let entry = if matches!(state, "run" | "flaky") {
            active(&entries, lane_id, &digest, &today)
        } else {
            None
        };
        // A quarantined lane still runs, as an observation that never blocks; one that already
        // failed or flaked at these inputs is printed and not run again by a changed plan.
        let state = if entry.is_some()
            && (state == "flaky" || (mode == "changed" && stands == Some("fail")))
        {
            "quarantined"
        } else {
            state
        };
        let mut row = Row::new(lane, state, &digest, last);
        row.quarantine = entry;
        row.stands = stands;
        row.line = moved_from;
        if state == "run" {
            row.unrecorded = unrun;
        }
        rows.push(row);
    }
    let mut refused = false;
    if mode == "all" && reason.is_none_or(str::is_empty) {
        for r in rows.iter().filter(|r| r.state == "run") {
            if !receipts(root, &r.id, &r.digest)?.is_empty() {
                refused = true;
                break;
            }
        }
    }
    Ok(Plan {
        mode: mode.to_string(),
        base: base.to_string(),
        head: head_sha,
        rows,
        refused,
        tier: tier.map(str::to_string),
    })
}

/// Python's truth value of a JSON value.
fn truthy(value: Option<&J>) -> bool {
    match value {
        None | Some(J::Null) | Some(J::Bool(false)) | Some(J::Int(0)) => false,
        Some(J::Str(s)) => !s.is_empty(),
        Some(J::List(v)) => !v.is_empty(),
        Some(J::Dict(v)) => !v.is_empty(),
        _ => true,
    }
}

fn field(last: &J, key: &str) -> String {
    py::py_str(last.get(key))
}

/// `describe`: one row of the printed plan.
pub fn describe(row: &Row) -> String {
    let id = &row.id;
    if let ("quarantined", Some(entry)) = (row.state, &row.quarantine) {
        let seen = if row.stands == Some("fail") {
            "failed"
        } else {
            "passed and failed"
        };
        return format!(
            "  quarantined {id}  {seen} at digest {}; not run again here\n             {}",
            head_chars(&row.digest, 12),
            held_line(entry)
        );
    }
    match (row.state, &row.last) {
        ("deferred", _) => {
            return format!(
                "  deferred   {id}  class S: judged by its sample after the merge, not here"
            )
        }
        ("postsubmit", _) => {
            return format!(
                "  postsubmit {id}  tier postsubmit: judged on main after the landing, not here"
            )
        }
        ("flaky", _) => {
            return format!(
                "  flaky      {id}  passed and failed at digest {}; not run again here",
                head_chars(&row.digest, 12)
            )
        }
        ("unchanged", _) => {
            return format!(
                "  unchanged  {id}  same inputs as the base; judged when the base was admitted"
            )
        }
        ("inherited", Some(last)) => {
            let said = if truthy(last.get("reason")) {
                format!(", reason: {}", field(last, "reason"))
            } else {
                String::new()
            };
            return format!(
                "  inherited  {id}  pass on {} (digest {}, {}{said})",
                head_chars(&field(last, "commit"), 12),
                head_chars(&row.digest, 12),
                field(last, "ended")
            );
        }
        _ => {}
    }
    let why = match &row.last {
        _ if !row.unrecorded.is_empty() => format!(
            "no test record of its leg(s) {} ({TEST_SETS}); this run writes it",
            row.unrecorded.join(", ")
        ),
        _ if row.line.is_some() => {
            let line = row.line.as_ref().expect("a line verdict");
            format!(
                "no verdict at digest {}; this line judged it {} on {} at digest {}",
                head_chars(&row.digest, 12),
                field(line, "verdict"),
                head_chars(&field(line, "commit"), 12),
                head_chars(&field(line, "digest"), 12)
            )
        }
        None => format!("no verdict at digest {}", head_chars(&row.digest, 12)),
        Some(last) if verdict_of(last) == Some("pass") => {
            format!(
                "pass on {} already; run again by --all --reason",
                head_chars(&field(last, "commit"), 12)
            )
        }
        Some(last) => format!(
            "fail on {} at {} (exit {})",
            head_chars(&field(last, "commit"), 12),
            field(last, "ended"),
            field(last, "exit")
        ),
    };
    let why = match &row.quarantine {
        Some(entry) => format!("{why}\n             {}", held_line(entry)),
        None => why,
    };
    format!("  run        {id}  {why}")
}

/// `print_plan`: the plan as printed, each run row explained when a provider is given.
pub fn print_plan(
    plan: &Plan,
    provider: Option<&mut dyn Provider>,
    out: &mut dyn FnMut(&str),
    err: &mut dyn FnMut(&str),
) -> Result<(), Error> {
    let mut counts: BTreeMap<&str, usize> = BTreeMap::new();
    for r in &plan.rows {
        *counts.entry(r.state).or_default() += 1;
    }
    let summary = counts
        .iter()
        .map(|(s, n)| format!("{n} {s}"))
        .collect::<Vec<_>>()
        .join(", ");
    let summary = if summary.is_empty() {
        "no lane".to_string()
    } else {
        summary
    };
    let base = if plan.base.is_empty() {
        "-"
    } else {
        plan.base.as_str()
    };
    let mode = match &plan.tier {
        None => plan.mode.clone(),
        Some(t) => format!("{} {t}", plan.mode),
    };
    out(&format!(
        "verify-once: {mode} {base}..{}: {summary}",
        head_chars(&plan.head, 12)
    ));
    let mut provider = provider;
    for r in &plan.rows {
        if r.state == "unchanged" {
            continue;
        }
        out(&describe(r));
        if let Some(p) = provider.as_deref_mut() {
            if r.state == "run" && !plan.base.is_empty() {
                if let Some(said) = p
                    .explain(&plan.base, &plan.head, &r.id)?
                    .filter(|s| !s.is_empty())
                {
                    out(&format!(
                        "             {}",
                        said.replace('\n', "\n             ")
                    ));
                }
            }
        }
    }
    if plan.refused {
        let judged = plan
            .rows
            .iter()
            .filter(|r| r.state == "run" && r.last.is_some())
            .count();
        err(&format!(
            "{REFUSAL_HEAD} the receipt store already holds a verdict for {judged} of {} lane(s) at these exact inputs.",
            plan.to_run().len()
        ));
        err("verify-once: run \x60bash scripts/verify-once.sh\x60 (the lanes whose inputs changed or failed) or \x60bash scripts/verify-once.sh --only-red\x60; a whole run is \x60bash scripts/verify-once.sh --all --reason '<why>'\x60, and every receipt keeps the reason.");
    }
    Ok(())
}

/// `is_exit`: an int that is not a bool.
fn is_exit(value: Option<&J>) -> bool {
    matches!(value, Some(J::Int(_)))
}

/// `list(x)` of a unit's argv.
fn argv_list(unit: &J) -> Result<J, Error> {
    match unit.get("argv") {
        None => Ok(J::List(vec![])),
        Some(J::List(items)) => Ok(J::List(items.clone())),
        Some(J::Str(s)) => Ok(J::List(s.chars().map(|c| J::s(c.to_string())).collect())),
        Some(J::Dict(items)) => Ok(J::List(
            items.iter().map(|(k, _)| J::s(k.clone())).collect(),
        )),
        Some(other) => Err(uncaught(
            "TypeError",
            format!("{} object is not iterable", py::py_repr(other)),
        )),
    }
}

/// `record`: a receipt per lane the results name; a unit with no exit status is written
/// unmeasured, which is no verdict. Returns the exit status.
#[allow(clippy::too_many_arguments)]
pub fn record(
    root: &Path,
    provider: &mut dyn Provider,
    mode: &str,
    head: &str,
    results: &Path,
    ids: &[String],
    reason: Option<&str>,
    started: &str,
    out: &mut dyn FnMut(&str),
    err: &mut dyn FnMut(&str),
) -> Result<i32, Error> {
    record_on(
        root, provider, mode, head, results, ids, reason, started, None, None, out, err,
    )
}

/// `LOGS_DIR`: where the store keeps the log of a run, by its SHA-256.
pub const LOGS_DIR: &str = "logs";

/// `keep_log`: the log of a bx call, kept in the store by its SHA-256 as `{"sha256", "ref"}`
/// (`ref` a path under the store); none when there is no file at `log`.
pub fn keep_log(root: &Path, log: &Path) -> Result<Option<J>, Error> {
    if !log.is_file() {
        return Ok(None);
    }
    let data = std::fs::read(log).map_err(|e| uncaught("OSError", e))?;
    let digest = sha(&data);
    let reference = format!("{LOGS_DIR}/{digest}.log");
    publish(&store_root(root)?.join(&reference), &data)?;
    Ok(Some(J::Dict(vec![
        ("sha256".into(), J::s(digest)),
        ("ref".into(), J::s(reference)),
    ])))
}

/// `record` with its `today` (none: `today_utc`) and the run's kept `log` (`keep_log`),
/// which every receipt names. A lane the judged tree's quarantine list holds at its digest is
/// recorded as any other and blocks nothing: its failure, its flake and its unmeasured run are
/// printed with the entry.
#[allow(clippy::too_many_arguments)]
pub fn record_on(
    root: &Path,
    provider: &mut dyn Provider,
    mode: &str,
    head: &str,
    results: &Path,
    ids: &[String],
    reason: Option<&str>,
    started: &str,
    today: Option<&str>,
    log: Option<&J>,
    out: &mut dyn FnMut(&str),
    err: &mut dyn FnMut(&str),
) -> Result<i32, Error> {
    let head_sha = resolve(root, head)?;
    if resolve(root, "HEAD")? != head_sha || !tree_is_clean(root)? {
        err("verify-once: the checkout changed while the lanes ran (dirty, untracked or HEAD moved); no receipt is written for bytes that were not the ones judged");
        return Ok(1);
    }
    let mut rows: IndexMap<String, J> = IndexMap::new();
    if results.is_file() {
        let data = std::fs::read(results).map_err(|e| uncaught("OSError", e))?;
        let text = String::from_utf8(data).map_err(|e| uncaught("UnicodeDecodeError", e))?;
        for line in py::splitlines(&text) {
            if py::strip(line).is_empty() {
                continue;
            }
            let value: serde_json::Value = serde_json::from_str(line)
                .map_err(|e| uncaught("json.decoder.JSONDecodeError", e))?;
            let row = J::from_serde(&value);
            if !matches!(row, J::Dict(_)) {
                return Err(uncaught(
                    "AttributeError",
                    "the results line is not an object",
                ));
            }
            rows.insert(py::py_str(row.get("name")), row);
        }
    }
    let lanes = lane_table(provider, &head_sha, None, true)?;
    let entries = quarantine_at(root, &head_sha, err)?;
    let today = today.map_or_else(today_utc, str::to_string);
    let executor = J::Dict(vec![
        ("kind".into(), J::s("author")),
        ("clone".into(), J::s(clone_id(root)?)),
    ]);
    let ended = now();
    let mut failed = 0;
    for lane_id in ids {
        let (Some(lane), Some(row)) = (lanes.get(lane_id), rows.get(lane_id)) else {
            let why = if lanes.contains_key(lane_id) {
                "bx reported no unit of it"
            } else {
                "not in the lane set"
            };
            out(&format!("  NO RESULT  {lane_id}: {why}"));
            failed += 1;
            continue;
        };
        let (verdict, exit_status, why) = run_verdict(row);
        let measured = exit_status.is_some();
        let exit_status = exit_status.as_ref();
        let (name, part) = split_id(lane_id);
        let unit = lane
            .get("unit")
            .ok_or_else(|| uncaught("KeyError", "'unit'"))?;
        let receipt = J::Dict(vec![
            ("schema".into(), J::Int(SCHEMA)),
            ("lane".into(), J::s(name)),
            ("lane_id".into(), J::s(lane_id.clone())),
            ("part_or_leg".into(), part.map_or(J::Null, J::s)),
            (
                "class".into(),
                lane.get("class").cloned().unwrap_or(J::Null),
            ),
            (
                "digest".into(),
                J::s(provider.digest(&head_sha, lane_id, None)?),
            ),
            (
                "manifest".into(),
                lane.get("manifest").cloned().unwrap_or(J::Null),
            ),
            ("argv".into(), argv_list(unit)?),
            ("verdict".into(), J::s(verdict)),
            ("exit".into(), exit_status.cloned().unwrap_or(J::Null)),
            ("unmeasured_why".into(), why.clone().map_or(J::Null, J::s)),
            ("ran".into(), J::Null),
            (
                "log_sha256".into(),
                log.and_then(|l| l.get("sha256"))
                    .cloned()
                    .unwrap_or(J::Null),
            ),
            (
                "log_ref".into(),
                log.and_then(|l| l.get("ref")).cloned().unwrap_or(J::Null),
            ),
            // The machine bx ran it on, and how many machines returned no verdict of it first
            // (`retried`, bx RFC 0004): a second run on the same machine classifies nothing.
            (
                "host".into(),
                match row.get("host") {
                    Some(host @ J::Str(_)) => host.clone(),
                    _ => J::Null,
                },
            ),
            (
                "retried".into(),
                match row.get("retried") {
                    Some(n) if is_exit(Some(n)) => n.clone(),
                    _ => J::Null,
                },
            ),
            ("executor".into(), executor.clone()),
            (
                "tools".into(),
                lane.get("tools").cloned().unwrap_or(J::Null),
            ),
            ("started".into(), J::s(started)),
            ("ended".into(), J::s(ended.clone())),
            ("commit".into(), J::s(head_sha.clone())),
            ("recorded_ns".into(), J::Int(recorded_ns() as i64)),
            ("mode".into(), J::s(mode)),
            (
                "reason".into(),
                reason.filter(|r| !r.is_empty()).map_or(J::Null, J::s),
            ),
        ]);
        write_receipt(root, &receipt)?;
        let shown = if measured {
            format!(" (exit {})", py::py_str(exit_status))
        } else {
            String::new()
        };
        let said = why.map(|w| format!(" ({w})")).unwrap_or_default();
        out(&format!("  {verdict:<10} {lane_id}{shown}{said}"));
        let digest = py::py_str(receipt.get("digest"));
        let flaky = verdict == "pass"
            && standing(&verdicts_of(&receipts(root, lane_id, &digest)?)) == Some("flaky");
        if flaky {
            out(&format!(
                "  flaky      {lane_id}  passed and failed at digest {}; change its inputs to clear it",
                head_chars(&digest, 12)
            ));
        }
        if flaky || verdict != "pass" {
            match active(&entries, lane_id, &digest, &today) {
                Some(entry) => out(&format!("  quarantined {lane_id}  {}", held_line(&entry))),
                None => failed += 1,
            }
        }
    }
    Ok(if failed > 0 { 1 } else { 0 })
}

/// `run_verdict`: a unit's verdict from its line of bx's results file, (verdict, exit, why it is
/// unmeasured). The verdict is the lane's own exit status: a run bx ended (`stopped`) or a unit it
/// never measured is unmeasured, so a hung machine neither fails a digest nor makes it flaky.
pub fn run_verdict(row: &J) -> (&'static str, Option<J>, Option<String>) {
    let exit_status = row.get("exit");
    let state = row.get("state").filter(|s| !matches!(s, J::Null));
    if !is_exit(exit_status) {
        let said = if truthy(state) {
            py::py_str(state)
        } else {
            "no state".to_string()
        };
        return (
            "unmeasured",
            None,
            Some(format!("bx measured no exit status ({said})")),
        );
    }
    if truthy(row.get("stopped")) {
        return (
            "unmeasured",
            None,
            Some(format!(
                "bx ended the run ({}), not the lane",
                py::py_str(row.get("stopped"))
            )),
        );
    }
    if let Some(s) = state {
        if !matches!(s.as_str(), Some("pass" | "fail")) {
            return (
                "unmeasured",
                None,
                Some(format!("bx says {}", py::py_str(Some(s)))),
            );
        }
    }
    let verdict = if exit_status == Some(&J::Int(0)) {
        "pass"
    } else {
        "fail"
    };
    (verdict, exit_status.cloned(), None)
}

/// `summary_lines`: one line per lane the change moved: lane, digest, verdict, executor class.
pub fn summary_lines(
    root: &Path,
    provider: &mut dyn Provider,
    base: &str,
    head: &str,
) -> Result<Vec<String>, Error> {
    let plan = make_plan(root, provider, "changed", base, head, None)?;
    let mut out = Vec::new();
    for r in &plan.rows {
        if r.state == "unchanged" || r.state == "deferred" {
            continue;
        }
        let (verdict, executor) = match &r.last {
            None => ("none".to_string(), "-".to_string()),
            Some(last) => {
                let executor = match last.get("executor") {
                    Some(e @ J::Dict(_)) if truthy(Some(e)) => py::py_str(e.get("kind")),
                    e if !truthy(e) => "None".to_string(),
                    _ => {
                        return Err(uncaught(
                            "AttributeError",
                            "the receipt's executor has no attribute 'get'",
                        ))
                    }
                };
                let verdict = if matches!(r.state, "flaky" | "quarantined") {
                    r.state.to_string()
                } else {
                    field(last, "verdict")
                };
                (verdict, executor)
            }
        };
        out.push(format!("{} {} {verdict} {executor}", r.id, r.digest));
    }
    Ok(out)
}

/// `units_for_root`: the plan lines bx runs for the lanes asked for.
pub fn units_for_root(
    root: &Path,
    provider: &mut dyn Provider,
    head: &str,
    ids: &[String],
) -> Result<Vec<J>, Error> {
    let lanes = lane_table(provider, &resolve(root, head)?, None, true)?;
    let mut out = Vec::new();
    for lane_id in ids {
        let Some(lane) = lanes.get(lane_id) else {
            return Err(ledger(format!(
                "no lane {lane_id} in the lane set at {head}"
            )));
        };
        if class_of(lane) == "S" {
            return Err(ledger(format!(
                "lane {lane_id} is class S: it is never judged here"
            )));
        }
        out.push(
            lane.get("unit")
                .cloned()
                .ok_or_else(|| uncaught("KeyError", "'unit'"))?,
        );
    }
    Ok(out)
}

#[cfg(test)]
mod tests;
