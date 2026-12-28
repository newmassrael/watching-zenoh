// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The test cases, what selects each and what each reads, checked before anything is opened.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::time::Duration;

use wz_conformance_lt::pixit::{
    ComponentEnd, TestLinkPixit, GROUP_INTERFACE, GROUP_LOCATOR, IUT_LOCATORS, LT_LOCATORS,
    TEST_LINK_INTERFACE,
};
use wz_conformance_suite::ats::{
    case_name, case_needs, executions, guard_duration, AtsFile, CaseNeeds, Execution,
};
use wz_conformance_suite::names::module_parameter;
use wz_conformance_suite::structure::{End, FailSays, LowerComponent, Structure};
use wz_conformance_suite::{resolve, AnswerKind, PicsAnswer, PicsProforma, Suite};

/// An implementation's answers to the PICS proforma, by item.
pub type Pics = BTreeMap<String, PicsAnswer>;

/// One test environment's answers to the PIXIT proforma, by item.
pub type Pixit = BTreeMap<String, String>;

/// One test case of the suite, as the PICS of an implementation leaves it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CaseEntry {
    /// The test purpose the case carries out, by which it is asked for ([`prepare`]).
    pub id: String,
    /// The test configuration it runs in.
    pub configuration: String,
    /// The most time it runs, on the run's clock. Every test case has a guard.
    pub guard: Duration,
    /// Whether it needs an upper tester beside the implementation.
    pub upper_tester: bool,
    /// The test links it opens, in the order its configuration names them.
    pub links: Vec<LinkEntry>,
    /// The PIXIT items it reads, each of which the environment must answer. It also reads
    /// `X-TEST-LINK-INTERFACE`, the links' label to a tap, where the environment answers it.
    pub needs: Vec<String>,
    /// The messages of `conformance/suite/ac.toml` it sends the lower tester's adapter, by name:
    /// what the adapter has to do on a test link beside carrying its messages. The adapter of this
    /// crate's runs carries out each of them.
    pub asks_adapter: Vec<String>,
    /// Whether the PICS selects it.
    pub selected: Selected,
    /// What the verdict `fail` of it says of the implementation, by which a report counts it.
    pub fail_says: FailSays,
}

/// One test link of a test case.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LinkEntry {
    /// The link's name, by which a tap and the log name it.
    pub name: String,
    /// The end the lower tester takes: it dials the implementation, or accepts its dial, or
    /// joins its multicast group.
    pub end: End,
}

/// Whether a PICS selects a test case.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Selected {
    /// It does.
    Yes,
    /// It does not, for the answers of these items.
    No(Vec<Unmet>),
}

/// A PICS item whose answer keeps a test case from being selected.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Unmet {
    /// The item.
    pub item: String,
    /// Its question.
    pub question: String,
    /// The implementation's answer; none if the PICS has none.
    pub answer: Option<PicsAnswer>,
}

/// Why a test case is not run, found before anything is opened.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Refused {
    /// The suite has no test case of this purpose.
    UnknownCase(String),
    /// The PICS does not select it, for the answers of these items.
    Excluded(Vec<Unmet>),
    /// The environment does not answer a PIXIT item the case reads.
    Missing {
        /// The PIXIT item.
        item: String,
        /// Its question.
        question: String,
    },
    /// An answer the case reads is not one its item takes, or an answer is to no item.
    Invalid {
        /// The PICS or PIXIT item.
        item: String,
        /// Why.
        why: String,
    },
    /// The PICS does not answer a value the case reads.
    Unanswered {
        /// The PICS item.
        item: String,
        /// Its question.
        question: String,
        /// What the PICS says of it, if it says anything.
        why: Option<String>,
    },
    /// The suite's own files do not hold together.
    Suite(String),
}

impl fmt::Display for Refused {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Refused::UnknownCase(id) => write!(f, "{id} is no test case of the suite"),
            Refused::Excluded(unmet) => {
                let items: Vec<&str> = unmet.iter().map(|unmet| unmet.item.as_str()).collect();
                write!(f, "the PICS does not select it: {}", items.join(", "))
            }
            Refused::Missing { item, question } => {
                write!(f, "the test environment does not answer {item}: {question}")
            }
            Refused::Invalid { item, why } => write!(f, "{item}: {why}"),
            Refused::Unanswered {
                item,
                question,
                why,
            } => {
                write!(f, "the PICS does not answer {item}: {question}")?;
                why.iter().try_for_each(|why| write!(f, " ({why})"))
            }
            Refused::Suite(why) => write!(f, "the suite: {why}"),
        }
    }
}

