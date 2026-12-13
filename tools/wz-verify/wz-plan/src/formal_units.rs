// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
//! The units of Layer FM as a planner reads them (`scripts/lib/formal_units.py`, its reader's
//! half): each run the judge of the pinned SCE makes of a model, a part of the lane of its own,
//! read from the product of bx.toml's action `formal-units` (bx docs/rfc/0105), which bx makes
//! once for what it is made of and keeps. Which files a unit reads is the judge's to say; nothing
//! here computes it.

use crate::runci_plan::UNIT_NAME_MAX;
use serde_json::Value;
use sha2::{Digest as _, Sha256};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

/// `PRODUCT_SCHEMA`: the schema word of the product.
pub const PRODUCT_SCHEMA: &str = "wz-formal-units/1";
/// `PRODUCT_ACTION`: the product action of bx.toml that makes the units.
pub const PRODUCT_ACTION: &str = "formal-units";
/// `PRODUCT_DIR` and `PRODUCT_FILE`: where the action lays the units.
pub const PRODUCT_DIR: &str = "products/formal-units";
pub const PRODUCT_FILE: &str = "units.json";
/// The flag of bx that lays a product (bx docs/rfc/0105).
pub const PRODUCT_FLAG: &str = "--product";
/// `FORMAL_ROOT`: the directory of the models.
pub const FORMAL_ROOT: &str = "docs/formal/";
/// `API_TRACE_PART`: the part of the lane's trace checker.
pub const API_TRACE_PART: &str = "api-trace";
/// `UNIT_LINE`: what `unit_line` prefixes the hash of a unit's entry with.
pub const UNIT_LINE: &str = "formal-unit:";
/// `PRODUCT_INPUTS`: what the product is a function of, as git lists it (`product_key`).
pub const PRODUCT_INPUTS: [&str; 3] = ["docs/formal", "vendor/sce", "scripts/lib/formal_units.py"];
/// The variable that names the plan store, the directory it keeps one in otherwise under the git
/// common directory, and the store the products are kept in (`scripts/lib/plan_store.py`).
pub const PLAN_STORE_ENV: &str = "WZ_PLAN_STORE";
pub const PLAN_STORE_DIR: &str = "wz-plan-store";
pub const STORE: &str = "lane-digest/formal-units";
/// `BASES`: what a unit's memory rests on, the last a bound no measurement stands behind.
const BASES: [&str; 3] = ["measured", "stale", UNMEASURED];
const UNMEASURED: &str = "unmeasured";
const LANE: &str = "FM";
const SUFFIX_HEX: usize = 10;

/// One unit of the product: its part, its manifest, the judge's name of it, its kind and weight,
/// its key, each file the judge reads for it with the sha256 of its content, and the GB it says,
/// none in a product of before they were said.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Unit {
    pub part: String,
    pub manifest: String,
    pub unit: String,
    pub kind: String,
    pub weight: u64,
    pub key: String,
    pub inputs: Vec<(String, String)>,
    pub mem_gb: Option<i64>,
}

/// `Refused` (and `Unavailable`, `unavailable` set): a product this reader does not take, or
/// none to be had where no bx is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Refused {
    pub message: String,
    pub unavailable: bool,
}

fn refused(message: String) -> Refused {
    Refused {
        message,
        unavailable: false,
    }
}

fn sha(data: &[u8]) -> String {
    Sha256::digest(data)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

fn part_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-')
}

/// `part_name`: the part a unit of `manifest` named `unit` (`<module>/<unit>`) is planned by:
/// `<manifest>.<module>.<unit>` when it is of the characters a unit name holds and fits, else
/// those characters alone, cut to fit, and `-` and ten hexadecimal digits of the sha256 of the
/// name in full.
pub fn part_name(manifest: &str, unit: &str) -> Result<String, Refused> {
    let Some(where_) = manifest
        .strip_prefix(FORMAL_ROOT)
        .and_then(|m| m.strip_suffix("models.json"))
    else {
        return Err(refused(format!(
            "{manifest} is no manifest of {FORMAL_ROOT}"
        )));
    };
    let (module, rest) = unit.split_once('/').unwrap_or((unit, ""));
    if module.is_empty() || rest.is_empty() {
        return Err(refused(format!(
            "{manifest}: unit {unit:?} is no <module>/<unit>"
        )));
    }
    let where_ = where_.trim_matches('/');
    let named = if where_.is_empty() {
        "root".to_string()
    } else {
        where_.replace('/', ".")
    };
    let raw = format!("{named}.{module}.{rest}");
    let budget = UNIT_NAME_MAX - LANE.len() - 1;
    let first_alnum = |s: &str| s.chars().next().is_some_and(|c| c.is_ascii_alphanumeric());
    if raw.chars().all(part_char) && first_alnum(&raw) && raw.len() <= budget {
        return Ok(raw);
    }
    let suffix = format!("-{}", &sha(raw.as_bytes())[..SUFFIX_HEX]);
    let mut clean = String::new();
    let mut in_run = false;
    for c in raw.chars() {
        if part_char(c) {
            clean.push(c);
            in_run = false;
        } else if !in_run {
            clean.push('-');
            in_run = true;
        }
    }
    if !first_alnum(&clean) {
        clean.insert(0, 'u');
    }
    clean.truncate(budget - suffix.len());
    Ok(clean + &suffix)
}

