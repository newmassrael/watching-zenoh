// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
//! The row tables of `scripts/lib` (`row_table.py`), as far as the planner reads them: a
//! table's rows and the legs of a table of legs.

use wz_corpus::py;

/// `Row`: one row of a table, with the comment lines above it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Row {
    pub key: String,
    pub value: String,
    pub comments: Vec<String>,
}

/// `Table`: the header's comment lines and the rows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Table {
    pub header: Vec<String>,
    pub rows: Vec<Row>,
}

/// `Leg`: one leg of a table of legs.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Leg {
    pub name: String,
    pub package: String,
    pub scope: String,
    pub tokens: Vec<String>,
    pub filter: String,
    pub handoff: String,
}

impl Leg {
    /// `row`: the leg's fields as one row, its tokens joined by commas.
    pub fn row(&self) -> String {
        [
            self.package.as_str(),
            self.scope.as_str(),
            &self.tokens.join(","),
            self.filter.as_str(),
            self.handoff.as_str(),
        ]
        .join("|")
    }
}

/// `leg_part`: the part of a lane parted by its table of legs
/// ([`crate::runci_plan::LEG_TABLE_PARTED`]) that runs the leg `name` alone: its package and the
/// first twelve hex digits of the SHA-256 of its name.
pub fn leg_part(name: &str) -> String {
    let package = name.split_once(':').map_or(name, |(p, _)| p);
    format!("{package}.{}", &crate::digest::sha(name.as_bytes())[..12])
}

fn quote(text: &str) -> String {
    format!("\"{}\"", text.replace('\\', "\\\\").replace('"', "\\\""))
}

/// `render`: the text of a table in its one form.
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

/// Whether `c` may stand unescaped in a key or a value: no quote, backslash or control.
fn plain(c: char) -> bool {
    !matches!(c, '"' | '\\' | '\u{0}'..='\u{1f}' | '\u{7f}')
}

/// `_ROW`: a row's line `"<key>" = "<value>"`, the key one or more plain characters, the value
/// plain characters and `\"` or `\\`; the key and the value unescaped.
fn row_of(line: &str) -> Option<(String, String)> {
    let rest = line.strip_prefix('"')?;
    let end = rest.find(|c: char| !plain(c)).unwrap_or(rest.len());
    let (key, rest) = rest.split_at(end);
    if key.is_empty() {
        return None;
    }
    let mut chars = rest.strip_prefix("\" = \"")?.chars();
    let mut value = String::new();
    loop {
        match chars.next()? {
            '"' => return chars.next().is_none().then(|| (key.to_string(), value)),
            '\\' => match chars.next()? {
                c @ ('"' | '\\') => value.push(c),
                _ => return None,
            },
            c if plain(c) => value.push(c),
            _ => return None,
        }
    }
}

/// `parse`: the table `text` is; the message of `Malformed`, naming the line, where it is not
/// one in the form.
pub fn parse(text: &str) -> Result<Table, String> {
    let Some(body) = text.strip_suffix('\n') else {
        return Err("the text does not end in a line end".into());
    };
    let lines: Vec<&str> = body.split('\n').collect();
    let mut header: Vec<String> = Vec::new();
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
        return Err("no blank line ends the header".into());
    }
    let mut rows: Vec<Row> = Vec::new();
    let mut comments: Vec<String> = Vec::new();
    for (number, line) in lines
        .iter()
        .enumerate()
        .skip(n + 1)
        .map(|(i, l)| (i + 1, *l))
    {
        if line.starts_with('#') {
            comments.push(line.to_string());
            continue;
        }
        if line.is_empty() {
            continue;
        }
        let Some((key, value)) = row_of(line) else {
            return Err(format!(
                "line {number}: no row: a row is \"<key>\" = \"<value>\" on one line"
            ));
        };
        if key != key.trim_matches(' ') {
            return Err(format!(
                "line {number}: the key {} starts or ends with a space",
                py::py_repr_str(&key)
            ));
        }
        if let Some(last) = rows.last().filter(|last| key <= last.key) {
            return Err(format!(
                "line {number}: the key {} does not sort after {}",
                py::py_repr_str(&key),
                py::py_repr_str(&last.key)
            ));
        }
        rows.push(Row {
            key,
            value,
            comments: std::mem::take(&mut comments),
        });
    }
    if !comments.is_empty() {
        return Err("the last lines are comments that no row follows".into());
    }
    let table = Table { header, rows };
    let rendered = render(&table);
    if rendered != text {
        let got: Vec<&str> = rendered.split('\n').collect();
        let want: Vec<&str> = text.split('\n').collect();
        // Past the shorter of the two where every line they share is equal.
        let line = got
            .iter()
            .zip(&want)
            .position(|(a, b)| a != b)
            .unwrap_or_else(|| got.len().min(want.len()))
            + 1;
        return Err(format!(
            "line {line}: the blank lines are not where the form puts them (a row with comments \
             follows one blank line, a row without none)"
        ));
    }
    Ok(table)
}

