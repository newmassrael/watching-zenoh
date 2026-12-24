// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The `[[profile]]` rows of the file a build declares profiles of its own in
//! (`crate::profile_table`), read by the build script and written as the Rust the crate compiles.
//!
//! A row has the shape of a `[[profile]]` of `deploy/wz-config.toml`: an `id`, a `help` and a
//! `[profile.policies]` table of policy ids to value ids, and it may state a `[profile.limits]`
//! table of limit ids to an integer or `"unbounded"`. The reading is of those forms alone, line
//! by line: a string is a basic one with no escape, a literal one, or a multi-line literal one
//! (`'''`), a key is bare, and a comment takes a line of its own or follows a value. Anything else
//! is refused with the line it is on, so a row is never read as something it does not say.
//!
//! Whether the build has each policy, value and limit a row names, and whether its domain holds
//! the value, the crate decides when it compiles the profiles written here.
//!
//! # Statements for a build that has the policy
//!
//! One file of rows may be handed to builds that carry different capabilities, a build that reads
//! its links on threads of their own and one that does not, while a policy a capability turns on
//! is a policy only of the build that carries it. A row states such a policy in
//! `[profile.when-built]`, a table of the form of `[profile.policies]`:
//!
//! ```toml
//! [profile.when-built]
//! concurrent-reads = "on"
//! ```
//!
//! - A build that has the policy applies the statement as one of `[profile.policies]`: a value the
//!   policy does not have, one its domain leaves out, or a policy only the build decides fails it.
//! - A build that does not have it applies nothing and records the statement as not applied, which
//!   `Profile::unapplied` of `crate::policy_document` reads.
//! - A policy no build lets a profile state, and a value the policy has in no build, fail every
//!   build, with the policy or without it: a misspelt name or value is never left out in silence.
//! - `[profile.policies]` stays as strict as it was: a policy the build does not have fails the
//!   build. A row states a policy once, in one table or the other.

use std::format;
use std::string::{String, ToString};
use std::vec::Vec;

/// One row of the file: a profile the build declares.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Row {
    /// The profile's id, as a document names it.
    pub(crate) id: String,
    /// What the profile is for, written beside it.
    pub(crate) help: String,
    /// Each policy the profile states and the value it states, in the file's order.
    pub(crate) policies: Vec<(String, String)>,
    /// Each policy the profile states for a build that has it (`[profile.when-built]`) and the
    /// value it states, in the file's order.
    pub(crate) when_built: Vec<(String, String)>,
    /// Each limit the profile states and the value it states, in the file's order.
    pub(crate) limits: Vec<(String, Limit)>,
    /// The line of the file its `[[profile]]` is on.
    pub(crate) line: usize,
}

/// The rows of one file the build reads, and the path a refusal names the file by.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct File {
    /// The file's path, as the build names it.
    pub(crate) source: String,
    /// Its rows, in its order.
    pub(crate) rows: Vec<Row>,
}

/// The files of profiles a directory holds, from the names of the files in it: each whose name
/// ends in `.toml`, in the byte order of the names, so the order the rows are declared in is the
/// same on every machine. Anything else in the directory is no file of profiles.
pub(crate) fn profile_files(mut names: Vec<String>) -> Vec<String> {
    names.retain(|name| name.ends_with(".toml"));
    names.sort_unstable();
    names
}

/// The value a row states of a limit.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Limit {
    /// An integer.
    Integer(u64),
    /// `unbounded`.
    Unbounded,
}

/// The table of a row a key line belongs to.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Table {
    Head,
    Policies,
    WhenBuilt,
    Limits,
}

