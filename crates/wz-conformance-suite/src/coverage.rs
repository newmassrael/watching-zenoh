// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! Which test case asks each sentence of the requirements, and why the others are asked by none.
//!
//! A purpose names the requirements its test case judges, so what is asked is read from the
//! purposes that have one. What is not is said in `unasked.toml`: a requirement no test case asks,
//! or the words of one that the cases naming it leave out, each with why. [`Coverage`] joins the
//! two and refuses a file that does not fit the purposes, so a requirement cannot be without both a
//! test case and a reason, and a reason goes with the case that takes it up.
//!
//! What it cannot see is a test case that names a requirement and leaves a part of it out with no
//! row that says so: a sentence with no row is taken as asked by every case that names its
//! requirement.

use std::fmt;

use serde::Deserialize;

use crate::ats::AtsFile;
use crate::structure::{Purpose, Structure};
use crate::{Requirement, Strength, Suite};

/// The format name and the one version of `unasked.toml` this module reads.
pub const UNASKED_FORMAT: &str = "wz-conformance-unasked";
pub const UNASKED_FORMAT_VERSION: u32 = 1;

/// The committed `conformance/suite/unasked.toml`.
pub const UNASKED: &str = include_str!("../../../conformance/suite/unasked.toml");

/// What of the requirements no test case asks.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct UnaskedFile {
    pub format: String,
    pub format_version: u32,
    #[serde(rename = "unasked")]
    pub rows: Vec<Unasked>,
}

/// One requirement, or some words of one, that no test case asks.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Unasked {
    pub requirement: String,
    /// The words that are not asked, as the requirement has them, within one of its sentences;
    /// absent, no test case asks any of the requirement.
    pub text: Option<String>,
    pub because: Because,
    pub why: String,
    /// The purpose that would ask it, where one is written and has no test case.
    pub purpose: Option<String>,
}

/// Why no test case asks something.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Because {
    /// It can be asked, and its test case is not written yet.
    Unwritten,
    /// Its test case needs something the suite is to be given.
    Waits,
    /// Nothing a test case sees shows it.
    Unobservable,
}

impl UnaskedFile {
    /// Reads the file from its text.
    pub fn parse(text: &str) -> Result<Self, String> {
        toml::from_str(text).map_err(|e| format!("unasked.toml: {e}"))
    }

    /// The file as committed.
    pub fn committed() -> Result<Self, String> {
        Self::parse(UNASKED)
    }
}

/// How much of a sentence a test case asks.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Asked {
    Whole,
    InPart,
    No,
}

/// One sentence of a requirement.
#[derive(Debug, Clone)]
pub struct Row {
    pub requirement: String,
    pub strength: Strength,
    pub sentence: String,
    /// The test cases that name the requirement, by their purposes.
    pub cases: Vec<String>,
    /// What of the sentence none of them asks.
    pub unasked: Vec<Unasked>,
}

impl Row {
    pub fn asked(&self) -> Asked {
        let whole = |row: &Unasked| {
            let of = row.text.as_deref();
            of.is_none_or(|text| plain(text).trim_end_matches('.') == bare(&self.sentence))
        };
        if self.unasked.is_empty() {
            Asked::Whole
        } else if self.unasked.iter().any(whole) {
            Asked::No
        } else {
            Asked::InPart
        }
    }
}

/// Every sentence of the requirements, in the files' order. Its `Display` is the table as text,
/// which the example `requirement_coverage` prints.
#[derive(Debug, Clone)]
pub struct Coverage {
    pub rows: Vec<Row>,
}

impl Coverage {
    /// The sentences of a suite read from its files, or every violation of what `file` says.
    pub fn new(
        suite: &Suite,
        structure: &Structure,
        ats: &AtsFile,
        file: &UnaskedFile,
    ) -> Result<Self, Vec<String>> {
        if file.format != UNASKED_FORMAT || file.format_version != UNASKED_FORMAT_VERSION {
            return Err(vec![format!(
                "unasked.toml: format {} version {}, not {UNASKED_FORMAT} version \
                 {UNASKED_FORMAT_VERSION}",
                file.format, file.format_version
            )]);
        }
        let requirements: Vec<&Requirement> = suite.all_requirements().collect();
        let mut purposes = Vec::new();
        for (_, of) in &structure.purposes {
            let has_case = |purpose: &Purpose| ats.realises(&of.part, &purpose.id);
            purposes.extend(of.purposes.iter().map(|one| (one, has_case(one))));
        }
        join(&requirements, &purposes, &file.rows).map(|rows| Self { rows })
    }

    /// The sentences of the committed files.
    pub fn committed() -> Result<Self, String> {
        Self::new(
            &Suite::committed()?,
            &Structure::committed()?,
            &AtsFile::committed()?,
            &UnaskedFile::committed()?,
        )
        .map_err(|violations| violations.join("\n"))
    }
}