/// Whether `path` is a path of the repository as `posixpath.normpath` leaves it: relative, and
/// no segment empty, `.` or `..`.
fn repository_path(path: &str) -> bool {
    !path.contains('\\')
        && path
            .split('/')
            .all(|s| !s.is_empty() && s != "." && s != "..")
}

fn is_sha256(s: &str) -> bool {
    s.len() == 64
        && s.bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

/// `_entry_memory`: the GB an entry says (`mem_gb`), the fields of its `memory` this reader does not
/// know left unread; none for an entry that says neither. Refused for one that does not say both its
/// GB and what they rest on, or lacks the measurement that basis has.
fn entry_memory(manifest: &str, unit: &str, entry: &Value) -> Result<Option<i64>, Refused> {
    let (mem_gb, said) = (entry.get("mem_gb"), entry.get("memory"));
    if mem_gb.is_none() && said.is_none() {
        return Ok(None);
    }
    let (mem_gb, said) = (mem_gb.unwrap_or(&Value::Null), said.unwrap_or(&Value::Null));
    let whole = |v: &Value| v.as_i64().filter(|n| *n >= 1);
    let count = |k: &str| said.get(k).and_then(whole);
    let basis = said
        .get("basis")
        .and_then(Value::as_str)
        .filter(|b| BASES.contains(b));
    let (Some(gb), Some(basis)) = (whole(mem_gb), basis) else {
        return Err(refused(format!(
            "{manifest}: unit {unit}: memory {mem_gb}, {said} says no GB and what they rest on"
        )));
    };
    let commit = said.get("commit").and_then(Value::as_str).unwrap_or("");
    let is_commit = commit.len() == 40
        && commit
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b));
    if basis != UNMEASURED
        && (count("samples").is_none() || count("max_kb").is_none() || !is_commit)
    {
        return Err(refused(format!(
            "{manifest}: unit {unit}: memory {said} names no measurement"
        )));
    }
    Ok(Some(gb))
}

/// One entry of the product as a [`Unit`].
fn read_entry(entry: &Value) -> Result<Unit, Refused> {
    let Some(manifest) = entry.get("manifest").and_then(Value::as_str) else {
        return Err(refused(format!(
            "a unit of the product names no manifest: {entry}"
        )));
    };
    let text = |k: &str| entry.get(k).and_then(Value::as_str);
    let (Some(unit), Some(kind)) = (text("unit"), text("kind").filter(|k| !k.is_empty())) else {
        return Err(refused(format!(
            "{manifest}: a plan line names no unit and kind: {entry}"
        )));
    };
    let Some(weight) = entry
        .get("weight")
        .and_then(Value::as_u64)
        .filter(|w| *w >= 1)
    else {
        return Err(refused(format!(
            "{manifest}: unit {unit}: weight is no count from 1"
        )));
    };
    let Some(key) = text("key").filter(|k| !k.is_empty()) else {
        return Err(refused(format!("{manifest}: unit {unit}: no key")));
    };
    let given = entry
        .get("inputs")
        .and_then(Value::as_array)
        .filter(|i| !i.is_empty());
    let Some(given) = given else {
        return Err(refused(format!(
            "{manifest}: unit {unit}: no inputs, though the judge reads its modules"
        )));
    };
    let mut inputs: Vec<(String, String)> = Vec::with_capacity(given.len());
    for input in given {
        let fields = input.as_object().filter(|o| o.len() == 2);
        let path = fields.and_then(|o| o.get("path")).and_then(Value::as_str);
        let digest = fields.and_then(|o| o.get("sha256")).and_then(Value::as_str);
        let (Some(path), Some(digest)) = (path, digest) else {
            return Err(refused(format!(
                "{manifest}: unit {unit}: input {input} is no {{path, sha256}}"
            )));
        };
        if !is_sha256(digest) {
            return Err(refused(format!(
                "{manifest}: unit {unit}: input {path:?} has no sha256"
            )));
        }
        let sorted = inputs.last().is_none_or(|(last, _)| last.as_str() < path);
        if !repository_path(path) || !sorted {
            return Err(refused(format!(
                "{manifest}: unit {unit}: the product's inputs are no sorted paths of the repository"
            )));
        }
        inputs.push((path.to_string(), digest.to_string()));
    }
    let part = part_name(manifest, unit)?;
    if entry.get("part").and_then(Value::as_str) != Some(part.as_str()) {
        return Err(refused(format!(
            "{manifest}: unit {unit} is part {}, not {part:?}",
            entry.get("part").unwrap_or(&Value::Null)
        )));
    }
    let mem_gb = entry_memory(manifest, unit, entry)?;
    Ok(Unit {
        part,
        manifest: manifest.to_string(),
        unit: unit.to_string(),
        kind: kind.to_string(),
        weight,
        key: key.to_string(),
        inputs,
        mem_gb,
    })
}