/// Every row `text` states, in its order, or why the file is refused: the first line that is no
/// form a row has, or a row that leaves out what a row states.
pub(crate) fn read(text: &str) -> Result<Vec<Row>, String> {
    let mut rows: Vec<Row> = Vec::new();
    let mut table: Option<Table> = None;
    let mut opened: Vec<Table> = Vec::new();
    let mut lines = text.lines().enumerate();
    while let Some((at, raw)) = lines.next() {
        let number = at.saturating_add(1);
        let line = raw.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let refused = |why: &str| format!("line {number}: {why}");
        if line == "[[profile]]" {
            rows.push(Row {
                id: String::new(),
                help: String::new(),
                policies: Vec::new(),
                when_built: Vec::new(),
                limits: Vec::new(),
                line: number,
            });
            table = Some(Table::Head);
            opened.clear();
            continue;
        }
        if line.starts_with('[') {
            let named = match line {
                "[profile.policies]" => Table::Policies,
                "[profile.when-built]" => Table::WhenBuilt,
                "[profile.limits]" => Table::Limits,
                _ => return Err(refused(&format!("`{line}` is no table a profile has"))),
            };
            if rows.is_empty() {
                return Err(refused(&format!("`{line}` comes before any `[[profile]]`")));
            }
            if opened.contains(&named) {
                return Err(refused(&format!("`{line}` is stated twice in one profile")));
            }
            opened.push(named);
            table = Some(named);
            continue;
        }
        let Some((key, value)) = line.split_once('=') else {
            return Err(refused("is neither a table nor `key = value`"));
        };
        let key = key.trim();
        if !is_word(key) {
            return Err(refused(&format!("`{key}` is no bare key")));
        }
        let (Some(table), Some(row)) = (table, rows.last_mut()) else {
            return Err(refused(&format!("`{key}` comes before any `[[profile]]`")));
        };
        let value = value.trim();
        match table {
            Table::Head => {
                let text = string(value, &mut lines).map_err(|why| refused(&why))?;
                let held = match key {
                    "id" => &mut row.id,
                    "help" => &mut row.help,
                    _ => return Err(refused(&format!("`{key}` is not a key a profile has"))),
                };
                if !held.is_empty() {
                    return Err(refused(&format!("`{key}` is stated twice")));
                }
                *held = text;
            }
            Table::Policies | Table::WhenBuilt => {
                let word = string(value, &mut lines).map_err(|why| refused(&why))?;
                if !is_word(&word) {
                    return Err(refused(&format!("{word:?} is no value id")));
                }
                if row
                    .policies
                    .iter()
                    .chain(&row.when_built)
                    .any(|(stated, _)| stated == key)
                {
                    return Err(refused(&format!("`{key}` is stated twice")));
                }
                let held = if table == Table::Policies {
                    &mut row.policies
                } else {
                    &mut row.when_built
                };
                held.push((key.to_string(), word));
            }
            Table::Limits => {
                let limit = limit(value).map_err(|why| refused(&why))?;
                if row.limits.iter().any(|(stated, _)| stated == key) {
                    return Err(refused(&format!("`{key}` is stated twice")));
                }
                row.limits.push((key.to_string(), limit));
            }
        }
    }
    for (at, row) in rows.iter().enumerate() {
        let refused = |why: &str| format!("the profile on line {}: {why}", row.line);
        if row.id.is_empty() {
            return Err(refused("it has no `id`"));
        }
        if !is_profile_id(&row.id) {
            return Err(refused(&format!(
                "{:?} is no profile id: lowercase words joined by `-`",
                row.id
            )));
        }
        if row.help.trim().is_empty() {
            return Err(refused("it has no `help`"));
        }
        if row.policies.is_empty() && row.when_built.is_empty() && row.limits.is_empty() {
            return Err(refused("it states no policy and no limit"));
        }
        if rows.iter().take(at).any(|earlier| earlier.id == row.id) {
            return Err(refused(&format!("`{}` is declared twice", row.id)));
        }
    }
    Ok(rows)
}

/// The string `value` states, reading the lines after it for a multi-line one, or why it is none.
fn string<'t>(
    value: &str,
    lines: &mut impl Iterator<Item = (usize, &'t str)>,
) -> Result<String, String> {
    if let Some(rest) = value.strip_prefix("'''") {
        if let Some((inner, after)) = rest.split_once("'''") {
            trailing(after)?;
            return Ok(inner.to_string());
        }
        let mut text = String::from(rest);
        for (_, line) in lines.by_ref() {
            if let Some((last, after)) = line.split_once("'''") {
                trailing(after)?;
                if !text.is_empty() {
                    text.push('\n');
                }
                text.push_str(last);
                return Ok(text);
            }
            if !text.is_empty() {
                text.push('\n');
            }
            text.push_str(line);
        }
        return Err("a `'''` string that never ends".to_string());
    }
    let (quote, rest) = match value.chars().next() {
        Some(quote @ ('"' | '\'')) => (quote, value.get(1..).unwrap_or_default()),
        _ => return Err(format!("{value:?} is no string")),
    };
    let Some((inner, after)) = rest.split_once(quote) else {
        return Err(format!("{value:?} is a string that never ends"));
    };
    if quote == '"' && inner.contains('\\') {
        return Err(format!("{value:?} has an escape, which is not read here"));
    }
    trailing(after)?;
    Ok(inner.to_string())
}

/// The value of a limit `value` states: an integer, or `"unbounded"`.
fn limit(value: &str) -> Result<Limit, String> {
    let (number, after) = value.split_at(
        value
            .find(|c: char| !c.is_ascii_digit())
            .unwrap_or(value.len()),
    );
    if !number.is_empty() {
        trailing(after)?;
        return number
            .parse()
            .map(Limit::Integer)
            .map_err(|_| format!("{number} is past the integers a limit holds"));
    }
    let mut none = core::iter::empty::<(usize, &str)>();
    match string(value, &mut none) {
        Ok(word) if word == "unbounded" => Ok(Limit::Unbounded),
        _ => Err(format!(
            "{value:?} is no limit's value: an integer, or \"unbounded\""
        )),
    }
}

/// Refuses what follows a value on its line, but a comment.
fn trailing(after: &str) -> Result<(), String> {
    let after = after.trim();
    if after.is_empty() || after.starts_with('#') {
        Ok(())
    } else {
        Err(format!("`{after}` follows the value"))
    }
}

