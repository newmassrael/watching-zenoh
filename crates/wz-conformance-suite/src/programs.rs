// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The programs of the upper testers, all built by one call that says where each is.
//!
//! A test system starts an upper tester as a program, and reads where it is from what [`build`]
//! prints and from nowhere else. That is a line for each upper tester of `upper-testers.toml`, in
//! the file's order, of three columns with a tab between them: its id, the implementation under
//! test it is above, and the absolute path of its program. An upper tester that has no program has
//! its line too: [`NO_PROGRAM`] and the reason stand in the place of the path.
//!
//! Programs of other repositories read these lines, so a column is added after the last one and
//! none is changed, moved or taken away.

use std::fmt;
use std::io::{self, Write};
use std::path::PathBuf;

use crate::upper::{UpperTester, UpperTesterFile};

/// An upper tester, and where its program is or why it is nowhere.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Program {
    pub id: String,
    /// The implementation under test, in the word of the suite's file.
    pub implementation: String,
    pub place: Result<PathBuf, String>,
}

impl Program {
    /// The program of `tester`, its fixture built by `fixture`.
    fn of(tester: &UpperTester, fixture: &mut impl FnMut(&str) -> Result<PathBuf, String>) -> Self {
        let place = match &tester.fixture {
            None => Err("the upper tester is not written".to_owned()),
            Some(name) => fixture(name).and_then(|place| {
                if place.is_absolute() {
                    Ok(place)
                } else {
                    Err(format!(
                        "{name} is at {}, no absolute path",
                        place.display()
                    ))
                }
            }),
        };
        Self {
            id: tester.id.clone(),
            implementation: tester.implementation.clone(),
            place,
        }
    }
}

/// What stands before the reason in the line of an upper tester that has no program.
pub const NO_PROGRAM: &str = "not built: ";

impl fmt::Display for Program {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}\t{}\t", self.id, self.implementation)?;
        match &self.place {
            Ok(place) => write!(f, "{}", place.display()),
            Err(why) => {
                let why: Vec<&str> = why.split_whitespace().collect();
                write!(f, "{NO_PROGRAM}{}", why.join(" "))
            }
        }
    }
}

/// Builds the program of every upper tester of `file` through `fixture`, which makes the test
/// fixture of a name, and writes the line of each to `out` as it is built. True when every one was.
pub fn build(
    file: &UpperTesterFile,
    mut fixture: impl FnMut(&str) -> Result<PathBuf, String>,
    out: &mut impl Write,
) -> io::Result<bool> {
    let mut all = true;
    for tester in &file.testers {
        let program = Program::of(tester, &mut fixture);
        writeln!(out, "{program}")?;
        all &= program.place.is_ok();
    }
    Ok(all)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Two upper testers, the second not written.
    const TWO: &str = r#"
format = "wz-conformance-upper-testers"
format_version = 1
rows = []

[[tester]]
id = "one"
library = "A library."
implementation = "wz"
fixture = "upper-tester-one"
reads = ["every"]

[[tester]]
id = "two"
library = "Another library."
implementation = "zenoh"
reads = []
"#;

    fn built(text: &str, fixture: impl FnMut(&str) -> Result<PathBuf, String>) -> (bool, String) {
        let mut out = Vec::new();
        let all = build(&UpperTesterFile::parse(text).unwrap(), fixture, &mut out).unwrap();
        (all, String::from_utf8(out).unwrap())
    }

    #[test]
    fn each_upper_tester_is_built_once_and_its_place_is_said() {
        let file = UpperTesterFile::committed().unwrap();
        let mut asked = Vec::new();
        let mut out = Vec::new();
        let all = build(
            &file,
            |name| {
                asked.push(name.to_owned());
                Ok(PathBuf::from(format!("/built/{name}")))
            },
            &mut out,
        );
        assert!(all.unwrap());
        let fixtures: Vec<String> = file
            .testers
            .iter()
            .map(|tester| tester.fixture.clone().unwrap())
            .collect();
        assert_eq!(asked, fixtures);
        let lines: Vec<String> = file
            .testers
            .iter()
            .zip(&fixtures)
            .map(|(tester, fixture)| {
                format!(
                    "{}\t{}\t/built/{fixture}\n",
                    tester.id, tester.implementation
                )
            })
            .collect();
        assert_eq!(String::from_utf8(out).unwrap(), lines.concat());
    }

    #[test]
    fn one_that_is_not_built_is_said_with_its_reason_and_the_rest_are_built() {
        let (all, said) = built(TWO, |_| Err("cc failed:\n\tno such file".to_owned()));
        assert!(!all);
        assert_eq!(
            said,
            "one\twz\tnot built: cc failed: no such file\n\
             two\tzenoh\tnot built: the upper tester is not written\n"
        );
    }

    #[test]
    fn one_that_is_not_written_is_a_failure_beside_one_that_is_built() {
        let (all, said) = built(TWO, |_| Ok(PathBuf::from("/built/one")));
        assert!(!all);
        assert!(said.starts_with("one\twz\t/built/one\n"), "{said}");
    }

    #[test]
    fn a_place_that_is_no_absolute_path_is_no_place() {
        let (all, said) = built(TWO, |_| Ok(PathBuf::from("target/one")));
        assert!(!all);
        assert!(
            said.starts_with("one\twz\tnot built: upper-tester-one is at target/one,"),
            "{said}"
        );
    }

    /// The fixture a tester names is declared, and its recipe builds that tester.
    #[test]
    fn the_fixture_of_each_upper_tester_builds_it() {
        #[derive(serde::Deserialize)]
        struct Fixtures {
            fixture: Vec<Fixture>,
        }
        #[derive(serde::Deserialize)]
        struct Fixture {
            name: String,
            recipe: Vec<String>,
        }
        let path = wz_codegen_build::data("scripts/lib/fixtures.toml");
        let text = std::fs::read_to_string(path).unwrap();
        let declared: Fixtures = toml::from_str(&text).unwrap();
        for tester in UpperTesterFile::committed().unwrap().testers {
            let name = tester.fixture.unwrap();
            let mut named = declared.fixture.iter().filter(|f| f.name == name);
            let fixture = named.next().unwrap_or_else(|| panic!("{name} is declared"));
            let recipe = ["scripts/build-wz-fixture.sh", "upper-tester", &tester.id];
            assert_eq!(fixture.recipe[1..], recipe, "{name}");
        }
    }
}
