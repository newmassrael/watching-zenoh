// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What the upper testers can be asked, and which test case can run above which library for it.
//!
//! `upper-testers.toml` states what each upper tester answers to every request of the test
//! management protocol, and the tests that ask the programs hold them to it. [`Count`] joins those
//! rows to the purposes, the configurations and the answers to the PICS: a test purpose stands
//! above a library when the PICS selects it and the library's upper tester does every request the
//! purpose lists. It holds no table of its own, so what it says moves with those files. Its
//! `Display` is the count as text, which the example `upper_testers` prints.
//!
//! A purpose lists primitives and not their parameters, so a primitive counts as done when the
//! upper tester does it in one form; the forms the library has no place for are counted beside it.
//! The opening of the session is the exception: its form is the configuration's ([`openings`]).

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

use serde::Deserialize;

use crate::answer::RUST_API;
use crate::ats::{selection_of, AtsFile};
use crate::structure::{Configuration, End, LinkKind, Purpose, Role, Structure};
use crate::{
    answer, answer_cited, configured_by_default, resolve, AnswerFile, AnswerKind, Catalogue,
    CitedAnswers, PicsAnswer, PicsItem, Selection, Statement, Suite,
};

/// The format name and the one version of `upper-testers.toml` this module reads.
pub const UPPER_TESTERS_FORMAT: &str = "wz-conformance-upper-testers";
pub const UPPER_TESTERS_FORMAT_VERSION: u32 = 1;

/// The committed `conformance/suite/upper-testers.toml`.
pub const UPPER_TESTERS: &str = include_str!("../../../conformance/suite/upper-testers.toml");

/// The file of wz's answers, as a tester names it.
const WZ_ANSWERS_FILE: &str = "answers/wz.toml";

/// The primitive whose form a configuration decides.
const SESSION_OPEN: &str = "SESSION-OPEN";

/// The upper testers and what they answer.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct UpperTesterFile {
    pub format: String,
    pub format_version: u32,
    pub rows: Vec<Row>,
    #[serde(rename = "tester")]
    pub testers: Vec<UpperTester>,
}

/// One thing asked of an upper tester, and its answer.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Row {
    /// A name of the protocol, and after a space the form it is asked in.
    pub asks: String,
    /// The result and its reason, by the kind of library that answers so.
    pub said: BTreeMap<String, String>,
}

/// One upper tester: a program above one build of one library.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct UpperTester {
    pub id: String,
    /// The library it is above, in words.
    pub library: String,
    /// What it says of itself in its hello-reply.
    pub implementation: String,
    pub abi: Option<String>,
    /// The library's answers to the PICS, where the suite has them.
    pub answers: Option<AnswersOf>,
    /// Why it has none, where it has none: no purpose is judged above such a library.
    pub unanswered: Option<String>,
    /// The test fixture (`scripts/lib/fixtures.toml`) that builds the program, where it is written.
    pub fixture: Option<String>,
    /// The kinds of library it answers as, the first a row has deciding; none when the upper
    /// tester is not written.
    pub reads: Vec<String>,
}

/// An answer file, and the ABI whose rows of it are meant.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AnswersOf {
    pub file: String,
    pub abi: Option<String>,
}

impl Row {
    /// The name of the protocol the row asks for.
    fn name(&self) -> &str {
        self.asks.split(' ').next().unwrap_or_default()
    }

    /// The answer of `tester`.
    fn said_by(&self, tester: &UpperTester) -> Option<&str> {
        let said = tester.reads.iter().find_map(|kind| self.said.get(kind))?;
        Some(said)
    }
}

/// The result an answer starts with, and its reason.
fn result_and_reason(said: &str) -> (&str, Option<&str>) {
    match said.split_once(": ") {
        Some((result, reason)) => (result, Some(reason)),
        None => (said, None),
    }
}

/// What an upper tester makes of one request.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Ability<'a> {
    /// It is done. The forms the library has no place for, each with the reason.
    Does(Vec<(&'a str, &'a str)>),
    /// The library has no place for it, for this reason.
    Cannot(&'a str),
    /// No row has it done or refused by the library.
    NotBuilt,
}

impl UpperTesterFile {
    /// Reads the file from its text.
    pub fn parse(text: &str) -> Result<Self, String> {
        toml::from_str(text).map_err(|e| format!("upper-testers.toml: {e}"))
    }

    /// The file as committed.
    pub fn committed() -> Result<Self, String> {
        Self::parse(UPPER_TESTERS)
    }

    /// The upper tester of `id`.
    pub fn tester(&self, id: &str) -> Option<&UpperTester> {
        self.testers.iter().find(|tester| tester.id == id)
    }

    /// What `tester` is asked and answers, in the order of the rows.
    pub fn rows_of<'a>(&'a self, tester: &'a UpperTester) -> Vec<(&'a str, &'a str)> {
        let rows = self.rows.iter();
        rows.filter_map(|row| Some((row.asks.as_str(), row.said_by(tester)?)))
            .collect()
    }

    /// What `tester` makes of `asked`: a name of the protocol in any form, or one form of it.
    pub fn ability<'a>(&'a self, tester: &'a UpperTester, asked: &str) -> Ability<'a> {
        let mut done = false;
        let mut refused = Vec::new();
        for row in &self.rows {
            if row.asks != asked && row.name() != asked {
                continue;
            }
            match row.said_by(tester).map(result_and_reason) {
                Some(("Ok", _)) => done = true,
                Some(("Unsupported", why)) => refused.push((row.asks.as_str(), why.unwrap_or(""))),
                _ => {}
            }
        }
        match refused.first() {
            _ if done => Ability::Does(refused),
            Some((_, why)) => Ability::Cannot(why),
            None => Ability::NotBuilt,
        }
    }
}

