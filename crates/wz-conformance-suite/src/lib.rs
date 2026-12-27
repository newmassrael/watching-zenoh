// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The front half of the zenoh conformance test suite, as data a test system reads.
//!
//! ISO/IEC 9646 builds a conformance test suite in a chain: the conformance requirements, the
//! test purposes drawn from them, the abstract test suite that realises the purposes, and beside
//! them two proformas an implementation and a test environment fill in, the PICS (what the
//! implementation is) and the PIXIT (where it is tested). This crate holds the parts of that
//! chain that do not depend on how the test suite is executed: the requirements, the two
//! proformas, wz's answers to the PICS, and the structure the abstract test suite is written to
//! (its test configurations and purposes, the service primitives and the test management
//! protocol, [`structure`]). They are TOML files in `conformance/suite/`, read here into
//! [`Suite`], [`AnswerFile`] and [`structure::Structure`] and held to their formats by
//! [`check()`], [`check_answers()`] and [`structure::check_structure()`]. How each id is spelled
//! where the abstract test suite reads it is [`names`]; the parts of the abstract test suite
//! the proformas and the purposes decide are written from them by [`ats`], and every document of
//! the suite is carried in [`documents`]. The test management
//! protocol's SCE codec documents are generated from its files by [`tmp_codec`], and the event
//! schemas of the lower tester's adapter control port from `ac.toml` by [`ac`].
//!
//! The checks are the static ones a test system makes before it selects any test: every
//! selection expression names a PICS item that exists and can be answered yes or no, every
//! PICS item names requirements that exist, every requirement says where it comes from, and a
//! requirement that rests on an implementation's behaviour alone says so in an `issue`. Whether
//! each cited source still says what the requirement claims is the upstream citation gate's
//! (each source is an anchor it resolves at the pin), so this crate checks only the form.
//!
//! [`suite_revision()`] names the content of the suite's files, by which a verdict says which suite
//! it is of.
//!
//! [`answer()`] reads a wz build's PICS from its conformance statement, the way the test system's
//! first exchange with an upper tester will: the statement names capabilities, limits, policies
//! and protocol facts, and `conformance/suite/answers/wz.toml` says which of them answers which
//! item; an item the implementation reads from its configuration is answered from the PIXIT
//! ([`resolve()`]).
//!
//! wz's crate of zenoh's Rust API states its build by the features it is built with
//! ([`Statement::of_rust_build`]), and is answered by rows of the same file.
//!
//! What verdict each library is expected to have of each test case is [`expected`], and which test
//! case asks each sentence of the requirements, or why none does, is [`coverage`].
//!
//! What each upper tester answers to each request is `upper-testers.toml`, and [`upper`] counts
//! from it which test case can run above which library.
//!
//! An implementation that carries no statement, the upstream libraries among them, answers
//! the PICS in a [`CitedAnswers`] file instead: each answer cites, by anchor, the upstream source
//! that shows it, and [`check_cited_answers()`] holds the file to the proforma.

#[cfg(test)]
use wz_test_panics as _;

pub mod ac;
mod answer;
pub mod ats;
mod check;
pub mod coverage;
pub mod documents;
pub mod expected;
pub mod names;
pub mod programs;
mod revision;
mod selection;
pub mod structure;
pub mod tmp_codec;
pub mod upper;
mod words;

use std::collections::BTreeMap;

use serde::Deserialize;

pub use answer::{
    answer, answer_cited, check_facts_pin, configured_by_default, facts_canonical, facts_digest,
    resolve, Catalogue, CatalogueCapability, CatalogueFact, CataloguePolicy, PicsAnswer, Statement,
    FACTS_PIN,
};
pub use check::{check, check_answers, check_cited_answers};
pub use revision::suite_revision;
pub use selection::Selection;

/// The requirement files of the list, by their path under `conformance/suite/`.
pub const REQUIREMENT_FILES: &[(&str, &str)] = &[
    (
        "requirements/base-transport.toml",
        include_str!("../../../conformance/suite/requirements/base-transport.toml"),
    ),
    (
        "requirements/base-network.toml",
        include_str!("../../../conformance/suite/requirements/base-network.toml"),
    ),
    (
        "requirements/base-zenoh.toml",
        include_str!("../../../conformance/suite/requirements/base-zenoh.toml"),
    ),
];

/// The PICS proforma, `conformance/suite/pics.toml`.
pub const PICS: &str = include_str!("../../../conformance/suite/pics.toml");