/// Whether `text` is a word a row names a policy, a value or a limit by: what a Rust string
/// literal holds with no escape.
fn is_word(text: &str) -> bool {
    !text.is_empty()
        && text
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'-' | b'.' | b':'))
}

/// Whether `text` is a profile's id: lowercase words of letters and digits joined by `-`.
fn is_profile_id(text: &str) -> bool {
    !text.is_empty()
        && text.split('-').all(|word| {
            !word.is_empty()
                && word
                    .bytes()
                    .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit())
        })
}

/// `text` as a Rust string literal that `assert!` takes as its message: escaped as a string,
/// and with every brace doubled, which a message reads as a brace.
fn message(text: &str) -> String {
    format!("{text:?}").replace('{', "{{").replace('}', "}}")
}

/// The Rust of a build that names no file: it declares no profile.
pub(crate) fn emit_none() -> String {
    [
        "// No file of profiles was named (`WZ_SESSION_PROFILES_FILE`): the build declares none.",
        "",
        "use crate::profile_table::DeclaredProfile;",
        "",
        "/// Every profile the build declares: none.",
        "pub const BUILD_PROFILES: [DeclaredProfile; 0] = [];",
        "",
    ]
    .join("\n")
}

/// The Rust of the rows of `files`, in the order of the files and of each file: each row a
/// profile, and a constant check of each statement, whose failure names the row, its file and
/// its line and says why. A profile two files declare, and a limit's integer past `most`, the
/// largest a `usize` of the target holds, are refused here.
pub(crate) fn emit(files: &[File], most: u64) -> Result<String, String> {
    let mut held: Vec<Row> = Vec::new();
    let mut sources: Vec<&str> = Vec::new();
    for file in files {
        for row in &file.rows {
            if let Some((earlier, first)) = held
                .iter()
                .zip(&sources)
                .find(|(earlier, _)| earlier.id == row.id)
            {
                return Err(format!(
                    "the profile `{}` of {}, line {}, is declared in {first}, line {}, too",
                    row.id, file.source, row.line, earlier.line
                ));
            }
            held.push(row.clone());
            sources.push(&file.source);
        }
    }
    let rows: &[Row] = &held;
    let with_policies = rows.iter().any(|row| !row.policies.is_empty());
    let with_when_built = rows.iter().any(|row| !row.when_built.is_empty());
    let with_statements = with_policies || with_when_built;
    let with_limits = rows.iter().any(|row| !row.limits.is_empty());
    let mut out = std::vec![format!(
        "// The profiles this build declares, written by the build script from {}.",
        files
            .iter()
            .map(|file| file.source.escape_debug().to_string())
            .collect::<Vec<_>>()
            .join(", ")
    )];
    out.push(String::new());
    if with_limits {
        out.push("use crate::limit_binding::LimitValue;".to_string());
    }
    if with_when_built {
        out.push("use crate::policy::{POLICIES, STATABLE_POLICY_NAMES};".to_string());
    } else if with_policies {
        out.push("use crate::policy::POLICIES;".to_string());
    }
    let mut document = std::vec!["PolicySet"];
    if with_limits {
        document.insert(0, "LimitAt");
    }
    if with_statements {
        document.push("Statement");
    }
    out.push(format!(
        "use crate::policy_document::{{{}}};",
        document.join(", ")
    ));
    let mut table = std::vec!["names_a_core_profile", "DeclaredProfile"];
    if with_policies {
        table.extend(["check_statement", "StatementCheck"]);
    }
    if with_when_built {
        table.extend([
            "check_when_built",
            "not_built",
            "not_built_count",
            "WhenBuiltCheck",
        ]);
    }
    if with_limits {
        table.extend(["check_limit", "LimitCheck"]);
    }
    table.sort_unstable();
    out.push(format!(
        "use crate::profile_table::{{{}}};",
        table.join(", ")
    ));
    out.push(String::new());
    out.push("/// Every profile the build declares, in the order of its file.".to_string());
    out.push(format!(
        "pub const BUILD_PROFILES: [DeclaredProfile; {}] = [",
        rows.len()
    ));
    for row in rows {
        for line in row.help.trim().lines() {
            out.push(format!("    // {}", line.trim_end()).trim_end().to_string());
        }
        out.push("    DeclaredProfile {".to_string());
        out.push(format!("        id: {:?},", row.id));
        if row.policies.is_empty() && row.when_built.is_empty() {
            out.push("        statements: PolicySet::new(),".to_string());
        } else {
            // The set holds a statement of `[profile.when-built]` only where the build has its
            // policy: one it does not have is left out, as `PolicySet::declared` leaves it.
            out.push("        statements: PolicySet::declared(&[".to_string());
            for (policy, value) in row.policies.iter().chain(&row.when_built) {
                out.push(format!(
                    "            Statement::new({policy:?}, {value:?}),"
                ));
            }
            out.push("        ]),".to_string());
        }
        out.push("    },".to_string());
    }
    out.push("];".to_string());
    for (row, source) in rows.iter().zip(&sources) {
        let whose = format!(
            "the profile `{}` the build declares ({source}, line {})",
            row.id, row.line
        );
        out.push(String::new());
        out.push("const _: () = assert!(".to_string());
        out.push(format!("    !names_a_core_profile({:?}),", row.id));
        out.push(format!(
            "    {}",
            message(&format!("{whose}: its name is a profile of the core's"))
        ));
        out.push(");".to_string());
        for (policy, value) in &row.policies {
            out.push(String::new());
            out.push("const _: () = {".to_string());
            out.push(format!(
                "    let check = check_statement(&POLICIES, {policy:?}, {value:?});"
            ));
            for (kind, why) in [
                ("NoPolicy", format!("`{policy}` is no policy of this build")),
                ("NoValue", format!("`{value}` is no value of `{policy}`")),
                (
                    "BuildBound",
                    format!("only the build decides `{policy}`, so no profile states it"),
                ),
                (
                    "OutsideDomain",
                    format!("the build's domain of `{policy}` leaves `{value}` out"),
                ),
            ] {
                out.push("    assert!(".to_string());
                out.push(format!("        !matches!(check, StatementCheck::{kind}),"));
                out.push(format!("        {}", message(&format!("{whose}: {why}"))));
                out.push("    );".to_string());
            }
            out.push("};".to_string());
        }
        for (policy, value) in &row.when_built {
            out.push(String::new());
            out.push("const _: () = {".to_string());
            out.push(format!(
                "    let check = check_when_built(&POLICIES, &STATABLE_POLICY_NAMES, {policy:?}, {value:?});"
            ));
            for (kind, why) in [
                (
                    "Undeclared",
                    format!(
                        "`{policy}` is no policy a profile may state, in this build or any other"
                    ),
                ),
                ("NoValue", format!("`{value}` is no value of `{policy}`")),
                (
                    "BuildBound",
                    format!("only the build decides `{policy}`, so no profile states it"),
                ),
                (
                    "OutsideDomain",
                    format!("the build's domain of `{policy}` leaves `{value}` out"),
                ),
            ] {
                out.push("    assert!(".to_string());
                out.push(format!("        !matches!(check, WhenBuiltCheck::{kind}),"));
                out.push(format!("        {}", message(&format!("{whose}: {why}"))));
                out.push("    );".to_string());
            }
            out.push("};".to_string());
        }
    }
    if with_when_built {
        out.extend(unapplied_table(rows));
    }
    if with_limits {
        out.push(String::new());
        out.push(
            "/// The limits each profile the build declares states, by the profile's id."
                .to_string(),
        );
        out.push(format!(
            "pub(crate) static BUILD_PROFILE_LIMITS: [(&str, &[(LimitAt, LimitValue)]); {}] = [",
            rows.len()
        ));
        for row in rows {
            out.push(format!("    ({:?}, &[", row.id));
            for (limit, value) in &row.limits {
                out.push(format!(
                    "        (LimitAt::of({limit:?}), {}),",
                    limit_value(*value, most, &row.id, limit)?
                ));
            }
            out.push("    ]),".to_string());
        }
        out.push("];".to_string());
        for (row, source) in rows.iter().zip(&sources) {
            let whose = format!(
                "the profile `{}` the build declares ({source}, line {})",
                row.id, row.line
            );
            for (limit, value) in &row.limits {
                let value = limit_value(*value, most, &row.id, limit)?;
                out.push(String::new());
                out.push("const _: () = {".to_string());
                out.push(format!("    let check = check_limit({limit:?}, {value});"));
                for (kind, why) in [
                    (
                        "NoLimit",
                        format!("`{limit}` is no limit a stage after this build may decide"),
                    ),
                    (
                        "NotRead",
                        format!(
                            "the machines of `{limit}` read the build's value, not a profile's"
                        ),
                    ),
                    (
                        "Zero",
                        format!("a bound of 0 for `{limit}` would admit nothing"),
                    ),
                    (
                        "OutsideDomain",
                        format!("the build's domain of `{limit}` leaves the value out"),
                    ),
                ] {
                    out.push("    assert!(".to_string());
                    out.push(format!("        !matches!(check, LimitCheck::{kind}),"));
                    out.push(format!("        {}", message(&format!("{whose}: {why}"))));
                    out.push("    );".to_string());
                }
                out.push("};".to_string());
            }
        }
    }
    out.push(String::new());
    out.push(
        "/// The text of each file the rows were read from, in their order, which the test of the rows"
            .to_string(),
    );
    out.push("/// reads back.".to_string());
    out.push("#[cfg(test)]".to_string());
    out.push(format!(
        "pub(crate) const BUILD_PROFILE_TEXTS: [&str; {}] = [",
        files.len()
    ));
    for file in files {
        out.push(format!("    include_str!({:?}),", file.source));
    }
    out.push("];".to_string());
    out.push(String::new());
    Ok(out.join("\n"))
}