impl std::error::Error for Refused {}

/// Every test case of the suite, in its order, with what each needs and whether `pics` selects
/// it. A case the PICS does not select is listed with the answers that keep it out.
///
/// Refused: a `pics` that answers no item of the proforma, or in no way the item takes.
pub fn cases(pics: &Pics) -> Result<Vec<CaseEntry>, Refused> {
    let catalog = Catalog::committed()?;
    catalog.hold_pics(pics)?;
    catalog
        .executions()?
        .iter()
        .map(|execution| Ok(catalog.reading(execution, pics)?.entry))
        .collect()
}

/// The test case `case` ready to run on the implementation `pics` describes in the environment
/// `pixit` describes. Nothing is opened.
///
/// Refused, naming the item: a case the PICS does not select, an item the case reads that is not
/// answered, and an answer that is not one the item takes. Only the items the case reads are
/// asked of the environment. Where the upper tester listens is no PIXIT item: it is given to the
/// run.
pub fn prepare(case: &str, pics: &Pics, pixit: &Pixit) -> Result<Prepared, Refused> {
    let catalog = Catalog::committed()?;
    catalog.hold_pics(pics)?;
    if let Some(item) = pixit
        .keys()
        .find(|item| catalog.suite.pixit_item(item).is_none())
    {
        return Err(Refused::Invalid {
            item: item.clone(),
            why: "is no item of the PIXIT proforma".to_string(),
        });
    }
    let executions = catalog.executions()?;
    let execution = executions
        .iter()
        .find(|execution| execution.purpose.id == case)
        .ok_or_else(|| Refused::UnknownCase(case.to_string()))?;
    catalog.prepare(catalog.reading(execution, pics)?, pics, pixit)
}

/// A test case ready to run: selected, and given everything it reads.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Prepared {
    entry: CaseEntry,
    parameters: BTreeMap<String, String>,
    links: Vec<PlacedLink>,
}

/// One test link of a prepared test case, and where the environment places it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlacedLink {
    /// The link's name.
    pub name: String,
    /// The end the lower tester takes.
    pub end: ComponentEnd,
    /// Its place.
    pub place: TestLinkPixit,
}

impl Prepared {
    /// The test case.
    pub fn entry(&self) -> &CaseEntry {
        &self.entry
    }

    /// The test case's name in the suite's documents, its log and its records.
    pub fn test_case(&self) -> String {
        case_name(&self.entry.id)
    }

    /// The module parameters its components read, by id, each with the answer it is given.
    pub fn parameters(&self) -> &BTreeMap<String, String> {
        &self.parameters
    }

    /// Its test links, in the order of [`CaseEntry::links`].
    pub fn links(&self) -> &[PlacedLink] {
        &self.links
    }
}

/// A value a test case reads as a module parameter.
struct Parameter {
    /// The module parameter's id.
    id: String,
    /// The proforma item that answers it.
    item: String,
    /// Whether the item is of the PIXIT.
    of_pixit: bool,
}

/// A test case with the module parameters it reads.
struct Reading {
    entry: CaseEntry,
    parameters: Vec<Parameter>,
}

/// The suite's files, read.
struct Catalog {
    suite: Suite,
    structure: Structure,
    ats: AtsFile,
}

impl Catalog {
    fn committed() -> Result<Catalog, Refused> {
        Ok(Catalog {
            suite: Suite::committed().map_err(Refused::Suite)?,
            structure: Structure::committed().map_err(Refused::Suite)?,
            ats: AtsFile::committed().map_err(Refused::Suite)?,
        })
    }

