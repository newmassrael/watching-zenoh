// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! Which test case asks each sentence of the requirements, and why the others are asked by none.
//!
//! A purpose quotes the words of the requirements its test case judges, so what is asked is read
//! from the purposes that have one. What is not is said in `unasked.toml`: a requirement no test
//! case asks, or the words of one, each with why. [`Coverage`] joins the two and refuses what does
//! not come out even: every word of a requirement is asked by a test case or has its row, and has
//! both only where the row names the test cases and says what of the words they do not ask. So a
//! test case that leaves a part of a requirement out leaves words nobody accounts for, and one
//! that takes a part up meets the row that says none does.
//!
//! What it cannot see is whether the verdict of a test case rests on the words its purpose quotes:
//! that is read in the case.

use std::fmt;
use std::ops::Range;

use serde::Deserialize;

use crate::ats::AtsFile;
use crate::structure::{Purpose, Structure};
use crate::words::{find, overlap, plain};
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
    /// The words that are not asked, quoted as a purpose quotes those it asks, within one sentence
    /// of the requirement; absent, no test case asks any of it.
    pub text: Option<String>,
    /// The test cases that do ask the words, where `why` says what of them those leave out.
    #[serde(default)]
    pub beside: Vec<String>,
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
    /// The test cases that ask some of the sentence, by their purposes.
    pub cases: Vec<String>,
    /// What of the sentence none of them asks.
    pub unasked: Vec<Unasked>,
}

impl Row {
    pub fn asked(&self) -> Asked {
        if self.unasked.is_empty() {
            Asked::Whole
        } else if self.cases.is_empty() {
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

/// Where the sentences of `text`, which is [`plain`], stand in it.
fn sentences(text: &str) -> Vec<Range<usize>> {
    let mut end = 0;
    let ends = text.split_inclusive(". ").map(|sentence| {
        let start = end;
        end += sentence.len();
        start..start + sentence.trim_end().len()
    });
    ends.collect()
}

/// Where the words of `text`, which is [`plain`], stand in it.
fn words(text: &str) -> Vec<Range<usize>> {
    let mut end = 0;
    let ends = text.split_inclusive(' ').map(|word| {
        let start = end;
        end += word.len();
        start..start + word.trim_end().len()
    });
    ends.collect()
}

/// Every sentence of `requirements` with the `purposes` that have a test case and ask some of it, and
/// what `rows` says is not asked. Each purpose comes with whether it has a test case.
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
                Some((_, false)) => {}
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
    let text = plain(&requirement.text);
    let sentences = sentences(&text);
    let mut asked: Vec<(&str, Range<usize>)> = Vec::new();
    let mut waiting: Vec<(&str, Range<usize>)> = Vec::new();
    for (purpose, has_case) in purposes {
        let (parts, of_it) = purpose.asked_of(requirement);
        violations.extend(of_it);
        let to = if *has_case { &mut asked } else { &mut waiting };
        to.extend(parts.into_iter().map(|part| (purpose.id.as_str(), part)));
    }
    let mut unasked: Vec<(&Unasked, Range<usize>)> = Vec::new();
    for row in rows.iter().filter(|row| row.requirement == *id) {
        match place(row, &text, &sentences) {
            Err(why) => violations.push(format!("{id}: {why}: {:?}", row.text)),
            Ok(part) => {
                let has = |of: &(&str, Range<usize>)| overlap(&of.1, &part);
                if unasked.iter().any(|(_, held)| overlap(held, &part)) {
                    violations.push(format!(
                        "{id}: two rows have the same words: {:?}",
                        row.text
                    ));
                }
                let of = &text[part.clone()];
                let known = |case: &str| row.beside.iter().any(|one| one == case);
                for (case, _) in asked.iter().filter(|of| has(of) && !known(of.0)) {
                    violations.push(format!(
                        "{id}: {case} asks what a row says none does: {of:?}"
                    ));
                }
                for case in &row.beside {
                    if !asked.iter().any(|of| of.0 == case && has(of)) {
                        violations.push(format!(
                            "{id}: {case} does not ask what a row says it does: {of:?}"
                        ));
                    }
                }
                let written =
                    |purpose: &String| waiting.iter().any(|of| of.0 == purpose && has(of));
                if row.purpose.as_ref().is_some_and(|of| !written(of)) {
                    violations.push(format!(
                        "{id}: a row's purpose does not ask it: {:?}",
                        row.text
                    ));
                }
                unasked.push((row, part));
            }
        }
    }
    let said = |word: &Range<usize>| {
        asked.iter().any(|(_, part)| overlap(part, word))
            || unasked.iter().any(|(_, part)| overlap(part, word))
    };
    for run in words(&text).chunk_by(|a, b| said(a) == said(b)) {
        if let ([first, ..], [.., last]) = (run, run) {
            if !said(first) {
                let of = &text[first.start..last.end];
                violations.push(format!(
                    "{id}: no test case asks, and no row says why: {of:?}"
                ));
            }
        }
    }
    let of_sentence = |sentence: Range<usize>| {
        let mut cases: Vec<String> = Vec::new();
        for (case, _) in asked.iter().filter(|(_, part)| overlap(part, &sentence)) {
            if cases.last().is_none_or(|last| last != case) {
                cases.push((*case).to_owned());
            }
        }
        let not = unasked.iter().filter(|(_, part)| overlap(part, &sentence));
        Row {
            requirement: id.clone(),
            strength: requirement.strength,
            cases,
            unasked: not.map(|(row, _)| (*row).clone()).collect(),
            sentence: text[sentence].to_owned(),
        }
    };
    sentences.into_iter().map(of_sentence).collect()
}

/// The part of a requirement's `text` that `row` is of.
fn place(
    row: &Unasked,
    text: &str,
    sentences: &[Range<usize>],
) -> Result<Range<usize>, &'static str> {
    let Some(quote) = &row.text else {
        return Ok(0..text.len());
    };
    let part = find(text, quote)?;
    if sentences
        .iter()
        .any(|of| of.start <= part.start && part.end <= of.end)
    {
        Ok(part)
    } else {
        Err("a row's words are of more than one sentence")
    }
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
        if !self.beside.is_empty() {
            write!(f, " beside {}", self.beside.join(", "))?;
        }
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
format_version = 2
part = "transport"

[[purpose]]
id = "TP-A-1"
asks = [{ of = "B-A-1", words = ["A node ... then two.", "It reads three"] }]
configuration = "CF"
primitives = []
with = "a"
when = "b"
then = "c"

[[purpose]]
id = "TP-B-1"
asks = [{ of = "B-B-1", words = ["A node waits."] }]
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
        joined_with(PURPOSES, file, cases)
    }