/// `read_product`: the units of a product, in its order; refused for one of another schema or
/// shape, a part that is not its unit's name, or two units of one part, in any case.
pub fn read_product(text: &str) -> Result<Vec<Unit>, Refused> {
    let doc: Value = serde_json::from_str(text)
        .map_err(|err| refused(format!("the product is no JSON: {err}")))?;
    let units = doc
        .get("units")
        .and_then(Value::as_array)
        .filter(|_| doc.get("schema").and_then(Value::as_str) == Some(PRODUCT_SCHEMA));
    let Some(units) = units else {
        return Err(refused(format!(
            "the product is no {PRODUCT_SCHEMA} document"
        )));
    };
    let mut out: Vec<Unit> = Vec::with_capacity(units.len());
    for entry in units {
        let unit = read_entry(entry)?;
        let lower = unit.part.to_ascii_lowercase();
        if lower == API_TRACE_PART {
            return Err(refused(format!(
                "{}: unit {} takes the part {API_TRACE_PART}, the trace checker's",
                unit.manifest, unit.unit
            )));
        }
        if let Some(other) = out.iter().find(|u| u.part.to_ascii_lowercase() == lower) {
            return Err(refused(format!(
                "units {}:{} and {}:{} are both part {}",
                other.manifest, other.unit, unit.manifest, unit.unit, unit.part
            )));
        }
        out.push(unit);
    }
    Ok(out)
}

/// `unit_line`: what a unit's part lists the product with: its entry, hashed field by field.
pub fn unit_line(unit: &Unit) -> String {
    let mut fields = vec![
        unit.part.clone(),
        unit.manifest.clone(),
        unit.unit.clone(),
        unit.kind.clone(),
        unit.weight.to_string(),
        unit.key.clone(),
    ];
    fields.extend(unit.inputs.iter().map(|(p, h)| format!("{p}\0{h}")));
    format!("{UNIT_LINE}{}", sha(fields.join("\0").as_bytes()))
}

/// `parts_of`: the parts of the lane, the trace checker's and then each unit's.
pub fn parts_of(units: &[Unit]) -> Vec<String> {
    std::iter::once(API_TRACE_PART.to_string())
        .chain(units.iter().map(|u| u.part.clone()))
        .collect()
}

/// `mem_of`: the GB of each part whose unit says its memory; the trace checker's, and a unit of a
/// product from before it was said, ask what the lane declares.
pub fn mem_of(units: &[Unit]) -> indexmap::IndexMap<String, i64> {
    units
        .iter()
        .filter_map(|u| u.mem_gb.map(|gb| (u.part.clone(), gb)))
        .collect()
}

/// `product_key`: what names the product of `commit`: the objects of [`PRODUCT_INPUTS`] there.
pub fn product_key(root: &Path, commit: &str) -> Result<String, Refused> {
    let mut args = vec!["ls-tree", "--full-tree", commit, "--"];
    args.extend(PRODUCT_INPUTS);
    wz_corpus::git::git(root, &args)
        .map(|out| String::from_utf8_lossy(&out).into_owned())
        .map_err(|err| {
            refused(format!(
                "git cannot list {}: {err}",
                crate::digest::short(commit)
            ))
        })
}

