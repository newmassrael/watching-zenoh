// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The call that builds every upper tester of the conformance suite
//! (`wz_conformance_suite::programs`), as the test system that reads its output has it.

use std::os::unix::fs::PermissionsExt as _;

use wz_conformance_suite::programs::build;
use wz_conformance_suite::upper::UpperTesterFile;

/// Every upper tester of the suite's file is built, and what is printed of it names a program.
// wz-proves: none -- grades the build of the suite's upper testers: no wz node runs
#[test]
#[ignore = "builds every upper tester, above upstream's libraries too; run by run-ci Layer C1ut"]
fn one_call_builds_every_upper_tester_and_says_where_it_is() {
    let file = UpperTesterFile::committed().expect("the suite's file of the upper testers");
    let mut out = Vec::new();
    let all = build(&file, wz_codegen_build::try_ensure_fixture, &mut out);
    let said = String::from_utf8(out).expect("the output is text");
    assert!(all.expect("the output is written"), "{said}");
    let lines: Vec<[&str; 3]> = said
        .lines()
        .map(|line| {
            let columns: Vec<&str> = line.split('\t').collect();
            columns.try_into().expect("three columns")
        })
        .collect();
    let names: Vec<[&str; 2]> = lines.iter().map(|&[id, of, _]| [id, of]).collect();
    let testers = file.testers.iter();
    let testers: Vec<[&str; 2]> = testers.map(|t| [&*t.id, &*t.implementation]).collect();
    assert_eq!(names, testers);
    for [id, _, place] in lines {
        let program = std::fs::metadata(place).unwrap_or_else(|e| panic!("{id}, {place}: {e}"));
        let runs = program.permissions().mode() & 0o111 != 0;
        assert!(program.is_file() && runs, "{id}: {place} is no program");
    }
}