/// The forms the session is opened in for `configuration`, one for each way a lower tester
/// component meets the implementation.
pub fn openings(configuration: &Configuration) -> Vec<String> {
    let mode = match configuration.iut {
        Role::Client => "client",
        Role::Peer => "peer",
        Role::Router => "router",
    };
    let mut out = Vec::new();
    for lower in &configuration.lower {
        let locator = match lower.end {
            End::Accepts | End::AcceptsNarrow => "connect-to",
            End::Dials | End::Group => "listen-on",
        };
        let link = match lower.link {
            LinkKind::Stream => "",
            LinkKind::Datagram => " datagram",
            LinkKind::Multicast => " group",
        };
        let form = format!("{SESSION_OPEN} {mode} {locator}{link}");
        if !out.contains(&form) {
            out.push(form);
        }
    }
    out
}

/// The PICS answers the suite has of the library of `tester`; none where it has none. A C library
/// is answered in its default build, and the crate of the Rust API in the build its upper tester
/// links, since a crate has none but its caller's.
///
/// Refused: an answer file the suite has not, and answers that do not answer the proforma.
pub fn pics_of(
    suite: &Suite,
    tester: &UpperTester,
) -> Result<Option<BTreeMap<String, PicsAnswer>>, String> {
    let Some(of) = &tester.answers else {
        return Ok(None);
    };
    if of.file == WZ_ANSWERS_FILE {
        let abi = of.abi.as_deref().unwrap_or_default();
        let catalogue = Catalogue::committed()?;
        let statement = if abi == RUST_API {
            Statement::of_rust_upper_tester(&catalogue)?
        } else {
            Statement::defaults(&catalogue, abi)
        };
        return answer(&suite.pics, &AnswerFile::committed_wz()?, &statement).map(Some);
    }
    let cited = CitedAnswers::committed()?;
    let (_, answers) = cited
        .iter()
        .find(|(file, _)| *file == of.file)
        .ok_or_else(|| format!("{}: {} is no answer file", tester.id, of.file))?;
    answer_cited(&suite.pics, answers).map(Some)
}

/// The number the library of the upper tester `tester` answers the PICS item `item` with, as a
/// session nobody configures has it: what a test of the library itself holds it to.
///
/// Refused: an upper tester the suite has not, a library it has no PICS answers of, and an item
/// whose answer is no number.
pub fn number_answered(tester: &str, item: &str) -> Result<u64, String> {
    let file = UpperTesterFile::committed()?;
    let of = file
        .tester(tester)
        .ok_or_else(|| format!("{tester} is no upper tester"))?;
    let suite = Suite::committed()?;
    let pics =
        pics_of(&suite, of)?.ok_or_else(|| format!("{tester}: its library has no PICS answers"))?;
    match resolve(&suite.pics, &pics, &configured_by_default()?)?.get(item) {
        Some(PicsAnswer::Value(value)) => value
            .parse()
            .map_err(|_| format!("{tester}: {item} is {value}, which is no number")),
        other => Err(format!("{tester}: {item} is answered {other:?}")),
    }
}

fn support(pics: &BTreeMap<String, PicsAnswer>) -> impl Fn(&str) -> Option<bool> + '_ {
    |item| match pics.get(item) {
        Some(PicsAnswer::Support(support)) => Some(*support),
        _ => None,
    }
}

/// Whether a library's PICS selects a test purpose.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Selected {
    /// It does.
    Yes,
    /// It does not, for the answers to these items.
    No(Vec<String>),
    /// The suite has no PICS answers of the library, so nothing selects it.
    Unanswered,
}

/// How a test purpose stands above one library: two answers, neither of which stands for the
/// other, nor for the purpose having a test case.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Standing<'a> {
    /// Whether the library's PICS selects it.
    pub pics: Selected,
    /// The requests it makes that the upper tester does not do.
    pub lacks: Vec<(String, Ability<'a>)>,
}

impl Standing<'_> {
    /// Whether the upper tester does all the purpose asks.
    pub fn does(&self) -> bool {
        self.lacks.is_empty()
    }
}

/// How one test purpose stands above every library.
#[derive(Debug, Clone)]
pub struct PurposeRow<'a> {
    pub purpose: &'a Purpose,
    /// Whether the abstract test suite has its test case.
    pub has_case: bool,
    /// One for each upper tester, in the file's order.
    pub standings: Vec<Standing<'a>>,
}

impl PurposeRow<'_> {
    /// Whether it runs above the library of the upper tester numbered `at`: the PICS selects it,
    /// the upper tester does what it asks, and it has a test case.
    pub fn runs(&self, at: usize) -> bool {
        let standing = &self.standings[at];
        self.has_case && standing.pics == Selected::Yes && standing.does()
    }
}

/// The upper testers counted against the suite.
#[derive(Debug, Clone)]
pub struct Count {
    structure: Structure,
    ats: AtsFile,
    file: UpperTesterFile,
    /// Each upper tester's PICS, in the file's order.
    pics: Vec<Option<BTreeMap<String, PicsAnswer>>>,
    /// The PICS items answered with a value.
    values: Vec<PicsItem>,
    /// The value each PIXIT item has where nothing is configured.
    defaults: BTreeMap<String, String>,
}

/// A request no upper tester of these libraries does yet, and the purposes it holds back.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Owed {
    pub asked: String,
    pub purposes: BTreeSet<String>,
    pub testers: BTreeSet<String>,
}

impl Count {
    /// The count of a suite read from its files.
    pub fn new(
        suite: &Suite,
        structure: Structure,
        ats: AtsFile,
        file: UpperTesterFile,
    ) -> Result<Self, String> {
        let pics = file.testers.iter().map(|tester| pics_of(suite, tester));
        Ok(Self {
            pics: pics.collect::<Result<_, _>>()?,
            values: suite
                .pics
                .items
                .iter()
                .filter(|item| item.answer == AnswerKind::Value)
                .cloned()
                .collect(),
            defaults: configured_by_default()?,
            structure,
            ats,
            file,
        })
    }

    /// The count of the committed files.
    pub fn committed() -> Result<Self, String> {
        Self::new(
            &Suite::committed()?,
            Structure::committed()?,
            AtsFile::committed()?,
            UpperTesterFile::committed()?,
        )
    }