/// `text` with one space where it has any run of white space.
fn plain(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// `sentence` without the stop that ends it.
fn bare(sentence: &str) -> &str {
    sentence.trim_end_matches('.')
}

/// The sentences of a requirement's text.
fn sentences(text: &str) -> Vec<String> {
    plain(text)
        .split_inclusive(". ")
        .map(|sentence| sentence.trim_end().to_owned())
        .collect()
}

/// Every sentence of `requirements` with the `purposes` that have a test case and name it, and what
/// `rows` says is not asked. Each purpose comes with whether it has a test case.
fn join(
    requirements: &[&Requirement],
    purposes: &[(&Purpose, bool)],
    rows: &[Unasked],
) -> Result<Vec<Row>, Vec<String>> {
    let mut violations = Vec::new();
    for row in rows {
        let id = &row.requirement;
        if !requirements.iter().any(|r| r.id == *id) {
            violations.push(format!("{id}: is no requirement"));
        }
        if row.why.trim().is_empty() {
            violations.push(format!("{id}: a row does not say why"));
        }
        if let Some(purpose) = &row.purpose {
            match purposes.iter().find(|(one, _)| one.id == *purpose) {
                None => violations.push(format!("{id}: {purpose} is no purpose")),
                Some((_, true)) => violations.push(format!("{id}: {purpose} has its test case")),
                Some((one, false)) if !one.requirements.contains(id) => {
                    violations.push(format!("{id}: {purpose} does not name it"));
                }
                Some(_) => {}
            }
        }
    }
    for (purpose, has_case) in purposes {
        let said = |row: &Unasked| row.purpose.as_deref() == Some(purpose.id.as_str());
        if !has_case && !rows.iter().any(said) {
            violations.push(format!(
                "{}: has no test case, and no row says why",
                purpose.id
            ));
        }
    }
    let mut out = Vec::new();
    for requirement in requirements {
        out.extend(rows_of(requirement, purposes, rows, &mut violations));
    }
    if violations.is_empty() {
        Ok(out)
    } else {
        Err(violations)
    }
}

/// The sentences of one requirement.
fn rows_of(
    requirement: &Requirement,
    purposes: &[(&Purpose, bool)],
    rows: &[Unasked],
    violations: &mut Vec<String>,
) -> Vec<Row> {
    let id = &requirement.id;
    let naming = purposes
        .iter()
        .filter(|(purpose, has_case)| *has_case && purpose.requirements.contains(id));
    let cases: Vec<String> = naming.map(|(purpose, _)| purpose.id.clone()).collect();
    let mut out: Vec<Row> = sentences(&requirement.text)
        .into_iter()
        .map(|sentence| Row {
            requirement: id.clone(),
            strength: requirement.strength,
            sentence,
            cases: cases.clone(),
            unasked: Vec::new(),
        })
        .collect();
    let of_it: Vec<&Unasked> = rows.iter().filter(|row| row.requirement == *id).collect();
    let whole = of_it.iter().filter(|row| row.text.is_none()).count();
    if whole > 0 && of_it.len() > 1 {
        violations.push(format!(
            "{id}: a row says that none of it is asked, and another says more"
        ));
        return out;
    }
    if cases.is_empty() && whole == 0 {
        violations.push(format!("{id}: no test case asks it, and no row says why"));
    }
    for row in of_it {
        match &row.text {
            None => out.iter_mut().for_each(|of| of.unasked.push(row.clone())),
            Some(text) => {
                if let Err(why) = place(&mut out, row, &plain(text)) {
                    violations.push(format!("{id}: {why}: {text:?}"));
                }
            }
        }
    }
    if !cases.is_empty() && out.iter().all(|row| row.asked() == Asked::No) {
        let cases = cases.join(", ");
        violations.push(format!("{id}: none of it is asked, and {cases} names it"));
    }
    out
}

/// Puts `row`, whose words are `text`, at the one sentence of `out` that has them.
fn place(out: &mut [Row], row: &Unasked, text: &str) -> Result<(), &'static str> {
    if text.is_empty() {
        return Err("a row's words are none");
    }
    let times: usize = out.iter().map(|of| of.sentence.matches(text).count()).sum();
    if times != 1 {
        return Err("no one sentence has these words once");
    }
    let Some((of, at)) = out
        .iter_mut()
        .find_map(|of| of.sentence.find(text).map(|at| (of, at)))
    else {
        return Err("no sentence has these words");
    };
    let end = at + text.len();
    for held in of.unasked.iter().filter_map(|held| held.text.as_deref()) {
        let held = plain(held);
        let from = of.sentence.find(&held).unwrap_or_default();
        if from < end && at < from + held.len() {
            return Err("two rows have the same words");
        }
    }
    of.unasked.push(row.clone());
    Ok(())
}

