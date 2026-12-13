// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
//! What a plan reads of the tree's build image (`scripts/lib/image_lock.py`): the `[image]` table
//! of bx.toml and the line of the lock its `select` picks. The recipe's checks stay that script's.

use wz_corpus::py;
use wz_corpus::pyre::{self, Re};

/// `Decl`: bx.toml's `[image]`, the lock's path, the selection, the record store repository.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Decl {
    pub lock: String,
    pub select: Vec<String>,
    pub repository: String,
}

/// `LockLine`: a line of the lock that is neither blank nor a comment.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LockLine {
    pub number: usize,
    pub columns: Vec<String>,
}

fn toml_string(value: &str, what: &str) -> Result<String, String> {
    Re::new(r#""([^"\\]*)""#, pyre::NONE)
        .fullmatch(py::strip(value))
        .map(|m| m.g(1).to_string())
        .ok_or_else(|| {
            format!(
                "bx.toml [image] {what} is not a plain string: {}",
                py::py_repr_str(value)
            )
        })
}

/// `image_decl`: the `[image]` table of the text of bx.toml, read by its keys on single lines.
pub fn image_decl(text: &str) -> Result<Decl, String> {
    let table = Re::new(r"^\[image\][ \t]*\n(.*?)(?=^\[|\Z)", pyre::MS);
    let Some(found) = table.search(text) else {
        return Err("bx.toml has no [image] table".to_string());
    };
    let body = found.g(1);
    let key = |name: &str| {
        Re::new(&format!(r"^{name}[ \t]*=[ \t]*(.+?)[ \t]*$"), pyre::M)
            .search(body)
            .map(|m| m.g(1).to_string())
            .ok_or_else(|| format!("bx.toml [image] has no {name}"))
    };
    let raw = key("select")?;
    let array = Re::new(
        r#"\[\s*(?:"[^"\\]*"\s*,\s*)*(?:"[^"\\]*"\s*)?,?\s*\]"#,
        pyre::NONE,
    );
    if array.fullmatch(&raw).is_none() {
        return Err(format!(
            "bx.toml [image] select is not an array of strings: {}",
            py::py_repr_str(&raw)
        ));
    }
    let select: Vec<String> = Re::new(r#""([^"\\]*)""#, pyre::NONE)
        .finditer(&raw)
        .iter()
        .map(|m| m.g(1).to_string())
        .collect();
    if select.is_empty() {
        return Err("bx.toml [image] select is empty; it names the lock's line".to_string());
    }
    Ok(Decl {
        lock: toml_string(&key("lock")?, "lock")?,
        select,
        repository: toml_string(&key("repository")?, "repository")?,
    })
}

/// `lock_lines`.
pub fn lock_lines(text: &str) -> Vec<LockLine> {
    py::splitlines(text)
        .into_iter()
        .enumerate()
        .map(|(i, raw)| (i + 1, py::strip(raw)))
        .filter(|(_, line)| !line.is_empty() && !line.starts_with('#'))
        .map(|(number, line)| LockLine {
            number,
            columns: py::split_ws(line).into_iter().map(str::to_string).collect(),
        })
        .collect()
}

/// `select_line`: the line `select` picks, none when the lock holds no such image yet; two lines
/// that match are refused.
pub fn select_line(text: &str, select: &[String]) -> Result<Option<LockLine>, String> {
    let mut found: Vec<LockLine> = lock_lines(text)
        .into_iter()
        .filter(|ln| ln.columns.len() > select.len() && ln.columns.starts_with(select))
        .collect();
    if found.len() > 1 {
        let numbers: Vec<String> = found.iter().map(|ln| ln.number.to_string()).collect();
        return Err(format!(
            "lines {} both match [{}]; select names one",
            numbers.join(", "),
            select.join(" ")
        ));
    }
    Ok(found.pop())
}

#[cfg(test)]
mod tests {
    use super::{image_decl, select_line, Decl};

    const TABLE: &str = "[platform.linux]\nimage = \"none\"\n\n[image]\n# why\nlock = \"scripts/image/image.lock\"\nselect = [\"noble\", \"build\"]\nrepository = \"images/x\"\n\n[tools.x]\nlock = \"other\"\n";

    #[test]
    fn image_lock_the_table_is_read_by_its_own_keys() {
        // Red if a key of another table is read as the image's, or the selection loses a column.
        assert_eq!(
            image_decl(TABLE),
            Ok(Decl {
                lock: "scripts/image/image.lock".into(),
                select: vec!["noble".into(), "build".into()],
                repository: "images/x".into(),
            })
        );
        let last = TABLE
            .split("\n[tools.x]")
            .next()
            .expect("the text before it");
        // Red if a table that ends the file is not read to its end.
        assert_eq!(image_decl(last), image_decl(TABLE));
    }

    #[test]
    fn image_lock_a_table_that_does_not_read_is_refused() {
        // Red if a declaration the planner cannot name an image from is planned all the same.
        for (from, to, why) in [
            ("[image]\n", "[images]\n", "has no [image] table"),
            ("repository = ", "repo = ", "has no repository"),
            (
                "\"scripts/image/image.lock\"",
                "'l'",
                "lock is not a plain string",
            ),
            (
                "[\"noble\", \"build\"]",
                "\"noble\"",
                "select is not an array of strings",
            ),
            ("[\"noble\", \"build\"]", "[]", "select is empty"),
        ] {
            let text = TABLE.replacen(from, to, 1);
            assert_ne!(text, TABLE, "{from}");
            let said = image_decl(&text).expect_err(why);
            assert!(said.contains(why), "{said}");
        }
    }

    #[test]
    fn image_lock_the_selection_picks_its_own_line() {
        let select = ["noble".to_string(), "build".to_string()];
        let built = "noble build aa sha256:bb";
        let other = "noble reference cc sha256:dd";
        // Red if a comment, another variant's line or the bare selection is read as the image.
        for none in ["", "# noble build aa sha256:bb\n", other, "noble build\n"] {
            assert_eq!(select_line(none, &select), Ok(None), "{none:?}");
        }
        let line = select_line(&format!("# the lock\n{other}\n{built}\n"), &select)
            .expect("one line")
            .expect("the image's line");
        assert_eq!(
            (line.number, line.columns.join(" ")),
            (3, built.to_string())
        );
        // Red if the first of two lines is taken: which image a unit runs in would be its order's.
        let twice = select_line(&format!("{built}\n{built}\n"), &select).expect_err("two lines");
        assert!(twice.contains("lines 1, 2 both match"), "{twice}");
    }
}
