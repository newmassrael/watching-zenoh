// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! §5.27 `api-compat-c` — the CONFIG DOCUMENT, read across the two
//! implementations.
//!
//! R2303 (open-debt item 636). `zc_config_to_string` is a drop-in door: a
//! program calls it and hands the text to `zenohd -c`, to a peer built against
//! the real zenoh-c, or back to its own `zc_config_from_str`. wz emitted a FLAT
//! key map (`{"connect/endpoints": […]}`) where upstream emits a NESTED
//! document, and NOTHING in this tree compared the two — measured before the
//! change: `grep -rn zc_config_to_string crates/` found no test and no lane.
//!
//! ## What the two sides are held to, and what they are NOT
//!
//! BYTE identity is unattainable and asserting it would be a lie about what a
//! drop-in is. Upstream serializes zenoh's whole `Config` — 2,916 bytes for a
//! default at 1.10.0, most of them `null`, because that struct is what it holds
//! — while wz's `ConfigState` keeps only the keys a caller inserted and models
//! no schema. Two implementations with different internal models cannot emit
//! the same bytes.
//!
//! What they CAN be held to is that each side's document is READ by the other
//! with every value arriving intact, and this file holds them to it in all FOUR
//! directions — wz→wz, wz→ref, ref→wz, ref→ref. The self directions are the
//! round trip; the cross directions are the drop-in claim. They are run as one
//! product rather than as a listed pair, so neither can be dropped quietly.
//!
//! ## Nothing here transcribes an expected value
//!
//! * The corpus is upstream's own `Z_CONFIG_*` defines, read out of
//!   `zenoh_constants.h`. A key added upstream joins the corpus with no edit
//!   here, and an EMPTY corpus fails rather than passing vacuously.
//! * The witness value for each key is DISCOVERED by asking the reference
//!   library: the first literal off one generic ladder that it both accepts and
//!   reads back DIFFERENTLY from that key's default. A key with no such literal
//!   is a failure, never a skip — a witness equal to the default cannot tell a
//!   document that carried the value from one that carried nothing.
//! * The expected value on the far side is what THAT library says after a
//!   direct insert of the same witness, so no cross-implementation assumption
//!   about spelling is made anywhere.
//!
//! ## The population of DOORS is derived too
//!
//! Open-debt item 636 named ONE door. There were three: `zc_config_to_string`
//! emitting, and TWO separate copies of a line scanner reading —
//! `zc_config_from_str` and `zc_config_from_file`, which had drifted into
//! duplicates of each other. A gate that drove only the door the item named
//! would have closed the item and left the file door broken, so the reader set
//! is derived from upstream's header (`zenoh_commons.h`) rather than listed
//! here, and the probe REPORTS which doors it drove so the two can be compared.
//! A config function upstream declares that this file cannot classify is a
//! failure.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::process::Command;

use wz_integration_tests::bounded::BoundedOutput as _;
use wz_integration_tests::common::{
    compile_zenoh_c_example, wz_capi_c_cdylib, zenoh_c_oracle, zenoh_c_shared_library,
};

/// The probe source.
///
/// C rather than a Rust `extern` block, on the sibling oracle's reasoning: the
/// header IS the ABI here, so the probe must be compiled BY a C compiler
/// AGAINST that header for the comparison to mean what it claims.
///
/// It never frees a config. A probe process runs one command and exits, and a
/// `z_config_drop` here would test this file's grasp of the move macros rather
/// than the doors under test — which the crate's own unit tests already cover.
const PROBE: &str = r#"/* `setenv` is POSIX, and the shared compile helper builds with `-std=c11`,
   under which glibc hides it. Without this the compiler IMPLICITLY declares
   what it cannot see — and an implicit declaration returns `int`, so a
   pointer-returning function comes back TRUNCATED. That is not hypothetical:
   the first draft of this probe used `strdup` and segfaulted on the wz arm,
   which read as a wz defect for exactly as long as it took to compile the probe
   by hand and see the warning nobody had read. */
#define _POSIX_C_SOURCE 200809L

#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include "zenoh.h"

/* The DOCUMENT READER doors this probe drives, in the order it drives them.
   Printed so the harness can compare the set against the one it derives from
   the header: a door added upstream and not driven here shows up as a
   difference rather than as silence. */
#define DOORS "zc_config_from_str,zc_config_from_substr,zc_config_from_file," \
              "zc_config_from_file_substr,zc_config_from_env"

static void show(const char *prefix, z_owned_string_t *s) {
    printf("%s=%.*s\n", prefix, (int)z_string_len(z_string_loan(s)),
           z_string_data(z_string_loan(s)));
}

/* `zc_config_get_from_str` on a loaned config, printed as `<prefix>=<value>`.
   An absent key prints the return code instead of an empty value, so "the
   document did not carry it" and "the document carried an empty string" are
   different lines. */
static void show_get(const char *prefix, const z_loaned_config_t *cfg, const char *key) {
    z_owned_string_t out;
    z_result_t rc = zc_config_get_from_str(cfg, key, &out);
    if (rc != 0) { printf("%s=<rc %d>\n", prefix, (int)rc); return; }
    show(prefix, &out);
}

static int mode_try(int argc, char **argv) {
    if (argc < 4) return 2;
    const char *key = argv[2], *value = argv[3];
    z_owned_config_t base;
    if (z_config_default(&base) != 0) return 3;
    show_get("default", z_config_loan(&base), key);
    z_owned_config_t cfg;
    if (z_config_default(&cfg) != 0) return 3;
    z_result_t rc = zc_config_insert_json5(z_config_loan_mut(&cfg), key, value);
    printf("insert.rc=%d\n", (int)rc);
    if (rc == 0) show_get("get", z_config_loan(&cfg), key);
    return 0;
}

/* Insert ONE value at `argv[2]` and read back a DIFFERENT path, `argv[4]`.

   The axis open-debt item 642 is about: a caller may state a subtree as one
   object (`insert("connect", "{\"endpoints\":[...]}")`) instead of stating its
   leaf, and upstream answers `get("connect/endpoints")` either way. Reading the
   SAME key back could never see that, which is why this mode exists beside
   `try` rather than as a flag on it. */
static int mode_try_at(int argc, char **argv) {
    if (argc < 5) return 2;
    const char *key = argv[2], *value = argv[3], *read_path = argv[4];
    z_owned_config_t cfg;
    if (z_config_default(&cfg) != 0) return 3;
    z_result_t rc = zc_config_insert_json5(z_config_loan_mut(&cfg), key, value);
    printf("insert.rc=%d\n", (int)rc);
    if (rc == 0) show_get("get", z_config_loan(&cfg), read_path);
    return 0;
}