/// The PIXIT proforma, `conformance/suite/pixit.toml`.
pub const PIXIT: &str = include_str!("../../../conformance/suite/pixit.toml");

/// wz's answers to the PICS proforma, `conformance/suite/answers/wz.toml`.
pub const WZ_ANSWERS: &str = include_str!("../../../conformance/suite/answers/wz.toml");

/// The cited answers of the implementations that carry no statement, by their path under
/// `conformance/suite/`.
pub const CITED_ANSWER_FILES: &[(&str, &str)] = &[
    (
        "answers/zenoh.toml",
        include_str!("../../../conformance/suite/answers/zenoh.toml"),
    ),
    (
        "answers/zenoh-pico.toml",
        include_str!("../../../conformance/suite/answers/zenoh-pico.toml"),
    ),
    (
        "answers/zenoh-c.toml",
        include_str!("../../../conformance/suite/answers/zenoh-c.toml"),
    ),
];

/// The build declaration the answers are read against, `deploy/wz-config.toml`.
pub const WZ_CONFIG: &str = include_str!("../../../deploy/wz-config.toml");

/// The manifest of wz's crate of zenoh's Rust API, whose features its answers are read from.
pub const WZ_RUST_MANIFEST: &str = include_str!("../../wz-zenoh/Cargo.toml");

/// The manifest of the suite's upper tester above that crate, which names the build it links.
pub const WZ_RUST_UPPER_TESTER_MANIFEST: &str =
    include_str!("../../../conformance/ut-zenoh/ut-zenoh-wz/Cargo.toml");

/// The format names and the one version of each this crate reads.
pub const REQUIREMENTS_FORMAT: &str = "wz-conformance-requirements";
pub const PICS_FORMAT: &str = "wz-conformance-pics-proforma";
pub const PIXIT_FORMAT: &str = "wz-conformance-pixit-proforma";
pub const ANSWERS_FORMAT: &str = "wz-conformance-pics-answers";
pub const CITED_ANSWERS_FORMAT: &str = "wz-conformance-pics-cited-answers";
pub const FORMAT_VERSION: u32 = 1;

/// The layer of the requirements a file belongs to: the base specification, or a profile
/// that selects, adds to and departs from it (ISO/IEC TR 10000, ISO/IEC 9646-6).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Layer {
    Base,
    Profile,
}

/// How strongly a requirement binds.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "UPPERCASE")]
pub enum Strength {
    Must,
    Should,
    May,
}

/// ISO/IEC 9646-1's two kinds of conformance requirement: static (which capabilities an
/// implementation has and how they combine) and dynamic (what it does when it communicates,
/// the encoding of what it sends included).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Static,
    Dynamic,
}

/// What a requirement is about: the form of a message, or a procedure. The encoding
/// requirements are what a codec is written from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Aspect {
    Encoding,
    Procedure,
}

/// Whom a requirement binds: what an implementation sends, what it accepts, or both.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Binds {
    Sender,
    Receiver,
    Both,
}

/// How a profile's requirement stands to the base: it selects an option or fixes a value the
/// base leaves open, it adds what the base does not say without contradicting it, or it departs
/// from the base.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Class {
    Selection,
    Addition,
    Deviation,
}

/// One file of the requirements.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RequirementFile {
    pub format: String,
    pub format_version: u32,
    pub layer: Layer,
    pub part: String,
    pub base: String,
    #[serde(rename = "requirement")]
    pub requirements: Vec<Requirement>,
}

/// One requirement.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Requirement {
    pub id: String,
    pub strength: Strength,
    pub kind: Kind,
    pub aspect: Aspect,
    pub binds: Binds,
    /// The PICS selection under which the requirement applies; absent, it always does.
    pub applies: Option<String>,
    pub text: String,
    pub sources: Vec<String>,
    /// Why the requirement's sources do not settle it. A test of it is inconclusive while this
    /// is present.
    pub issue: Option<String>,
    /// A profile requirement's standing to the base; a base requirement has none.
    pub class: Option<Class>,
    /// The base requirements a profile's deviation departs from.
    #[serde(default)]
    pub deviates_from: Vec<String>,
}

/// The kind of answer a PICS item takes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum AnswerKind {
    Support,
    Value,
}

/// The PICS proforma.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PicsProforma {
    pub format: String,
    pub format_version: u32,
    #[serde(rename = "item")]
    pub items: Vec<PicsItem>,
}