/// `legs`: the legs of a table of legs: a row `"<name>" = "<package>|<scope>|<filter>|<handoff>"`
/// and a row `"<name> <token>" = ""` for each token of the leg's feature list. A name starts with
/// its package and a colon; a token row of no leg, or a value where none belongs, is `Malformed`.
pub fn legs(table: &Table) -> Result<Vec<Leg>, String> {
    let mut out: Vec<Leg> = Vec::new();
    for row in &table.rows {
        let (name, token) = row.key.split_once(' ').unwrap_or((row.key.as_str(), ""));
        if !token.is_empty() {
            match out.last_mut() {
                Some(last) if last.name == name && !token.contains(' ') => {
                    if !row.value.is_empty() {
                        return Err(format!(
                            "the token row {} holds a value; a token row holds none",
                            py::py_repr_str(&row.key)
                        ));
                    }
                    last.tokens.push(token.to_string());
                }
                _ => {
                    return Err(format!(
                        "the row {} is no token of a leg whose row is above it",
                        py::py_repr_str(&row.key)
                    ))
                }
            }
            continue;
        }
        let fields: Vec<&str> = row.value.split('|').collect();
        let [package, scope, filter, handoff] = fields[..] else {
            return Err(format!(
                "the leg {} is not `package|scope|filter|handoff`: {}",
                py::py_repr_str(name),
                py::py_repr_str(&row.value)
            ));
        };
        if package.is_empty() || !name.starts_with(&format!("{package}:")) {
            return Err(format!(
                "the leg {} is not named `{package}:<filter or *>:<word>`",
                py::py_repr_str(name)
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

#[cfg(test)]
mod tests {
    use super::{leg_part, legs, parse};

    #[test]
    fn row_table_a_legs_part_is_its_package_and_a_hash_of_its_name() {
        // Red if two legs of one package share a part, or the part is not `row_table.leg_part`'s.
        let part = leg_part("wz-capi-pico:key_ids::tests:::c6f801e4");
        assert_eq!(
            part,
            format!(
                "wz-capi-pico.{}",
                &crate::digest::sha(b"wz-capi-pico:key_ids::tests:::c6f801e4")[..12]
            )
        );
        assert_eq!(part.len(), "wz-capi-pico.".len() + 12);
        assert_ne!(part, leg_part("wz-capi-pico:key_ids::tests:::c6f801e5"));
        let got = legs(&parse(LEGS).expect("a table")).expect("legs");
        assert_eq!(got[0].row(), "wz-a|hook|f1,f2|filt|");
    }

    const LEGS: &str = "# legs\n\n\"wz-a:filt:1\" = \"wz-a|hook|filt|\"\n\"wz-a:filt:1 f1\" = \"\"\n\"wz-a:filt:1 f2\" = \"\"\n\n# a comment\n\"wz-b:f:0\" = \"wz-b|lane|f|x \\\"q\\\" \\\\\"\n";

    #[test]
    fn row_table_reads_rows_comments_and_escapes_and_the_legs_they_make() {
        let table = parse(LEGS).expect("a table");
        // Red if an escape is kept, a comment is lost, or the rows' order changes.
        assert_eq!(table.header, vec!["# legs"]);
        assert_eq!(table.rows[3].value, "wz-b|lane|f|x \"q\" \\");
        assert_eq!(table.rows[3].comments, vec!["# a comment"]);
        let got = legs(&table).expect("legs");
        let read: Vec<(&str, &str, Vec<&str>, &str, &str)> = got
            .iter()
            .map(|l| {
                (
                    l.name.as_str(),
                    l.package.as_str(),
                    l.tokens.iter().map(String::as_str).collect(),
                    l.filter.as_str(),
                    l.scope.as_str(),
                )
            })
            .collect();
        // Red if a token row is not its leg's, or a leg's fields are read out of place.
        assert_eq!(
            read,
            vec![
                ("wz-a:filt:1", "wz-a", vec!["f1", "f2"], "filt", "hook"),
                ("wz-b:f:0", "wz-b", vec![], "f", "lane")
            ]
        );
    }

    #[test]
    fn row_table_refuses_a_text_out_of_its_form() {
        let refused = |text: &str| parse(text).and_then(|t| legs(&t)).err().unwrap_or_default();
        // Red if any of these is read as a table of legs; each names what it is not.
        for (text, said) in [
            ("# h\n\n\"a:*:0\" = \"a|hook||\"", "the text does not end in a line end"),
            ("x\n\n", "line 1: the header holds only comment lines, ended by a blank line"),
            ("# h\n", "no blank line ends the header"),
            ("# h\n\na = b\n", "line 3: no row: a row is \"<key>\" = \"<value>\" on one line"),
            ("# h\n\n\"a \" = \"\"\n", "line 3: the key 'a ' starts or ends with a space"),
            ("# h\n\n\"b:*:0\" = \"b|hook||\"\n\"a:*:0\" = \"a|hook||\"\n", "line 4: the key 'a:*:0' does not sort after 'b:*:0'"),
            ("# h\n\n\"a:*:0\" = \"a|hook||\"\n# trailing\n", "the last lines are comments that no row follows"),
            ("# h\n\n\"a:*:0\" = \"a|hook||\"\n\n\"b:*:0\" = \"b|hook||\"\n", "line 4: the blank lines are not where the form puts them (a row with comments follows one blank line, a row without none)"),
            ("# h\n\n\"wz-a:*:0\" = \"wz-a|hook\"\n", "the leg 'wz-a:*:0' is not `package|scope|filter|handoff`: 'wz-a|hook'"),
            ("# h\n\n\"x:*:0\" = \"wz-a|hook||\"\n", "the leg 'x:*:0' is not named `wz-a:<filter or *>:<word>`"),
            ("# h\n\n\"a:*:0 t\" = \"\"\n", "the row 'a:*:0 t' is no token of a leg whose row is above it"),
            ("# h\n\n\"a:*:0\" = \"a|hook||\"\n\"a:*:0 t\" = \"v\"\n", "the token row 'a:*:0 t' holds a value; a token row holds none"),
        ] {
            assert_eq!(refused(text), said, "{text:?}");
        }
    }
}
