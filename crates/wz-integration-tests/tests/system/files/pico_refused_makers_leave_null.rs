// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A door of the pico library that refuses to make a value leaves the program's variable null.
//!
//! A C program hands a maker a variable it never wrote, reads the code, and lets go of the variable
//! whatever the code was, or asks its check. A door that answers an error and leaves the variable as
//! it was gives that check, and that drop, whatever the stack held.
//!
//! The doors are not listed here: they are read off the headers a program of the build compiles
//! against. Every function they declare that answers a `z_result_t` and is handed a writable owned
//! or view value, and that the library exports, is called with each such value filled with bytes no
//! door wrote, once for each of [`ROUNDS`], whose other arguments, or whose memory, the doors
//! refuse. Each call is a process of its own, so one that reads what it should not names itself.
//! Every value of a refused call must be what the null door of its type makes of the same bytes, but
//! for those of [`MADE_WITH_THE_CODE`], and every door must have been refused in some round but
//! those of [`NOT_REFUSED`].
//!
//! The library is the one-library form of the `pico-forms` test fixture (`scripts/lib/fixtures.toml`),
//! the default features and the additional doors, with the headers of that build beside it.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::process::Command;

use wz_integration_tests::bounded::BoundedOutput as _;
use wz_integration_tests::common::{artifact, baked_library_dir};

/// What a round hands the arguments that are no value the door makes.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Round {
    /// Null pointers, and no length.
    Pointers,
    /// Null pointers, and a length of what is not there.
    Lengths,
    /// Pointers to null values.
    Values,
    /// Values that hold something the makers refuse to read.
    Unread,
    /// Values the makers read, and no memory to make one of.
    NoMemory,
}

const ROUNDS: [Round; 5] = [
    Round::Pointers,
    Round::Lengths,
    Round::Values,
    Round::Unread,
    Round::NoMemory,
];

impl Round {
    fn what(self) -> &'static str {
        match self {
            Self::Pointers => "null pointers",
            Self::Lengths => "null pointers with a length",
            Self::Values => "null values",
            Self::Unread => "values no maker reads",
            Self::NoMemory => "no memory",
        }
    }
}

/// The doors no round is refused by, under why.
const NOT_REFUSED: [(&str, &[&str]); 3] = [
    (
        "the host's lock and condition take nothing that could be missing",
        &["z_mutex_init", "z_condvar_init"],
    ),
    (
        "an empty value holds nothing until the program puts something in it",
        &[
            "z_config_default",
            "z_bytes_writer_empty",
            "ze_serializer_empty",
        ],
    ),
    (
        "a closure is the words the program hands, null ones included",
        &[
            "z_closure_sample",
            "z_closure_query",
            "z_closure_reply",
            "z_closure_hello",
            "z_closure_zid",
            "z_closure_matching_status",
            "ze_closure_miss",
            "zext_closure_declaration_event",
            "zext_closure_replay_sample",
        ],
    ),
];

/// The doors that write a value with the code they refuse by, each with why.
const MADE_WITH_THE_CODE: [(&str, &str); 1] = [(
    "z_whatami_to_view_string",
    "zenoh-pico answers a role it does not know with the name it reads one by, a text of the \
     library's own",
)];

/// One parameter of a door: the words of its declaration, its name left out where it has one.
type Param = Vec<String>;

/// A maker, by its C name and its parameters.
struct Maker {
    name: String,
    params: Vec<Param>,
}