/// One question of the PICS proforma.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PicsItem {
    pub id: String,
    pub question: String,
    /// ISO/IEC 9646-7's status notation: `m`, `o`, `o.<n>`, `x` or `c`.
    pub status: String,
    /// For status `c`: the selection that decides between `then` and `else`.
    pub condition: Option<String>,
    pub then: Option<String>,
    #[serde(rename = "else")]
    pub otherwise: Option<String>,
    pub answer: AnswerKind,
    /// A value item's admitted values, when they are a list.
    #[serde(default)]
    pub values: Vec<String>,
    /// A value item's admitted range, when its values are integers.
    pub min: Option<u64>,
    pub max: Option<u64>,
    pub unit: Option<String>,
    /// The messages of a session's opening that state a value item's value.
    #[serde(default)]
    pub stated_in: Vec<String>,
    /// What an implementation does that shows a value item's value, where no message states it. An
    /// answer to an item with neither is read from a source, and nothing on the wire holds it.
    pub shown_by: Option<String>,
    /// The one implementation `shown_by` is seen of, as an upper tester names it; without it, every
    /// implementation shows the value.
    pub shown_of: Option<String>,
    pub reference: Vec<String>,
}

/// The messages of a session's opening an item's `stated_in` can name.
pub const STATING_MESSAGES: &[&str] = &["Init", "Open", "Join"];

impl PicsItem {
    /// Whether `value` is an answer this value item admits.
    pub fn admits(&self, value: &str) -> bool {
        if !self.values.is_empty() {
            return self.values.iter().any(|v| v == value);
        }
        match (value.parse::<u64>(), self.min) {
            (Ok(v), Some(min)) => v >= min && !matches!(self.max, Some(max) if v > max),
            _ => false,
        }
    }

    /// Whether `word` answers this item: `yes` or `no` for a support item, a value it admits
    /// for a value item.
    pub fn takes(&self, word: &str) -> bool {
        match self.answer {
            AnswerKind::Support => word == "yes" || word == "no",
            AnswerKind::Value => self.admits(word),
        }
    }
}

/// The kind of answer a PIXIT item takes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PixitKind {
    Text,
    Integer,
    Choice,
}

/// The PIXIT proforma.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PixitProforma {
    pub format: String,
    pub format_version: u32,
    #[serde(rename = "item")]
    pub items: Vec<PixitItem>,
}

/// One question of the PIXIT proforma.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PixitItem {
    pub id: String,
    pub question: String,
    pub answer: PixitKind,
    #[serde(default)]
    pub values: Vec<String>,
    pub unit: Option<String>,
    /// A text item's bound, in bytes: the suite reads the answer as a module parameter, whose
    /// type is bounded.
    pub max_bytes: Option<u32>,
    /// An integer item's largest answer, which the type of its module parameter is taken from.
    /// Without it the type is of 64 bits, which no duration of a test case can be reckoned with.
    pub max: Option<u64>,
    /// Another item whose answer this one's must differ from.
    pub distinct_from: Option<String>,
}

impl PixitItem {
    /// Refuses an answer the item does not take, saying why: a text that is empty, holds a
    /// control character or is past `max_bytes`, an integer not written in digits or past `max`,
    /// and a word that is none of a choice's `values`.
    pub fn takes(&self, answer: &str) -> Result<(), String> {
        match self.answer {
            PixitKind::Text => {
                let max = self.max_bytes.map_or(usize::MAX, |max| max as usize);
                if answer.is_empty() {
                    Err("the text is empty".to_string())
                } else if answer.chars().any(char::is_control) {
                    Err("the text holds a control character".to_string())
                } else if answer.len() > max {
                    Err(format!(
                        "the text is {} bytes, past the item's {max}",
                        answer.len()
                    ))
                } else {
                    Ok(())
                }
            }
            PixitKind::Integer => {
                let digits = !answer.is_empty() && answer.bytes().all(|b| b.is_ascii_digit());
                let max = self.max.unwrap_or(u64::MAX);
                match answer.parse::<u64>() {
                    Ok(number) if digits && number <= max => Ok(()),
                    Ok(number) if digits => Err(format!("{number} is past the item's {max}")),
                    _ => Err(format!("{answer:?} is no unsigned integer in digits")),
                }
            }
            PixitKind::Choice if self.values.iter().any(|value| value == answer) => Ok(()),
            PixitKind::Choice => Err(format!("{answer:?} is none of {}", self.values.join(", "))),
        }
    }
}