    fn executions(&self) -> Result<Vec<Execution<'_>>, Refused> {
        executions(&self.structure, &self.ats).map_err(|why| Refused::Suite(why.join("; ")))
    }

    /// Hold each answer of `pics` to its item.
    fn hold_pics(&self, pics: &Pics) -> Result<(), Refused> {
        for (id, answer) in pics {
            let why = match (self.suite.pics_item(id), answer) {
                (None, _) => "is no item of the PICS proforma".to_string(),
                (Some(_), PicsAnswer::Unanswered(_)) => continue,
                (Some(_), PicsAnswer::Configured(from)) => {
                    if self.suite.pixit_item(from).is_some() {
                        continue;
                    }
                    format!("is answered by {from}, which is no item of the PIXIT proforma")
                }
                (Some(item), PicsAnswer::Support(_)) => {
                    if item.answer == AnswerKind::Support {
                        continue;
                    }
                    "takes a value, and is answered by support".to_string()
                }
                (Some(item), PicsAnswer::Value(value)) => {
                    if item.answer == AnswerKind::Value && item.admits(value) {
                        continue;
                    }
                    format!("does not take the value {value:?}")
                }
            };
            return Err(Refused::Invalid {
                item: id.clone(),
                why,
            });
        }
        Ok(())
    }

    /// The test case of `execution`, as `pics` leaves it.
    fn reading(&self, execution: &Execution<'_>, pics: &Pics) -> Result<Reading, Refused> {
        let id = &execution.purpose.id;
        let needs = case_needs(id).map_err(Refused::Suite)?;
        let links = links_of(&needs, &execution.configuration.lower)
            .map_err(|why| Refused::Suite(format!("{id}: {why}")))?;
        let parameters: Vec<Parameter> = needs
            .parameters
            .iter()
            .map(|parameter| self.parameter(parameter))
            .collect::<Result<_, _>>()?;
        let mut pixit = BTreeSet::new();
        for parameter in &parameters {
            match pics.get(&parameter.item) {
                _ if parameter.of_pixit => pixit.insert(parameter.item.clone()),
                Some(PicsAnswer::Configured(from)) => pixit.insert(from.clone()),
                _ => false,
            };
        }
        let placing = links.iter().flat_map(|link| places(end_of(link.end)));
        pixit.extend(placing.map(ToString::to_string));
        let unmet = self.unmet(execution, pics);
        Ok(Reading {
            entry: CaseEntry {
                id: id.clone(),
                configuration: execution.configuration.id.clone(),
                guard: guard_duration(execution.guard).ok_or_else(|| {
                    Refused::Suite(format!("{id}: {} is no guard", execution.guard))
                })?,
                upper_tester: needs.upper_tester.is_some(),
                links,
                needs: pixit.into_iter().collect(),
                asks_adapter: needs.asks_adapter,
                selected: if unmet.is_empty() {
                    Selected::Yes
                } else {
                    Selected::No(unmet)
                },
                fail_says: execution.purpose.fail_says(&self.suite),
            },
            parameters,
        })
    }

    /// The items whose answers in `pics` keep `execution` from being selected.
    fn unmet(&self, execution: &Execution<'_>, pics: &Pics) -> Vec<Unmet> {
        let support = |id: &str| match pics.get(id) {
            Some(PicsAnswer::Support(support)) => Some(*support),
            _ => None,
        };
        let Some(selection) = &execution.selection else {
            return Vec::new();
        };
        selection
            .unmet(&support)
            .into_iter()
            .map(|item| Unmet {
                item: item.to_string(),
                question: self
                    .suite
                    .pics_item(item)
                    .map_or_else(String::new, |item| item.question.clone()),
                answer: pics.get(item).cloned(),
            })
            .collect()
    }

    /// The proforma item the module parameter `id` is of.
    fn parameter(&self, id: &str) -> Result<Parameter, Refused> {
        let pics = self.suite.pics.items.iter().map(|item| (&item.id, false));
        let pixit = self.suite.pixit.items.iter().map(|item| (&item.id, true));
        pics.chain(pixit)
            .find(|(item, _)| module_parameter(item) == id)
            .map(|(item, of_pixit)| Parameter {
                id: id.to_string(),
                item: item.clone(),
                of_pixit,
            })
            .ok_or_else(|| Refused::Suite(format!("{id} is the parameter of no proforma item")))
    }

    fn prepare(&self, reading: Reading, pics: &Pics, pixit: &Pixit) -> Result<Prepared, Refused> {
        let Reading { entry, parameters } = reading;
        if let Selected::No(unmet) = entry.selected {
            return Err(Refused::Excluded(unmet));
        }
        let mut values = BTreeMap::new();
        for parameter in parameters {
            let value = if parameter.of_pixit {
                self.pixit_answer(&parameter.item, pixit)?.to_string()
            } else {
                self.pics_value(&parameter.item, pics, pixit)?
            };
            values.insert(parameter.id, value);
        }
        let mut links = Vec::new();
        for link in &entry.links {
            let end = end_of(link.end);
            links.push(PlacedLink {
                name: link.name.clone(),
                end,
                place: self.placed(end, pixit)?,
            });
        }
        Ok(Prepared {
            entry,
            parameters: values,
            links,
        })
    }

    /// Where `pixit` places a test link whose lower tester end is `end`.
    fn placed(&self, end: ComponentEnd, pixit: &Pixit) -> Result<TestLinkPixit, Refused> {
        for item in places(end) {
            self.pixit_answer(item, pixit)?;
        }
        if pixit.contains_key(TEST_LINK_INTERFACE) {
            self.pixit_answer(TEST_LINK_INTERFACE, pixit)?;
        }
        let place = TestLinkPixit::from_items(pixit);
        let invalid = |item: &str, why: String| Refused::Invalid {
            item: item.to_string(),
            why,
        };
        let locator = places(end)[0];
        let address = place.address(end);
        let address = address.map_err(|error| invalid(locator, error.to_string()))?;
        if address.port() == 0 {
            let why = "port 0 is no port the other end can dial".to_string();
            return Err(invalid(locator, why));
        }
        if end == ComponentEnd::Group {
            let group = place.group();
            group.map_err(|error| invalid(GROUP_INTERFACE, error.to_string()))?;
        }
        Ok(place)
    }

    /// The environment's answer to the PIXIT item `id`, which the case reads.
    fn pixit_answer<'a>(&self, id: &str, pixit: &'a Pixit) -> Result<&'a str, Refused> {
        let item = self
            .suite
            .pixit_item(id)
            .ok_or_else(|| Refused::Suite(format!("{id} is no item of the PIXIT proforma")))?;
        let answer = pixit.get(id).ok_or_else(|| Refused::Missing {
            item: id.to_string(),
            question: item.question.clone(),
        })?;
        item.takes(answer).map_err(|why| Refused::Invalid {
            item: id.to_string(),
            why,
        })?;
        Ok(answer)
    }

    /// The implementation's value for the PICS item `id`, which the case reads: the PICS's, or
    /// the environment's where the implementation reads it from its configuration.
    fn pics_value(&self, id: &str, pics: &Pics, pixit: &Pixit) -> Result<String, Refused> {
        let unanswered = |why: Option<String>| Refused::Unanswered {
            item: id.to_string(),
            question: self
                .suite
                .pics_item(id)
                .map_or_else(String::new, |item| item.question.clone()),
            why,
        };
        let answer = pics.get(id).ok_or_else(|| unanswered(None))?;
        let resolved = match answer {
            PicsAnswer::Configured(from) => {
                self.pixit_answer(from, pixit)?;
                resolved(&self.suite.pics, id, answer, pixit).map_err(|why| Refused::Invalid {
                    item: from.clone(),
                    why,
                })?
            }
            answer => answer.clone(),
        };
        match resolved {
            PicsAnswer::Value(value) => Ok(value),
            PicsAnswer::Unanswered(why) => Err(unanswered(Some(why))),
            other => Err(unanswered(Some(format!("answered {other:?}")))),
        }
    }
}