/// The Rust of the statements of `[profile.when-built]` each row the build declares makes that the
/// build does not apply, which the crate finds as it compiles: for each row that makes one, the
/// statements and the static of those not applied, and `BUILD_PROFILE_UNAPPLIED`, every row's
/// by its id.
fn unapplied_table(rows: &[Row]) -> Vec<String> {
    let const_name = |row: &Row| row.id.to_uppercase().replace('-', "_");
    let mut out = Vec::new();
    for row in rows.iter().filter(|row| !row.when_built.is_empty()) {
        let name = const_name(row);
        out.push(String::new());
        out.push(format!(
            "const WHEN_BUILT_{name}: [Statement<'static>; {}] = [",
            row.when_built.len()
        ));
        for (policy, value) in &row.when_built {
            out.push(format!("    Statement::new({policy:?}, {value:?}),"));
        }
        out.push("];".to_string());
        out.push(format!(
            "static UNAPPLIED_{name}: [Statement<'static>; not_built_count(&POLICIES, &WHEN_BUILT_{name})] ="
        ));
        out.push(format!("    not_built(&POLICIES, &WHEN_BUILT_{name});"));
    }
    out.push(String::new());
    out.push(
        "/// The statements of `[profile.when-built]` of each profile the build declares that the build"
            .to_string(),
    );
    out.push("/// does not apply, by the profile's id.".to_string());
    out.push(format!(
        "pub(crate) static BUILD_PROFILE_UNAPPLIED: [(&str, &[Statement<'static>]); {}] = [",
        rows.len()
    ));
    for row in rows {
        if row.when_built.is_empty() {
            out.push(format!("    ({:?}, &[]),", row.id));
        } else {
            out.push(format!(
                "    ({:?}, &UNAPPLIED_{}),",
                row.id,
                const_name(row)
            ));
        }
    }
    out.push("];".to_string());
    out
}