/// An implementation's answers to the PICS proforma, read from its conformance statement.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AnswerFile {
    pub format: String,
    pub format_version: u32,
    pub implementation: String,
    #[serde(rename = "answer")]
    pub answers: Vec<AnswerRow>,
}

/// How one PICS item is answered for one ABI: by exactly one of `capability`, `limit`,
/// `policy` (with `map`), `fact` (with `map` when the fact's words are not the item's), `pixit`,
/// `fixed` (with `why`) and `unanswered`.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AnswerRow {
    /// `pico` or `c`, or `rust` for zenoh's Rust API.
    pub abi: String,
    pub item: String,
    /// A capability of the declaration; for the Rust API, a feature of its crate.
    pub capability: Option<String>,
    pub limit: Option<String>,
    pub policy: Option<String>,
    /// A protocol fact of the declaration, read from the statement for the row's ABI.
    pub fact: Option<String>,
    /// A PIXIT item: the implementation reads the value from its configuration when a session
    /// opens, so the test environment states it.
    pub pixit: Option<String>,
    #[serde(default)]
    pub map: BTreeMap<String, String>,
    pub fixed: Option<String>,
    pub why: Option<String>,
    pub unanswered: Option<String>,
}

/// An implementation's answers to the PICS proforma read from its sources: each cites, by anchor,
/// the upstream source that shows it.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CitedAnswers {
    pub format: String,
    pub format_version: u32,
    pub implementation: String,
    /// The release the cited sources are of.
    pub version: String,
    #[serde(rename = "answer")]
    pub answers: Vec<CitedAnswer>,
}

/// How one PICS item is answered: by `answer` alone, or, for a value the implementation reads
/// from its configuration when a session opens, by the PIXIT item that states it with the
/// `default` it takes when nothing is configured.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CitedAnswer {
    pub item: String,
    pub answer: Option<String>,
    pub pixit: Option<String>,
    pub default: Option<String>,
    /// Each an anchor, `` `<path>` @ `<needle>` ``, of the pinned upstream, of the zenoh-pico
    /// submodule or of the pinned zenoh-c; the upstream citation gate resolves it.
    pub cites: Vec<String>,
    /// Why the cited sources show the answer.
    pub why: String,
}

/// The requirements and the two proformas.
#[derive(Debug, Clone)]
pub struct Suite {
    /// Each requirement file with the name it was read under.
    pub requirements: Vec<(String, RequirementFile)>,
    pub pics: PicsProforma,
    pub pixit: PixitProforma,
}

impl Suite {
    /// Reads a suite from the texts of its files; `requirement_files` pairs each file's name with
    /// its text. A text that is not of its format's shape is refused with the file's name.
    pub fn parse(
        requirement_files: &[(&str, &str)],
        pics: &str,
        pixit: &str,
    ) -> Result<Suite, String> {
        let mut requirements = Vec::new();
        for (name, text) in requirement_files {
            let file: RequirementFile = toml::from_str(text).map_err(|e| format!("{name}: {e}"))?;
            requirements.push(((*name).to_string(), file));
        }
        Ok(Suite {
            requirements,
            pics: toml::from_str(pics).map_err(|e| format!("pics.toml: {e}"))?,
            pixit: toml::from_str(pixit).map_err(|e| format!("pixit.toml: {e}"))?,
        })
    }

    /// The suite as committed in `conformance/suite/`.
    pub fn committed() -> Result<Suite, String> {
        Suite::parse(REQUIREMENT_FILES, PICS, PIXIT)
    }

    /// Every requirement of every file, in file order.
    pub fn all_requirements(&self) -> impl Iterator<Item = &Requirement> {
        self.requirements
            .iter()
            .flat_map(|(_, file)| file.requirements.iter())
    }

    /// The requirements a codec is written from: those about the form of a message. This is
    /// the whole of what an independent codec's author is handed.
    pub fn encoding_requirements(&self) -> impl Iterator<Item = &Requirement> {
        self.all_requirements()
            .filter(|r| r.aspect == Aspect::Encoding)
    }

    /// The PICS item of `id`.
    pub fn pics_item(&self, id: &str) -> Option<&PicsItem> {
        self.pics.items.iter().find(|item| item.id == id)
    }