/* The answers of a config that states the `key=value` pairs before `--`, to each key after it:
   `answer.<key>=<value>`, one line a key. */
static int mode_answers(int argc, char **argv) {
    z_owned_config_t cfg;
    if (z_config_default(&cfg) != 0) return 3;
    int i = 2;
    for (; i < argc && strcmp(argv[i], "--") != 0; i++) {
        char pair[1024];
        if (strlen(argv[i]) >= sizeof(pair)) return 2;
        strcpy(pair, argv[i]);
        char *eq = strchr(pair, '=');
        if (!eq) return 2;
        *eq = '\0';
        z_result_t rc = zc_config_insert_json5(z_config_loan_mut(&cfg), pair, eq + 1);
        printf("insert.%s.rc=%d\n", pair, (int)rc);
    }
    for (i++; i < argc; i++) {
        char prefix[512];
        snprintf(prefix, sizeof(prefix), "answer.%s", argv[i]);
        show_get(prefix, z_config_loan(&cfg), argv[i]);
    }
    return 0;
}

static int mode_emit(int argc, char **argv) {
    if (argc < 3) return 2;
    const char *out_path = argv[2];
    z_owned_config_t cfg;
    if (z_config_default(&cfg) != 0) return 3;
    for (int i = 3; i < argc; i++) {
        char pair[1024];
        if (strlen(argv[i]) >= sizeof(pair)) return 2;
        strcpy(pair, argv[i]);
        char *eq = strchr(pair, '=');
        if (!eq) return 2;
        *eq = '\0';
        z_result_t rc = zc_config_insert_json5(z_config_loan_mut(&cfg), pair, eq + 1);
        printf("insert.%s.rc=%d\n", pair, (int)rc);
    }
    z_owned_string_t doc;
    z_result_t rc = zc_config_to_string(z_config_loan(&cfg), &doc);
    printf("to_string.rc=%d\n", (int)rc);
    if (rc != 0) return 0;
    size_t len = z_string_len(z_string_loan(&doc));
    printf("to_string.bytes=%zu\n", len);
    FILE *f = fopen(out_path, "wb");
    if (!f) return 4;
    fwrite(z_string_data(z_string_loan(&doc)), 1, len, f);
    fclose(f);
    return 0;
}

/* Every reader door, over the SAME document, printed as
   `<door>.<key>=<value>`. Driving them together is the point: two of them held
   separate copies of the parser in wz, and a probe that drove one would have
   reported the other's defect as absent. */
static int mode_read(int argc, char **argv) {
    if (argc < 3) return 2;
    const char *in_path = argv[2];
    size_t path_len = strlen(in_path);

    FILE *f = fopen(in_path, "rb");
    if (!f) return 4;
    static char text[262144];
    size_t n = fread(text, 1, sizeof(text) - 1, f);
    fclose(f);
    text[n] = '\0';

    printf("doors=%s\n", DOORS);

    for (int door = 0; door < 5; door++) {
        z_owned_config_t cfg;
        z_result_t rc;
        const char *name;
        switch (door) {
        case 0:
            name = "zc_config_from_str";
            rc = zc_config_from_str(&cfg, text);
            break;
        case 1:
            name = "zc_config_from_substr";
            rc = zc_config_from_substr(&cfg, text, n);
            break;
        case 2:
            name = "zc_config_from_file";
            rc = zc_config_from_file(&cfg, in_path);
            break;
        case 3:
            name = "zc_config_from_file_substr";
            rc = zc_config_from_file_substr(&cfg, in_path, path_len);
            break;
        default:
            name = "zc_config_from_env";
            setenv("ZENOH_CONFIG", in_path, 1);
            rc = zc_config_from_env(&cfg);
            break;
        }
        printf("%s.rc=%d\n", name, (int)rc);
        if (rc != 0) continue;
        for (int i = 3; i < argc; i++) {
            char prefix[512];
            snprintf(prefix, sizeof(prefix), "%s.%s", name, argv[i]);
            show_get(prefix, z_config_loan(&cfg), argv[i]);
        }
    }
    return 0;
}

int main(int argc, char **argv) {
    if (argc < 2) return 2;
    if (strcmp(argv[1], "try") == 0) return mode_try(argc, argv);
    if (strcmp(argv[1], "try_at") == 0) return mode_try_at(argc, argv);
    if (strcmp(argv[1], "answers") == 0) return mode_answers(argc, argv);
    if (strcmp(argv[1], "emit") == 0) return mode_emit(argc, argv);
    if (strcmp(argv[1], "read") == 0) return mode_read(argc, argv);
    return 2;
}
"#;

/// The reader doors [`PROBE`] drives, as it names them itself.
const PROBE_READER_DOORS: &[&str] = &[
    "zc_config_from_str",
    "zc_config_from_substr",
    "zc_config_from_file",
    "zc_config_from_file_substr",
    "zc_config_from_env",
];

/// One candidate literal per rung, tried in order against the REFERENCE
/// library until one is both accepted and distinguishable from the key's
/// default.
///
/// ONE ladder for every key rather than a value per key, because a per-key
/// table would be this file asserting what each key means and would go stale
/// silently when upstream retyped one. The oracle decides; the ladder only
/// offers. A key no rung reaches is reported by name so the ladder can be
/// extended deliberately — `scouting/multicast/address` is why the locator rung
/// exists, and it was found by the check failing rather than by reading.
const LADDER: &[&str] = &[
    "\"client\"",
    "\"peer\"",
    "true",
    "false",
    "1234",
    "\"224.0.0.224:7446\"",
    "[\"tcp/127.0.0.1:17447\"]",
    "\"wz-witness\"",
];

/// One compiled arm of the probe.
struct Arm {
    name: &'static str,
    exe: PathBuf,
    libdir: PathBuf,
}

impl Arm {
    /// Run the probe and return its stdout as `key -> value` lines.
    fn run(&self, args: &[&str]) -> BTreeMap<String, String> {
        let out = Command::new(&self.exe)
            .args(args)
            .env("LD_LIBRARY_PATH", &self.libdir)
            .output_bounded()
            .unwrap_or_else(|why| panic!("spawn {}: {why}", self.exe.display()));
        assert!(
            out.status.success(),
            "the {} arm exited {:?} for {args:?}\n--- stderr ---\n{}",
            self.name,
            out.status.code(),
            String::from_utf8_lossy(&out.stderr),
        );
        String::from_utf8_lossy(&out.stdout)
            .lines()
            .filter_map(|line| line.split_once('='))
            .map(|(k, v)| (k.to_owned(), v.to_owned()))
            .collect()
    }
}

