// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The gates, one module per file of `src/gates/`; `build.rs` declares them and lists them in
//! [`ALL`].

include!(concat!(env!("OUT_DIR"), "/gates.rs"));

#[cfg(test)]
mod tests {
    use super::{ALL, FILES};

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
}