/// How a commit's product is laid into a directory: [`bx_product`], or a test's.
pub type Lay = dyn Fn(&Path, &str, &Path) -> Result<PathBuf, Refused>;

/// `bx_product`: the product of `commit` laid into `into` by bx (`bx --product`); unavailable
/// where no bx is on PATH or its call fails.
pub fn bx_product(root: &Path, commit: &str, into: &Path) -> Result<PathBuf, Refused> {
    let on_path = std::env::var_os("PATH")
        .map(|p| std::env::split_paths(&p).any(|d| d.join("bx").is_file()))
        .unwrap_or(false);
    if !on_path {
        return Err(Refused {
            message: format!(
                "no bx on PATH here to have the product of {} made or read",
                crate::digest::short(commit)
            ),
            unavailable: true,
        });
    }
    product_by(Path::new("bx"), root, commit, into)
}

/// `_product_by`: [`bx_product`] by the bx `bx` runs. Any failure of it is no product to be had
/// here, never a tree refused: no bx says in a form a program reads whether it makes products,
/// and one that does not fails the call as one whose judge fails it does.
fn product_by(bx: &Path, root: &Path, commit: &str, into: &Path) -> Result<PathBuf, Refused> {
    let bx_text = bx.to_string_lossy();
    let into_text = into.to_string_lossy();
    let argv = [
        bx_text.as_ref(),
        PRODUCT_FLAG,
        PRODUCT_ACTION,
        "--at",
        commit,
        "--into",
        &into_text,
    ];
    let done = Command::new(bx)
        .args(&argv[1..])
        .current_dir(root)
        .stdin(Stdio::null())
        .output()
        .map_err(|err| Refused {
            message: format!("`{}` cannot be run: {err}", argv.join(" ")),
            unavailable: true,
        })?;
    if !done.status.success() {
        let said_by = if done.stderr.is_empty() {
            &done.stdout
        } else {
            &done.stderr
        };
        return Err(Refused {
            message: format!(
                "`{}` failed (exit {}): {}",
                argv.join(" "),
                done.status
                    .code()
                    .map_or("-1".to_string(), |c| c.to_string()),
                String::from_utf8_lossy(said_by).trim()
            ),
            unavailable: true,
        });
    }
    Ok(into.join(PRODUCT_DIR).join(PRODUCT_FILE))
}

/// The plan store a planner keeps the products it read in (`plan_store.store` of
/// `lane_digest.PRODUCT_STORE`): under `WZ_PLAN_STORE` when it names an absolute directory, else
/// in the git common directory of `root`; None where there is neither.
pub fn default_store(root: &Path) -> Option<PathBuf> {
    if let Some(value) = std::env::var_os(PLAN_STORE_ENV).filter(|v| !v.is_empty()) {
        let base = PathBuf::from(value);
        return base.is_absolute().then(|| base.join(STORE));
    }
    crate::ledger::common_dir(root)
        .ok()
        .map(|common| common.join(PLAN_STORE_DIR).join(STORE))
}

/// `stored_at`: where `store` keeps the product named `key`, as the Python keeps it.
pub fn stored_at(store: &Path, key: &str) -> PathBuf {
    store.join(format!("{}.json", sha(key.as_bytes())))
}

/// `units_at` without its memory: the units of the product named `key`, the one `store` keeps
/// under it, else the one `lay` lays for `commit`, which `store` then keeps. A product is named
/// by what it is made of, so a kept one is the one bx would lay; with neither, `lay`'s refusal.
pub fn units_kept(
    root: &Path,
    commit: &str,
    key: &str,
    store: Option<&Path>,
    lay: &Lay,
) -> Result<Vec<Unit>, Refused> {
    let kept = store.map(|s| stored_at(s, key));
    if let Some(text) = kept.as_ref().and_then(|p| std::fs::read_to_string(p).ok()) {
        return read_product(&text);
    }
    let tmp = wz_corpus::scratch::TempDir::new("wz-formal-units-")
        .map_err(|err| refused(format!("OSError: {err}")))?;
    let laid = lay(root, commit, &tmp.path)?;
    let text = std::fs::read_to_string(&laid).map_err(|err| {
        refused(format!(
            "the product of {} is not where it is laid ({}): {err}",
            crate::digest::short(commit),
            laid.display()
        ))
    })?;
    let units = read_product(&text)?;
    if let Some(path) = kept {
        keep(&path, &text);
    }
    Ok(units)
}

