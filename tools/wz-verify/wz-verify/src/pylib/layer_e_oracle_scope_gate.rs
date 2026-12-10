// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The one reader of Layer E's `--skip` list: the port of `tokens_in` of
//! `scripts/lib/layer_e_oracle_scope_gate.py`, which Layer E's count of a family and
//! `lane_reach_gate` read through. The rest of that gate stays a script.

use std::sync::LazyLock;

use wz_corpus::pyre::{self, Re};

/// The script's `RUN_CI`.
const RUN_CI: &str = "scripts/run-ci.sh";

static SWEEP: LazyLock<Re> = LazyLock::new(|| {
    Re::new(
        r"cargo test -p wz-integration-tests[^\n]*--ignored((?:[^\n)]|\n\s*)*)",
        pyre::M,
    )
});
static TOKEN: LazyLock<Re> = LazyLock::new(|| Re::new(r"--skip\s+(\S+)", pyre::NONE));
static NAMED_TARGET: LazyLock<Re> = LazyLock::new(|| Re::new(r"\s--test\s", pyre::NONE));

/// An invocation that names `--test <file>` before `--ignored` selects one file, not the sweep.
pub fn narrowed_to_one_target(invocation: &str) -> bool {
    let before = invocation.split("--ignored").next().unwrap_or("");
    NAMED_TARGET.search(before).is_some()
}

/// The `--skip` tokens of the one sweep `text` (run-ci.sh, expanded) runs; the error is the
/// script's `SweepUnreadable` message.
pub fn tokens_in(text: &str) -> Result<Vec<String>, String> {
    let with_tokens: Vec<String> = SWEEP
        .finditer(text)
        .into_iter()
        .map(|m| m.whole().to_string())
        .filter(|whole| !TOKEN.findall(whole).is_empty() && !narrowed_to_one_target(whole))
        .collect();
    if with_tokens.len() != 1 {
        return Err(format!(
            "expected exactly ONE `cargo test -p wz-integration-tests -- --ignored` invocation \
             carrying `--skip` tokens in {RUN_CI}, found {}. Zero means the lane was renamed or \
             restructured and this gate grades a sweep that no longer exists -- repoint it, do not \
             delete it. Several means the scope is split and picking one would be a guess.",
            with_tokens.len()
        ));
    }
    Ok(TOKEN.findall(&with_tokens[0]))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn layer_e_sweep_tokens_come_from_the_one_unnarrowed_sweep() {
        let text = "x() {\n    out=\"$( (cd crates && cargo test -p wz-integration-tests -- --ignored \\\n        --skip zenohd --skip wz_peer) 2>&1 )\"\n    cargo test -p wz-integration-tests --test one -- --ignored --skip other\n}\n";
        // Red if the narrowed run's tokens are read, or the sweep's last token takes its `)`.
        assert_eq!(tokens_in(text).unwrap(), ["zenohd", "wz_peer"]);
        assert!(tokens_in("true\n").unwrap_err().contains("found 0"));
        let twice = format!("{text}{text}");
        assert!(tokens_in(&twice).unwrap_err().contains("found 2"));
    }
}
