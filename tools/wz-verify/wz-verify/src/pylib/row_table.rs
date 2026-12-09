// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A row table, a registry kept as data one row a line: the port of the reader of
//! `scripts/lib/row_table.py` (`parse`, `render` and `legs`), whose docstring states the form.
//! The merge driver and the checks of the tables stay with the script.

use std::sync::LazyLock;

use wz_corpus::pyre::{self, Re};

use crate::text::py_str;

/// The legs of `scripts/lib/nondefault-tests-gate.sh`.
pub const LEGS_TABLE: &str = "scripts/lib/nondefault_test_legs.toml";

static ROW: LazyLock<Re> = LazyLock::new(|| {
    Re::new(
        r#""([^"\\\x00-\x1f\x7f]+)" = "((?:[^"\\\x00-\x1f\x7f]|\\["\\])*)""#,
        pyre::NONE,
    )
});
static UNESCAPE: LazyLock<Re> = LazyLock::new(|| Re::new(r#"\\(["\\])"#, pyre::NONE));

/// One row: its key, its value and the comment lines directly above it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Row {
    pub key: String,
    pub value: String,
    pub comments: Vec<String>,
}

/// A table: its header's comment lines and its rows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Table {
    pub header: Vec<String>,
    pub rows: Vec<Row>,
}

fn quote(text: &str) -> String {
    format!("\"{}\"", text.replace('\\', "\\\\").replace('"', "\\\""))
}

/// The text of a table, in the one form.
pub fn render(table: &Table) -> String {
    let mut lines: Vec<String> = table.header.clone();
    lines.push(String::new());
    for (n, row) in table.rows.iter().enumerate() {
        if !row.comments.is_empty() && n > 0 {
            lines.push(String::new());
        }
        lines.extend(row.comments.iter().cloned());
        lines.push(format!("{} = {}", quote(&row.key), quote(&row.value)));
    }
    lines.join("\n") + "\n"
}

/// The table `text` is; the script's `Malformed` message, naming the line, where it is none.
pub fn parse(text: &str) -> Result<Table, String> {
    let Some(body) = text.strip_suffix('\n') else {
        return Err("the text does not end in a line end".to_string());
    };
    let lines: Vec<&str> = body.split('\n').collect();
    let mut header = Vec::new();
    let mut n = 0;
    while n < lines.len() && !lines[n].is_empty() {
        if !lines[n].starts_with('#') {
            return Err(format!(
                "line {}: the header holds only comment lines, ended by a blank line",
                n + 1
            ));
        }
        header.push(lines[n].to_string());
        n += 1;
    }
    if n == lines.len() {
        return Err("no blank line ends the header".to_string());
    }
    let mut rows: Vec<Row> = Vec::new();
    let mut comments = Vec::new();
    for (i, line) in lines.iter().enumerate().skip(n + 1) {
        let number = i + 1;
        if line.starts_with('#') {
            comments.push(line.to_string());
            continue;
        }
        if line.is_empty() {
            continue;
        }
        let Some(m) = ROW.fullmatch(line) else {
            return Err(format!(
                "line {number}: no row: a row is \"<key>\" = \"<value>\" on one line"
            ));
        };
        let key = m.g(1);
        if key != key.trim_matches(' ') {
            return Err(format!(
                "line {number}: the key {} starts or ends with a space",
                py_str(key)
            ));
        }
        if let Some(last) = rows.last() {
            if key <= last.key.as_str() {
                return Err(format!(
                    "line {number}: the key {} does not sort after {}",
                    py_str(key),
                    py_str(&last.key)
                ));
            }
        }
        rows.push(Row {
            key: key.to_string(),
            value: UNESCAPE.sub(m.g(2), |c| c.g(1).to_string()),
            comments: std::mem::take(&mut comments),
        });
    }
    if !comments.is_empty() {
        return Err("the last lines are comments that no row follows".to_string());
    }
    let table = Table { header, rows };
    let rendered = render(&table);
    if rendered != text {
        let line = rendered
            .split('\n')
            .zip(text.split('\n'))
            .position(|(a, b)| a != b)
            .map_or(0, |i| i + 1);
        return Err(format!(
            "line {line}: the blank lines are not where the form puts them (a row with comments \
             follows one blank line, a row without none)"
        ));
    }
    Ok(table)
}

/// A leg of a table of legs.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Leg {
    pub name: String,
    pub package: String,
    pub scope: String,
    pub tokens: Vec<String>,
    pub filter: String,
    pub handoff: String,
}