/// A config document read down to its members: an object is a branch, and
/// everything else (a string, a number, `null`, an array, an empty object) is a
/// leaf kept as the TEXT it was written with, so a leaf is replayed to a
/// library exactly as its writer spelt it and never re-rendered here.
#[derive(Debug, PartialEq, Eq)]
enum Node {
    /// Each member as its key AS WRITTEN (quotes included) and its value.
    Object(Vec<(String, Node)>),
    Leaf(String),
}

/// A cursor over a JSON document's text. Both libraries write JSON, so this
/// reads JSON and nothing wider: it exists to LOCATE a member, not to judge it.
struct Scan<'a> {
    text: &'a str,
    at: usize,
}

impl<'a> Scan<'a> {
    fn peek(&self) -> Option<u8> {
        self.text.as_bytes().get(self.at).copied()
    }

    fn skip_space(&mut self) {
        while self.peek().is_some_and(|b| b.is_ascii_whitespace()) {
            self.at += 1;
        }
    }

    fn expect(&mut self, want: u8) -> Result<(), String> {
        self.skip_space();
        if self.peek() == Some(want) {
            self.at += 1;
            Ok(())
        } else {
            Err(format!(
                "expected `{}` at byte {}",
                char::from(want),
                self.at
            ))
        }
    }

    /// A string, quotes included, from the opening `"` to the closing one.
    fn string(&mut self) -> Result<&'a str, String> {
        let start = self.at;
        if self.peek() != Some(b'"') {
            return Err(format!("expected a string at byte {start}"));
        }
        self.at += 1;
        while let Some(b) = self.peek() {
            self.at += if b == b'\\' { 2 } else { 1 };
            if b == b'"' {
                return Ok(&self.text[start..self.at]);
            }
        }
        Err(format!("the string at byte {start} is not closed"))
    }

    /// An array, brackets included. Strings are stepped over whole so a `]`
    /// inside one does not end the array.
    fn array(&mut self) -> Result<&'a str, String> {
        let start = self.at;
        let mut depth = 0usize;
        while let Some(b) = self.peek() {
            if b == b'"' {
                self.string()?;
                continue;
            }
            match b {
                b'[' => depth += 1,
                b']' => depth = depth.saturating_sub(1),
                _ => {}
            }
            self.at += 1;
            if depth == 0 {
                return Ok(&self.text[start..self.at]);
            }
        }
        Err(format!("the array at byte {start} is not closed"))
    }

    fn scalar(&mut self) -> Result<&'a str, String> {
        let start = self.at;
        while self
            .peek()
            .is_some_and(|b| !b.is_ascii_whitespace() && !matches!(b, b',' | b'}' | b']'))
        {
            self.at += 1;
        }
        if self.at == start {
            Err(format!("expected a value at byte {start}"))
        } else {
            Ok(&self.text[start..self.at])
        }
    }

    fn node(&mut self) -> Result<Node, String> {
        self.skip_space();
        match self.peek() {
            Some(b'{') => {
                self.at += 1;
                let mut members = Vec::new();
                self.skip_space();
                if self.peek() == Some(b'}') {
                    self.at += 1;
                    return Ok(Node::Object(members));
                }
                loop {
                    self.skip_space();
                    let key = self.string()?.to_owned();
                    self.expect(b':')?;
                    members.push((key, self.node()?));
                    self.skip_space();
                    match self.peek() {
                        Some(b',') => self.at += 1,
                        Some(b'}') => {
                            self.at += 1;
                            return Ok(Node::Object(members));
                        }
                        _ => return Err(format!("expected `,` or `}}` at byte {}", self.at)),
                    }
                }
            }
            Some(b'"') => Ok(Node::Leaf(self.string()?.to_owned())),
            Some(b'[') => Ok(Node::Leaf(self.array()?.to_owned())),
            _ => Ok(Node::Leaf(self.scalar()?.to_owned())),
        }
    }
}

/// Every leaf of `document` as `(keys from the root, leaf text)`. An EMPTY
/// object is a leaf too: a library that refuses `{}` at some path refuses a
/// member, and dropping it here would hide that member.
fn leaves_of(document: &str) -> Result<Vec<(Vec<String>, String)>, String> {
    fn walk(node: &Node, path: &mut Vec<String>, out: &mut Vec<(Vec<String>, String)>) {
        match node {
            Node::Object(members) if !members.is_empty() => {
                for (key, child) in members {
                    path.push(key.clone());
                    walk(child, path, out);
                    path.pop();
                }
            }
            Node::Object(_) => out.push((path.clone(), String::from("{}"))),
            Node::Leaf(text) => out.push((path.clone(), text.clone())),
        }
    }
    let mut scan = Scan {
        text: document,
        at: 0,
    };
    let root = scan.node()?;
    scan.skip_space();
    if scan.at != document.len() {
        return Err(format!("trailing text at byte {}", scan.at));
    }
    let mut out = Vec::new();
    walk(&root, &mut Vec::new(), &mut out);
    Ok(out)
}

/// The document that carries ONE leaf, nested under its keys: the keys `"a"`,
/// `"b"` and the leaf `1` make `{"a":{"b":1}}`.
fn document_of_one_leaf(path: &[String], leaf: &str) -> String {
    path.iter()
        .rev()
        .fold(leaf.to_owned(), |inner, key| format!("{{{key}:{inner}}}"))
}

/// A leaf's path as a config key: `connect/endpoints`.
fn key_of(path: &[String]) -> String {
    path.iter()
        .map(|k| k.trim_matches('"'))
        .collect::<Vec<_>>()
        .join("/")
}

/// WHICH members of `document` a library refuses, per reader door.
///
/// The doors answer with a bare return code. `Z_EPARSE` for a whole document
/// says that SOMETHING in it was refused and not what, which is how open-debt
/// item 854 was first read: five directions lost, no key named, and the cause
/// (`"id": null`) found only by measuring the reference's default document with
/// a separate program. So when a door refuses, the document is split into its
/// leaves and each leaf is offered ALONE to the same library, and the report
/// names the ones that are refused alone.
///
/// A leaf accepted alone is not thereby innocent of a refusal that needs two
/// members; the report says when no single leaf is refused, so a combination
/// is not mistaken for nothing.
fn refused_leaves_by_door(
    arm: &Arm,
    document: &str,
    scratch: &Path,
) -> Result<BTreeMap<&'static str, Vec<String>>, String> {
    let mut refused: BTreeMap<&'static str, Vec<String>> = PROBE_READER_DOORS
        .iter()
        .map(|door| (*door, Vec::new()))
        .collect();
    for (index, (path, leaf)) in leaves_of(document)?.iter().enumerate() {
        let file = scratch.join(format!("{}-leaf-{index}.json5", arm.name));
        std::fs::write(&file, document_of_one_leaf(path, leaf))
            .map_err(|why| format!("write {}: {why}", file.display()))?;
        let out = arm.run(&["read", file.to_str().expect("utf-8 path")]);
        for door in PROBE_READER_DOORS {
            let rc = out.get(&format!("{door}.rc")).map(String::as_str);
            if rc != Some("0") {
                refused
                    .get_mut(door)
                    .expect("every door was seeded")
                    .push(format!(
                        "{} = {leaf} (rc {})",
                        key_of(path),
                        rc.unwrap_or("<no line>")
                    ));
            }
        }
    }
    Ok(refused)
}