/// The end of a link the lower tester makes where its component takes `end`.
fn end_of(end: End) -> ComponentEnd {
    match end {
        End::Accepts => ComponentEnd::Accepts,
        End::AcceptsNarrow => ComponentEnd::AcceptsNarrow,
        End::Dials => ComponentEnd::Dials,
        End::Group => ComponentEnd::Group,
    }
}

/// The PIXIT items that place a link whose lower tester end is `end`, its locator's first.
fn places(end: ComponentEnd) -> &'static [&'static str] {
    match end {
        ComponentEnd::Accepts | ComponentEnd::AcceptsNarrow => &[LT_LOCATORS],
        ComponentEnd::Dials => &[IUT_LOCATORS],
        ComponentEnd::Group => &[GROUP_LOCATOR, GROUP_INTERFACE],
    }
}

/// The one answer `answer` to the item `id`, with what `pixit` states of it.
fn resolved(
    proforma: &PicsProforma,
    id: &str,
    answer: &PicsAnswer,
    pixit: &Pixit,
) -> Result<PicsAnswer, String> {
    let one = BTreeMap::from([(id.to_string(), answer.clone())]);
    let resolved = resolve(proforma, &one, pixit)?;
    Ok(resolved.into_values().next().unwrap_or(answer.clone()))
}