/// The legs of a table of legs: a row `"<name>" = "<package>|<scope>|<filter>|<handoff>"` and a
/// row `"<name> <token>" = ""` for each token of the leg's feature list.
pub fn legs(table: &Table) -> Result<Vec<Leg>, String> {
    let mut out: Vec<Leg> = Vec::new();
    for row in &table.rows {
        let (name, token) = row.key.split_once(' ').unwrap_or((row.key.as_str(), ""));
        if !token.is_empty() {
            let Some(last) = out
                .last_mut()
                .filter(|l| l.name == name && !token.contains(' '))
            else {
                return Err(format!(
                    "the row {} is no token of a leg whose row is above it",
                    py_str(&row.key)
                ));
            };
            if !row.value.is_empty() {
                return Err(format!(
                    "the token row {} holds a value; a token row holds none",
                    py_str(&row.key)
                ));
            }
            last.tokens.push(token.to_string());
            continue;
        }
        let fields: Vec<&str> = row.value.split('|').collect();
        let [package, scope, filter, handoff] = fields.as_slice() else {
            return Err(format!(
                "the leg {} is not `package|scope|filter|handoff`: {}",
                py_str(name),
                py_str(&row.value)
            ));
        };
        if package.is_empty() || !name.starts_with(&format!("{package}:")) {
            return Err(format!(
                "the leg {} is not named `{package}:<filter or *>:<word>`",
                py_str(name)
            ));
        }
        out.push(Leg {
            name: name.to_string(),
            package: package.to_string(),
            scope: scope.to_string(),
            tokens: Vec::new(),
            filter: filter.to_string(),
            handoff: handoff.to_string(),
        });
    }
    Ok(out)
}

/// A table of legs from `package|scope|tokens|filter|handoff` rows, the n-th named
/// `<package>:<filter or *>:<n>`, for a selftest's fixture.
pub fn legs_text(specs: &[&str]) -> String {
    let mut rows = Vec::new();
    for (n, spec) in specs.iter().enumerate() {
        let mut fields: Vec<&str> = spec.split('|').collect();
        fields.resize(5, "");
        let (package, scope, tokens, filter, handoff) =
            (fields[0], fields[1], fields[2], fields[3], fields[4]);
        let name = format!(
            "{package}:{}:{n}",
            if filter.is_empty() { "*" } else { filter }
        );
        rows.push(Row {
            key: name.clone(),
            value: [package, scope, filter, handoff].join("|"),
            comments: Vec::new(),
        });
        let mut set: Vec<&str> = tokens.split(',').filter(|t| !t.is_empty()).collect();
        set.sort_unstable();
        set.dedup();
        rows.extend(set.into_iter().map(|t| Row {
            key: format!("{name} {t}"),
            value: String::new(),
            comments: Vec::new(),
        }));
    }
    rows.sort_by(|a, b| a.key.cmp(&b.key));
    render(&Table {
        header: vec!["# legs".to_string()],
        rows,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn row_table_reads_a_leg_and_its_tokens_in_their_rows_order() {
        let text = legs_text(&["a|hook|z,w|mod::", "b|lane|q|"]);
        let table = parse(&text).unwrap();
        // Red if a reader drops a token, reorders the fields or renders another form.
        assert_eq!(render(&table), text);
        let found = legs(&table).unwrap();
        assert_eq!(
            found
                .iter()
                .map(|l| (
                    l.package.as_str(),
                    l.scope.as_str(),
                    l.tokens.join(","),
                    l.filter.as_str()
                ))
                .collect::<Vec<_>>(),
            [
                ("a", "hook", "w,z".to_string(), "mod::"),
                ("b", "lane", "q".to_string(), "")
            ]
        );
    }

    #[test]
    fn row_table_refuses_what_is_not_in_the_form() {
        // Red if a malformed table is read as legs rather than refused with its line.
        assert_eq!(
            parse("# h\n\n\"b\" = \"\"\n\"a\" = \"\"\n").unwrap_err(),
            "line 4: the key 'a' does not sort after 'b'"
        );
        assert_eq!(parse("# h\n").unwrap_err(), "no blank line ends the header");
        assert_eq!(
            parse("# h\n\nx\n").unwrap_err(),
            "line 3: no row: a row is \"<key>\" = \"<value>\" on one line"
        );
        assert_eq!(
            parse("# h\n\n# c\n").unwrap_err(),
            "the last lines are comments that no row follows"
        );
        assert_eq!(
            parse("# h\n\n\"a\" = \"\"").unwrap_err(),
            "the text does not end in a line end"
        );
        let stray = parse("# h\n\n\"a:x:0 t\" = \"\"\n").unwrap();
        assert_eq!(
            legs(&stray).unwrap_err(),
            "the row 'a:x:0 t' is no token of a leg whose row is above it"
        );
        let short = parse("# h\n\n\"a:x:0\" = \"a|hook\"\n").unwrap();
        assert_eq!(
            legs(&short).unwrap_err(),
            "the leg 'a:x:0' is not `package|scope|filter|handoff`: 'a|hook'"
        );
        let misnamed = parse("# h\n\n\"b:x:0\" = \"a|hook||\"\n").unwrap();
        assert_eq!(
            legs(&misnamed).unwrap_err(),
            "the leg 'b:x:0' is not named `a:<filter or *>:<word>`"
        );
    }

    #[test]
    fn row_table_unescapes_a_value() {
        let table = parse("# h\n\n\"k\" = \"a \\\"q\\\" \\\\ b\"\n").unwrap();
        // Red if an escaped quote or backslash is kept escaped.
        assert_eq!(table.rows[0].value, "a \"q\" \\ b");
    }
}
