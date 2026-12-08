// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The gates, one module per file of `src/gates/`; `build.rs` declares them and lists them in
//! [`ALL`].

include!(concat!(env!("OUT_DIR"), "/gates.rs"));

#[cfg(test)]
mod tests {
    use super::{ALL, FILES};
    use crate::gate::{Origin, Reads, COMMAND};
    use regex::Regex;

    #[test]
    fn every_gate_is_named_by_its_file_and_its_python_module() {
        assert_eq!(ALL.len(), FILES.len());
        for (gate, file) in ALL.iter().zip(FILES) {
            assert_eq!(
                gate.name(),
                *file,
                "{file}: a gate lives in the file of another"
            );
            match gate.origin() {
                Origin::Script(script) => assert_eq!(script, format!("scripts/lib/{file}.py")),
                Origin::Retired(command) => {
                    assert_eq!(command, format!("{COMMAND}{file}"));
                    // Red if a gate replaces a script while every hook and lane still runs it.
                    assert!(gate.wired(), "{file}: retired but not wired");
                }
            }
        }
        let mut names: Vec<&str> = ALL.iter().map(|gate| gate.name()).collect();
        names.dedup();
        assert_eq!(names.len(), ALL.len());
        assert!(names.contains(&"policy_read_gate") && names.contains(&"limit_read_gate"));
    }

    #[test]
    fn a_gate_names_its_script_while_this_repository_holds_it_and_only_then() {
        let root = crate::gate::this_repository();
        for (gate, file) in ALL.iter().zip(FILES) {
            #[expect(
                clippy::disallowed_methods,
                reason = "the test reads which scripts this repository holds, in no run of a gate"
            )]
            let held = root.join(format!("scripts/lib/{file}.py")).is_file();
            // Red when a port names a script the tree no longer holds, or is retired while the
            // script is still here.
            assert_eq!(
                matches!(gate.origin(), Origin::Script(_)),
                held,
                "{file}: {:?}",
                gate.origin()
            );
        }
    }

    /// The wired gates whose ports do not yet declare what a run of them reads, by name: what a
    /// lane captures of a run of one is keyed by nothing it reads, so it is run again by every
    /// plan. The list only shrinks; each gate leaves it with the declaration its runs over this
    /// repository are held to (`over_this_repository`).
    const NOT_YET_DECLARED: &[&str] = &[
        "census_shard_plan",
        "coverage_floor_gate",
        "mutation_ratchet_gate",
        "reduced_docs_gate",
    ];

    #[test]
    fn every_wired_gate_declares_what_a_run_reads_but_those_not_yet_declared() {
        let undeclared: Vec<&str> = ALL
            .iter()
            .filter(|gate| gate.wired() && gate.reads().is_none())
            .map(|gate| gate.name())
            .collect();
        // Red when a gate is wired without READS, or when one listed declares and stays listed.
        assert_eq!(undeclared, NOT_YET_DECLARED);
    }

    /// A declaration as the plan reads it: the graph, the paths, the variables, what is outside.
    type Declared = (bool, Vec<String>, Vec<String>, Vec<String>);

    /// The declaration of what a run of a gate reads as `lane_digest.gate_reads` and `wz-plan`
    /// read it from the port's file: whether it asks about the graph, the paths, the variables
    /// of the environment and what it reads outside the tree.
    fn declared(text: &str) -> Option<Declared> {
        declared_as(text, "READS")
    }

    /// [`declared`] of the constant `name` (`READS`, or `SELFTEST_READS` for the selftest
    /// alone).
    fn declared_as(text: &str, name: &str) -> Option<Declared> {
        let form = Regex::new(&format!(
            r#"\bconst {name}: Reads = Reads \{{\s*graph: (true|false),\s*paths: &\[((?:\s*"[^"\\\n]*",?)*)\s*\],\s*env: &\[((?:\s*"[^"\\\n]*",?)*)\s*\],\s*outside: &\[((?:\s*"[^"\\\n]*",?)*)\s*\],?\s*\}};"#
        ))
        .expect("the declaration's form");
        let item = Regex::new(r#""([^"\\\n]*)""#).expect("an item's form");
        let found = form.captures(text)?;
        let items = |group: usize| {
            item.captures_iter(&found[group])
                .map(|p| p[1].to_string())
                .collect()
        };
        Some((&found[1] == "true", items(2), items(3), items(4)))
    }

    #[test]
    fn every_declared_read_is_written_as_the_plan_reads_it() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src/gates");
        let mut declaring = 0;
        for (gate, file) in ALL.iter().zip(FILES) {
            let path = dir.join(format!("{file}.rs"));
            #[expect(
                clippy::disallowed_methods,
                reason = "the test reads the crate's own sources, in no run of a gate"
            )]
            let text = std::fs::read_to_string(&path).expect("a gate's file");
            let read = declared(&text);
            let as_declared = |reads: Reads| {
                let list = |items: &[&str]| -> Vec<String> {
                    items.iter().map(|p| p.to_string()).collect()
                };
                (
                    reads.graph,
                    list(reads.paths),
                    list(reads.env),
                    list(reads.outside),
                )
            };
            let held = gate.reads().map(as_declared);
            // Red if a port declares READS in a form the plan does not read, or returns another
            // value than its file declares: the plan would key a run by reads it does not have.
            assert_eq!(read, held, "{file}: READS as the plan reads it");
            declaring += usize::from(held.is_some());
            // Red if a port's selftest is held to another declaration than the plan reads for it:
            // SELFTEST_READS where the file declares it, else READS.
            assert_eq!(
                declared_as(&text, "SELFTEST_READS").or(read),
                gate.selftest_reads().map(as_declared),
                "{file}: SELFTEST_READS as the plan reads it"
            );
        }
        assert!(declaring > 0, "no gate declares what a run of it reads");
        let rustfmt = "pub const READS: Reads = Reads {\n    graph: false,\n    paths: &[\n        \"a/b\",\n        \"c\",\n    ],\n    env: &[\"WZ_A\"],\n    outside: &[\"the upstream checkout\"],\n};\n";
        let strings = |items: &[&str]| items.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        assert_eq!(
            declared(rustfmt),
            Some((
                false,
                strings(&["a/b", "c"]),
                strings(&["WZ_A"]),
                strings(&["the upstream checkout"])
            ))
        );
        assert_eq!(
            declared("const READS: Reads = Reads { paths: &[], graph: true };"),
            None
        );
        // Red when the selftest's declaration is read as the gate's, or the gate's as the
        // selftest's.
        let apart = rustfmt.replace("const READS", "const SELFTEST_READS");
        assert_eq!(declared(&apart), None);
        assert_eq!(declared_as(&apart, "SELFTEST_READS"), declared(rustfmt));
        assert_eq!(declared_as(rustfmt, "SELFTEST_READS"), None);
        // Red when a declaration without the variables or what is outside is read as one that
        // reads neither.
        assert_eq!(
            declared("const READS: Reads = Reads { graph: true, paths: &[] };"),
            None
        );
    }
}