/// The words and the marks of `text`, a preprocessed C unit.
fn tokens(text: &str) -> Vec<&str> {
    let mut found = Vec::new();
    for line in text.lines().filter(|line| !line.starts_with('#')) {
        let mut rest = line.trim_start();
        while let Some(first) = rest.chars().next() {
            let end = if first.is_ascii_alphanumeric() || first == '_' {
                rest.find(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
                    .unwrap_or(rest.len())
            } else {
                first.len_utf8()
            };
            found.push(&rest[..end]);
            rest = rest[end..].trim_start();
        }
    }
    found
}

/// Whether `param` is a value the door writes: a pointer to an owned or a view type that is not
/// `const`.
fn is_made(param: &Param) -> bool {
    let words: Vec<&str> = param.iter().map(String::as_str).collect();
    matches!(words[..], [ty, "*"] if ty.contains("_owned_") || ty.contains("_view_"))
}

/// One parameter's words, the name it declares left out.
fn param_of(words: &[&str]) -> Param {
    let named = words.len() > 1
        && words
            .last()
            .is_some_and(|last| last.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_'));
    let kept = words.len() - usize::from(named);
    words[..kept]
        .iter()
        .map(|word| (*word).to_owned())
        .collect()
}

/// The makers `text` declares: each `z_result_t name(...)` with no body, of a public name, that is
/// handed a value to write.
fn makers(text: &str) -> Vec<Maker> {
    let tokens = tokens(text);
    let mut found: Vec<Maker> = Vec::new();
    for at in 0..tokens.len() {
        let ("z_result_t", Some(name), Some(&"(")) =
            (tokens[at], tokens.get(at + 1), tokens.get(at + 2))
        else {
            continue;
        };
        if !["z_", "ze_", "zp_", "zext_"]
            .iter()
            .any(|own| name.starts_with(own))
        {
            continue;
        }
        let mut depth = 0usize;
        let mut params: Vec<Vec<&str>> = vec![Vec::new()];
        let mut end = at + 2;
        for (offset, token) in tokens[at + 2..].iter().enumerate() {
            end = at + 2 + offset;
            match *token {
                "(" => depth += 1,
                ")" => depth -= 1,
                _ => {}
            }
            if depth == 0 {
                break;
            }
            match *token {
                "(" if depth == 1 => {}
                "," if depth == 1 => params.push(Vec::new()),
                other => params.last_mut().expect("one at the least").push(other),
            }
        }
        let has_body = tokens.get(end + 1) == Some(&"{");
        let params: Vec<Param> = params.iter().map(|words| param_of(words)).collect();
        if !has_body && params.iter().any(is_made) && found.iter().all(|maker| maker.name != *name)
        {
            found.push(Maker {
                name: (*name).to_owned(),
                params,
            });
        }
    }
    found
}

/// The C expression a round hands a parameter the door does not make.
fn handed(param: &Param, round: Round) -> String {
    let words: Vec<&str> = param.iter().map(String::as_str).collect();
    let pointer = words.iter().any(|word| ["*", "(", "["].contains(word));
    if !pointer {
        return match (&words[..], round) {
            (["size_t"], Round::Lengths | Round::Unread) => "4".to_owned(),
            (["size_t"], Round::NoMemory) => "strlen(wide)".to_owned(),
            _ => format!("({}){{0}}", words.join(" ")),
        };
    }
    // A callback the program does not give, in every round.
    if words.contains(&"(") || matches!(round, Round::Pointers | Round::Lengths) {
        return "NULL".to_owned();
    }
    let read = match (&words[..], round) {
        (["const", "char", "*"], Round::Unread) => "\"a//b\"",
        (["const", "char", "*"], Round::NoMemory) => "wide",
        (["const", "z_loaned_bytes_t", "*"], Round::Unread) => "z_bytes_loan(&cut)",
        (["const", "z_loaned_bytes_t", "*"], Round::NoMemory) => "z_bytes_loan(&whole)",
        (["ze_deserializer_t", "*"], Round::Unread) => "&cut_reader",
        (["ze_deserializer_t", "*"], Round::NoMemory) => "&whole_reader",
        (["const", "z_loaned_keyexpr_t", "*"], Round::Unread | Round::NoMemory) => {
            "z_view_keyexpr_loan(&key)"
        }
        (["const", "z_loaned_string_t", "*"], Round::NoMemory) => "z_view_string_loan(&text)",
        (["const", "z_loaned_slice_t", "*"], Round::NoMemory) => "z_view_slice_loan(&slice)",
        (["const", "z_loaned_encoding_t", "*"], Round::NoMemory) => "z_encoding_loan(&encoding)",
        _ => "(void *)none",
    };
    read.to_owned()
}

/// The door that writes the null value of `made`, the type of a value a maker writes.
fn null_door(made: &str) -> String {
    match made.split_once("_owned_") {
        Some((family, ty)) => format!("{family}_internal_{}_null", ty.trim_end_matches("_t")),
        None => format!("{}_empty", made.trim_end_matches("_t")),
    }
}

/// The program: its arguments are a maker's place in `makers` and a round's in [`ROUNDS`]. It prints
/// the code the maker answered, then for each value it was handed whether it is other than what the
/// null door of its type makes of the same bytes.
fn program(makers: &[Maker]) -> String {
    let mut text = String::from(
        r#"#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include "zenoh-pico.h"
#include "zext.h"

/* What a null value of any type is read as, and room a door may write a report in. */
static _Alignas(16) unsigned char none[4096];

/* A key, and an encoding whose schema is longer than its own words hold. */
static const char wide[] = "demo;a-schema-longer-than-the-words-an-encoding-is-held-in";

/* The C library's allocator, refused to every caller once the program says so. */
static int spent = 0;
void *__libc_malloc(size_t size);
void *__libc_calloc(size_t count, size_t size);
void *__libc_realloc(void *at, size_t size);
void *__libc_memalign(size_t align, size_t size);
void *malloc(size_t size) { return spent ? NULL : __libc_malloc(size); }
void *calloc(size_t count, size_t size) { return spent ? NULL : __libc_calloc(count, size); }
void *realloc(void *at, size_t size) { return spent ? NULL : __libc_realloc(at, size); }
void *memalign(size_t align, size_t size) { return spent ? NULL : __libc_memalign(align, size); }
void *aligned_alloc(size_t align, size_t size) { return memalign(align, size); }
int posix_memalign(void **at, size_t align, size_t size) {
    void *made = memalign(align, size);
    if (made == NULL) {
        return 12;
    }
    *at = made;
    return 0;
}

/* Take what the library's own pools hold, an encoding at a time and a payload of each size, with
   nothing left to grow them by. */
static int spend(void) {
    static const unsigned char bytes[1 << 14];
    int refused = 0;
    spent = 1;
    z_owned_encoding_t named;
    for (size_t taken = 0; taken < (1u << 20); taken++) {
        if (z_encoding_from_str(&named, wide) != Z_OK) {
            break;
        }
    }
    for (size_t size = sizeof bytes; size != 0; size /= 2) {
        z_owned_bytes_t held;
        size_t taken = 0;
        while (taken++ < (1u << 20) && z_bytes_copy_from_buf(&held, bytes, size) == Z_OK) {
        }
        refused = taken <= (1u << 20);
    }
    return refused;
}

int main(int argc, char **argv) {
    if (argc != 3) {
        return 2;
    }
    const int round = atoi(argv[2]);
    /* A length of 127 and no byte after it. */
    z_owned_bytes_t cut;
    if (z_bytes_copy_from_str(&cut, "\x7f") != Z_OK) {
        return 3;
    }
    ze_deserializer_t cut_reader = ze_deserializer_from_bytes(z_bytes_loan(&cut));
    /* A record of a hundred bytes. */
    char record[102];
    memset(record, 'r', sizeof record);
    record[0] = 100;
    record[101] = 0;
    z_owned_bytes_t whole;
    if (z_bytes_copy_from_str(&whole, record) != Z_OK) {
        return 3;
    }
    ze_deserializer_t whole_reader = ze_deserializer_from_bytes(z_bytes_loan(&whole));
    z_view_keyexpr_t key;
    z_view_string_t text;
    z_view_slice_t slice;
    z_owned_encoding_t encoding;
    if (z_view_keyexpr_from_str(&key, "demo/key") != Z_OK ||
        z_view_string_from_str(&text, record) != Z_OK ||
        z_view_slice_from_buf(&slice, (const uint8_t *)record, sizeof record) != Z_OK ||
        z_encoding_from_str(&encoding, wide) != Z_OK) {
        return 4;
    }
    (void)cut_reader;
    (void)whole_reader;
    int rc = 0;
    switch (atoi(argv[1])) {
"#,
    );
    for (at, maker) in makers.iter().enumerate() {
        text.push_str(&format!("    case {at}: {{\n"));
        for (n, param) in maker.params.iter().enumerate().filter(|(_, p)| is_made(p)) {
            let ty = &param[0];
            text.push_str(&format!(
                "        {ty} made{n}, null{n};\n        memset(&made{n}, 0xAA, sizeof made{n});\n        \
                 memset(&null{n}, 0xAA, sizeof null{n});\n        {}(&null{n});\n",
                null_door(ty)
            ));
        }
        for (at, round) in ROUNDS.into_iter().enumerate() {
            let args: Vec<String> = maker
                .params
                .iter()
                .enumerate()
                .map(|(n, param)| {
                    if is_made(param) {
                        format!("&made{n}")
                    } else {
                        handed(param, round)
                    }
                })
                .collect();
            text.push_str(&format!(
                "        if (round == {at}) {{\n            {}rc = (int)({})({});\n        }}\n",
                if round == Round::NoMemory {
                    "if (!spend()) {\n                return 6;\n            }\n            "
                } else {
                    ""
                },
                maker.name,
                args.join(", ")
            ));
        }
        text.push_str("        spent = 0;\n        printf(\"rc=%d\", rc);\n");
        for (n, _) in maker.params.iter().enumerate().filter(|(_, p)| is_made(p)) {
            text.push_str(&format!(
                "        printf(\" %d\", memcmp(&made{n}, &null{n}, sizeof made{n}) != 0);\n"
            ));
        }
        text.push_str("        break;\n    }\n");
    }
    text.push_str("    default:\n        return 5;\n    }\n    return 0;\n}\n");
    text
}

/// The host C compiler over the headers beside the library: `args` added, its output returned.
fn cc(include: &Path, args: &[&std::ffi::OsStr]) -> Vec<u8> {
    let cc = std::env::var("CC").unwrap_or_else(|_| "cc".to_owned());
    let out = Command::new(&cc)
        .args(["-std=gnu11", "-DZENOH_LINUX", "-I"])
        .arg(include)
        .args(args)
        .output_bounded()
        .unwrap_or_else(|e| panic!("the C compiler {cc:?} could not be started: {e}"));
    assert!(
        out.status.success(),
        "the C compiler refused {args:?}\n{}",
        String::from_utf8_lossy(&out.stderr)
    );
    out.stdout
}

/// The names `library` exports.
fn exports(library: &Path) -> BTreeSet<String> {
    let out = Command::new("nm")
        .args(["-D", "--defined-only"])
        .arg(library)
        .output_bounded()
        .expect("nm reads the library's dynamic symbols");
    String::from_utf8_lossy(&out.stdout)
        .lines()
        .filter_map(|line| line.split_whitespace().last())
        .map(str::to_owned)
        .collect()
}

/// The reader of the headers' own control: a maker is a declaration with a value to write, its
/// callbacks and arrays kept whole; a body, a private name, a value only read and a call are none.
#[test]
fn a_maker_is_read_off_a_declaration() {
    let text = "# 1 \"zenoh-pico.h\"\n\
                z_result_t z_a_new(z_owned_a_t *out, const char *text, size_t len);\n\
                z_result_t z_b_new(z_view_b_t *out, void (*call)(int, void *), uint8_t id[16]);\n\
                z_result_t z_c_read(const z_owned_a_t *out);\n\
                z_result_t _z_d_new(z_owned_a_t *out);\n\
                static inline z_result_t z_e_new(z_owned_a_t *out) { return z_a_new(out, 0, 0); }\n\
                void z_f_new(z_owned_a_t *out);\n";
    let found = makers(text);
    let names: Vec<&str> = found.iter().map(|maker| maker.name.as_str()).collect();
    assert_eq!(names, ["z_a_new", "z_b_new"]);
    assert_eq!(
        found[0].params,
        [
            vec!["z_owned_a_t", "*"],
            vec!["const", "char", "*"],
            vec!["size_t"]
        ]
    );
    assert_eq!(handed(&found[0].params[2], Round::Pointers), "(size_t){0}");
    assert_eq!(handed(&found[0].params[2], Round::Lengths), "4");
    assert_eq!(handed(&found[1].params[1], Round::Unread), "NULL");
    assert_eq!(handed(&found[1].params[2], Round::Values), "(void *)none");
    assert_eq!(
        null_door("ze_owned_serializer_t"),
        "ze_internal_serializer_null"
    );
    assert_eq!(null_door("z_view_string_t"), "z_view_string_empty");
}

/// Turned red by a maker that returns before it writes its value: a view emptied only where its text
/// is not checked (`key_from`), or a deserialized value written once its record is read
/// (`deserialize_record`).
#[test]
fn a_door_that_refuses_to_make_a_value_leaves_it_null() {
    wz_codegen_build::ensure_fixture("pico-forms");
    let forms = artifact("target/pico-forms");
    let include = forms.join("include");
    let libdir = forms.join("single");
    let scratch = tempfile::tempdir().expect("a directory for the program");

    let unit = scratch.path().join("headers.c");
    std::fs::write(&unit, "#include \"zenoh-pico.h\"\n#include \"zext.h\"\n").expect("the unit");
    let headers = cc(&include, &["-E".as_ref(), unit.as_os_str()]);
    let exports = exports(&libdir.join("libwz_capi_pico.so"));
    let mut makers = makers(&String::from_utf8_lossy(&headers));
    makers.retain(|maker| exports.contains(&maker.name));
    for control in [
        "z_view_keyexpr_from_str",
        "z_declare_subscriber",
        "ze_deserialize_string",
    ] {
        assert!(
            makers.iter().any(|maker| maker.name == control),
            "CONTROL: {control} is not among the {} makers read",
            makers.len()
        );
    }

    let source = scratch.path().join("refused_makers.c");
    std::fs::write(&source, program(&makers)).expect("the program");
    let exe: PathBuf = scratch.path().join("refused_makers");
    cc(
        &include,
        &[
            source.as_os_str(),
            "-o".as_ref(),
            exe.as_os_str(),
            format!("-L{}", libdir.display()).as_ref(),
            "-lwz_capi_pico".as_ref(),
            baked_library_dir(&libdir).as_ref(),
        ],
    );

    let mut found = Vec::new();
    for (at, maker) in makers.iter().enumerate() {
        let mut refused = false;
        for (round, what) in ROUNDS.map(Round::what).iter().enumerate() {
            let out = Command::new(&exe)
                .args([at.to_string(), round.to_string()])
                .output_bounded()
                .unwrap_or_else(|e| panic!("{} did not run on {what}: {e}", maker.name));
            let said = String::from_utf8_lossy(&out.stdout).into_owned();
            let Some((rc, held)) = said
                .strip_prefix("rc=")
                .and_then(|answer| answer.split_once(' '))
                .filter(|_| out.status.success())
            else {
                found.push(format!("{} on {what}: ended {}", maker.name, out.status));
                continue;
            };
            if rc == "0" {
                continue;
            }
            refused = true;
            let made = MADE_WITH_THE_CODE
                .iter()
                .any(|(name, _)| *name == maker.name);
            if held.contains('1') != made {
                found.push(format!(
                    "{} on {what}: answered {rc} and wrote {}",
                    maker.name,
                    if made { "a null" } else { "no null" }
                ));
            }
        }
        let expected = NOT_REFUSED
            .iter()
            .any(|(_, names)| names.contains(&maker.name.as_str()));
        if refused == expected {
            found.push(if refused {
                format!("{}: refused, and NOT_REFUSED says it is not", maker.name)
            } else {
                format!(
                    "{}: refused in no round, so nothing was read of it",
                    maker.name
                )
            });
        }
    }
    assert!(
        found.is_empty(),
        "{} finding(s) on the {} makers read:\n{}",
        found.len(),
        makers.len(),
        found.join("\n")
    );
}