    /// Everything the suite can ask: each opening a configuration needs, each other primitive,
    /// and each compound procedure.
    pub fn asked(&self) -> Vec<String> {
        let mut out: Vec<String> = Vec::new();
        for configuration in &self.structure.configurations.configurations {
            for form in openings(configuration) {
                if !out.contains(&form) {
                    out.push(form);
                }
            }
        }
        let primitives = self.structure.asp.primitives.iter().map(|p| &p.id);
        out.extend(primitives.filter(|id| *id != SESSION_OPEN).cloned());
        out.extend(self.structure.tmp.procedures.iter().map(|p| p.name.clone()));
        out
    }

    fn configuration_of(&self, purpose: &Purpose) -> Result<&Configuration, String> {
        let configurations = &self.structure.configurations.configurations;
        let mut configurations = configurations.iter();
        let id = &purpose.configuration;
        configurations
            .find(|configuration| configuration.id == *id)
            .ok_or_else(|| format!("{}: runs in {id}, which is no configuration", purpose.id))
    }

    /// What `purpose` asks of an upper tester.
    fn asked_by(&self, purpose: &Purpose) -> Result<Vec<String>, String> {
        let mut out = Vec::new();
        for primitive in &purpose.primitives {
            if primitive == SESSION_OPEN {
                out.extend(openings(self.configuration_of(purpose)?));
            } else {
                out.push(primitive.clone());
            }
        }
        Ok(out)
    }

    /// How `purpose` stands above the library of the upper tester numbered `at`.
    fn standing(&self, purpose: &Purpose, at: usize) -> Result<Standing<'_>, String> {
        let pics = match &self.pics[at] {
            None => Selected::Unanswered,
            Some(pics) => {
                let selection = selection_of(self.configuration_of(purpose)?, purpose)?;
                let unmet = selection.iter().flat_map(|s| s.unmet(&support(pics)));
                let unmet: Vec<String> = unmet.map(str::to_string).collect();
                if unmet.is_empty() {
                    Selected::Yes
                } else {
                    Selected::No(unmet)
                }
            }
        };
        let tester = &self.file.testers[at];
        let mut lacks = Vec::new();
        for asked in self.asked_by(purpose)? {
            match self.file.ability(tester, &asked) {
                Ability::Does(_) => {}
                ability => lacks.push((asked, ability)),
            }
        }
        Ok(Standing { pics, lacks })
    }

    /// How every purpose stands above every library, in the files' order.
    pub fn standings(&self) -> Result<Vec<PurposeRow<'_>>, String> {
        let mut out = Vec::new();
        for (_, file) in &self.structure.purposes {
            for purpose in &file.purposes {
                let standings = (0..self.file.testers.len()).map(|at| self.standing(purpose, at));
                out.push(PurposeRow {
                    purpose,
                    has_case: self.ats.realises(&file.part, &purpose.id),
                    standings: standings.collect::<Result<_, _>>()?,
                });
            }
        }
        Ok(out)
    }

    /// The requests no upper tester builds yet that hold back a purpose the PICS does not leave
    /// out, the one that holds back most first.
    pub fn owed(&self) -> Result<Vec<Owed>, String> {
        let mut out: Vec<Owed> = Vec::new();
        for row in self.standings()? {
            for (tester, standing) in self.file.testers.iter().zip(row.standings) {
                if matches!(standing.pics, Selected::No(_)) {
                    continue;
                }
                for (asked, ability) in standing.lacks {
                    if ability != Ability::NotBuilt {
                        continue;
                    }
                    let at = out.iter().position(|owed| owed.asked == asked);
                    let at = at.unwrap_or_else(|| {
                        out.push(Owed {
                            asked,
                            purposes: BTreeSet::new(),
                            testers: BTreeSet::new(),
                        });
                        out.len() - 1
                    });
                    out[at].purposes.insert(row.purpose.id.clone());
                    out[at].testers.insert(tester.id.clone());
                }
            }
        }
        out.sort_by_key(|owed| std::cmp::Reverse(owed.purposes.len()));
        Ok(out)
    }

    /// The value the library of the upper tester numbered `at` answers `item` with, and for one it
    /// is configured with the PIXIT item that states it.
    fn value(&self, item: &PicsItem, at: usize) -> String {
        let answers = self.pics[at].as_ref();
        match answers.and_then(|pics| pics.get(&item.id)) {
            Some(PicsAnswer::Value(value)) => value.clone(),
            Some(PicsAnswer::Configured(pixit)) => match self.defaults.get(pixit) {
                Some(value) => format!("{value} ({pixit})"),
                None => pixit.clone(),
            },
            _ => "unanswered".to_owned(),
        }
    }

    /// The values the PICS answers give, each with what holds it: the messages that state it, what
    /// the implementations do that shows it, or nothing but the source it was read from.
    fn values(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        writeln!(
            f,
            "A value beside a PIXIT item is the one of a session nobody configures; that item states \
             it for one environment, whose test link may lower the batch size of an Init.\n"
        )?;
        self.head(f, "PICS value | held to")?;
        for item in &self.values {
            let held = match (item.stated_in.as_slice(), &item.shown_by) {
                ([], Some(shown_by)) => match &item.shown_of {
                    Some(one) => format!("of {one}, {shown_by}; of the others, the source"),
                    None => shown_by.clone(),
                },
                ([], None) => "nothing sent: read from the source".to_owned(),
                (messages, _) => messages.join(", "),
            };
            write!(f, "| {} | {held} |", item.id)?;
            for at in 0..self.file.testers.len() {
                write!(f, " {} |", self.value(item, at))?;
            }
            writeln!(f)?;
        }
        Ok(())
    }

    fn head(&self, f: &mut fmt::Formatter<'_>, first: &str) -> fmt::Result {
        write!(f, "| {first} |")?;
        for tester in &self.file.testers {
            write!(f, " {} |", tester.id)?;
        }
        let columns = first.split('|').count() + self.file.testers.len();
        writeln!(f, "\n|{}", "---|".repeat(columns))
    }
}