    /// The PIXIT item of `id`.
    pub fn pixit_item(&self, id: &str) -> Option<&PixitItem> {
        self.pixit.items.iter().find(|item| item.id == id)
    }
}

impl AnswerFile {
    /// Reads an answer file from its text.
    pub fn parse(text: &str) -> Result<AnswerFile, String> {
        toml::from_str(text).map_err(|e| format!("answers: {e}"))
    }

    /// wz's answers as committed in `conformance/suite/answers/wz.toml`.
    pub fn committed_wz() -> Result<AnswerFile, String> {
        AnswerFile::parse(WZ_ANSWERS)
    }
}

impl CitedAnswers {
    /// Reads a cited answer file from its text; a text not of the format's shape is refused
    /// with `name`.
    pub fn parse(name: &str, text: &str) -> Result<CitedAnswers, String> {
        toml::from_str(text).map_err(|e| format!("{name}: {e}"))
    }

    /// The cited answers as committed, each with its path under `conformance/suite/`.
    pub fn committed() -> Result<Vec<(&'static str, CitedAnswers)>, String> {
        CITED_ANSWER_FILES
            .iter()
            .map(|(name, text)| Ok((*name, CitedAnswers::parse(name, text)?)))
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_committed_files_read() {
        let suite = Suite::committed().expect("the committed suite reads");
        assert_eq!(suite.requirements.len(), REQUIREMENT_FILES.len());
        assert!(suite.all_requirements().next().is_some());
        AnswerFile::committed_wz().expect("the committed answers read");
        let cited = CitedAnswers::committed().expect("the committed cited answers read");
        assert_eq!(cited.len(), CITED_ANSWER_FILES.len());
    }

    #[test]
    fn the_codec_input_is_the_encoding_requirements_only() {
        let suite = Suite::committed().unwrap();
        let ids: Vec<&str> = suite
            .encoding_requirements()
            .map(|r| r.id.as_str())
            .collect();
        assert!(ids.contains(&"B-ENC-1"), "{ids:?}");
        assert!(ids.contains(&"B-JOIN-1"), "{ids:?}");
        assert!(ids.contains(&"B-PUT-1"), "{ids:?}");
        assert!(ids.contains(&"B-TOAM-1"), "{ids:?}");
        assert!(
            !ids.contains(&"B-INIT-5"),
            "a procedure is not codec input: {ids:?}"
        );
    }

    #[test]
    fn a_value_item_admits_its_list_or_its_range() {
        let suite = Suite::committed().unwrap();
        let res = suite.pics_item("T-FSN-RES").unwrap();
        assert!(res.admits("32"));
        assert!(!res.admits("12"));
        let batch = suite.pics_item("T-BATCH-UNICAST").unwrap();
        assert!(batch.admits("1"));
        assert!(batch.admits("65535"));
        assert!(!batch.admits("0"));
        assert!(!batch.admits("65536"));
        assert!(!batch.admits("a lot"));
        let rejoined = suite.pics_item("T-FRAG-MAX").unwrap();
        assert!(
            rejoined.admits("18446744073709551615"),
            "no max is no upper bound"
        );
    }

    #[test]
    fn an_integer_of_the_environment_is_taken_up_to_the_item_s_max() {
        let suite = Suite::committed().unwrap();
        let item = |id: &str| {
            let mut items = suite.pixit.items.iter();
            items.find(|item| item.id == id).unwrap().clone()
        };
        let tolerance = item("X-TIMER-TOLERANCE-MS");
        assert_eq!(tolerance.takes("1000"), Ok(()));
        let refused = tolerance.takes("1001").unwrap_err();
        assert!(
            refused.contains("1001 is past the item's 1000"),
            "{refused}"
        );
        for answer in ["", "+5", "ten", "18446744073709551616"] {
            let refused = tolerance.takes(answer).unwrap_err();
            assert!(refused.contains("no unsigned integer"), "{refused}");
        }
        let unbounded = item("X-IUT-FRAG-MAX");
        assert_eq!(unbounded.takes("18446744073709551615"), Ok(()));
    }

    #[test]
    fn an_unknown_field_is_refused() {
        let text = PICS.replacen("question =", "questoin =", 1);
        assert_ne!(text, PICS);
        let err = Suite::parse(REQUIREMENT_FILES, &text, PIXIT).unwrap_err();
        assert!(err.starts_with("pics.toml:"), "{err}");
    }
}
