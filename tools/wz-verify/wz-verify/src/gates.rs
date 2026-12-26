// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The gates, one module per file of `src/gates/`; `build.rs` declares them and lists them in
//! [`ALL`].

include!(concat!(env!("OUT_DIR"), "/gates.rs"));

#[cfg(test)]
mod tests {
    use super::{ALL, FILES, HAVE};
    use crate::gate::{Origin, Reads, COMMAND};
    use regex::Regex;
    use std::collections::{BTreeMap, BTreeSet};

    #[test]
    fn a_change_of_one_gate_leaves_most_of_the_others_as_they_were() {
        // Red when a file every gate has names them all: each change of a gate then makes what every
        // gate said, and every count, be asked again (`code.rs`).
        let few = HAVE.iter().filter(|have| **have * 10 < ALL.len()).count();
        assert!(few * 2 > ALL.len(), "{few} of {} gates", ALL.len());
    }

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

    /// A wired gate whose port declared nothing would leave what a lane captures of its run
    /// keyed by nothing it reads, run again by every plan; each declares, and its runs over this
    /// repository are held to the declaration (`reads_only_what_it_declares`).
    #[test]
    fn every_wired_gate_declares_what_a_run_reads() {
        let undeclared: Vec<&str> = ALL
            .iter()
            .filter(|gate| gate.wired() && gate.reads().is_none())
            .map(|gate| gate.name())
            .collect();
        assert_eq!(undeclared, Vec::<&str>::new());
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

    /// A source of the crates, read in no run of a gate.
    #[expect(
        clippy::disallowed_methods,
        reason = "the test reads the crates' own sources, in no run of a gate"
    )]
    fn read(path: std::path::PathBuf) -> String {
        std::fs::read_to_string(path).expect("a source of the crates")
    }

    /// The `&str` constants a source declares, by name.
    fn str_consts(text: &str) -> BTreeMap<String, String> {
        let form = Regex::new(r#"\bconst ([A-Z][A-Z0-9_]*): &(?:'static )?str =\s*"([^"\\\n]*)";"#)
            .expect("a constant's form");
        form.captures_iter(text)
            .map(|c| (c[1].to_string(), c[2].to_string()))
            .collect()
    }

    /// What a source names to its tracer as read outside the tree (`outside(<what>)`,
    /// `elsewhere(<root>, <what>)`), each a string literal or a constant of `own`, else of
    /// `shared`; a name spelt otherwise (a variable) is left to the hold of the gate's runs.
    fn outside_names(
        text: &str,
        own: &BTreeMap<String, String>,
        shared: &BTreeMap<String, Option<String>>,
    ) -> BTreeSet<String> {
        let call = Regex::new(
            r#"(?:\.outside\(|\belsewhere\([^,()]+,)\s*([A-Za-z_][A-Za-z0-9_:]*|"[^"\\\n]*")\s*\)"#,
        )
        .expect("a call's form");
        call.captures_iter(text)
            .filter_map(|c| {
                let what = &c[1];
                if let Some(literal) = what.strip_prefix('"') {
                    return Some(literal.trim_end_matches('"').to_string());
                }
                let name = what.rsplit("::").next().unwrap_or(what);
                own.get(name)
                    .cloned()
                    .or_else(|| shared.get(name).cloned().flatten())
            })
            .collect()
    }

    /// A run that reads outside the tree what its port's READS does not name fails, so a form of
    /// a gate no lane's hold runs (a flag naming a file, another tree) would fail at its first
    /// use: every name a port's own file reads outside the tree is in its READS.
    #[test]
    fn every_name_a_port_reads_outside_the_tree_is_declared() {
        let manifest = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
        let texts: Vec<String> = FILES
            .iter()
            .map(|file| read(manifest.join(format!("src/gates/{file}.rs"))))
            .collect();
        // A constant two sources spell apart names nothing here.
        let mut shared: BTreeMap<String, Option<String>> = BTreeMap::new();
        let trace = read(manifest.join("../wz-corpus/src/trace.rs"));
        for text in texts.iter().chain([&trace]) {
            for (name, value) in str_consts(text) {
                let entry = shared.entry(name).or_insert_with(|| Some(value.clone()));
                if entry.as_deref() != Some(value.as_str()) {
                    *entry = None;
                }
            }
        }
        let mut undeclared = Vec::new();
        for ((gate, file), text) in ALL.iter().zip(FILES).zip(&texts) {
            let Some(declared) = gate.reads() else {
                continue;
            };
            for what in outside_names(text, &str_consts(text), &shared) {
                if !declared.outside.contains(&what.as_str()) {
                    undeclared.push(format!("{file}: {what}"));
                }
            }
        }
        // Red when a port reads outside the tree under a name its READS leaves out.
        assert_eq!(undeclared, Vec::<String>::new());
        let given = "const GIVEN: &str = \"the file --file names\";\n\
                     fn f(cx: &Context) { cx.tracer().outside(GIVEN).read(p); }\n\
                     fn g(cx: &Context) { cx.elsewhere(root, \"another tree\"); }\n\
                     fn h(cx: &Context) { cx.tracer().outside(wz_corpus::trace::LOCATION); }\n\
                     fn i(cx: &Context, what: &str) { cx.tracer().outside(what); }\n";
        let names: Vec<String> = outside_names(given, &str_consts(given), &shared)
            .into_iter()
            .collect();
        // Red when a constant, a literal or a shared constant goes unread, or a variable is read
        // as a name.
        assert_eq!(
            names,
            [
                "another tree",
                "the file --file names",
                "the location of the tree"
            ]
        );
    }

    #[test]
    fn every_declared_read_is_written_as_the_plan_reads_it() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src/gates");
        let mut declaring = 0;
        let mut unread = Vec::new();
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
            if read != held {
                unread.push(format!(
                    "{file}: READS is {held:?}, the plan reads {read:?}"
                ));
            }
            declaring += usize::from(held.is_some());
            // Red if a port's selftest is held to another declaration than the plan reads for it:
            // SELFTEST_READS where the file declares it, else READS.
            let read = declared_as(&text, "SELFTEST_READS").or(read);
            let held = gate.selftest_reads().map(as_declared);
            if read != held {
                unread.push(format!(
                    "{file}: SELFTEST_READS is {held:?}, the plan reads {read:?}"
                ));
            }
        }
        assert_eq!(unread, Vec::<String>::new());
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