impl fmt::Display for Ability<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Ability::Does(refused) => {
                write!(f, "does")?;
                refused
                    .iter()
                    .try_for_each(|(form, why)| write!(f, "; not `{form}` ({why})"))
            }
            Ability::Cannot(why) => write!(f, "cannot: {why}"),
            Ability::NotBuilt => write!(f, "NOT BUILT"),
        }
    }
}

impl fmt::Display for Selected {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Selected::Yes => write!(f, "yes"),
            Selected::No(items) => write!(f, "no: {}", items.join(", ")),
            Selected::Unanswered => write!(f, "unanswered"),
        }
    }
}

impl fmt::Display for Standing<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} / ", self.pics)?;
        if self.does() {
            return write!(f, "yes");
        }
        let each = self.lacks.iter().map(|(asked, ability)| match ability {
            Ability::NotBuilt => format!("`{asked}`"),
            other => format!("`{asked}` ({other})"),
        });
        write!(f, "LACKS {}", each.collect::<Vec<_>>().join(", "))
    }
}

impl fmt::Display for Count {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.head(f, "asked")?;
        for asked in self.asked() {
            write!(f, "| {asked} |")?;
            for tester in &self.file.testers {
                write!(f, " {} |", self.file.ability(tester, &asked))?;
            }
            writeln!(f)?;
        }
        writeln!(f)?;
        // A file whose purposes do not hold together is refused by `check_structure`.
        let rows = self.standings().map_err(|_| fmt::Error)?;
        writeln!(
            f,
            "Each cell: the PICS selects it / the upper tester does it.\n"
        )?;
        self.head(f, "purpose | test case")?;
        for row in &rows {
            let case = if row.has_case { "yes" } else { "NONE" };
            write!(f, "| {} | {case} |", row.purpose.id)?;
            for standing in &row.standings {
                write!(f, " {standing} |")?;
            }
            writeln!(f)?;
        }
        let of =
            |holds: &dyn Fn(&PurposeRow<'_>) -> bool| rows.iter().filter(|row| holds(row)).count();
        writeln!(
            f,
            "\n| of {} purposes | selected | done | have a test case | all three |\n|---|---|---|---|---|",
            rows.len()
        )?;
        for (at, tester) in self.file.testers.iter().enumerate() {
            writeln!(
                f,
                "| {} | {} | {} | {} | {} |",
                tester.id,
                of(&|row| row.standings[at].pics == Selected::Yes),
                of(&|row| row.standings[at].does()),
                of(&|row| row.has_case),
                of(&|row| row.runs(at)),
            )?;
        }
        for tester in &self.file.testers {
            if let Some(why) = &tester.unanswered {
                writeln!(f, "\n{} has no PICS answers: {why}", tester.id)?;
            }
        }
        writeln!(f)?;
        self.values(f)?;
        writeln!(f, "\n| not built | purposes | testers |\n|---|---|---|")?;
        for owed in self.owed().map_err(|_| fmt::Error)? {
            let join = |names: &BTreeSet<String>| {
                let names: Vec<&str> = names.iter().map(String::as_str).collect();
                names.join(", ")
            };
            writeln!(
                f,
                "| {} | {}: {} | {} |",
                owed.asked,
                owed.purposes.len(),
                join(&owed.purposes),
                join(&owed.testers)
            )?;
        }
        Ok(())
    }
}

/// A name of the protocol in the words of an answer: `invalid-argument` is `InvalidArgument`.
fn worded(name: &str) -> String {
    let words = name.split('-').map(|word| {
        let mut letters = word.chars();
        let first = letters.next().map(|c| c.to_ascii_uppercase());
        first.into_iter().chain(letters).collect::<String>()
    });
    words.collect()
}