/// The test links of a case: the system ports its documents declare, each at the end the lower
/// tester component in its place takes.
fn links_of(needs: &CaseNeeds, lower: &[LowerComponent]) -> Result<Vec<LinkEntry>, String> {
    if needs.links.len() != lower.len() {
        return Err(format!(
            "{} test links for {} lower tester components",
            needs.links.len(),
            lower.len()
        ));
    }
    Ok(needs
        .links
        .iter()
        .zip(lower)
        .map(|(name, component)| LinkEntry {
            name: name.clone(),
            end: component.end,
        })
        .collect())
}

#[cfg(test)]
pub(crate) mod tests {
    use wz_codegen_build::data_dir;
    use wz_conformance_suite::{answer, expected, AnswerFile, Catalogue, Statement};

    use super::*;

    /// The answers of a default build of one ABI family.
    pub(crate) fn pics(abi: &str) -> Pics {
        let suite = Suite::committed().unwrap();
        let statement = Statement::defaults(&Catalogue::committed().unwrap(), abi);
        answer(
            &suite.pics,
            &AnswerFile::committed_wz().unwrap(),
            &statement,
        )
        .unwrap()
    }

    fn pixit(items: &[(&str, &str)]) -> Pixit {
        items
            .iter()
            .map(|(item, answer)| (item.to_string(), answer.to_string()))
            .collect()
    }

    /// An environment that answers what every case reads of a pico-family build.
    pub(crate) fn environment() -> Pixit {
        pixit(&[
            (LT_LOCATORS, "tcp/127.0.0.1:7447"),
            (IUT_LOCATORS, "tcp/127.0.0.1:7448"),
            (GROUP_LOCATOR, "udp/224.0.0.224:7446#iface=lo"),
            (GROUP_INTERFACE, "127.0.0.1"),
            ("X-TIMER-TOLERANCE-MS", "100"),
        ])
    }

    fn invalid(item: &str, refused: &Refused) -> String {
        match refused {
            Refused::Invalid { item: found, why } if found == item => why.clone(),
            other => panic!("{item} is not named as invalid: {other:?}"),
        }
    }

    #[test]
    fn a_case_is_listed_with_what_it_asks_of_the_adapter() {
        let listed = cases(&pics("pico")).unwrap();
        let asked = |id: &str| {
            let case = listed.iter().find(|case| case.id == id).unwrap();
            case.asks_adapter.join(" ")
        };
        assert_eq!(asked("TP-CLOSE-9"), "close-link");
        // It hears of the end of its link, and asks for nothing.
        assert_eq!(asked("TP-CLOSE-8"), "");
    }