/// The Rust of a limit's `value`, or why it is refused: an integer past `most`.
fn limit_value(value: Limit, most: u64, row: &str, limit: &str) -> Result<String, String> {
    match value {
        Limit::Unbounded => Ok("LimitValue::Unbounded".to_string()),
        Limit::Integer(number) if number <= most => Ok(format!("LimitValue::Integer({number})")),
        Limit::Integer(number) => Err(format!(
            "the profile `{row}` states {number} for `{limit}`, past the {most} a limit of this \
             target holds"
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const TWO: &str = "\
# a comment
[[profile]]
id = \"quiet-lantern\"
help = '''
Two lines
of help.
'''

[profile.policies]
tx-expiry-keeps-session = \"on\" # why
lookup-after-loss = 'on'

[profile.limits]
DECLARATION_SYNC_BURST_MESSAGES = 3
SOME_BOUND = \"unbounded\"

[[profile]]
id = \"open-meadow\"
help = \"One line.\"
[profile.policies]
reply-err-key = \"empty\"
";

    fn refused(text: &str) -> String {
        read(text).expect_err("refused")
    }

    /// `rows` as the one file `source` names.
    fn one(source: &str, rows: &[Row]) -> [File; 1] {
        [File {
            source: source.to_string(),
            rows: rows.to_vec(),
        }]
    }

    /// The rows of two files are declared in the order of the files, each checked under the file
    /// it is in, and each file's text is read back from the path the build named it by. Turned red
    /// by `emit` writing the rows of only one file, or naming another file in a row's refusal.
    #[test]
    fn the_rows_of_two_files_are_declared_in_the_order_of_the_files() {
        let rows = read(TWO).expect("the rows");
        let files = [
            File {
                source: "/p/b.toml".to_string(),
                rows: rows.get(1..).expect("two rows").to_vec(),
            },
            File {
                source: "/p/c.toml".to_string(),
                rows: rows.get(..1).expect("two rows").to_vec(),
            },
        ];
        let text = emit(&files, u64::MAX).expect("written");
        assert!(text.contains("written by the build script from /p/b.toml, /p/c.toml."));
        let first = text.find("id: \"open-meadow\"").expect("the row of b");
        let second = text.find("id: \"quiet-lantern\"").expect("the row of c");
        assert!(first < second);
        assert!(text.contains("the profile `open-meadow` the build declares (/p/b.toml, line 17)"));
        assert!(text.contains("the profile `quiet-lantern` the build declares (/p/c.toml, line 2)"));
        assert!(text.contains(
            "pub(crate) const BUILD_PROFILE_TEXTS: [&str; 2] = [\n    \
             include_str!(\"/p/b.toml\"),\n    include_str!(\"/p/c.toml\"),\n];\n"
        ));
    }

    /// A profile two files declare is refused, naming both files and both lines, as one file that
    /// declares it twice is. Turned red by `emit` checking a row only against the rows of its file.
    #[test]
    fn a_profile_two_files_declare_is_refused_naming_both() {
        let rows = read(TWO).expect("the rows");
        let files = [
            File {
                source: "/p/a.toml".to_string(),
                rows: rows.clone(),
            },
            File {
                source: "/p/b.toml".to_string(),
                rows: rows.get(1..).expect("two rows").to_vec(),
            },
        ];
        assert_eq!(
            emit(&files, u64::MAX).expect_err("declared twice"),
            "the profile `open-meadow` of /p/b.toml, line 17, is declared in /p/a.toml, line 17, too"
        );
    }

    /// A directory's files of profiles are those whose name ends in `.toml`, in the byte order of
    /// the names, so capitals come first and nothing else in it is read. Turned red by an order
    /// the listing gives, or by a file of another kind read as one of profiles.
    #[test]
    fn a_directory_holds_its_toml_files_in_the_byte_order_of_their_names() {
        let names = [
            "b.toml",
            "README.md",
            "a.toml",
            "B.toml",
            "c.toml.orig",
            "toml",
        ];
        assert_eq!(
            profile_files(names.iter().map(|name| name.to_string()).collect()),
            ["B.toml", "a.toml", "b.toml"]
        );
        assert!(profile_files(std::vec!["notes.txt".to_string()]).is_empty());
    }

    #[test]
    fn the_rows_of_a_file_are_read_in_its_order() {
        let rows = read(TWO).expect("the rows");
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0].id, "quiet-lantern");
        // As TOML reads it: the line break after the opening quotes is none of the text.
        assert_eq!(rows[0].help, "Two lines\nof help.\n");
        assert_eq!(rows[0].line, 2);
        assert_eq!(
            rows[0].policies,
            [
                ("tx-expiry-keeps-session".to_string(), "on".to_string()),
                ("lookup-after-loss".to_string(), "on".to_string()),
            ]
        );
        assert_eq!(
            rows[0].limits,
            [
                (
                    "DECLARATION_SYNC_BURST_MESSAGES".to_string(),
                    Limit::Integer(3)
                ),
                ("SOME_BOUND".to_string(), Limit::Unbounded),
            ]
        );
        assert_eq!(rows[1].help, "One line.");
        assert!(rows[1].limits.is_empty());
        assert!(read("# nothing\n\n").expect("no rows").is_empty());
    }

    #[test]
    fn a_line_that_is_no_form_of_a_row_is_refused_with_its_number() {
        let head = "[[profile]]\nid = \"a\"\nhelp = \"h\"\n";
        for (text, words) in [
            (
                "[profile.other]\n",
                "line 4: `[profile.other]` is no table a profile has",
            ),
            (
                "[profile.policies]\nx = \"on\"\n[profile.policies]\n",
                "line 6: `[profile.policies]` is stated twice",
            ),
            (
                "[profile.policies]\nx = \"on\"\nx = \"off\"\n",
                "line 6: `x` is stated twice",
            ),
            (
                "[profile.policies]\nx = on\n",
                "line 5: \"on\" is no string",
            ),
            (
                "[profile.policies]\nx = \"o n\"\n",
                "line 5: \"o n\" is no value id",
            ),
            (
                "[profile.policies]\nx = \"on\" y\n",
                "line 5: `y` follows the value",
            ),
            ("[profile.policies]\nx = \"o\\\\n\"\n", "has an escape"),
            (
                "[profile.policies]\nx = \"on\n",
                "is a string that never ends",
            ),
            ("[profile.limits]\nL = -1\n", "is no limit's value"),
            ("[profile.limits]\nL = \"many\"\n", "is no limit's value"),
            (
                "[profile.limits]\nL = 99999999999999999999999\n",
                "is past the integers a limit holds",
            ),
            (
                "[profile.limits]\nL = 1\nL = 2\n",
                "line 6: `L` is stated twice",
            ),
            (
                "spare = \"x\"\n",
                "line 4: `spare` is not a key a profile has",
            ),
            ("id = \"b\"\n", "line 4: `id` is stated twice"),
            ("\"quoted\" = 1\n", "is no bare key"),
            ("just words\n", "is neither a table nor `key = value`"),
            ("help2 = '''\nopen\n", "a `'''` string that never ends"),
        ] {
            let why = refused(&format!("{head}{text}"));
            assert!(why.contains(words), "{text:?}: {why}");
        }
        for (text, words) in [
            ("x = \"on\"\n", "line 1: `x` comes before any `[[profile]]`"),
            (
                "[profile.policies]\n",
                "line 1: `[profile.policies]` comes before any `[[profile]]`",
            ),
            (
                "[[profile]]\nhelp = \"h\"\n[profile.policies]\nx = \"on\"\n",
                "line 1: it has no `id`",
            ),
            (
                "[[profile]]\nid = \"Not_One\"\nhelp = \"h\"\n[profile.policies]\nx = \"on\"\n",
                "is no profile id",
            ),
            (
                "[[profile]]\nid = \"a\"\n[profile.policies]\nx = \"on\"\n",
                "it has no `help`",
            ),
            (
                "[[profile]]\nid = \"a\"\nhelp = \"h\"\n",
                "it states no policy and no limit",
            ),
        ] {
            let why = refused(text);
            assert!(why.contains(words), "{text:?}: {why}");
        }
        let twice =
            format!("{head}[profile.policies]\nx = \"on\"\n{head}[profile.policies]\nx = \"on\"\n");
        assert!(refused(&twice).contains("the profile on line 6: `a` is declared twice"));
    }

    #[test]
    fn each_row_is_written_with_a_constant_check_of_each_statement_naming_the_row() {
        let rows = read(TWO).expect("the rows");
        let text = emit(&one("/tmp/profiles.toml", &rows), u64::from(u32::MAX)).expect("written");
        assert!(text.contains("pub const BUILD_PROFILES: [DeclaredProfile; 2] = ["));
        assert!(text.contains(
            "        id: \"quiet-lantern\",\n        statements: PolicySet::declared(&[\n"
        ));
        assert!(text.contains("            Statement::new(\"reply-err-key\", \"empty\"),\n"));
        // An item of its own, which the compiler evaluates: not an element of a table.
        assert!(text.contains(
            "\nconst _: () = assert!(\n    !names_a_core_profile(\"open-meadow\"),\n    \
             \"the profile `open-meadow` the build declares (/tmp/profiles.toml, line 17): \
             its name is a profile of the core's\"\n);\n"
        ));
        assert!(text.contains(
            "    let check = check_statement(&POLICIES, \"lookup-after-loss\", \"on\");\n"
        ));
        assert!(text.contains(
            "the profile `quiet-lantern` the build declares (/tmp/profiles.toml, line 2): \
             the build's domain of `lookup-after-loss` leaves `on` out"
        ));
        assert!(text.contains("        !matches!(check, StatementCheck::BuildBound),\n"));
        assert!(text.contains(
            "pub(crate) static BUILD_PROFILE_LIMITS: [(&str, &[(LimitAt, LimitValue)]); 2] = [\n"
        ));
        assert!(text.contains(
            "        (LimitAt::of(\"DECLARATION_SYNC_BURST_MESSAGES\"), LimitValue::Integer(3)),\n"
        ));
        assert!(text.contains("    (\"open-meadow\", &[\n    ]),\n"));
        assert!(
            text.contains("    let check = check_limit(\"SOME_BOUND\", LimitValue::Unbounded);\n")
        );
        assert!(text.contains("        !matches!(check, LimitCheck::NotRead),\n"));
        let past = read("[[profile]]\nid = \"a\"\nhelp = \"h\"\n[profile.limits]\nL = 70000\n")
            .expect("the rows");
        assert!(emit(&one("f", &past), u64::from(u16::MAX))
            .expect_err("past the target's word")
            .contains("states 70000 for `L`, past the 65535"));
        let policies_only =
            read("[[profile]]\nid = \"a\"\nhelp = \"h\"\n[profile.policies]\nx = \"on\"\n")
                .expect("the rows");
        let text = emit(&one("f", &policies_only), u64::MAX).expect("written");
        assert!(!text.contains("LimitValue") && !text.contains("BUILD_PROFILE_LIMITS"));
        assert!(emit_none().contains("pub const BUILD_PROFILES: [DeclaredProfile; 0] = [];"));
    }

    /// `[profile.when-built]` is read beside `[profile.policies]`, in the same form, and a row
    /// states a policy once across the two. Turned red by the arm of `read` that names the table.
    #[test]
    fn a_when_built_table_is_read_beside_the_policies_and_states_a_policy_once() {
        let rows = read(
            "[[profile]]\nid = \"a\"\nhelp = \"h\"\n[profile.policies]\nx = \"on\"\n\
             [profile.when-built]\ny = \"off\" # only where the build has it\n",
        )
        .expect("the rows");
        assert_eq!(rows[0].policies, [("x".to_string(), "on".to_string())]);
        assert_eq!(rows[0].when_built, [("y".to_string(), "off".to_string())]);
        let alone =
            read("[[profile]]\nid = \"a\"\nhelp = \"h\"\n[profile.when-built]\ny = \"off\"\n")
                .expect("a row of statements for a build that has the policy alone");
        assert!(alone[0].policies.is_empty());
        assert_eq!(alone[0].when_built.len(), 1);
        assert!(read(TWO)
            .expect("the rows")
            .iter()
            .all(|row| row.when_built.is_empty()));
        let head = "[[profile]]\nid = \"a\"\nhelp = \"h\"\n";
        for (text, words) in [
            (
                "[profile.policies]\nx = \"on\"\n[profile.when-built]\nx = \"off\"\n",
                "line 7: `x` is stated twice",
            ),
            (
                "[profile.when-built]\nx = \"on\"\n[profile.policies]\nx = \"on\"\n",
                "line 7: `x` is stated twice",
            ),
            (
                "[profile.when-built]\nx = \"on\"\n[profile.when-built]\n",
                "line 6: `[profile.when-built]` is stated twice",
            ),
            (
                "[profile.when-built]\nx = on\n",
                "line 5: \"on\" is no string",
            ),
            (
                "[profile.when-built]\nx = \"o n\"\n",
                "line 5: \"o n\" is no value id",
            ),
            (
                "[profile.when_built]\nx = \"on\"\n",
                "line 4: `[profile.when_built]` is no table a profile has",
            ),
        ] {
            let why = refused(&format!("{head}{text}"));
            assert!(why.contains(words), "{text:?}: {why}");
        }
    }

    /// A statement for a build that has its policy is written into the profile's set beside the
    /// others and checked by `check_when_built`, whose answer for a policy the build lacks refuses
    /// nothing; the same statement in `[profile.policies]` keeps the check that refuses it. Turned
    /// red by the loop of `emit` over `when_built`, or by `unapplied_table`.
    #[test]
    fn a_when_built_statement_is_written_with_a_check_that_records_it_rather_than_refusing() {
        let rows = read(
            "[[profile]]\nid = \"quiet-lantern\"\nhelp = \"h\"\n\
             [profile.policies]\nlookup-after-loss = \"on\"\n\
             [profile.when-built]\nconcurrent-reads = \"on\"\n\n\
             [[profile]]\nid = \"open-meadow\"\nhelp = \"h\"\n\
             [profile.policies]\nreply-err-key = \"empty\"\n",
        )
        .expect("the rows");
        let text = emit(&one("f", &rows), u64::MAX).expect("written");
        assert!(text.contains(
            "            Statement::new(\"lookup-after-loss\", \"on\"),\n\
             \x20           Statement::new(\"concurrent-reads\", \"on\"),\n"
        ));
        assert!(text.contains(
            "    let check = check_statement(&POLICIES, \"lookup-after-loss\", \"on\");\n"
        ));
        assert!(text.contains("        !matches!(check, StatementCheck::NoPolicy),\n"));
        assert!(!text.contains("check_statement(&POLICIES, \"concurrent-reads\""));
        let check = text
            .split("    let check = check_when_built(&POLICIES, &STATABLE_POLICY_NAMES, ")
            .nth(1)
            .and_then(|rest| rest.split("};").next())
            .expect("the check of the statement");
        assert!(check.starts_with("\"concurrent-reads\", \"on\");\n"));
        for kind in ["Undeclared", "NoValue", "BuildBound", "OutsideDomain"] {
            assert!(
                check.contains(&format!(
                    "        !matches!(check, WhenBuiltCheck::{kind}),\n"
                )),
                "{kind}"
            );
        }
        assert!(!check.contains("NoPolicy") && !check.contains("NotBuilt"));
        assert!(check.contains(
            "the profile `quiet-lantern` the build declares (f, line 1): `concurrent-reads` is no \
             policy a profile may state, in this build or any other"
        ));
        assert!(text.contains(
            "const WHEN_BUILT_QUIET_LANTERN: [Statement<'static>; 1] = [\n\
             \x20   Statement::new(\"concurrent-reads\", \"on\"),\n];\n"
        ));
        assert!(text.contains(
            "static UNAPPLIED_QUIET_LANTERN: [Statement<'static>; \
             not_built_count(&POLICIES, &WHEN_BUILT_QUIET_LANTERN)] =\n\
             \x20   not_built(&POLICIES, &WHEN_BUILT_QUIET_LANTERN);\n"
        ));
        assert!(text.contains(
            "pub(crate) static BUILD_PROFILE_UNAPPLIED: [(&str, &[Statement<'static>]); 2] = [\n\
             \x20   (\"quiet-lantern\", &UNAPPLIED_QUIET_LANTERN),\n\
             \x20   (\"open-meadow\", &[]),\n];\n"
        ));
        assert!(text.contains("use crate::policy::{POLICIES, STATABLE_POLICY_NAMES};\n"));
        assert!(text.contains(
            "use crate::profile_table::{DeclaredProfile, StatementCheck, WhenBuiltCheck, \
             check_statement, check_when_built, names_a_core_profile, not_built, not_built_count};\n"
        ));
        let plain = emit(&one("f", &read(TWO).expect("the rows")), u64::MAX).expect("written");
        assert!(!plain.contains("STATABLE_POLICY_NAMES"));
        assert!(!plain.contains("WhenBuiltCheck") && !plain.contains("BUILD_PROFILE_UNAPPLIED"));
        let alone =
            read("[[profile]]\nid = \"a\"\nhelp = \"h\"\n[profile.when-built]\ny = \"off\"\n")
                .expect("the rows");
        let alone = emit(&one("f", &alone), u64::MAX).expect("written");
        assert!(!alone.contains("check_statement") && !alone.contains("StatementCheck"));
        assert!(alone.contains(
            "        statements: PolicySet::declared(&[\n            Statement::new(\"y\", \"off\"),\n"
        ));
    }

    #[test]
    fn a_message_keeps_its_braces_and_quotes_as_text() {
        assert_eq!(message("a {b} \"c\""), "\"a {{b}} \\\"c\\\"\"");
    }
}