/// Every violation of the upper testers' file: a row asks for a name of the protocol, once, and
/// says a result of it, a refusal of the library with its reason; what a tester reads some row
/// says, and what a row says some tester reads; a tester that is written names a fixture of its own
/// and one that is not names none; a tester has PICS answers or says why its library has none;
/// every library the suite has PICS answers of has a tester; what a PICS item is `shown_of` is an
/// implementation some tester is above; and no upper tester refuses, as what its library has no
/// place for, a request the PICS answers say the library has.
pub fn check_upper_testers(
    suite: &Suite,
    structure: &Structure,
    file: &UpperTesterFile,
) -> Result<Vec<String>, String> {
    let mut out = Vec::new();
    if file.format != UPPER_TESTERS_FORMAT || file.format_version != UPPER_TESTERS_FORMAT_VERSION {
        out.push(format!(
            "format {} version {}, not {UPPER_TESTERS_FORMAT} version \
             {UPPER_TESTERS_FORMAT_VERSION}",
            file.format, file.format_version
        ));
    }
    let primitives = structure.asp.primitives.iter().map(|p| p.id.as_str());
    let procedures = structure.tmp.procedures.iter().map(|p| p.name.as_str());
    let names: BTreeSet<&str> = primitives.chain(procedures).chain(["reset"]).collect();
    let results: BTreeSet<String> = structure
        .tmp
        .results
        .iter()
        .map(|result| worded(&result.name))
        .collect();
    let read: BTreeSet<&str> = file
        .testers
        .iter()
        .flat_map(|tester| tester.reads.iter().map(String::as_str))
        .collect();
    let mut asked = BTreeSet::new();
    let mut kinds = BTreeSet::new();
    for row in &file.rows {
        let at = &row.asks;
        if !names.contains(row.name()) {
            out.push(format!("{at}: asks for no name of the protocol"));
        }
        if !asked.insert(at.as_str()) {
            out.push(format!("{at}: is asked by two rows"));
        }
        for (kind, said) in &row.said {
            kinds.insert(kind.as_str());
            let (result, reason) = result_and_reason(said);
            if !results.contains(result) {
                out.push(format!("{at}: {result} is no result of the protocol"));
            }
            if result == "Unsupported" && reason.is_none_or(|reason| reason.trim().is_empty()) {
                out.push(format!("{at}: {kind} is unsupported for no reason"));
            }
        }
    }
    for kind in kinds.difference(&read) {
        out.push(format!("{kind}: no tester reads what the rows say of it"));
    }
    for kind in read.difference(&kinds) {
        out.push(format!("{kind}: a tester reads it, and no row says it"));
    }
    let mut ids = BTreeSet::new();
    let mut fixtures = BTreeSet::new();
    for tester in &file.testers {
        let id = &tester.id;
        if !ids.insert(id.as_str()) {
            out.push(format!("{id}: names two testers"));
        }
        match &tester.fixture {
            Some(_) if tester.reads.is_empty() => {
                out.push(format!("{id}: names a fixture, and it is not written"));
            }
            Some(fixture) if !fixtures.insert(fixture.as_str()) => {
                out.push(format!("{id}: {fixture} builds another tester"));
            }
            None if !tester.reads.is_empty() => {
                out.push(format!("{id}: names no fixture that builds it"));
            }
            _ => {}
        }
        let why = tester.unanswered.as_deref().map(str::trim);
        match (&tester.answers, why) {
            (Some(_), None) => {}
            (None, Some(why)) if !why.is_empty() => {}
            (None, _) => out.push(format!("{id}: has no PICS answers for no reason")),
            (Some(_), Some(_)) => {
                out.push(format!("{id}: has PICS answers, and a reason to have none"));
            }
        }
    }
    for item in &suite.pics.items {
        let Some(one) = &item.shown_of else {
            continue;
        };
        if !file.testers.iter().any(|t| t.implementation == *one) {
            out.push(format!(
                "{}: is shown of {one}, which no tester is above",
                item.id
            ));
        }
    }
    let wz = AnswerFile::committed_wz()?;
    let of_wz = wz.answers.iter().map(|row| AnswersOf {
        file: WZ_ANSWERS_FILE.to_string(),
        abi: Some(row.abi.clone()),
    });
    let cited = CitedAnswers::committed()?;
    let of_cited = cited.iter().map(|(name, _)| AnswersOf {
        file: (*name).to_string(),
        abi: None,
    });
    let mut unnamed: Vec<AnswersOf> = Vec::new();
    for answers in of_wz.chain(of_cited) {
        let named = file
            .testers
            .iter()
            .any(|tester| tester.answers.as_ref() == Some(&answers));
        if !named && !unnamed.contains(&answers) {
            unnamed.push(answers);
        }
    }
    out.extend(unnamed.iter().map(|answers| {
        let abi = answers.abi.as_deref().unwrap_or("");
        format!("{} {abi}: is the answers of no tester", answers.file)
    }));
    for tester in &file.testers {
        let Some(pics) = pics_of(suite, tester)? else {
            continue;
        };
        let selects = |text: &str| {
            Selection::parse(text).map(|selection| selection.holds(&support(&pics)) == Some(true))
        };
        let mut has = Vec::new();
        for configuration in &structure.configurations.configurations {
            if configuration
                .selection
                .as_deref()
                .map_or(Ok(true), selects)?
            {
                has.extend(openings(configuration));
            }
        }
        for primitive in &structure.asp.primitives {
            if let Some(selection) = &primitive.selection {
                if selects(selection)? {
                    has.push(primitive.id.clone());
                }
            }
        }
        for asked in has {
            if let Ability::Cannot(why) = file.ability(tester, &asked) {
                out.push(format!(
                    "{}: {asked} is refused ({why}), and the library's PICS answers say it has it",
                    tester.id
                ));
            }
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn violations(text: &str) -> Vec<String> {
        let suite = Suite::committed().unwrap();
        let structure = Structure::committed().unwrap();
        let file = UpperTesterFile::parse(text).expect("the file reads");
        check_upper_testers(&suite, &structure, &file).unwrap()
    }

    fn edited(from: &str, to: &str) -> String {
        assert!(UPPER_TESTERS.contains(from), "{from:?} is in the file");
        UPPER_TESTERS.replacen(from, to, 1)
    }

    /// The file with the upper tester of wz's zenoh-c library not written.
    fn with_one_unwritten() -> String {
        let fixture = r#"fixture = "upper-tester-wz-zenoh-c""#;
        let reads = r#"reads = ["zenoh-c", "c-api", "every"]"#;
        edited(&format!("{fixture}\n{reads}"), "reads = []")
    }

    /// The one violation of the file with `from` made `to`.
    fn refused(from: &str, to: &str, needle: &str) {
        let found = violations(&edited(from, to));
        assert!(found.iter().any(|v| v.contains(needle)), "{found:#?}");
    }

    fn count_of(text: &str) -> Count {
        Count::new(
            &Suite::committed().unwrap(),
            Structure::committed().unwrap(),
            AtsFile::committed().unwrap(),
            UpperTesterFile::parse(text).unwrap(),
        )
        .unwrap()
    }

    fn standing_of<'a>(count: &'a Count, purpose: &str, tester: &str) -> Standing<'a> {
        let testers = &count.file.testers;
        let at = testers.iter().position(|t| t.id == tester).unwrap();
        let mut rows = count.standings().unwrap().into_iter();
        let mut row = rows.find(|row| row.purpose.id == purpose).unwrap();
        row.standings.remove(at)
    }

    /// How a purpose stands above an upper tester that does all it asks.
    fn stands(pics: Selected) -> Standing<'static> {
        Standing {
            pics,
            lacks: Vec::new(),
        }
    }

    #[test]
    fn the_committed_file_holds() {
        let found = violations(UPPER_TESTERS);
        assert!(found.is_empty(), "{found:#?}");
        println!("{}", Count::committed().unwrap());
    }

    #[test]
    fn a_row_asks_and_says_in_the_words_of_the_protocol() {
        let zid = r#"{ asks = "SESSION-ZID", said = { every = "Ok" } }"#;
        for (to, needle) in [
            (
                r#"{ asks = "SESSION-ID", said = { every = "Ok" } }"#,
                "asks for no name of the protocol",
            ),
            (
                r#"{ asks = "SESSION-CLOSE", said = { every = "Ok" } }"#,
                "is asked by two rows",
            ),
            (
                r#"{ asks = "SESSION-ZID", said = { every = "Done" } }"#,
                "Done is no result of the protocol",
            ),
            (
                r#"{ asks = "SESSION-ZID", said = { every = "Unsupported" } }"#,
                "every is unsupported for no reason",
            ),
            (
                r#"{ asks = "SESSION-ZID", said = { nobody = "Ok" } }"#,
                "nobody: no tester reads what the rows say of it",
            ),
        ] {
            refused(zid, to, needle);
        }
        refused(
            r#"format_version = 1"#,
            r#"format_version = 2"#,
            "version 2, not wz-conformance-upper-testers version 1",
        );
    }

    #[test]
    fn a_tester_is_named_once_and_reads_what_is_said() {
        refused(r#"id = "wz-pico""#, r#"id = "zenoh""#, "names two testers");
        refused(
            r#"reads = ["rust", "every"]"#,
            r#"reads = ["rust", "other", "every"]"#,
            "other: a tester reads it, and no row says it",
        );
    }

    #[test]
    fn a_tester_that_is_written_names_a_fixture_of_its_own() {
        let fixture = r#"fixture = "upper-tester-wz-pico""#;
        refused(fixture, "", "wz-pico: names no fixture that builds it");
        refused(
            fixture,
            r#"fixture = "upper-tester-zenoh""#,
            "wz-pico: upper-tester-zenoh builds another tester",
        );
        refused(
            r#"reads = ["zenoh-c", "c-api", "every"]"#,
            "reads = []",
            "zenoh-c: names a fixture, and it is not written",
        );
        assert!(violations(&with_one_unwritten()).is_empty());
    }

    #[test]
    fn a_tester_has_pics_answers_or_says_why_it_has_none() {
        let answers = r#"answers = { file = "answers/zenoh-c.toml" }"#;
        let none = "zenoh-c: has no PICS answers for no reason";
        refused(answers, "", none);
        refused(answers, r#"unanswered = " ""#, none);
        refused(
            answers,
            &format!("{answers}\nunanswered = \"none is read\""),
            "zenoh-c: has PICS answers, and a reason to have none",
        );
        let found = violations(&edited(answers, r#"unanswered = "none is read""#));
        assert_eq!(
            found,
            ["answers/zenoh-c.toml : is the answers of no tester"]
        );
    }

    /// The answers of zenoh-pico are cited of its default build. Each build of it that has them, a
    /// header arm of `scripts/lib/pico_header_arms.toml` by the tail of its tester's id, sets no
    /// CMake variable an answer cites; the build of zenoh-pico's own tests sets three.
    #[test]
    fn a_build_of_zenoh_pico_answers_as_the_default_build_when_it_moves_nothing_cited() {
        let arms = wz_codegen_build::data("scripts/lib/pico_header_arms.toml");
        let arms = std::fs::read_to_string(arms).unwrap();
        let arms: BTreeMap<String, String> = toml::from_str(&arms).unwrap();
        let cited = CitedAnswers::committed().unwrap();
        let pico = "answers/zenoh-pico.toml";
        let (_, cited) = cited.iter().find(|(file, _)| *file == pico).unwrap();
        let moved = |arm: &str| -> Vec<String> {
            let head = format!("arm {arm} ");
            let set: Vec<String> = arms
                .keys()
                .filter_map(|key| key.strip_prefix(&head))
                .map(|variable| format!("`set({variable} "))
                .collect();
            assert!(!set.is_empty(), "{arm} is a header arm");
            let moves = |cite: &String| set.iter().any(|set| cite.contains(set.as_str()));
            let rows = cited.answers.iter();
            let rows = rows.filter(|row| row.cites.iter().any(moves));
            rows.map(|row| row.item.clone()).collect()
        };
        let none: [&str; 0] = [];
        let file = UpperTesterFile::committed().unwrap();
        let answered = |tester: &&UpperTester| {
            let answers = tester.answers.as_ref();
            answers.is_some_and(|of| of.file == pico)
        };
        let arms_of = file.testers.iter().filter(answered).map(|tester| {
            let arm = tester.id.strip_prefix("zenoh-pico").unwrap();
            arm.strip_prefix('-').unwrap_or("default")
        });
        let arms_of: Vec<&str> = arms_of.collect();
        assert_eq!(arms_of, ["default", "reference"]);
        for arm in arms_of {
            assert_eq!(moved(arm), none, "{arm}");
        }
        assert_eq!(
            moved("integration"),
            ["T-BATCH-UNICAST", "T-BATCH-MCAST", "T-FRAG-MAX"]
        );
    }

    #[test]
    fn a_library_with_pics_answers_has_a_tester() {
        refused(
            r#"answers = { file = "answers/zenoh.toml" }"#,
            "",
            "answers/zenoh.toml : is the answers of no tester",
        );
        refused(
            r#"answers = { file = "answers/wz.toml", abi = "c" }"#,
            r#"answers = { file = "answers/wz.toml", abi = "pico" }"#,
            "answers/wz.toml c: is the answers of no tester",
        );
    }

    #[test]
    fn an_answer_file_the_suite_has_not_is_refused() {
        let text = edited("answers/zenoh.toml", "answers/other.toml");
        let file = UpperTesterFile::parse(&text).unwrap();
        let why = pics_of(&Suite::committed().unwrap(), file.tester("zenoh").unwrap());
        assert_eq!(
            why.unwrap_err(),
            "zenoh: answers/other.toml is no answer file"
        );
    }

    #[test]
    fn a_refusal_the_pics_answers_contradict_is_refused() {
        let no = "Unsupported: none";
        refused(
            r#"{ asks = "TOKEN-DECLARE", said = { every = "Ok" } }"#,
            &format!(r#"{{ asks = "TOKEN-DECLARE", said = {{ every = "{no}" }} }}"#),
            "TOKEN-DECLARE is refused (none), and the library's PICS answers say it has it",
        );
        refused(
            r#""SESSION-OPEN router listen-on", said = { every = "Ok""#,
            &format!(r#""SESSION-OPEN router listen-on", said = {{ every = "{no}""#),
            "zenoh: SESSION-OPEN router listen-on is refused (none)",
        );
    }

    #[test]
    fn a_tester_answers_as_the_first_kind_it_reads_that_a_row_has() {
        let file = UpperTesterFile::parse(&with_one_unwritten()).unwrap();
        let said = |tester, asks| {
            let tester = file.tester(tester).unwrap();
            let rows = file.rows_of(tester);
            rows.into_iter().find(|(a, _)| *a == asks).map(|(_, s)| s)
        };
        let locality = "SUBSCRIBER-DECLARE locality";
        let none = "Unsupported: locality: this build has no local subscriber";
        assert_eq!(said("zenoh-pico", locality), Some(none));
        assert_eq!(said("wz-pico", locality), Some(none));
        assert_eq!(said("zenoh-pico-integration", locality), Some("Ok"));
        assert_eq!(said("zenoh", locality), Some("Ok"));
        assert_eq!(said("wz-zenoh-c", locality), None);
    }

    #[test]
    fn a_request_is_done_refused_by_the_library_or_not_built() {
        let file = UpperTesterFile::parse(&with_one_unwritten()).unwrap();
        let of = |tester, asked| file.ability(file.tester(tester).unwrap(), asked);
        assert_eq!(of("zenoh", "SESSION-ZID"), Ability::Does(vec![]));
        assert_eq!(
            of("zenoh-pico-integration", "PUBLISHER-DELETE"),
            Ability::Does(vec![(
                "PUBLISHER-DELETE attachment",
                "attachment: the C API deletes with none"
            )])
        );
        assert_eq!(
            of("wz-pico", "SESSION-OPEN router listen-on"),
            Ability::Cannot("the pico API opens no router")
        );
        assert_eq!(of("wz-zenoh-c", "SESSION-ZID"), Ability::NotBuilt);
        assert_eq!(
            of("zenoh", "SESSION-OPEN peer"),
            Ability::NotBuilt,
            "a form is asked whole"
        );
    }

    #[test]
    fn a_configuration_decides_how_the_session_is_opened() {
        let structure = Structure::committed().unwrap();
        let configurations = &structure.configurations.configurations;
        let forms: Vec<_> = configurations
            .iter()
            .map(|c| (c.id.as_str(), openings(c)))
            .collect();
        let one = |form: &str| vec![format!("SESSION-OPEN {form}")];
        assert_eq!(
            forms,
            [
                ("CF-UC-IUT-DIALS", one("client connect-to")),
                ("CF-UC-IUT-DIALS-NARROW", one("client connect-to")),
                ("CF-UC-LT-DIALS", one("peer listen-on")),
                ("CF-UC-TWO-DIAL", one("peer listen-on")),
                ("CF-UC-FOUR-DIAL", one("peer listen-on")),
                ("CF-UC-DGRAM", one("client connect-to datagram")),
                ("CF-MC-GROUP", one("peer listen-on group")),
                ("CF-ROUTER-ONE", one("router listen-on")),
                ("CF-ROUTER-TWO", one("router listen-on")),
                ("CF-ROUTER-THREE", one("router listen-on")),
            ]
        );
    }

    #[test]
    fn a_purpose_stands_by_the_pics_and_by_what_the_upper_tester_does() {
        let count = Count::committed().unwrap();
        assert_eq!(
            standing_of(&count, "TP-REQ-1", "zenoh"),
            stands(Selected::Yes)
        );
        assert_eq!(
            standing_of(&count, "TP-ROUTE-1", "zenoh-pico").pics,
            Selected::No(vec!["T-ROLE-ROUTER".into()])
        );
        assert_eq!(
            standing_of(&count, "TP-REQ-1", "zenoh-pico-integration"),
            stands(Selected::Unanswered)
        );
        for tester in ["wz-zenoh", "zenoh-c", "wz-zenoh-c"] {
            for purpose in ["TP-REQ-1", "TP-ROUTE-1"] {
                let stood = standing_of(&count, purpose, tester);
                assert_eq!(stood, stands(Selected::Yes), "{tester} {purpose}");
            }
        }
        let group = r#"    { asks = "SESSION-OPEN peer listen-on group", said = { every = "Ok" } },
"#;
        let alone = count_of(&edited(group, ""));
        let opening = (
            "SESSION-OPEN peer listen-on group".into(),
            Ability::NotBuilt,
        );
        let lacks = Standing {
            pics: Selected::Yes,
            lacks: vec![opening],
        };
        for tester in ["zenoh", "wz-zenoh", "zenoh-pico"] {
            let joins = standing_of(&count, "TP-JOIN-1", tester);
            assert_eq!(joins, stands(Selected::Yes), "{tester}");
            assert_eq!(standing_of(&alone, "TP-JOIN-1", tester), lacks, "{tester}");
        }
        let mute = count_of(&edited(
            r#"    { asks = "GET target consolidation query-timeout payload", said = { every = "Ok" } },
"#,
            "",
        ));
        let lacks = Standing {
            pics: Selected::Yes,
            lacks: vec![("GET".into(), Ability::NotBuilt)],
        };
        for tester in ["zenoh", "wz-zenoh", "zenoh-pico"] {
            assert_eq!(standing_of(&mute, "TP-REQ-2", tester), lacks);
        }
        assert_eq!(
            standing_of(&mute, "TP-REQ-1", "zenoh"),
            stands(Selected::Yes)
        );
        assert_eq!(
            lacks.to_string(),
            "yes / LACKS `GET`",
            "what is not built is named alone"
        );
    }

    #[test]
    fn a_purpose_runs_when_the_pics_the_upper_tester_and_a_test_case_all_say_so() {
        let mut count = count_of(&with_one_unwritten());
        count.ats.parts.clear();
        count.ats.purposes = ["TP-OPEN-1", "TP-ROUTE-1", "TP-JOIN-1"]
            .map(String::from)
            .to_vec();
        let runs = |count: &Count, tester: &str| -> Vec<String> {
            let testers = &count.file.testers;
            let at = testers.iter().position(|t| t.id == tester).unwrap();
            let rows = count.standings().unwrap();
            let rows = rows.iter().filter(|row| row.runs(at));
            rows.map(|row| row.purpose.id.clone()).collect()
        };
        assert_eq!(runs(&count, "zenoh-pico"), ["TP-OPEN-1", "TP-JOIN-1"]);
        assert_eq!(
            runs(&count, "wz-zenoh"),
            ["TP-OPEN-1", "TP-JOIN-1", "TP-ROUTE-1"]
        );
        let none: [&str; 0] = [];
        assert_eq!(
            runs(&count, "zenoh-pico-reference"),
            runs(&count, "zenoh-pico")
        );
        assert_eq!(runs(&count, "zenoh-pico-integration"), none);
        assert_eq!(runs(&count, "wz-zenoh-c"), none);
        let printed = count.to_string();
        let row = |id: &str| {
            let head = format!("| {id} | ");
            printed
                .lines()
                .filter_map(move |line| line.strip_prefix(&head))
        };
        assert!(row("TP-OPEN-1").any(|rest| rest.starts_with("yes |")));
        assert!(row("TP-REQ-1").any(|rest| rest.starts_with("NONE |")));
        assert!(
            row("zenoh-pico").any(|rest| rest.ends_with("| 3 | 2 |")),
            "{printed}"
        );
        let sent = "Open, Join | 10000 (X-IUT-LEASE) | 10000 (X-IUT-LEASE) | 10000 | 10000 |";
        assert!(
            row("T-LEASE").any(|rest| rest.starts_with(&format!("{sent} unanswered |"))),
            "{printed}"
        );
        let of_one = |rest: &str| {
            rest.starts_with("of wz, ")
                && rest.contains("; of the others, the source | 4 (X-IUT-KA-PER-LEASE) |")
        };
        assert!(row("T-KA-PER-LEASE").any(of_one), "{printed}");
        let shown = |rest: &str| {
            rest.starts_with("a message of that length delivered")
                && rest.contains(" | 1073741824 (X-IUT-FRAG-MAX) | ")
                && rest.contains(" | 4096 | ")
        };
        assert!(row("T-FRAG-MAX").any(shown), "{printed}");
        let why = "zenoh-pico-integration has no PICS answers: ";
        assert!(printed.lines().any(|line| line.starts_with(why)));
        count.ats.purposes.clear();
        assert_eq!(runs(&count, "wz-zenoh"), none);
    }

    #[test]
    fn a_value_nothing_sent_holds_is_said_to_be_read_from_the_source() {
        let mut suite = Suite::committed().unwrap();
        let items = suite.pics.items.iter_mut();
        for item in items.filter(|item| item.id == "T-KA-PER-LEASE") {
            (item.shown_by, item.shown_of) = (None, None);
        }
        let count = Count::new(
            &suite,
            Structure::committed().unwrap(),
            AtsFile::committed().unwrap(),
            UpperTesterFile::committed().unwrap(),
        )
        .unwrap();
        let read = "| T-KA-PER-LEASE | nothing sent: read from the source | 4 (";
        let printed = count.to_string();
        assert!(
            printed.lines().any(|line| line.starts_with(read)),
            "{printed}"
        );
    }

    #[test]
    fn what_a_value_is_shown_of_is_above_a_tester() {
        let mut suite = Suite::committed().unwrap();
        let shown = |suite: &Suite| {
            let structure = Structure::committed().unwrap();
            let file = UpperTesterFile::committed().unwrap();
            check_upper_testers(suite, &structure, &file).unwrap()
        };
        assert_eq!(shown(&suite), [""; 0]);
        let items = &mut suite.pics.items;
        let item = items.iter_mut().find(|item| item.shown_of.is_some());
        let item = item.expect("an item shown of one implementation");
        item.shown_of = Some("wzz".to_string());
        let owed = format!("{}: is shown of wzz, which no tester is above", item.id);
        assert_eq!(shown(&suite), [owed]);
    }

    #[test]
    fn a_library_answers_an_item_with_a_number() {
        for (tester, per_lease) in [
            ("wz-pico", 3),
            ("zenoh-pico", 3),
            ("wz-zenoh-c", 4),
            ("wz-zenoh", 4),
            ("zenoh", 4),
        ] {
            assert_eq!(number_answered(tester, "T-KA-PER-LEASE"), Ok(per_lease));
        }
        let refused = |tester: &str, item: &str| number_answered(tester, item).unwrap_err();
        assert_eq!(refused("zenoh-x", "T-LEASE"), "zenoh-x is no upper tester");
        assert_eq!(
            refused("zenoh-pico-integration", "T-LEASE"),
            "zenoh-pico-integration: its library has no PICS answers"
        );
        assert_eq!(
            refused("wz-pico", "T-UNICAST"),
            "wz-pico: T-UNICAST is answered Some(Support(true))"
        );
        assert_eq!(
            refused("wz-pico", "T-NONE"),
            "wz-pico: T-NONE is answered None"
        );
    }

    #[test]
    fn what_holds_back_most_purposes_is_owed_first() {
        let count = count_of(&with_one_unwritten());
        let owed = count.owed().unwrap();
        assert!(owed
            .windows(2)
            .all(|pair| pair[0].purposes.len() >= pair[1].purposes.len()));
        let refused = owed.iter().find(|owed| owed.testers.contains("wz-pico"));
        assert!(
            refused.is_none_or(|owed| owed.asked != "SESSION-OPEN router listen-on"),
            "what a library cannot do is not owed"
        );
        let first = &owed[0];
        assert_eq!(first.asked, "SESSION-OPEN client connect-to");
        assert_eq!(
            first.testers.iter().map(String::as_str).collect::<Vec<_>>(),
            ["wz-zenoh-c"]
        );
    }
}