    fn joined_with(purposes: &str, file: &str, cases: &[&str]) -> Result<Vec<Row>, Vec<String>> {
        let requirements: RequirementFile = toml::from_str(REQUIREMENTS).unwrap();
        let requirements: Vec<&Requirement> = requirements.requirements.iter().collect();
        let purposes: PurposeFile = toml::from_str(purposes).unwrap();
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
    fn a_sentence_has_the_cases_that_ask_it_and_the_words_they_leave_out() {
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
        let first = PURPOSES.replace(", \"It reads three\"", "");
        let sentence = ROWS.replace("\"or four\"", "\"It reads ... four.\"");
        let rows = joined_with(&first, &sentence, &["TP-A-1"]).unwrap();
        assert_eq!(rows[0].cases, ["TP-A-1"]);
        assert!(rows[1].cases.is_empty());
        assert_eq!(rows[1].asked(), Asked::No);
    }

    #[test]
    fn words_no_case_asks_and_no_row_has_are_refused() {
        let refused = |asked: &str, why: &str| {
            let purposes = PURPOSES.replace("A node ... then two.", asked);
            let found = joined_with(&purposes, ROWS, &["TP-A-1"]).unwrap_err();
            let said = format!("B-A-1: no test case asks, and no row says why: {why:?}");
            assert_eq!(found, [said]);
        };
        refused("A node sends one,", "then two.");
        refused("one, then two.", "A node sends");
    }

    #[test]
    fn a_case_that_asks_twice_of_a_sentence_is_one_of_it() {
        let twice = PURPOSES.replace("\"A node ... then two.\"", "\"A node\", \"sends ... two.\"");
        let rows = joined_with(&twice, ROWS, &["TP-A-1"]).unwrap();
        assert_eq!(rows[0].cases, ["TP-A-1"]);
    }

    #[test]
    fn a_row_beside_the_case_that_asks_its_words_leaves_them_asked_in_part() {
        let beside = "text = \"two.\"\nbeside = [\"TP-A-1\"]\nbecause = \"unwritten\"";
        let row = format!("[[unasked]]\nrequirement = \"B-A-1\"\n{beside}\nwhy = \"Of one.\"\n");
        let rows = joined(&format!("{ROWS}\n{row}"), &["TP-A-1"]).unwrap();
        assert_eq!(rows[0].asked(), Asked::InPart);
        assert_eq!(rows[0].cases, ["TP-A-1"]);
        let said = rows[0].unasked[0].to_string();
        assert_eq!(said, "\"two.\": unwritten beside TP-A-1. Of one.");
    }

    #[test]
    fn a_quote_of_words_the_requirement_does_not_have_is_refused() {
        let other = PURPOSES.replace("It reads three", "It reads two");
        let found = joined_with(&other, ROWS, &["TP-A-1"]).unwrap_err();
        let why = "TP-A-1: of B-A-1, the requirement does not have the words: \"It reads two\"";
        assert!(found.iter().any(|of| of == why), "{found:?}");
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
            (ROWS.to_owned(), vec![], "B-A-1: no test case asks, and"),
            (
                ROWS.to_owned(),
                vec!["TP-A-1", "TP-B-1"],
                "B-B-1: TP-B-1 asks what a row says none does",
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
                ROWS.replace(
                    "because = \"unwritten\"",
                    "because = \"waits\"\npurpose = \"TP-B-1\"",
                ),
                vec!["TP-A-1"],
                "B-A-1: a row's purpose does not ask it",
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
            (more(a), vec!["TP-A-1"], "two rows have the same words"),
            (more(a), vec!["TP-A-1"], "B-A-1: TP-A-1 asks what a row"),
            (
                more(&format!("{a}\ntext = \"five\"")),
                vec!["TP-A-1"],
                "B-A-1: the requirement does not have the words",
            ),
            (
                more(&format!("{a}\ntext = \"two. It\"")),
                vec!["TP-A-1"],
                "a row's words are of more than one sentence",
            ),
            (
                more(&format!("{a}\ntext = \"then two.\"\nbeside = [\"TP-B-1\"]")),
                vec!["TP-A-1"],
                "B-A-1: TP-B-1 does not ask what a row says it does",
            ),
            (
                more(&format!("{a}\ntext = \"then two.\"\nbeside = [\"TP-B-1\"]")),
                vec!["TP-A-1"],
                "B-A-1: TP-A-1 asks what a row says none does",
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
