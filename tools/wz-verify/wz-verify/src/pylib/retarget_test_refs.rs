// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The reading half of `scripts/lib/retarget_test_refs.py`: [`expand`], which reads each
//! `wz_test_args C N [W]` call of run-ci.sh, with the helper array the next command hands cargo, back as
//! the `--test N [W]` it stands for. The rewriting half (`retarget`, `prefix_exact_names` and the
//! command line) writes run-ci.sh: it is a writer's, and not ported.

use std::sync::LazyLock;

use wz_corpus::pyre::{self, Caps, Re};

/// The array a call fills for `cargo test`: the test target, and the filter when the call names one.
pub const ARRAY: &str = "\"DLR{WZ_TEST_ARGS[@]}\"";
/// The array a call fills for a command that builds a target and runs none: the target alone.
pub const TARGET_ARRAY: &str = "\"DLR{WZ_TEST_TARGET[@]}\"";

/// The helper's third word: a test name, or a quoted variable that holds one.
const THIRD: &str = r#"([A-Za-z0-9_:]+|"\$[A-Za-z_]\w*")"#;

fn call_pattern(head: &str, tail: &str) -> Re {
    Re::new(
        &format!(
            r"{head}wz_test_args[ \t]+[A-Za-z0-9_-]+[ \t]+([A-Za-z0-9_]+)(?:[ \t]+{THIRD})?[ \t]*{tail}"
        ),
        pyre::M,
    )
}

/// A call on a line of its own.
static CALL: LazyLock<Re> = LazyLock::new(|| call_pattern(r"^[ \t]*", r"\n"));
/// A call on a line of its own inside a chain of commands, continued onto the next line.
static CHAIN_CALL: LazyLock<Re> = LazyLock::new(|| call_pattern(r"^[ \t]*&&[ \t]+", r"\\\n"));
/// A call inside a chain of commands on one line.
static INLINE_CALL: LazyLock<Re> = LazyLock::new(|| call_pattern("", r"&&[ \t]*"));
/// A test named whole in a merged executable: `--exact "DLR{WZ_TEST_PREFIX}<test>"`.
static PREFIXED: LazyLock<Re> =
    LazyLock::new(|| Re::new(r#""\$\{WZ_TEST_PREFIX\}([^"]*)""#, pyre::NONE));

/// `str.splitlines(keepends=True)`: each line with its end, a final line without one.
fn lines_with_ends(text: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let mut start = 0;
    let mut chars = text.char_indices().peekable();
    while let Some((at, c)) = chars.next() {
        let ends = matches!(
            c,
            '\n' | '\r'
                | '\x0b'
                | '\x0c'
                | '\x1c'
                | '\x1d'
                | '\x1e'
                | '\u{85}'
                | '\u{2028}'
                | '\u{2029}'
        );
        if !ends {
            continue;
        }
        let mut end = at + c.len_utf8();
        if c == '\r' {
            if let Some(&(next, '\n')) = chars.peek() {
                chars.next();
                end = next + 1;
            }
        }
        out.push(&text[start..end]);
        start = end;
    }
    if start < text.len() {
        out.push(&text[start..]);
    }
    out
}

/// What a call stands for: (for the test array, for the target array).
fn stands_for(call: &Caps) -> (String, String) {
    let target = format!("--test {}", call.g(1));
    let whole = match call.get(2) {
        Some(name) if !name.is_empty() => format!("{target} {name}"),
        _ => target.clone(),
    };
    (whole, target)
}

/// `text` with each `wz_test_args C N [W]` call and the next helper array turned back into
/// `--test N [W]`: the file as it read before the rewrite, up to line breaks. With `keep_lines` a
/// call line stays an empty line, so every other line keeps its number.
pub fn expand(text: &str, keep_lines: bool) -> String {
    let mut out = String::with_capacity(text.len());
    let mut pending: Option<(String, String)> = None;
    for line in lines_with_ends(text) {
        if let Some(chain) = CHAIN_CALL.match_(line) {
            pending = Some(stands_for(&chain));
            if keep_lines {
                out.push_str("\\\n");
            }
            continue;
        }
        let mut line = line.to_string();
        let inline = INLINE_CALL
            .search(&line)
            .map(|m| (stands_for(&m), m.start(), m.end()));
        if let Some((call, from, to)) = inline {
            pending = Some(call);
            line.replace_range(from..to, "");
        }
        if let Some(call) = CALL.match_(&line) {
            pending = Some(stands_for(&call));
            if keep_lines {
                out.push('\n');
            }
            continue;
        }
        if let Some((test, target)) = &pending {
            let mut replaced = None;
            for (token, replacement) in [(ARRAY, test), (TARGET_ARRAY, target)] {
                if line.contains(token) {
                    replaced = Some(line.replacen(token, replacement, 1));
                    break;
                }
            }
            if let Some(next) = replaced {
                line = next;
                pending = None;
            }
        }
        let line = PREFIXED.sub(&line, |m| {
            let name = m.g(1);
            if name.starts_with('$') {
                format!("\"{name}\"")
            } else {
                name.to_string()
            }
        });
        out.push_str(&line.replace("${WZ_TEST_PREFIX}", ""));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn retarget_test_refs_expands_each_call_shape() {
        let text = concat!(
            "    wz_test_args wz-c alpha\n",
            "    cargo test -p wz-c \"${WZ_TEST_ARGS[@]}\" -- --ignored --exact \"${WZ_TEST_PREFIX}one\"\n",
            "    wz_test_args wz-c beta \"$leg\"\n",
            "    cargo clippy -p wz-c \"${WZ_TEST_TARGET[@]}\"\n",
            "    (cd crates \\\n",
            "        && wz_test_args wz-c gamma g_test \\\n",
            "        && cargo test -p wz-c \"${WZ_TEST_ARGS[@]}\")\n",
            "    x && wz_test_args wz-c delta && cargo test \"${WZ_TEST_ARGS[@]}\" --exact \"${WZ_TEST_PREFIX}$t\"\n",
        );
        assert_eq!(
            expand(text, false),
            concat!(
                "    cargo test -p wz-c --test alpha -- --ignored --exact one\n",
                "    cargo clippy -p wz-c --test beta\n",
                "    (cd crates \\\n",
                "        && cargo test -p wz-c --test gamma g_test)\n",
                "    x && cargo test --test delta --exact \"$t\"\n",
            )
        );
        assert_eq!(
            expand(text, true).lines().count(),
            text.lines().count(),
            "keep_lines keeps every line in place"
        );
    }

    #[test]
    fn retarget_test_refs_leaves_a_text_without_calls_alone() {
        let text = "cargo test -p a \"${WZ_TEST_ARGS[@]}\"\r\nno end";
        assert_eq!(expand(text, false), text);
    }
}