/// `text` at `path` whole or not at all (a rename); a store that cannot keep it keeps nothing,
/// and the next plan lays the product again.
fn keep(path: &Path, text: &str) {
    let tmp = path.with_extension(format!("json.{}.tmp", std::process::id()));
    let kept = path
        .parent()
        .map_or(Ok(()), std::fs::create_dir_all)
        .and_then(|()| std::fs::write(&tmp, text))
        .and_then(|()| std::fs::rename(&tmp, path));
    if kept.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn h(c: char) -> String {
        std::iter::repeat_n(c, 64).collect()
    }

    fn entry(unit: &str, inputs: &[(&str, &str)]) -> Value {
        let manifest = "docs/formal/conn-events/models.json";
        serde_json::json!({
            "part": part_name(manifest, unit).unwrap(), "manifest": manifest, "unit": unit,
            "kind": "run", "weight": 3, "key": "k",
            "inputs": inputs.iter().map(|(p, s)| serde_json::json!({"path": p, "sha256": s})).collect::<Vec<_>>(),
        })
    }

    fn product(entries: Vec<Value>) -> String {
        serde_json::json!({"schema": PRODUCT_SCHEMA, "units": entries}).to_string()
    }

    /// Red if a plain name is changed, a name of another character or past the length is kept or
    /// refused, or the shortened name loses the digest of the whole: the Python's names.
    #[test]
    fn formal_units_name_a_part_as_the_python_does() {
        let conn = "docs/formal/conn-events/models.json";
        assert_eq!(
            part_name(conn, "ConnEvents/ConnEvents.cfg").unwrap(),
            "conn-events.ConnEvents.ConnEvents.cfg"
        );
        assert_eq!(
            part_name("docs/formal/models.json", "WzApi/WzApi_samples.cfg").unwrap(),
            "root.WzApi.WzApi_samples.cfg"
        );
        let raw = "conn-events.ConnEvents.inductive:Typed one";
        assert_eq!(
            part_name(conn, "ConnEvents/inductive:Typed one").unwrap(),
            format!(
                "conn-events.ConnEvents.inductive-Typed-one-{}",
                &sha(raw.as_bytes())[..10]
            )
        );
        let long = part_name(conn, &format!("M/{}", "x".repeat(200))).unwrap();
        assert_eq!(LANE.len() + 1 + long.len(), UNIT_NAME_MAX);
        assert!(long.starts_with("conn-events.M.xxx") && long.as_bytes()[long.len() - 11] == b'-');
        assert!(part_name(conn, "M").is_err());
        assert!(part_name("x/models.json", "M/u").is_err());
    }

    /// Red if a unit's fields, its sorted inputs or its line are read otherwise than the Python
    /// writes and hashes them, or a product of another shape is read.
    #[test]
    fn formal_units_read_a_product_as_the_python_writes_it() {
        let a = h('a');
        let b = h('b');
        let one = entry(
            "ConnEvents/ConnEvents.cfg",
            &[
                ("docs/formal/WzApi.tla", &b),
                ("docs/formal/conn-events/ConnEvents.tla", &a),
            ],
        );
        let units = read_product(&product(vec![one.clone()])).unwrap();
        assert_eq!(units[0].part, "conn-events.ConnEvents.ConnEvents.cfg");
        assert_eq!(units[0].weight, 3);
        let fields = [
            "conn-events.ConnEvents.ConnEvents.cfg".to_string(),
            "docs/formal/conn-events/models.json".to_string(),
            "ConnEvents/ConnEvents.cfg".to_string(),
            "run".to_string(),
            "3".to_string(),
            "k".to_string(),
            format!("docs/formal/WzApi.tla\0{b}"),
            format!("docs/formal/conn-events/ConnEvents.tla\0{a}"),
        ];
        assert_eq!(
            unit_line(&units[0]),
            format!("{UNIT_LINE}{}", sha(fields.join("\0").as_bytes()))
        );
        assert_eq!(
            parts_of(&units),
            vec!["api-trace", "conn-events.ConnEvents.ConnEvents.cfg"]
        );
        let mut moved = units[0].clone();
        moved.key = "other".into();
        assert_ne!(unit_line(&moved), unit_line(&units[0]));
        let with = |k: &str, v: Value| {
            let mut e = one.clone();
            e[k] = v;
            product(vec![e])
        };
        for (broken, says) in [
            (with("weight", serde_json::json!(0)), "no count from 1"),
            (with("weight", serde_json::json!(true)), "no count from 1"),
            (with("weight", serde_json::json!(1.0)), "no count from 1"),
            (with("key", serde_json::json!("")), "no key"),
            (with("inputs", serde_json::json!([])), "no inputs"),
            (
                with("part", serde_json::json!("conn-events.other")),
                "is part",
            ),
            (
                with(
                    "inputs",
                    serde_json::json!([{"path": "docs/formal/a.tla", "sha256": "x"}]),
                ),
                "has no sha256",
            ),
            (
                with(
                    "inputs",
                    serde_json::json!([{"path": "docs/formal/a.tla", "sha256": a, "at": 1}]),
                ),
                "is no {path, sha256}",
            ),
            (
                with(
                    "inputs",
                    serde_json::json!([{"path": "docs/formal/../x.tla", "sha256": a}]),
                ),
                "no sorted paths",
            ),
            (
                with(
                    "inputs",
                    serde_json::json!([{"path": "/etc/x", "sha256": a}]),
                ),
                "no sorted paths",
            ),
            (
                with(
                    "inputs",
                    serde_json::json!([{"path": "docs/formal/b.tla", "sha256": a}, {"path": "docs/formal/a.tla", "sha256": a}]),
                ),
                "no sorted paths",
            ),
            (product(vec![one.clone(), one.clone()]), "are both part"),
            (
                product(vec![
                    one.clone(),
                    entry("connEvents/ConnEvents.cfg", &[("docs/formal/a.tla", &a)]),
                ]),
                "are both part",
            ),
            ("{".to_string(), "no JSON"),
            (
                serde_json::json!({"schema": "wz-formal-units/0", "units": []}).to_string(),
                "no wz-formal-units/1",
            ),
        ] {
            let got = read_product(&broken).expect_err(&broken);
            assert!(got.message.contains(says), "{broken}: {got:?}");
        }
    }

    /// Red if the memory of an entry is not read, moves the unit's line, or is taken without its GB,
    /// its basis or its measurement; if an entry from before it was said, or one with a field this
    /// reader does not know, is refused.
    #[test]
    fn formal_units_read_the_memory_of_a_unit() {
        let a = h('a');
        let one = entry(
            "ConnEvents/ConnEvents.cfg",
            &[("docs/formal/conn-events/ConnEvents.tla", &a)],
        );
        let with = |said: Value| {
            let mut e = one.clone();
            for (field, value) in said.as_object().expect("the fields of an entry") {
                e[field] = value.clone();
            }
            read_product(&product(vec![e]))
        };
        let commit = "1".repeat(40);
        let bare = read_product(&product(vec![one.clone()])).unwrap();
        assert_eq!((bare[0].mem_gb, mem_of(&bare).len()), (None, 0));
        for (memory, gb) in [
            (
                serde_json::json!({"mem_gb": 4, "memory": {"basis": "measured", "samples": 3, "max_kb": 5, "commit": commit, "later": 1}}),
                4,
            ),
            (
                serde_json::json!({"mem_gb": 9, "memory": {"basis": "stale", "samples": 3, "max_kb": 5, "commit": commit}}),
                9,
            ),
            (
                serde_json::json!({"mem_gb": 8, "memory": {"basis": "unmeasured"}}),
                8,
            ),
        ] {
            let units = with(memory).unwrap();
            assert_eq!(mem_of(&units)[units[0].part.as_str()], gb);
            assert_eq!(unit_line(&units[0]), unit_line(&bare[0]));
        }
        for (broken, says) in [
            (serde_json::json!({"mem_gb": 4, "memory": 4}), "says no GB"),
            (serde_json::json!({"mem_gb": 4}), "says no GB"),
            (
                serde_json::json!({"memory": {"basis": "unmeasured"}}),
                "says no GB",
            ),
            (
                serde_json::json!({"mem_gb": 0, "memory": {"basis": "unmeasured"}}),
                "says no GB",
            ),
            (
                serde_json::json!({"mem_gb": 2.5, "memory": {"basis": "unmeasured"}}),
                "says no GB",
            ),
            (
                serde_json::json!({"mem_gb": 4, "memory": {"basis": "guessed"}}),
                "says no GB",
            ),
            (
                serde_json::json!({"mem_gb": 4, "memory": {"basis": "measured", "max_kb": 5, "commit": commit}}),
                "names no measurement",
            ),
            (
                serde_json::json!({"mem_gb": 4, "memory": {"basis": "stale", "samples": 3, "commit": commit}}),
                "names no measurement",
            ),
            (
                serde_json::json!({"mem_gb": 4, "memory": {"basis": "measured", "samples": 3, "max_kb": 5, "commit": "main"}}),
                "names no measurement",
            ),
        ] {
            let got = with(broken.clone()).expect_err("a memory of no shape");
            assert!(got.message.contains(says), "{broken}: {got:?}");
        }
    }

    /// Red if a product that is not where it is laid is read as none, a lay's refusal is lost, a
    /// product laid is not kept under its key, a kept one is laid again, or a machine with no bx
    /// and none kept is given anything but its refusal.
    #[test]
    fn formal_units_read_what_is_laid() {
        let a = h('a');
        let text = product(vec![entry(
            "ConnEvents/ConnEvents.cfg",
            &[("docs/formal/conn-events/ConnEvents.tla", &a)],
        )]);
        let lay = move |_: &Path, _: &str, into: &Path| -> Result<PathBuf, Refused> {
            let dir = into.join(PRODUCT_DIR);
            std::fs::create_dir_all(&dir).unwrap();
            std::fs::write(dir.join(PRODUCT_FILE), &text).unwrap();
            Ok(dir.join(PRODUCT_FILE))
        };
        let commit = "c".repeat(40);
        let units = units_kept(Path::new("."), &commit, "k1", None, &lay).unwrap();
        assert_eq!(units.len(), 1);
        let none =
            |_: &Path, _: &str, into: &Path| -> Result<PathBuf, Refused> { Ok(into.join("none")) };
        let got = units_kept(Path::new("."), &commit, "k1", None, &none).unwrap_err();
        assert!(got.message.contains("is not where it is laid"), "{got:?}");
        let store = wz_corpus::scratch::TempDir::new("wz-formal-units-store-").unwrap();
        units_kept(Path::new("."), &commit, "k1", Some(&store.path), &lay).unwrap();
        assert!(
            stored_at(&store.path, "k1").is_file(),
            "a product laid is kept under its key"
        );
        let no_bx = |_: &Path, _: &str, _: &Path| -> Result<PathBuf, Refused> {
            Err(Refused {
                message: "no bx".into(),
                unavailable: true,
            })
        };
        assert_eq!(
            units_kept(Path::new("."), &commit, "k1", Some(&store.path), &no_bx).unwrap(),
            units,
            "a kept product is read where no bx is"
        );
        let got = units_kept(Path::new("."), &commit, "k2", Some(&store.path), &no_bx).unwrap_err();
        assert!(
            got.unavailable,
            "with no bx and none kept the units are unavailable: {got:?}"
        );
        assert_eq!(
            stored_at(&store.path, "k1")
                .file_name()
                .unwrap()
                .to_string_lossy(),
            format!("{}.json", sha(b"k1")),
            "a product is kept where the Python keeps it"
        );
    }

    /// Red if a failed or unrunnable product call is read as a tree refused rather than no
    /// product to be had, or a call that ends 0 is read as a failure.
    #[cfg(unix)]
    #[test]
    fn formal_units_read_a_failed_product_call_as_none_to_be_had() {
        use std::os::unix::fs::PermissionsExt as _;
        let dir = wz_corpus::scratch::TempDir::new("wz-formal-units-bx-").unwrap();
        let fake = |name: &str, end: u8| -> PathBuf {
            let path = dir.path.join(name);
            std::fs::write(&path, format!("#!/bin/sh\necho said >&2\nexit {end}\n")).unwrap();
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
            path
        };
        let commit = "c".repeat(40);
        let into = dir.path.join("into");
        let failed = product_by(&fake("fails", 2), &dir.path, &commit, &into).unwrap_err();
        assert!(
            failed.unavailable && failed.message.contains("exit 2"),
            "{failed:?}"
        );
        let gone = product_by(&dir.path.join("gone"), &dir.path, &commit, &into).unwrap_err();
        assert!(gone.unavailable, "{gone:?}");
        assert_eq!(
            product_by(&fake("lays", 0), &dir.path, &commit, &into).unwrap(),
            into.join(PRODUCT_DIR).join(PRODUCT_FILE)
        );
    }
}