/// What to append to a door's refusal line so the reader sees WHICH member.
fn refusal_detail(
    split: &Result<BTreeMap<&'static str, Vec<String>>, String>,
    door: &str,
) -> String {
    match split {
        Ok(by_door) => match by_door.get(door).map(Vec::as_slice) {
            Some([]) | None => String::from(
                "no single member is refused alone: the refusal needs a combination of members, \
                 or the document as a whole",
            ),
            Some(members) => format!("refused alone: {}", members.join("; ")),
        },
        Err(why) => format!("the document could not be split into members: {why}"),
    }
}

// wz-proves: none -- a unit test of this file's own document splitter, no library involved
#[test]
fn a_document_is_split_into_the_members_a_library_could_refuse() {
    let document = r#"{
        "id": null,
        "mode": "cli{ent\"]",
        "connect": {"endpoints": ["tcp/a:1", "tcp/b:2]"], "timeout_ms": {"router": -1}},
        "gateway": {"south": null},
        "plugins": {}
    }"#;
    let leaves: Vec<(String, String)> = leaves_of(document)
        .expect("the document splits")
        .iter()
        .map(|(path, leaf)| (key_of(path), leaf.clone()))
        .collect();
    let want: Vec<(String, String)> = [
        ("id", "null"),
        ("mode", r#""cli{ent\"]""#),
        ("connect/endpoints", r#"["tcp/a:1", "tcp/b:2]"]"#),
        ("connect/timeout_ms/router", "-1"),
        ("gateway/south", "null"),
        ("plugins", "{}"),
    ]
    .iter()
    .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
    .collect();
    assert_eq!(
        leaves, want,
        "a bracket or brace inside a string ends nothing"
    );
}

// wz-proves: none -- a unit test of this file's own document splitter, no library involved
#[test]
fn one_leaf_is_replayed_nested_under_its_keys_as_it_was_written() {
    let path = vec![String::from("\"connect\""), String::from("\"endpoints\"")];
    let one = document_of_one_leaf(&path, "[\"tcp/a:1\"]");
    assert_eq!(one, r#"{"connect":{"endpoints":["tcp/a:1"]}}"#);
    let again = leaves_of(&one).expect("the one-leaf document splits");
    assert_eq!(again, vec![(path, String::from("[\"tcp/a:1\"]"))]);
    assert_eq!(document_of_one_leaf(&[], "null"), "null");
}

// wz-proves: none -- a unit test of this file's own document splitter, no library involved
#[test]
fn a_document_that_is_not_json_is_refused_by_name_rather_than_split_wrongly() {
    for bad in [
        "{\"a\": }",
        "{\"a\" 1}",
        "{\"a\": [1, 2}",
        "{\"a\": 1} trailing",
        "{\"a\": \"open",
    ] {
        assert!(leaves_of(bad).is_err(), "{bad:?} is not a document");
    }
}

/// Every `Z_CONFIG_*` key upstream's own header defines.
fn corpus(include: &Path) -> Vec<String> {
    let header = include.join("zenoh_constants.h");
    let text = std::fs::read_to_string(&header)
        .unwrap_or_else(|why| panic!("read {}: {why}", header.display()));
    let mut out = Vec::new();
    for line in text.lines() {
        let Some(rest) = line.trim().strip_prefix("#define Z_CONFIG_") else {
            continue;
        };
        let Some((_name, value)) = rest.split_once(char::is_whitespace) else {
            continue;
        };
        let value = value.trim();
        if let Some(path) = value.strip_prefix('"').and_then(|v| v.strip_suffix('"')) {
            out.push(path.to_owned());
        }
    }
    out
}

/// How this file classifies one config function upstream declares.
#[derive(Debug, PartialEq, Eq)]
enum DoorClass {
    /// Takes a `key` — one value in or out, not a document.
    Key,
    /// Ingests a whole document from somewhere.
    DocumentReader,
    /// Emits the whole document.
    DocumentWriter,
    /// Handle lifecycle: no document and no key.
    Handle,
}

/// Every `z_config_*` / `zc_config_*` function upstream declares, classified.
///
/// The classification is DERIVED from the declaration, in this order:
///
/// 1. a parameter named `key` makes it a KEY door — that is cbindgen echoing
///    upstream's own parameter name, not a guess;
/// 2. `config_from_*` ingests a document, `config_to_*` emits one;
/// 3. the handle names, each cross-checked to carry NO text at all — so a door
///    that grew a `const char *` falls out of the list rather than staying in it
///    on the strength of its name;
/// 4. anything else is `None`, and the caller FAILS on it. An unclassified door
///    is not a pass.
fn classify(decl: &str, name: &str) -> Option<DoorClass> {
    if decl.contains("*key") || decl.contains(" key,") || decl.contains(" key)") {
        return Some(DoorClass::Key);
    }
    let bare = name
        .strip_prefix("zc_config_")
        .or_else(|| name.strip_prefix("z_config_"))?;
    if bare.starts_with("from_") {
        return Some(DoorClass::DocumentReader);
    }
    if bare.starts_with("to_") {
        return Some(DoorClass::DocumentWriter);
    }
    let carries_text = decl.contains("char *") || decl.contains("z_owned_string_t *");
    match bare {
        "default" | "clone" | "drop" | "loan" | "loan_mut" if !carries_text => {
            Some(DoorClass::Handle)
        }
        _ => None,
    }
}

/// Read every config declaration out of `zenoh_commons.h`, classified.
fn declared_doors(include: &Path) -> Vec<(String, DoorClass)> {
    let header = include.join("zenoh_commons.h");
    let text = std::fs::read_to_string(&header)
        .unwrap_or_else(|why| panic!("read {}: {why}", header.display()));
    // cbindgen wraps a long declaration, so a declaration is gathered from its
    // opening `(` to its `);` rather than assumed to be one line.
    let flat: String = text
        .lines()
        .filter(|l| !l.trim_start().starts_with('*') && !l.trim_start().starts_with("/*"))
        .collect::<Vec<_>>()
        .join(" ");
    let mut out = Vec::new();
    let mut rest = flat.as_str();
    while let Some(at) = rest.find("_config_") {
        // Walk back to the start of the identifier and forward to `);`.
        let head = &rest[..at];
        let start = head
            .rfind(|c: char| !(c.is_alphanumeric() || c == '_'))
            .map_or(0, |i| i + 1);
        let Some(end) = rest[at..].find(");") else {
            break;
        };
        let decl = &rest[start..at + end + 1];
        let name: String = decl
            .chars()
            .take_while(|c| c.is_alphanumeric() || *c == '_')
            .collect();
        if (name.starts_with("z_config_") || name.starts_with("zc_config_"))
            && decl[name.len()..].trim_start().starts_with('(')
            && !out.iter().any(|(n, _): &(String, DoorClass)| *n == name)
        {
            let class = classify(decl, &name).unwrap_or_else(|| {
                panic!(
                    "upstream declares `{name}` and this file cannot classify it. An \
                     unclassified config door is a FAILURE, not a pass: it may be a \
                     document door this oracle is not driving.\n{decl}"
                )
            });
            out.push((name, class));
        }
        rest = &rest[at + end + 1..];
    }
    out
}

/// Compile the probe against both libraries.
fn build_arms(include: &Path, dir: &Path) -> [Arm; 2] {
    let src_dir = dir.join("src");
    std::fs::create_dir_all(&src_dir).expect("probe source dir");
    std::fs::write(src_dir.join("wz_config_document.c"), PROBE).expect("write the probe source");

    let cdylib = wz_capi_c_cdylib();
    let wz_libdir = cdylib.parent().expect("cdylib has a parent").to_path_buf();
    let wz_exe = compile_zenoh_c_example(
        "wz_config_document",
        dir,
        include,
        &src_dir,
        &wz_libdir,
        "wz_capi_c",
    )
    .unwrap_or_else(|diag| {
        panic!(
            "§5.27 api-compat-c: the config-document probe does NOT link against wz's \
             C-ABI cdylib. A missing symbol here is a program upstream can write and \
             wz cannot run.\n{diag}"
        )
    });

    let reference = zenoh_c_shared_library();
    let ref_libdir = reference
        .parent()
        .expect("libzenohc.so has a parent")
        .to_path_buf();
    let ref_dir = dir.join("reference");
    std::fs::create_dir_all(&ref_dir).expect("reference build dir");
    let ref_exe = compile_zenoh_c_example(
        "wz_config_document",
        &ref_dir,
        include,
        &src_dir,
        &ref_libdir,
        "zenohc",
    )
    .unwrap_or_else(|diag| {
        panic!("the config-document probe does not link against the REAL libzenohc.so\n{diag}")
    });

    [
        Arm {
            name: "wz",
            exe: wz_exe,
            libdir: wz_libdir,
        },
        Arm {
            name: "reference",
            exe: ref_exe,
            libdir: ref_libdir,
        },
    ]
}

/// R2306 — the proof annotation R2303 owed and Layer A4 collected. This file
/// links zenoh's OWN library as the second arm and drives a config document
/// through it, so the claim is the same kind its two siblings make; `partial`
/// because it covers the CONFIG plane and nothing else — no session, no
/// encoding, no keyexpr.
///
/// (The token is spelled ONLY on the annotation line below. Naming it in prose
/// makes the scanner read the prose as a second, unattached annotation — which
/// is how this comment first failed A4.)
// wz-proves: api-compat-c wz->zenoh-c partial
#[test]
#[ignore = "reads the installed zenoh-c oracle; run by run-ci Layer C1cc"]
fn a_config_document_written_by_either_implementation_is_read_by_the_other() {
    let (include, _, _) = zenoh_c_oracle();

    // THE DOOR POPULATION, derived from upstream's header. Done first because
    // everything below only exercises the doors it names, and a set this file
    // got wrong would make the rest of the test measure the wrong surface.
    let doors = declared_doors(&include);
    assert!(
        doors.len() >= 10,
        "only {} config declaration(s) found in zenoh_commons.h — the header parse \
         is broken, and a population of zero passes every check below",
        doors.len()
    );
    let readers: Vec<&str> = doors
        .iter()
        .filter(|(_, c)| *c == DoorClass::DocumentReader)
        .map(|(n, _)| n.as_str())
        .collect();
    let writers: Vec<&str> = doors
        .iter()
        .filter(|(_, c)| *c == DoorClass::DocumentWriter)
        .map(|(n, _)| n.as_str())
        .collect();
    assert_eq!(
        writers,
        vec!["zc_config_to_string"],
        "the document WRITER set moved; this oracle drives only the one it knew"
    );

    let dir = tempfile::tempdir().expect("tempdir for the compiled probes");
    let [wz, reference] = build_arms(&include, dir.path());

    // The probe says which reader doors it drove; the header says which exist.
    // Compared rather than assumed, because open-debt item 636 named ONE door
    // and there were three.
    let probe_doors = {
        let doc = dir.path().join("doorcheck.json5");
        reference.run(&["emit", doc.to_str().expect("utf-8 path")]);
        let out = reference.run(&["read", doc.to_str().expect("utf-8 path")]);
        out.get("doors")
            .expect("the probe prints its door list")
            .split(',')
            .map(str::to_owned)
            .collect::<Vec<_>>()
    };
    assert_eq!(
        probe_doors,
        PROBE_READER_DOORS
            .iter()
            .map(|d| d.to_string())
            .collect::<Vec<_>>(),
        "the probe's own door list and this file's copy of it disagree"
    );
    let mut declared = readers.clone();
    declared.sort_unstable();
    let mut driven: Vec<&str> = probe_doors.iter().map(String::as_str).collect();
    driven.sort_unstable();
    assert_eq!(
        driven, declared,
        "the document READER doors upstream declares and the ones this probe drives \
         differ. A door left undriven is a door whose parser can be the old one — \
         which is exactly what `zc_config_from_file` was."
    );

    // THE CORPUS, from upstream's own constants.
    let paths = corpus(&include);
    assert!(
        paths.len() >= 10,
        "only {} Z_CONFIG_* key(s) read out of zenoh_constants.h — an empty corpus \
         makes every assertion below vacuous",
        paths.len()
    );
    assert!(
        paths.iter().filter(|p| p.contains('/')).count() >= 5,
        "fewer than five multi-segment keys in the corpus, so this proves little \
         about nesting — which is the whole subject"
    );

    // THE WITNESSES, discovered against the reference library.
    let mut witnesses: Vec<(String, String)> = Vec::new();
    let mut unreachable: Vec<String> = Vec::new();
    for path in &paths {
        let mut chosen = None;
        for candidate in LADDER {
            let out = reference.run(&["try", path, candidate]);
            let accepted = out.get("insert.rc").map(String::as_str) == Some("0");
            let default = out.get("default").cloned().unwrap_or_default();
            let got = out.get("get").cloned().unwrap_or_default();
            if accepted && got != default {
                chosen = Some((*candidate).to_owned());
                break;
            }
        }
        match chosen {
            Some(value) => witnesses.push((path.clone(), value)),
            None => unreachable.push(path.clone()),
        }
    }
    assert!(
        unreachable.is_empty(),
        "no rung of the ladder gives a DISCRIMINATING value for {unreachable:?}. A \
         witness equal to the key's default cannot tell a document that carried the \
         value from one that carried nothing, so this is a failure rather than a \
         skip: extend LADDER."
    );

    // What each library says after a DIRECT insert of its witness — the
    // expectation for that same library after a document round trip. Taken per
    // arm so no cross-implementation assumption about spelling is made.
    let expected = |arm: &Arm| -> BTreeMap<String, String> {
        witnesses
            .iter()
            .map(|(path, value)| {
                let out = arm.run(&["try", path, value]);
                assert_eq!(
                    out.get("insert.rc").map(String::as_str),
                    Some("0"),
                    "the {} arm refused the witness {value} at {path}",
                    arm.name
                );
                (
                    path.clone(),
                    out.get("get")
                        .unwrap_or_else(|| panic!("{} read nothing back at {path}", arm.name))
                        .clone(),
                )
            })
            .collect()
    };
    let expect_wz = expected(&wz);
    let expect_ref = expected(&reference);

    // EMIT, once per arm.
    let pairs: Vec<String> = witnesses
        .iter()
        .map(|(path, value)| format!("{path}={value}"))
        .collect();
    let mut documents: BTreeMap<&str, PathBuf> = BTreeMap::new();
    for arm in [&wz, &reference] {
        let out_path = dir.path().join(format!("{}.json5", arm.name));
        let mut args: Vec<&str> = vec!["emit", out_path.to_str().expect("utf-8 path")];
        args.extend(pairs.iter().map(String::as_str));
        let out = arm.run(&args);
        assert_eq!(
            out.get("to_string.rc").map(String::as_str),
            Some("0"),
            "the {} arm's zc_config_to_string failed",
            arm.name
        );
        documents.insert(arm.name, out_path);
    }

    // ANCHOR: a value known from OUTSIDE both programs. Every corpus path that
    // carries a `/` must be SPELT AS NESTING, so the flat key must not occur in
    // either document. An arm-vs-arm comparison cannot see both arms emitting
    // flat; this can.
    for (arm, path) in documents.iter() {
        let text = std::fs::read_to_string(path).expect("the arm wrote its document");
        for key in paths.iter().filter(|p| p.contains('/')) {
            assert!(
                !text.contains(&format!("\"{key}\"")),
                "the {arm} document spells `{key}` FLAT. A path key is a query over the \
                 tree, not a member name — upstream's own reader refuses the flat \
                 spelling.\n{text}"
            );
        }
    }

    // THE FOUR DIRECTIONS, as a product rather than a list.
    let mut failures: Vec<String> = Vec::new();
    for writer in [&wz, &reference] {
        for reader in [&wz, &reference] {
            let doc = documents[writer.name].to_str().expect("utf-8 path");
            let mut args: Vec<&str> = vec!["read", doc];
            args.extend(paths.iter().map(String::as_str));
            let out = reader.run(&args);
            let want = if reader.name == "wz" {
                &expect_wz
            } else {
                &expect_ref
            };
            // Split the document into members only when a door refuses it, and
            // once for the pair rather than once per door.
            let mut split = None;
            for door in PROBE_READER_DOORS {
                let rc = out.get(&format!("{door}.rc")).map(String::as_str);
                if rc != Some("0") {
                    let split = split.get_or_insert_with(|| {
                        let text = std::fs::read_to_string(&documents[writer.name])
                            .expect("the writer's document");
                        refused_leaves_by_door(reader, &text, dir.path())
                    });
                    failures.push(format!(
                        "  {}'s document -> {}'s {door}: rc {}; {}",
                        writer.name,
                        reader.name,
                        rc.unwrap_or("<no line>"),
                        refusal_detail(split, door)
                    ));
                    continue;
                }
                for (path, expect) in want {
                    let got = out.get(&format!("{door}.{path}")).map(String::as_str);
                    if got != Some(expect.as_str()) {
                        failures.push(format!(
                            "  {}'s document -> {}'s {door} at {path}: got {:?}, want {expect:?}",
                            writer.name,
                            reader.name,
                            got.unwrap_or("<no line>")
                        ));
                    }
                }
            }
        }
    }
    assert!(
        failures.is_empty(),
        "{} config-document direction(s) lost a value between wz's C ABI and the real \
         libzenohc.\n{}\n--- wz's document ---\n{}\n--- reference's document (first \
         400 bytes) ---\n{}",
        failures.len(),
        failures.join("\n"),
        std::fs::read_to_string(&documents["wz"]).unwrap_or_default(),
        std::fs::read_to_string(&documents["reference"])
            .unwrap_or_default()
            .chars()
            .take(400)
            .collect::<String>(),
    );

    // THE INSERT SHAPE (open-debt item 642). A caller may state a subtree as one
    // OBJECT rather than stating its leaf, and upstream answers the leaf path
    // either way — so a store that only answers the key it was handed diverges
    // on an insert upstream accepts. The two spellings of the SAME config must
    // read alike.
    //
    // Derived from the corpus: every witness path with a `/` splits at its last
    // separator into the object's key and its member. A corpus of only
    // single-segment keys would leave nothing to check and fails here.
    // WHICH object spellings are legal is decided by UPSTREAM, per run, not by a
    // table here. Not every parent takes a one-member object — `usrpwd` wants
    // its user and password together and refuses either alone (`Z_EGENERIC`,
    // measured) — and a config upstream will not accept is not part of a
    // drop-in contract. Naming those keys in an exemption list would be the
    // escape hatch this file refuses everywhere else; asking the reference is
    // the same move the witness ladder already makes.
    let mut shape_failures: Vec<String> = Vec::new();
    let mut checked = 0usize;
    let mut declined_upstream: Vec<String> = Vec::new();
    for (path, witness) in &witnesses {
        let Some((parent, leaf)) = path.rsplit_once('/') else {
            continue;
        };
        let object = format!("{{\"{leaf}\": {witness}}}");
        let on_ref = reference.run(&["try_at", parent, &object, path]);
        if on_ref.get("insert.rc").map(String::as_str) != Some("0") {
            declined_upstream.push(format!("{parent} <- {object}"));
            continue;
        }
        checked += 1;
        // The PREMISE, asserted rather than assumed: upstream answers the leaf
        // path the same whether the caller stated the leaf or the object above
        // it. If this ever fails, the contract below is not upstream's.
        let expect_ref_here = &expect_ref[path];
        if on_ref.get("get").map(String::as_str) != Some(expect_ref_here.as_str()) {
            shape_failures.push(format!(
                "  reference: stated `{object}` at {parent}, then {path} reads {:?}, \
                 want {expect_ref_here:?} — the premise of this axis does not hold",
                on_ref.get("get").map_or("<no line>", String::as_str)
            ));
            continue;
        }
        let on_wz = wz.run(&["try_at", parent, &object, path]);
        if on_wz.get("insert.rc").map(String::as_str) != Some("0") {
            shape_failures.push(format!(
                "  wz refused `{object}` at {parent} — upstream accepts it: rc {}",
                on_wz.get("insert.rc").map_or("<no line>", String::as_str)
            ));
            continue;
        }
        let expect_wz_here = &expect_wz[path];
        let got = on_wz.get("get").map(String::as_str);
        if got != Some(expect_wz_here.as_str()) {
            shape_failures.push(format!(
                "  wz: stated `{object}` at {parent}, then {path} reads {:?}, want \
                 {expect_wz_here:?}",
                got.unwrap_or("<no line>")
            ));
        }
    }
    assert!(
        checked >= 5,
        "only {checked} object spelling(s) survived upstream's own acceptance, so this \
         axis proves little. Declined upstream: {declined_upstream:?}"
    );
    assert!(
        shape_failures.is_empty(),
        "{} insert-shape divergence(s) over {checked} spelling(s) upstream accepts: the \
         same config answers differently depending on whether the caller stated a leaf \
         or the object above it.\n{}\n(upstream itself declined {}: {declined_upstream:?})",
        shape_failures.len(),
        shape_failures.join("\n"),
        declined_upstream.len(),
    );
}

/// Open-debt item 854: a refused document must name the member it refused.
///
/// The four-direction test above reports a door's return code. When the
/// reference library refused a document in a hosted run the report was five
/// lines of `rc -2`, and the member responsible (`"id": null`) was found only
/// by writing a second program. This plants ONE refused member in a document of
/// otherwise accepted ones, against the REAL libzenohc, and holds the report's
/// locator to naming exactly that member at every reader door.
// wz-proves: none -- it grades this file's refusal locator against the real library, and claims no wz atom
#[test]
#[ignore = "reads the installed zenoh-c oracle; run by run-ci Layer C1cc"]
fn a_refused_config_document_names_the_member_that_was_refused() {
    let (include, _, _) = zenoh_c_oracle();
    let dir = tempfile::tempdir().expect("tempdir for the compiled probes");
    let [wz, reference] = build_arms(&include, dir.path());

    let planted = r#"{"scouting": {"timeout": 3000}, "mode": "not-a-mode", "connect": {"endpoints": ["tcp/127.0.0.1:17447"]}}"#;
    let file = dir.path().join("planted.json5");
    std::fs::write(&file, planted).expect("write the planted document");
    let whole = reference.run(&["read", file.to_str().expect("utf-8 path")]);
    for door in PROBE_READER_DOORS {
        assert_ne!(
            whole.get(&format!("{door}.rc")).map(String::as_str),
            Some("0"),
            "the premise failed: the real libzenohc's {door} accepted a document with \
             `\"mode\": \"not-a-mode\"`, so there is no refusal to locate"
        );
    }

    let named = refused_leaves_by_door(&reference, planted, dir.path()).expect("the split");
    for door in PROBE_READER_DOORS {
        let members = &named[door];
        assert_eq!(
            members.len(),
            1,
            "{door}: exactly the planted member is refused alone, got {members:?}"
        );
        assert!(
            members[0].starts_with("mode = \"not-a-mode\""),
            "{door}: the refused member is named as its key and value, got {:?}",
            members[0]
        );
    }

    // The wz arm is held to the same locator whenever it refuses the whole
    // document; whether it SHOULD refuse is the four-direction test's subject.
    let on_wz = wz.run(&["read", file.to_str().expect("utf-8 path")]);
    let named_wz = refused_leaves_by_door(&wz, planted, dir.path()).expect("the split");
    for door in PROBE_READER_DOORS {
        if on_wz.get(&format!("{door}.rc")).map(String::as_str) != Some("0") {
            assert!(
                named_wz[door]
                    .iter()
                    .any(|m| m.starts_with("mode = \"not-a-mode\"")),
                "wz's {door} refused the whole document and the locator did not name \
                 `mode`: {:?}",
                named_wz[door]
            );
        }
    }
}

/// A get answers what upstream answers, at every path upstream's config has: the default where the
/// config states nothing, and a stated member in its place among the defaults of a subtree above
/// it. zenoh-c answers from a config that begins as `Config::default()`, so a program that reads a
/// setting it never stated reads the default, and one that reads a subtree reads every member.
///
/// The paths are the members of the reference library's own default document and the objects above
/// them, with a few it answers nothing for. Turned red by a get that answers an unstated key with
/// nothing, a subtree with its stated members alone, or a default that is not the reference's.
// wz-proves: api-compat-c wz->zenoh-c partial
#[test]
#[ignore = "reads the installed zenoh-c oracle; run by run-ci Layer C1cc"]
fn a_config_get_answers_the_default_of_what_the_config_does_not_state() {
    let (include, _, _) = zenoh_c_oracle();
    let dir = tempfile::tempdir().expect("tempdir for the compiled probes");
    let [wz, reference] = build_arms(&include, dir.path());

    let file = dir.path().join("default.json5");
    reference.run(&["emit", file.to_str().expect("utf-8 path")]);
    let document = std::fs::read_to_string(&file).expect("the reference's default document");
    // Names it answers nothing for, and members it answers at their own key and writes in no
    // subtree.
    let mut keys: BTreeSet<String> = [
        "",
        "scout",
        "connect/endpoints/0",
        "connect/endpoints/peer",
        "connect/timeout_ms/peer",
        "listen/endpoints/client",
        "metadata/wz-fixture",
        "mode/router",
        "plugins/wz-fixture",
        "plugins/wz-fixture/depth",
        "routing/peer",
        "routing/peer/mode",
        "routing/router/peers_failover_brokering",
        "transport/link/tls/connect_certificate_base64",
        "transport/link/tls/root_ca_certificate_base64",
    ]
    .map(String::from)
    .into();
    for (path, _) in leaves_of(&document).expect("the default document splits") {
        keys.extend((1..=path.len()).map(|depth| key_of(&path[..depth])));
    }
    assert!(
        keys.len() > 100,
        "only {} path(s) read out of the reference's default document",
        keys.len()
    );

    let statements: [&[&str]; 9] = [
        &[],
        &[
            r#"mode="peer""#,
            r#"connect/endpoints=["tcp/127.0.0.1:17447"]"#,
            "scouting/timeout=1234",
            r#"scouting/multicast/address="224.0.0.224:7446""#,
        ],
        // An object stated whole leaves the members it does not name at their defaults.
        &[r#"scouting={"multicast":{"enabled":false}}"#],
        // A value by the node's role is one value: what it states replaces the default whole.
        &[
            r#"listen/endpoints={"router":["tcp/127.0.0.1:17448"]}"#,
            r#"connect/endpoints={"peer":["tcp/127.0.0.1:17449"]}"#,
            r#"connect/timeout_ms={"router":5,"peer":-1}"#,
        ],
        // A section stated with no member keeps its defaults; a value by role holds no role.
        &["scouting={}", "listen/endpoints={}", "gateway={}"],
        &[
            "plugins/wz-fixture/depth=1",
            r#"plugins/wz-fixture/breadth=[2,"two"]"#,
        ],
        &[
            r#"transport/link/tls/root_ca_certificate_base64="cm9vdA==""#,
            r#"transport/link/tls/connect_certificate_base64="Y2VydA==""#,
        ],
        &[
            r#"metadata={"wz-fixture":{"depth":1}}"#,
            r#"routing/peer={"mode":"linkstate"}"#,
            "routing/router/peers_failover_brokering=true",
        ],
        &["transport/link/tx/threads=3"],
    ];
    let mut differ = Vec::new();
    for stated in statements {
        let mut args = vec!["answers"];
        args.extend_from_slice(stated);
        args.push("--");
        args.extend(keys.iter().map(String::as_str));
        let want = reference.run(&args);
        let got = wz.run(&args);
        assert_eq!(want.len(), stated.len() + keys.len(), "a line for each");
        for (line, want) in &want {
            let got = got.get(line).map(String::as_str);
            if got != Some(want) {
                differ.push(format!(
                    "{stated:?} {line}\n  upstream {want}\n  wz {got:?}"
                ));
            }
        }
    }
    assert!(
        differ.is_empty(),
        "{} answer(s) differ from upstream's:\n{}",
        differ.len(),
        differ.join("\n")
    );
}

/// The document a config is written as holds what upstream's holds of the members the program
/// stated: no key material, which upstream keeps out of what it prints, and every other member
/// with its value.
///
/// Turned red by a document that writes a `*_base64` member, and by one that leaves out a member
/// upstream writes.
// wz-proves: api-compat-c wz->zenoh-c partial
#[test]
#[ignore = "reads the installed zenoh-c oracle; run by run-ci Layer C1cc"]
fn a_config_document_writes_no_key_material() {
    let (include, _, _) = zenoh_c_oracle();
    let dir = tempfile::tempdir().expect("tempdir for the compiled probes");
    let [wz, reference] = build_arms(&include, dir.path());

    let material = "bm8tb25lLXJlYWRzLXRoaXM=";
    let mut stated: Vec<(String, String)> = [
        ("mode", r#""client""#),
        ("transport/link/tls/root_ca_certificate", r#""ca.pem""#),
        ("transport/link/tls/connect_private_key", r#""key.pem""#),
        ("transport/link/tls/enable_mtls", "true"),
        (
            "transport/auth/usrpwd",
            r#"{"user":"wz-user","password":"wz-password"}"#,
        ),
        ("routing/peer", r#"{"mode":"linkstate"}"#),
        ("routing/router/peers_failover_brokering", "true"),
    ]
    .map(|(key, value)| (key.to_owned(), value.to_owned()))
    .into();
    for member in [
        "connect_certificate_base64",
        "connect_private_key_base64",
        "listen_certificate_base64",
        "listen_private_key_base64",
        "root_ca_certificate_base64",
    ] {
        stated.push((
            format!("transport/link/tls/{member}"),
            format!("\"{material}\""),
        ));
    }
    let pairs: Vec<String> = stated
        .iter()
        .map(|(key, value)| format!("{key}={value}"))
        .collect();
    let document = |arm: &Arm| -> String {
        let file = dir.path().join(format!("{}.json5", arm.name));
        let mut args = vec!["emit", file.to_str().expect("utf-8 path")];
        args.extend(pairs.iter().map(String::as_str));
        let out = arm.run(&args);
        for line in stated
            .iter()
            .map(|(key, _)| format!("insert.{key}.rc"))
            .chain([String::from("to_string.rc")])
        {
            assert_eq!(
                out.get(&line).map(String::as_str),
                Some("0"),
                "the {} arm refused {line}",
                arm.name
            );
        }
        std::fs::read_to_string(&file).expect("the arm wrote its document")
    };
    let of_reference = document(&reference);
    let of_wz = document(&wz);
    assert!(
        !of_reference.contains(material),
        "the premise failed: the real libzenohc writes key material"
    );

    let members = |text: &str| -> BTreeMap<String, String> {
        leaves_of(text)
            .expect("the document splits")
            .iter()
            .map(|(path, leaf)| (key_of(path), leaf.clone()))
            .collect()
    };
    let (of_reference, of_wz) = (members(&of_reference), members(&of_wz));
    let mut written = 0usize;
    let mut differ = Vec::new();
    for (key, value) in &stated {
        for (path, _) in leaves_of(value).expect("the stated value splits") {
            let mut leaf = key.clone();
            for step in &path {
                leaf.push('/');
                leaf.push_str(&key_of(std::slice::from_ref(step)));
            }
            let (want, got) = (of_reference.get(&leaf), of_wz.get(&leaf));
            written += usize::from(want.is_some());
            if want != got {
                differ.push(format!("{leaf}\n  upstream {want:?}\n  wz {got:?}"));
            }
        }
    }
    assert!(
        differ.is_empty(),
        "{} member(s) differ from upstream's document:\n{}",
        differ.len(),
        differ.join("\n")
    );
    assert!(
        written >= 4,
        "upstream wrote {written} of the members stated, so little was compared"
    );
}