impl fmt::Display for Because {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Because::Unwritten => "unwritten",
            Because::Waits => "waits",
            Because::Unobservable => "unobservable",
        })
    }
}

impl fmt::Display for Unasked {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if let Some(text) = &self.text {
            write!(f, "\"{}\": ", plain(text))?;
        }
        write!(f, "{}", self.because)?;
        if let Some(purpose) = &self.purpose {
            write!(f, " ({purpose})")?;
        }
        write!(f, ". {}", plain(&self.why))
    }
}

impl fmt::Display for Coverage {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let count =
            |holds: &dyn Fn(&Row) -> bool| self.rows.iter().filter(|row| holds(row)).count();
        writeln!(
            f,
            "| sentences | asked | asked in part | not asked |\n|---|---|---|---|\n| {} | {} | {} | {} |\n",
            self.rows.len(),
            count(&|row| row.asked() == Asked::Whole),
            count(&|row| row.asked() == Asked::InPart),
            count(&|row| row.asked() == Asked::No),
        )?;
        writeln!(
            f,
            "| of the sentences not asked whole, because | |\n|---|---|"
        )?;
        for because in [Because::Unwritten, Because::Waits, Because::Unobservable] {
            let has = |row: &Row| row.unasked.iter().any(|of| of.because == because);
            writeln!(f, "| {because} | {} |", count(&has))?;
        }
        writeln!(
            f,
            "\n| requirement | strength | sentence | asked by | not asked |\n|---|---|---|---|---|"
        )?;
        for row in &self.rows {
            let strength = match row.strength {
                Strength::Must => "MUST",
                Strength::Should => "SHOULD",
                Strength::May => "MAY",
            };
            let cases = match row.asked() {
                Asked::No => String::new(),
                Asked::Whole | Asked::InPart => row.cases.join(", "),
            };
            let unasked: Vec<String> = row.unasked.iter().map(ToString::to_string).collect();
            writeln!(
                f,
                "| {} | {strength} | {} | {cases} | {} |",
                row.requirement,
                row.sentence,
                unasked.join(" ")
            )?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::structure::PurposeFile;
    use crate::RequirementFile;

    const REQUIREMENTS: &str = r#"
format = "wz-conformance-requirements"
format_version = 1
layer = "base"
part = "transport"
base = "zenoh"

[[requirement]]
id = "B-A-1"
strength = "MUST"
kind = "dynamic"
aspect = "procedure"
binds = "both"
text = '''
A node sends one,
then two. It reads three or four.
'''
sources = []

[[requirement]]
id = "B-B-1"
strength = "SHOULD"
kind = "dynamic"
aspect = "procedure"
binds = "both"
text = "A node waits."
sources = []
"#;

    const PURPOSES: &str = r#"
format = "wz-conformance-purposes"
format_version = 1
part = "transport"

[[purpose]]
id = "TP-A-1"
requirements = ["B-A-1"]
configuration = "CF"
primitives = []
with = "a"
when = "b"
then = "c"

[[purpose]]
id = "TP-B-1"
requirements = ["B-B-1"]
configuration = "CF"
primitives = []
with = "a"
when = "b"
then = "c"
"#;

    /// What fits the two above, with a test case of TP-A-1 alone.
    const ROWS: &str = r#"
format = "wz-conformance-unasked"
format_version = 1

[[unasked]]
requirement = "B-A-1"
text = "or four"
because = "unwritten"
why = "It is not written."

[[unasked]]
requirement = "B-B-1"
because = "waits"
purpose = "TP-B-1"
why = "It waits."
"#;

    /// The rows of `file` joined, with a test case of the purposes `cases`.
    fn joined(file: &str, cases: &[&str]) -> Result<Vec<Row>, Vec<String>> {
        let requirements: RequirementFile = toml::from_str(REQUIREMENTS).unwrap();
        let requirements: Vec<&Requirement> = requirements.requirements.iter().collect();
        let purposes: PurposeFile = toml::from_str(PURPOSES).unwrap();
        let purposes: Vec<(&Purpose, bool)> = purposes
            .purposes
            .iter()
            .map(|purpose| (purpose, cases.contains(&purpose.id.as_str())))
            .collect();
        join(
            &requirements,
            &purposes,
            &UnaskedFile::parse(file).unwrap().rows,
        )
    }

    #[test]
    fn the_committed_requirements_are_asked_or_said_not_to_be() {
        let coverage = Coverage::committed().unwrap();
        println!("{coverage}");
        for requirement in Suite::committed().unwrap().all_requirements() {
            let of_it = coverage
                .rows
                .iter()
                .filter(|r| r.requirement == requirement.id);
            let sentences: Vec<&str> = of_it.map(|row| row.sentence.as_str()).collect();
            assert_eq!(sentences.join(" "), plain(&requirement.text));
        }
    }

    #[test]
    fn a_sentence_has_the_cases_that_name_it_and_the_words_they_leave_out() {
        let rows = joined(ROWS, &["TP-A-1"]).unwrap();
        let said: Vec<(&str, Asked, usize)> = rows
            .iter()
            .map(|row| (row.sentence.as_str(), row.asked(), row.cases.len()))
            .collect();
        assert_eq!(
            said,
            [
                ("A node sends one, then two.", Asked::Whole, 1),
                ("It reads three or four.", Asked::InPart, 1),
                ("A node waits.", Asked::No, 0),
            ]
        );
        let sentence = ROWS.replace("\"or four\"", "\"It reads\\n three or four.\"");
        let rows = joined(&sentence, &["TP-A-1"]).unwrap();
        assert_eq!(rows[1].asked(), Asked::No);
    }

    #[test]
    fn the_table_counts_the_sentences_and_says_why() {
        let rows = joined(ROWS, &["TP-A-1"]).unwrap();
        let table = Coverage { rows }.to_string();
        for line in [
            "| 3 | 1 | 1 | 1 |",
            "| waits | 1 |",
            "| unobservable | 0 |",
            "| B-A-1 | MUST | A node sends one, then two. | TP-A-1 |  |",
            "| B-A-1 | MUST | It reads three or four. | TP-A-1 | \"or four\": unwritten. It is not \
             written. |",
            "| B-B-1 | SHOULD | A node waits. |  | waits (TP-B-1). It waits. |",
        ] {
            assert!(table.lines().any(|of| of == line), "{line}\n{table}");
        }
    }

    #[test]
    fn a_file_that_does_not_fit_the_purposes_is_refused() {
        let more = |row: &str| format!("{ROWS}\n[[unasked]]\nbecause = \"waits\"\n{row}\n");
        let a = "requirement = \"B-A-1\"\nwhy = \"w\"";
        for (file, cases, why) in [
            (ROWS.to_owned(), vec![], "B-A-1: no test case asks it"),
            (
                ROWS.to_owned(),
                vec!["TP-A-1", "TP-B-1"],
                "B-B-1: none of it is asked, and TP-B-1 names it",
            ),
            (
                ROWS.to_owned(),
                vec!["TP-A-1", "TP-B-1"],
                "B-B-1: TP-B-1 has its test case",
            ),
            (
                ROWS.replace("purpose = \"TP-B-1\"", ""),
                vec!["TP-A-1"],
                "TP-B-1: has no test case, and no row says why",
            ),
            (
                ROWS.replace("purpose = \"TP-B-1\"", "purpose = \"TP-C-1\""),
                vec!["TP-A-1"],
                "B-B-1: TP-C-1 is no purpose",
            ),
            (
                more(&format!("{a}\ntext = \"one\"\npurpose = \"TP-B-1\"")),
                vec!["TP-A-1"],
                "B-A-1: TP-B-1 does not name it",
            ),
            (
                more("requirement = \"B-C-1\"\nwhy = \"w\""),
                vec!["TP-A-1"],
                "B-C-1: is no requirement",
            ),
            (
                ROWS.replace("It waits.", " "),
                vec!["TP-A-1"],
                "B-B-1: a row does not say why",
            ),
            (more(a), vec!["TP-A-1"], "B-A-1: a row says that none of it"),
            (
                more(&format!("{a}\ntext = \"five\"")),
                vec!["TP-A-1"],
                "no one sentence has these words once",
            ),
            (
                more(&format!("{a}\ntext = \"two. It\"")),
                vec!["TP-A-1"],
                "no one sentence has these words once",
            ),
            (
                more(&format!("{a}\ntext = \"t\"")),
                vec!["TP-A-1"],
                "no one sentence has these words once",
            ),
            (
                more(&format!("{a}\ntext = \" \"")),
                vec!["TP-A-1"],
                "a row's words are none",
            ),
            (
                more(&format!("{a}\ntext = \"three or\"")),
                vec!["TP-A-1"],
                "two rows have the same words",
            ),
        ] {
            let found = joined(&file, &cases).err().unwrap_or_default();
            assert!(found.iter().any(|of| of.contains(why)), "{why}: {found:?}");
        }
    }

    #[test]
    fn a_file_of_another_format_is_refused() {
        let new = |file: &UnaskedFile| {
            Coverage::new(
                &Suite::committed().unwrap(),
                &Structure::committed().unwrap(),
                &AtsFile::committed().unwrap(),
                file,
            )
        };
        let mut file = UnaskedFile::committed().unwrap();
        assert!(new(&file).is_ok());
        file.format_version = 2;
        let refused = new(&file).unwrap_err();
        assert!(refused[0].contains("version 2, not wz-conformance-unasked"));
        assert!(UnaskedFile::parse("format = 1").is_err());
    }
}
