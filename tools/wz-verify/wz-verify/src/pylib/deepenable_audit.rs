// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The readers of the honoured-key constants in the config reader's own source, from
//! `scripts/lib/deepenable_audit.py`: [`rust_const`], [`rust_const_rows`] and [`honoured_surface`]. The
//! script's audit itself starts a zenohd and is a driver; it is not ported.
//!
//! Differences:
//! 1. A refusal is handed back as the text the script's `SystemExit` prints, naming the source under
//!    the corpus's root as the script names it under the checkout; the caller prints it on
//!    stderr and exits 1, as `SystemExit` does.
//! 2. A source the tree does not hold, or one that is not UTF-8, is a refusal of the same shape,
//!    where the script raises from `read_text` with a traceback.

use std::sync::LazyLock;

use wz_corpus::pyre::{self, Re};
use wz_corpus::{py, Corpus};

use crate::gates::rust_comments::strip_comments;

/// The config reader whose constants these are.
pub const SOURCE: &str = crate::pylib::config_reader_source::ZENOH_CONFIG_RS;

/// An item declaration, which no constant's body holds: finding one means a read ran past the
/// constant it was asked for.
static SWALLOWED: LazyLock<Re> =
    LazyLock::new(|| Re::new(r"^\s*(?:pub )?(?:const|fn|struct|enum) ", pyre::M));