    #[test]
    fn every_case_is_listed_with_what_it_needs() {
        let listed = cases(&pics("pico")).unwrap();
        let expected = expected::read(&data_dir("conformance/suite/ats/expected")).unwrap();
        let expected: Vec<&str> = expected.iter().map(|(id, _)| id.as_str()).collect();
        let ids: Vec<&str> = listed.iter().map(|case| case.id.as_str()).collect();
        assert_eq!(ids, expected);
        let structure = Structure::committed().unwrap();
        for case in &listed {
            let one: &[&str] = &["link"];
            let mut purposes = structure.all_purposes();
            let purpose = purposes.find(|purpose| purpose.id == case.id).unwrap();
            assert_eq!(case.configuration, purpose.configuration);
            let (links, end) = match purpose.configuration.as_str() {
                "CF-UC-IUT-DIALS" => (one, End::Accepts),
                "CF-UC-IUT-DIALS-NARROW" => (one, End::AcceptsNarrow),
                "CF-UC-LT-DIALS" | "CF-ROUTER-ONE" => (one, End::Dials),
                "CF-MC-GROUP" => (one, End::Group),
                "CF-ROUTER-TWO" => (&["lt1", "lt2"][..], End::Dials),
                "CF-ROUTER-THREE" => (&["lt1", "lt2", "lt3"][..], End::Dials),
                "CF-UC-TWO-DIAL" => (&["lt1", "lt2"][..], End::Dials),
                "CF-UC-FOUR-DIAL" => (&["lt1", "lt2", "lt3", "lt4"][..], End::Dials),
                other => panic!("{}: {other} is no configuration of a case yet", case.id),
            };
            // A pico-family build routes for no one, answers no Interest and has no channels of
            // priorities.
            let unmet: Vec<&str> = match &case.selected {
                Selected::Yes => Vec::new(),
                Selected::No(unmet) => unmet.iter().map(|unmet| unmet.item.as_str()).collect(),
            };
            let expected: &[&str] = match purpose.configuration.as_str() {
                "CF-ROUTER-ONE" | "CF-ROUTER-TWO" | "CF-ROUTER-THREE" => &["T-ROLE-ROUTER"],
                _ => match purpose.selection.as_deref() {
                    Some("N-INTEREST" | "N-INTEREST and N-TOKEN") => &["N-INTEREST"],
                    Some("T-QOS") => &["T-QOS"],
                    _ => &[],
                },
            };
            assert_eq!(unmet, expected, "{case:?}");
            let fail_says = match case.id.as_str() {
                "TP-KA-1" | "TP-INT-7" => FailSays::RecommendationNotFollowed,
                _ => FailSays::RequirementBroken,
            };
            assert_eq!(case.fail_says, fail_says, "{}", case.id);
            assert_eq!(case.guard, Duration::from_secs(60));
            assert!(case.upper_tester);
            let links: Vec<LinkEntry> = links
                .iter()
                .map(|name| LinkEntry {
                    name: name.to_string(),
                    end,
                })
                .collect();
            assert_eq!(case.links, links);
            let placing: &[&str] = match end {
                End::Accepts | End::AcceptsNarrow => &[LT_LOCATORS],
                End::Dials => &[IUT_LOCATORS],
                End::Group => &[GROUP_LOCATOR, GROUP_INTERFACE],
            };
            // The cases that judge when something comes.
            let is_timed = case.id == "TP-KA-1" || case.id.starts_with("TP-LEASE-");
            let timed = is_timed.then_some("X-TIMER-TOLERANCE-MS");
            let needs: Vec<&str> = placing.iter().copied().chain(timed).collect();
            assert_eq!(case.needs, needs);
        }
    }

    #[test]
    fn a_value_the_implementation_configures_is_needed_of_the_environment() {
        let listed = cases(&pics("c")).unwrap();
        let open = listed.iter().find(|case| case.id == "TP-OPEN-1").unwrap();
        assert_eq!(
            open.needs,
            ["X-IUT-BATCH-UNICAST", "X-IUT-LEASE", LT_LOCATORS]
        );
        let init = listed.iter().find(|case| case.id == "TP-INIT-1").unwrap();
        assert_eq!(init.needs, [LT_LOCATORS]);
    }

    #[test]
    fn an_excluded_case_is_listed_with_the_answers_that_exclude_it() {
        let mut pics = pics("pico");
        let every = cases(&pics).unwrap().len();
        pics.insert("T-INITIATOR".to_string(), PicsAnswer::Support(false));
        pics.remove("T-STREAM-LINK");
        let listed = cases(&pics).unwrap();
        assert_eq!(listed.len(), every, "an excluded case is listed too");
        let Selected::No(unmet) = &listed[0].selected else {
            panic!("selected");
        };
        let answers: Vec<(&str, Option<&PicsAnswer>)> = unmet
            .iter()
            .map(|unmet| (unmet.item.as_str(), unmet.answer.as_ref()))
            .collect();
        assert_eq!(
            answers,
            [
                ("T-INITIATOR", Some(&PicsAnswer::Support(false))),
                ("T-STREAM-LINK", None)
            ]
        );
        assert!(unmet.iter().all(|unmet| !unmet.question.is_empty()));
        assert_eq!(
            prepare("TP-INIT-1", &pics, &environment()),
            Err(Refused::Excluded(unmet.clone()))
        );
    }

