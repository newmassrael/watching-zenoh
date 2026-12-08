// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The gates, one module per file of `src/gates/`; `build.rs` declares them and lists them in
//! [`ALL`].

include!(concat!(env!("OUT_DIR"), "/gates.rs"));

#[cfg(test)]
mod tests {
    use super::{ALL, FILES};
    use crate::gate::Reads;
    use regex::Regex;

    #[test]
    fn every_gate_is_named_by_its_file_and_its_python_module() {
        assert_eq!(ALL.len(), FILES.len());
        for (gate, file) in ALL.iter().zip(FILES) {
            assert_eq!(
                gate.name(),
                *file,
                "{} lives in the file of another",
                gate.python()
            );
            assert_eq!(gate.python(), format!("scripts/lib/{file}.py"));
        }
        let mut names: Vec<&str> = ALL.iter().map(|gate| gate.name()).collect();
        names.dedup();
        assert_eq!(names.len(), ALL.len());
        assert!(names.contains(&"policy_read_gate") && names.contains(&"limit_read_gate"));
    }

    /// The declaration of what a run of a gate reads as `lane_digest.gate_reads` and `wz-plan`
    /// read it from the port's file: whether it asks about the graph, and the paths.
    fn declared(text: &str) -> Option<(bool, Vec<String>)> {
        let form = Regex::new(
            r#"\bconst READS: Reads = Reads \{\s*graph: (true|false),\s*paths: &\[((?:\s*"[^"\\\n]*",?)*)\s*\],?\s*\};"#,
        )
        .expect("the declaration's form");
        let path = Regex::new(r#""([^"\\\n]*)""#).expect("a path's form");
        let found = form.captures(text)?;
        let paths = path
            .captures_iter(&found[2])
            .map(|p| p[1].to_string())
            .collect();
        Some((&found[1] == "true", paths))
    }

    #[test]
    fn every_declared_read_is_written_as_the_plan_reads_it() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src/gates");
        let mut declaring = 0;
        for (gate, file) in ALL.iter().zip(FILES) {
            let path = dir.join(format!("{file}.rs"));
            let text = std::fs::read_to_string(&path).expect("a gate's file");
            let read = declared(&text);
            let held = gate.reads().map(|reads: Reads| {
                let paths: Vec<String> = reads.paths.iter().map(|p| p.to_string()).collect();
                (reads.graph, paths)
            });
            // Red if a port declares READS in a form the plan does not read, or returns another
            // value than its file declares: the plan would key a run by reads it does not have.
            assert_eq!(read, held, "{file}: READS as the plan reads it");
            declaring += usize::from(held.is_some());
        }
        assert!(declaring > 0, "no gate declares what a run of it reads");
        let rustfmt = "pub const READS: Reads = Reads {\n    graph: false,\n    paths: &[\n        \"a/b\",\n        \"c\",\n    ],\n};\n";
        assert_eq!(
            declared(rustfmt),
            Some((false, vec!["a/b".to_string(), "c".to_string()]))
        );
        assert_eq!(
            declared("const READS: Reads = Reads { paths: &[], graph: true };"),
            None
        );
    }
}