static QUOTED: LazyLock<Re> = LazyLock::new(|| Re::new(r#""([^"]+)""#, pyre::NONE));
static ROW: LazyLock<Re> = LazyLock::new(|| {
    Re::new(
        r#"\(\s*"([^"]*)"\s*,\s*"([^"]*)"\s*,\s*"([^"]*)"\s*,?\s*\)"#,
        pyre::S,
    )
});
static SURFACE_PARTS: LazyLock<Re> = LazyLock::new(|| {
    Re::new(
        r"(?:pub )?const HONOURED_SURFACE_PARTS: &\[&\[&str\]\] = &\[(.*?)\];",
        pyre::S,
    )
});
static PART: LazyLock<Re> = LazyLock::new(|| Re::new(r"\b[A-Z][A-Z0-9_]*\b", pyre::NONE));

/// `SOURCE` as the script prints it: under the checkout.
fn shown(corpus: &Corpus) -> String {
    match corpus.root() {
        Some(root) => root.join(SOURCE).display().to_string(),
        None => SOURCE.to_string(),
    }
}

/// The text to read: `text` when the caller hands one, else the source as `read_text` reads it.
fn source(corpus: &Corpus, text: Option<&str>) -> Result<String, String> {
    if let Some(text) = text {
        return Ok(text.to_string());
    }
    match corpus.text(SOURCE) {
        Ok(Some(text)) => Ok(py::universal_newlines(text)),
        Ok(None) => Err(format!(
            "deepenable-audit: FAIL -- {} does not exist",
            shown(corpus)
        )),
        Err(e) => Err(format!("deepenable-audit: FAIL -- {e}")),
    }
}

/// The body of `const NAME: SHAPE = &[...]` in `src`, read on one line first and then to the next
/// `\n];` for `&[&str]`, or the refusal.
fn const_body(
    corpus: &Corpus,
    src: &str,
    name: &str,
    one_line_first: bool,
) -> Result<String, String> {
    let shape = if one_line_first {
        r"&\[&str\]"
    } else {
        r"&\[\(&str, &str, &str\)\]"
    };
    let head = format!(r"(?:pub )?const {name}: {shape} = &\[");
    let found = one_line_first
        .then(|| {
            Re::new(&format!(r"{head}([^\n]*?)\];"), pyre::NONE)
                .search(src)
                .map(|m| m.g(1).to_string())
        })
        .flatten()
        .or_else(|| {
            Re::new(&format!(r"{head}(.*?)\n\];"), pyre::S)
                .search(src)
                .map(|m| m.g(1).to_string())
        });
    let Some(body) = found else {
        return Err(format!(
            "deepenable-audit: FAIL -- {name} not found in {}",
            shown(corpus)
        ));
    };
    if SWALLOWED.search(&body).is_some() {
        return Err(if one_line_first {
            format!(
                "deepenable-audit: FAIL -- the read of {name} ran past its own \
                 `];` and swallowed a following item. Do not widen this pattern to \
                 accept the result: fix the shape it could not match."
            )
        } else {
            format!(
                "deepenable-audit: FAIL -- the read of {name} ran past its own \
                 `];` and swallowed a following item."
            )
        });
    }
    Ok(body)
}

/// A `&[&str]` constant of the reader's source (or of `text`), comments blanked first so a quoted
/// phrase in a rationale is not read as an entry.
pub fn rust_const(corpus: &Corpus, name: &str, text: Option<&str>) -> Result<Vec<String>, String> {
    let src = source(corpus, text)?;
    let body = const_body(corpus, &src, name, true)?;
    Ok(QUOTED.findall(&strip_comments(&body, false)))
}

/// A `&[(&str, &str, &str)]` constant of the reader's source (or of `text`), a row read across lines.
pub fn rust_const_rows(
    corpus: &Corpus,
    name: &str,
    text: Option<&str>,
) -> Result<Vec<(String, String, String)>, String> {
    let src = source(corpus, text)?;
    let body = const_body(corpus, &src, name, false)?;
    Ok(ROW
        .finditer(&strip_comments(&body, false))
        .iter()
        .map(|m| (m.g(1).to_string(), m.g(2).to_string(), m.g(3).to_string()))
        .collect())
}

/// Every honoured key of the upstream surface, in `HONOURED_SURFACE_PARTS` order: each part named
/// there read by [`rust_const`].
pub fn honoured_surface(corpus: &Corpus, text: Option<&str>) -> Result<Vec<String>, String> {
    let src = strip_comments(&source(corpus, text)?, false);
    let Some(m) = SURFACE_PARTS.search(&src) else {
        return Err(format!(
            "deepenable-audit: FAIL -- HONOURED_SURFACE_PARTS not found in {}",
            shown(corpus)
        ));
    };
    let parts = PART.findall(m.g(1));
    if parts.is_empty() {
        return Err(
            "deepenable-audit: FAIL -- HONOURED_SURFACE_PARTS names no list, so \
                    the honoured half of the surface would read as empty and pass."
                .to_string(),
        );
    }
    let mut out = Vec::new();
    for part in parts {
        out.extend(rust_const(corpus, &part, text)?);
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    const SRC: &str = concat!(
        "pub const ONE_LINE: &[&str] = &[\"a/b\"];\n",
        "pub const MANY: &[&str] = &[\n",
        "    // \"not an entry\"\n",
        "    \"c\",\n",
        "    \"d/e\", // \"nor this\"\n",
        "];\n",
        "pub const HONOURED_SURFACE_PARTS: &[&[&str]] = &[ONE_LINE, /* SKIPPED */ MANY];\n",
        "pub const ROWS: &[(&str, &str, &str)] = &[\n",
        "    (\"k\", \"build\",\n",
        "        \"a reason\"),\n",
        "];\n",
    );

    fn corpus() -> Corpus {
        Corpus::in_memory([(SOURCE, SRC)])
    }

    fn strings(items: &[&str]) -> Vec<String> {
        items.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn deepenable_audit_reads_a_constant_on_one_line_and_across_lines() {
        let corpus = corpus();
        assert_eq!(rust_const(&corpus, "ONE_LINE", None), Ok(strings(&["a/b"])));
        assert_eq!(
            rust_const(&corpus, "MANY", None),
            Ok(strings(&["c", "d/e"]))
        );
        assert_eq!(
            honoured_surface(&corpus, None),
            Ok(strings(&["a/b", "c", "d/e"]))
        );
        assert_eq!(
            rust_const_rows(&corpus, "ROWS", None),
            Ok(vec![("k".into(), "build".into(), "a reason".into())])
        );
    }

    #[test]
    fn deepenable_audit_refuses_a_missing_or_swallowing_read() {
        let corpus = corpus();
        assert_eq!(
            rust_const(&corpus, "ABSENT", None),
            Err(format!(
                "deepenable-audit: FAIL -- ABSENT not found in {SOURCE}"
            ))
        );
        let swallowing = "const A: &[&str] = &[\"x\",\nconst B: usize = 1;\n];\n";
        let refused = rust_const(&corpus, "A", Some(swallowing)).expect_err("a swallow");
        assert!(refused.contains("ran past its own"), "{refused}");
        let empty = Corpus::in_memory([("other.rs", "")]);
        assert!(rust_const(&empty, "A", None).is_err());
    }
}