    #[test]
    fn a_prepared_case_has_every_value_it_reads() {
        let prepared = prepare("TP-OPEN-1", &pics("pico"), &environment()).unwrap();
        assert_eq!(prepared.test_case(), "tp_open_1");
        assert_eq!(prepared.entry().id, "TP-OPEN-1");
        let read: Vec<(&str, &str)> = prepared
            .parameters()
            .iter()
            .map(|(id, value)| (id.as_str(), value.as_str()))
            .collect();
        assert_eq!(
            read,
            [
                ("T_BATCH_UNICAST", "2048"),
                ("T_FSN_RES", "32"),
                ("T_LEASE", "10000"),
                ("T_RID_RES", "32"),
                ("X_LT_LOCATORS", "tcp/127.0.0.1:7447"),
            ]
        );
        let [link] = prepared.links() else {
            panic!("one link");
        };
        assert_eq!(
            (link.name.as_str(), link.end),
            ("link", ComponentEnd::Accepts)
        );
        assert_eq!(link.place.lt_locator.as_deref(), Some("tcp/127.0.0.1:7447"));
        assert_eq!(link.place.interface, None);
    }

    #[test]
    fn a_link_the_lower_tester_dials_is_placed_by_the_implementation_s_locator() {
        let prepared = prepare("TP-OPEN-2", &pics("pico"), &environment()).unwrap();
        let [link] = prepared.links() else {
            panic!("one link");
        };
        assert_eq!(link.end, ComponentEnd::Dials);
        assert_eq!(
            link.place.iut_locator.as_deref(),
            Some("tcp/127.0.0.1:7448")
        );
        assert_eq!(
            prepared.parameters()["X_IUT_LOCATORS"],
            "tcp/127.0.0.1:7448"
        );
        let of_the_lower_tester = pixit(&[(LT_LOCATORS, "tcp/127.0.0.1:7447")]);
        assert!(matches!(
            prepare("TP-OPEN-2", &pics("pico"), &of_the_lower_tester),
            Err(Refused::Missing { item, .. }) if item == IUT_LOCATORS
        ));
    }

    #[test]
    fn a_prepared_case_goes_to_another_thread() {
        fn sent<T: Send + Sync>() {}
        sent::<Prepared>();
    }

    #[test]
    fn a_configured_value_is_the_environment_s() {
        let mut environment = environment();
        environment.insert("X-IUT-BATCH-UNICAST".to_string(), "4096".to_string());
        let refused = prepare("TP-OPEN-1", &pics("c"), &environment).unwrap_err();
        assert!(
            matches!(&refused, Refused::Missing { item, question }
                if item == "X-IUT-LEASE" && !question.is_empty()),
            "{refused:?}"
        );
        environment.insert("X-IUT-LEASE".to_string(), "10000".to_string());
        let prepared = prepare("TP-OPEN-1", &pics("c"), &environment).unwrap();
        assert_eq!(prepared.parameters()["T_BATCH_UNICAST"], "4096");

        environment.insert("X-IUT-BATCH-UNICAST".to_string(), "70000".to_string());
        let refused = prepare("TP-OPEN-1", &pics("c"), &environment).unwrap_err();
        assert!(invalid("X-IUT-BATCH-UNICAST", &refused).contains("70000"));
        environment.insert("X-IUT-BATCH-UNICAST".to_string(), "many".to_string());
        let refused = prepare("TP-OPEN-1", &pics("c"), &environment).unwrap_err();
        assert!(invalid("X-IUT-BATCH-UNICAST", &refused).contains("no unsigned integer"));
    }

    #[test]
    fn what_the_environment_does_not_place_is_named() {
        let pics = pics("pico");
        assert!(matches!(
            prepare("TP-INIT-1", &pics, &Pixit::new()),
            Err(Refused::Missing { item, .. }) if item == LT_LOCATORS
        ));
        for (locator, why) in [
            ("", "empty"),
            ("udp/127.0.0.1:7447", "udp/127.0.0.1:7447"),
            ("tcp/127.0.0.1:0", "port 0"),
        ] {
            let refused = prepare("TP-INIT-1", &pics, &pixit(&[(LT_LOCATORS, locator)]));
            let said = invalid(LT_LOCATORS, &refused.unwrap_err());
            assert!(said.contains(why), "{locator}: {said}");
        }
        let mut environment = environment();
        environment.insert(TEST_LINK_INTERFACE.to_string(), "x".repeat(65));
        let refused = prepare("TP-INIT-1", &pics, &environment).unwrap_err();
        assert!(invalid(TEST_LINK_INTERFACE, &refused).contains("65 bytes"));
    }

