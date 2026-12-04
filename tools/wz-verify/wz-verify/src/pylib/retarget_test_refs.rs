// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! `scripts/lib/retarget_test_refs.py`'s reading side: a lane text with each `wz_test_args`
//! call turned back into the `--test` it stands for. The script's own command line rewrites
//! `run-ci.sh` (`--apply`) and is not ported; the gates that import it read `expand` and
//! `tokens`, which are here.

use std::sync::LazyLock;

use wz_corpus::py;
use wz_corpus::pyre::{self, Re};

/// The array a `wz_test_args` call fills with `--test <file> [<filter>]`.
pub const ARRAY: &str = r#""${WZ_TEST_ARGS[@]}""#;
/// The array a build-only command takes, the target alone.
pub const TARGET_ARRAY: &str = r#""${WZ_TEST_TARGET[@]}""#;

/// The helper's third word: a test name, or a quoted variable that holds one.
const THIRD: &str = r#"([A-Za-z0-9_:]+|"\$[A-Za-z_]\w*")"#;

static CALL: LazyLock<Re> = LazyLock::new(|| {
    Re::new(
        &format!(
            r"(?m)^[ \t]*wz_test_args[ \t]+[A-Za-z0-9_-]+[ \t]+([A-Za-z0-9_]+)(?:[ \t]+{THIRD})?[ \t]*\n"
        ),
        pyre::NONE,
    )
});
static CHAIN_CALL: LazyLock<Re> = LazyLock::new(|| {
    Re::new(
        &format!(
            r"^[ \t]*&&[ \t]+wz_test_args[ \t]+[A-Za-z0-9_-]+[ \t]+([A-Za-z0-9_]+)(?:[ \t]+{THIRD})?[ \t]*\\\n"
        ),
        pyre::NONE,
    )
});
static INLINE_CALL: LazyLock<Re> = LazyLock::new(|| {
    Re::new(
        &format!(
            r"wz_test_args[ \t]+[A-Za-z0-9_-]+[ \t]+([A-Za-z0-9_]+)(?:[ \t]+{THIRD})?[ \t]*&&[ \t]*"
        ),
        pyre::NONE,
    )
});
static PREFIXED: LazyLock<Re> =
    LazyLock::new(|| Re::new(r#""\$\{WZ_TEST_PREFIX\}([^"]*)""#, pyre::NONE));

/// `text.splitlines(keepends=True)`.
fn lines_with_ends(text: &str) -> Vec<&str> {
    let starts: Vec<usize> = py::splitlines(text)
        .iter()
        .map(|line| line.as_ptr() as usize - text.as_ptr() as usize)
        .collect();
    starts
        .iter()
        .enumerate()
        .map(|(i, &start)| &text[start..starts.get(i + 1).copied().unwrap_or(text.len())])
        .collect()
}

/// What a call stands for: `--test N [W]` for the full array, `--test N` for the target one.
fn stands_for(m: &wz_corpus::pyre::Caps) -> (String, String) {
    let target = format!("--test {}", m.g(1));
    let full = match m.get(2) {
        Some(filter) if !filter.is_empty() => format!("{target} {filter}"),
        _ => target.clone(),
    };
    (full, target)
}

/// `expand(text, keep_lines)`: `text` with each `wz_test_args C N [W]` line and the next
/// array that follows it turned back into `--test N [W]`. With `keep_lines` a call line is left
/// as an empty line, so every other line keeps its number.
pub fn expand(text: &str, keep_lines: bool) -> String {
    let mut out = String::new();
    let mut pending: Option<(String, String)> = None;
    for raw in lines_with_ends(text) {
        if let Some(chain) = CHAIN_CALL.match_(raw) {
            pending = Some(stands_for(&chain));
            if keep_lines {
                out.push_str("\\\n");
            }
            continue;
        }
        let mut line = raw.to_string();
        if let Some(inline) = INLINE_CALL.search(raw) {
            pending = Some(stands_for(&inline));
            line = format!("{}{}", &raw[..inline.start()], &raw[inline.end()..]);
        }
        if let Some(m) = CALL.match_(&line) {
            pending = Some(stands_for(&m));
            if keep_lines {
                out.push('\n');
            }
            continue;
        }
        if let Some((full, target)) = pending.take() {
            if line.contains(ARRAY) {
                line = line.replacen(ARRAY, &full, 1);
            } else if line.contains(TARGET_ARRAY) {
                line = line.replacen(TARGET_ARRAY, &target, 1);
            } else {
                pending = Some((full, target));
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

/// `tokens(text)`: the words of a text, a line continuation read as a space.
pub fn tokens(text: &str) -> Vec<String> {
    py::split_ws(&text.replace("\\\n", " "))
        .into_iter()
        .filter(|t| *t != "\\")
        .map(str::to_string)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn retarget_test_refs_expand_reads_each_call_back_as_its_test() {
        let text = concat!(
            "    wz_test_args wz-c alpha\n",
            "    cargo test -p wz-c \"${WZ_TEST_ARGS[@]}\" -- --ignored\n",
            "    wz_test_args wz-c beta one_test\n",
            "    cargo clippy -p wz-c \"${WZ_TEST_TARGET[@]}\"\n",
            "    true && wz_test_args wz-c gamma && cargo test \"${WZ_TEST_ARGS[@]}\"\n",
            "    cargo test -p wz-c \\\n",
            "        && wz_test_args wz-c delta \\\n",
            "        && cargo test \"${WZ_TEST_ARGS[@]}\" -- --exact \"${WZ_TEST_PREFIX}one\"\n",
            "    cargo test -- --exact \"${WZ_TEST_PREFIX}$leg\"\n",
        );
        assert_eq!(
            expand(text, false),
            concat!(
                "    cargo test -p wz-c --test alpha -- --ignored\n",
                "    cargo clippy -p wz-c --test beta\n",
                "    true && cargo test --test gamma\n",
                "    cargo test -p wz-c \\\n",
                "        && cargo test --test delta -- --exact one\n",
                "    cargo test -- --exact \"$leg\"\n",
            )
        );
        let kept = expand(text, true);
        assert_eq!(kept.lines().count(), text.lines().count());
        assert!(kept.starts_with("\n    cargo test -p wz-c --test alpha"));
    }

    #[test]
    fn retarget_test_refs_tokens_read_a_continuation_as_a_space() {
        assert_eq!(
            tokens("cargo test \\\n  --test a \\ b\n"),
            ["cargo", "test", "--test", "a", "b"]
        );
    }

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