    #[test]
    fn an_item_the_case_does_not_read_is_not_asked_and_an_unknown_one_is_refused() {
        let pics = pics("pico");
        let mut environment = environment();
        environment.insert("X-IUT-LEASE".to_string(), "not read".to_string());
        assert!(prepare("TP-INIT-1", &pics, &environment).is_ok());
        environment.insert("X-LT-LOCATOR".to_string(), "tcp/127.0.0.1:1".to_string());
        let refused = prepare("TP-INIT-1", &pics, &environment).unwrap_err();
        assert!(invalid("X-LT-LOCATOR", &refused).contains("no item"));
        assert_eq!(
            prepare("TP-NONE-1", &pics, &Pixit::new()),
            Err(Refused::UnknownCase("TP-NONE-1".to_string()))
        );
    }

    #[test]
    fn a_pics_that_answers_beside_its_items_is_refused() {
        let unknown = "X-NOT-PIXIT".to_string();
        for (item, answer) in [
            ("T-NONE", PicsAnswer::Support(true)),
            ("T-LEASE", PicsAnswer::Support(true)),
            ("T-UNICAST", PicsAnswer::Value("yes".to_string())),
            ("T-FSN-RES", PicsAnswer::Value("33".to_string())),
            ("T-LEASE", PicsAnswer::Configured(unknown)),
        ] {
            let mut pics = pics("pico");
            pics.insert(item.to_string(), answer);
            invalid(item, &cases(&pics).unwrap_err());
        }
    }

    #[test]
    fn a_value_the_pics_does_not_answer_is_named_when_it_is_read() {
        let mut pics = pics("pico");
        pics.insert(
            "T-LEASE".to_string(),
            PicsAnswer::Unanswered("not stated".to_string()),
        );
        assert!(prepare("TP-INIT-2", &pics, &environment()).is_ok());
        let refused = prepare("TP-OPEN-1", &pics, &environment()).unwrap_err();
        assert!(
            matches!(&refused, Refused::Unanswered { item, why: Some(why), .. }
                if item == "T-LEASE" && why == "not stated"),
            "{refused:?}"
        );
        assert!(refused.to_string().contains("(not stated)"), "{refused}");
        pics.remove("T-LEASE");
        let refused = prepare("TP-OPEN-1", &pics, &environment()).unwrap_err();
        assert!(
            matches!(&refused, Refused::Unanswered { why: None, .. }),
            "{refused:?}"
        );
    }

    #[test]
    fn a_multicast_group_is_placed_by_its_locator_and_the_lower_tester_s_interface() {
        let pics = pics("pico");
        let prepared = prepare("TP-JOIN-1", &pics, &environment()).unwrap();
        let [link] = prepared.links() else {
            panic!("one link");
        };
        assert_eq!(link.end, ComponentEnd::Group);
        let group = link.place.group().unwrap();
        assert_eq!(group.address().to_string(), "224.0.0.224:7446");
        let handed = &prepared.parameters()["X_GROUP_LOCATOR"];
        assert_eq!(handed, "udp/224.0.0.224:7446#iface=lo");
        for (item, answer, why) in [
            (GROUP_LOCATOR, "tcp/224.0.0.224:7446", "is udp, not tcp"),
            (GROUP_LOCATOR, "udp/127.0.0.1:7446", "no multicast group"),
            (GROUP_INTERFACE, "lo", "neither an interface's index"),
            (GROUP_INTERFACE, "1", "an IPv4 group"),
        ] {
            let mut environment = environment();
            environment.insert(item.to_string(), answer.to_string());
            let refused = prepare("TP-JOIN-1", &pics, &environment).unwrap_err();
            let said = invalid(item, &refused);
            assert!(said.contains(why), "{answer}: {said}");
        }
        for item in [GROUP_LOCATOR, GROUP_INTERFACE] {
            let mut environment = environment();
            environment.remove(item);
            assert!(matches!(
                prepare("TP-JOIN-1", &pics, &environment),
                Err(Refused::Missing { item: missing, .. }) if missing == item
            ));
        }
    }

    #[test]
    fn a_case_whose_links_are_not_its_components_is_refused() {
        let catalog = Catalog::committed().unwrap();
        let executions = catalog.executions().unwrap();
        let lower = &executions[0].configuration.lower;
        let mut needs = case_needs("TP-INIT-1").unwrap();
        assert_eq!(links_of(&needs, lower).unwrap().len(), 1);
        needs.links.push("other".to_string());
        let refused = links_of(&needs, lower).unwrap_err();
        assert_eq!(refused, "2 test links for 1 lower tester components");
    }
}
