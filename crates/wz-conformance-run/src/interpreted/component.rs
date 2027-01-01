// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The components of a test case (`ats/components/`): the statechart of each document, and the
//! machine that runs it as the test profile says (SCE_TEST_PROFILE.md, P2 to P14).

use std::sync::Arc;

use sce_rust_runtime::json::Value;
use sce_rust_runtime::saved_state::StateRefusal;
use sce_rust_runtime::test::{ComponentContext, ComponentMachine, Queued, Verdict};
use wz_conformance_suite::ats::guard_duration;

use super::expression::{Expression, Held, Kind, Names, Place, Scalar, Taken, MESSAGE};
use super::source::{attribute, bound, elements, only, required, Node, Source};
use super::template::Template;
use super::value::{message, Datum, Enum, Type};
use super::{octets_of, record_named, OCTETS};

/// How many branches with no event a component takes after one before it is taken to loop.
const EVENTLESS: usize = 1000;

#[derive(Debug)]
pub(super) struct Component {
    /// The ids of its ports, each with the records it takes and those it sends.
    pub(super) ports: Vec<Port>,
    pub(super) timers: Vec<Timer>,
    variables: Vec<(String, Type)>,
    /// The enums it imports, and the tags of the variants of the codecs it imports.
    enums: Vec<(String, Arc<Enum>)>,
    starts: Vec<Start>,
    initial: usize,
    states: Vec<State>,
}

#[derive(Debug)]
pub(super) struct Port {
    pub(super) id: String,
    of: PortType,
}

/// A port type: the messages it takes and those it sends.
#[derive(Debug)]
pub(super) struct PortType {
    pub(super) takes: Vec<String>,
    pub(super) sends: Vec<String>,
}

#[derive(Debug)]
pub(super) struct Timer {
    pub(super) id: String,
    duration: Option<i64>,
}

/// What a variable holds as the component starts.
#[derive(Debug)]
enum Start {
    Value(Datum),
    ModuleParameter,
}

#[derive(Debug)]
struct State {
    id: String,
    is_final: bool,
    entry: Vec<Action>,
    branches: Vec<Branch>,
}

#[derive(Debug)]
struct Branch {
    on: Event,
    condition: Option<Expression>,
    content: Vec<Action>,
    target: Option<usize>,
}

#[derive(Debug)]
enum Event {
    /// A message on a port, one that a template matches or any.
    Message(String, Option<Bound>),
    Timeout(String),
    None,
}

/// A template with the variables its parameters are bound to.
#[derive(Debug)]
struct Bound {
    template: Arc<Template>,
    arguments: Vec<usize>,
}

#[derive(Debug)]
enum Action {
    Assign(usize, Expression),
    Send(String, Bound),
    StartTimer(String, Wait),
    StopTimer(String),
    SetVerdict(Verdict, Option<Expression>),
    If(Expression, Vec<Action>),
    /// The content for each item of a list, by the name it has there.
    Each(Place, String, Vec<Action>),
}

/// How long a timer is started for.
#[derive(Debug)]
enum Wait {
    Microseconds(i64),
    /// A number of seconds over the module parameters.
    Seconds(Expression),
}

impl PortType {
    pub(super) fn read(source: &Source) -> Result<Self, String> {
        let mut port = PortType {
            takes: Vec::new(),
            sends: Vec::new(),
        };
        for node in source.body() {
            only(node, &["type", "direction", "max-size"])?;
            let name = match required(node, "type")? {
                OCTETS => octets_of(bound(node, "max-size")?),
                alias if attribute(node, "max-size").is_none() => {
                    let import = source.import(alias)?;
                    let of = Source::read(&import.path, &import.kind)?;
                    of.name()?.to_string()
                }
                alias => return Err(source.wrong(format!("{alias} has a bound of its own"))),
            };
            match required(node, "direction")? {
                "in" => port.takes.push(name),
                "out" => port.sends.push(name),
                "inout" => {
                    port.takes.push(name.clone());
                    port.sends.push(name);
                }
                other => return Err(source.wrong(format!("{other} is no direction"))),
            }
        }
        Ok(port)
    }
}

impl Component {
    pub(super) fn read(source: &Source) -> Result<Self, String> {
        Component::load(source).map_err(|why| source.wrong(why))
    }

    fn load(source: &Source) -> Result<Self, String> {
        let root = source.root();
        only(root, &["version", "kind", "name", "datamodel", "initial"])?;
        let mut component = Component {
            ports: Vec::new(),
            timers: Vec::new(),
            variables: Vec::new(),
            enums: Vec::new(),
            starts: Vec::new(),
            initial: 0,
            states: Vec::new(),
        };
        for node in source.imports() {
            let alias = required(node, "as")?;
            match required(node, "kind")? {
                "enum" => {
                    let of = Enum::read(&source.imported(alias, "enum")?)?;
                    component.enums.push((alias.to_string(), Arc::new(of)));
                }
                "codec" => {
                    let codec = source.imported(alias, "codec")?;
                    let record = record_named(codec.name()?)?;
                    for tags in Type::Record(record).tags() {
                        if component.enums.iter().all(|(name, _)| *name != tags.name) {
                            component.enums.push((tags.name.clone(), tags));
                        }
                    }
                }
                _ => {}
            }
        }
        let mut states = Vec::new();
        for node in source.body() {
            match node.tag_name().name() {
                "test-port" => {
                    only(node, &["id", "type"])?;
                    let of = source.imported(required(node, "type")?, "test-port-type")?;
                    component.ports.push(Port {
                        id: required(node, "id")?.to_string(),
                        of: PortType::read(&of)?,
                    });
                }
                "test-timer" => {
                    only(node, &["id", "duration"])?;
                    component.timers.push(Timer {
                        id: required(node, "id")?.to_string(),
                        duration: attribute(node, "duration").map(duration).transpose()?,
                    });
                }
                "data" => {
                    let (variable, start) = variable(source, node)?;
                    component.variables.push(variable);
                    component.starts.push(start);
                }
                "state" | "final" => states.push(node),
                other => return Err(format!("<{other}> is no part of a component this reads")),
            }
        }
        let ids = states.iter().map(|state| required(*state, "id"));
        let reading = Reading {
            source,
            component: &component,
            states: ids.collect::<Result<_, _>>()?,
        };
        let initial = reading.state(required(root, "initial")?)?;
        let states = states.into_iter().map(|node| {
            let id = required(node, "id")?;
            reading.read(node).map_err(|why| format!("{id}: {why}"))
        });
        let states = states.collect::<Result<_, String>>()?;
        component.initial = initial;
        component.states = states;
        Ok(component)
    }

    /// The ids of the module parameters it reads.
    pub(super) fn module_parameters(&self) -> impl Iterator<Item = &str> {
        let held = self.variables.iter().zip(&self.starts);
        held.filter(|(_, start)| matches!(start, Start::ModuleParameter))
            .map(|((id, _), _)| id.as_str())
    }

    /// The machine that runs it.
    pub(super) fn machine(self: &Arc<Self>) -> Machine {
        Machine {
            component: Arc::clone(self),
            context: None,
            variables: Vec::new(),
            state: self.initial,
            is_over: false,
        }
    }
}

fn variable(source: &Source, node: Node<'_>) -> Result<((String, Type), Start), String> {
    only(node, &["id", "type", "expr", "module-parameter"])?;
    let id = required(node, "id")?;
    let (of, _) = Type::parse(source, required(node, "type")?)?;
    let start = match (attribute(node, "module-parameter"), attribute(node, "expr")) {
        (Some("true"), None) => Start::ModuleParameter,
        (None, Some(text)) => {
            let (value, _) = Expression::parse(text, &Names::default())?;
            Start::Value(value.value(&[], &[])?.into(&of)?)
        }
        _ => return Err(format!("{id} starts with nothing")),
    };
    Ok(((id.to_string(), of), start))
}

/// The condition `text` is.
fn truth(text: &str, names: &Names) -> Result<Expression, String> {
    match Expression::parse(text, names)? {
        (condition, Kind::Bool) => Ok(condition),
        _ => Err(format!("{text:?} is no truth value")),
    }
}

/// A duration in microseconds.
fn duration(text: &str) -> Result<i64, String> {
    let time = guard_duration(text).and_then(|time| i64::try_from(time.as_micros()).ok());
    time.ok_or_else(|| format!("{text:?} is no duration"))
}

struct Reading<'a> {
    source: &'a Source,
    component: &'a Component,
    states: Vec<&'a str>,
}

impl Reading<'_> {
    /// What the expressions of the component name, where no message was taken.
    fn names(&self) -> Names<'_> {
        Names::of(&self.component.variables, &self.component.enums)
    }

    fn state(&self, id: &str) -> Result<usize, String> {
        let at = self.states.iter().position(|state| *state == id);
        at.ok_or_else(|| format!("{id} is no state"))
    }

    fn variable(&self, id: &str) -> Result<usize, String> {
        let variables = &self.component.variables;
        let at = variables.iter().position(|(variable, _)| variable == id);
        at.ok_or_else(|| format!("{id} is no variable"))
    }

    fn port(&self, id: &str) -> Result<&Port, String> {
        let port = self.component.ports.iter().find(|port| port.id == id);
        port.ok_or_else(|| format!("{id} is no port"))
    }

    fn timer(&self, id: &str) -> Result<&Timer, String> {
        let timer = self.component.timers.iter().find(|timer| timer.id == id);
        timer.ok_or_else(|| format!("{id} is no timer"))
    }

    fn read(&self, node: Node<'_>) -> Result<State, String> {
        only(node, &["id"])?;
        let mut state = State {
            id: required(node, "id")?.to_string(),
            is_final: node.has_tag_name("final"),
            entry: Vec::new(),
            branches: Vec::new(),
        };
        for child in elements(node) {
            match child.tag_name().name() {
                "onentry" if !state.is_final => {
                    state.entry.extend(self.content(child, &self.names())?);
                }
                "transition" if !state.is_final => state.branches.push(self.branch(child)?),
                other => return Err(format!("<{other}> is no part of a state this reads")),
            }
        }
        Ok(state)
    }

    fn branch(&self, node: Node<'_>) -> Result<Branch, String> {
        only(
            node,
            &[
                "receive",
                "test-template",
                "template-args",
                "timeout",
                "cond",
                "target",
            ],
        )?;
        let templated = attribute(node, "test-template").is_some();
        let on = match (attribute(node, "receive"), attribute(node, "timeout")) {
            (Some(port), None) => {
                let held = self.port(port)?;
                let bound = templated.then(|| self.bound(node, &held.of.takes));
                Event::Message(port.to_string(), bound.transpose()?)
            }
            (None, Some(timer)) if !templated => Event::Timeout(self.timer(timer)?.id.clone()),
            (None, None) if !templated => Event::None,
            _ => return Err("a branch on more than one event".to_string()),
        };
        // The record of the message, for the content of a branch that says which it takes.
        let names = match &on {
            Event::Message(_, Some(bound)) => {
                let record = record_named(&bound.template.record)?;
                self.names().with(MESSAGE, Type::Record(record))?
            }
            _ => self.names(),
        };
        let condition = attribute(node, "cond").map(|text| truth(text, &self.names()));
        Ok(Branch {
            on,
            condition: condition.transpose()?,
            content: self.content(node, &names)?,
            target: attribute(node, "target")
                .map(|id| self.state(id))
                .transpose()?,
        })
    }

    /// The template `node` names, over a message that is one of `records`.
    fn bound(&self, node: Node<'_>, records: &[String]) -> Result<Bound, String> {
        let name = required(node, "test-template")?;
        let template = Template::read(&self.source.import(name)?.path)?;
        if !records.contains(&template.record) {
            return Err(format!("{name} is of a message its port does not carry"));
        }
        let names = attribute(node, "template-args").unwrap_or_default();
        let arguments = names.split_whitespace().map(|id| self.variable(id));
        let arguments = arguments.collect::<Result<Vec<_>, _>>()?;
        let given = arguments.iter().map(|at| &self.component.variables[*at].1);
        if !given.eq(template.parameters.iter().map(|(_, of)| of)) {
            return Err(format!("{name} is not given the values it takes"));
        }
        Ok(Bound {
            template,
            arguments,
        })
    }

    /// The number of seconds `text` is, over the integer module parameters.
    fn seconds(&self, text: &str) -> Result<Expression, String> {
        let (expression, _) = Expression::parse(text, &self.names())?;
        let greatest = |at: usize| {
            let (id, of) = &self.component.variables[at];
            match (of, &self.component.starts[at]) {
                (Type::Integer(greatest), Start::ModuleParameter) => Ok(*greatest),
                _ => Err(format!("{id} is no integer module parameter")),
            }
        };
        let is_seconds = expression.is_seconds(&greatest);
        is_seconds.map_err(|why| format!("{text:?}: {why}"))?;
        Ok(expression)
    }

    fn content(&self, node: Node<'_>, names: &Names) -> Result<Vec<Action>, String> {
        let content = elements(node).map(|action| self.action(action, names));
        content.collect()
    }

    fn action(&self, node: Node<'_>, names: &Names) -> Result<Action, String> {
        let variables = &self.component.variables;
        match node.tag_name().name() {
            "assign" => {
                only(node, &["location", "expr"])?;
                let at = self.variable(required(node, "location")?)?;
                if matches!(self.component.starts[at], Start::ModuleParameter) {
                    return Err("writes a module parameter".to_string());
                }
                let (value, kind) = Expression::parse(required(node, "expr")?, names)?;
                let (_, of) = Expression::parse(&variables[at].0, &self.names())?;
                if kind != of {
                    return Err(format!(
                        "{} is given a value it cannot hold",
                        variables[at].0
                    ));
                }
                Ok(Action::Assign(at, value))
            }
            "send" => {
                only(node, &["type", "target", "test-template", "template-args"])?;
                if required(node, "type")? != "http://sce.dev/ext/test-port" {
                    return Err("sends elsewhere than on a port".to_string());
                }
                let port = self.port(required(node, "target")?)?;
                let bound = self.bound(node, &port.of.sends)?;
                if !bound.template.is_specific() {
                    return Err("sends a template that matches more than one value".to_string());
                }
                Ok(Action::Send(port.id.clone(), bound))
            }
            "start-timer" => {
                only(node, &["timer", "duration", "durationexpr"])?;
                let timer = self.timer(required(node, "timer")?)?;
                let own = attribute(node, "duration").map(duration).transpose()?;
                let wait = match (own, attribute(node, "durationexpr")) {
                    (Some(_), Some(_)) => {
                        return Err(format!("{} is started for two times", timer.id));
                    }
                    (None, Some(text)) => Wait::Seconds(self.seconds(text)?),
                    (own, None) => {
                        let duration = own.or(timer.duration).map(Wait::Microseconds);
                        duration.ok_or_else(|| format!("{} has no time", timer.id))?
                    }
                };
                Ok(Action::StartTimer(timer.id.clone(), wait))
            }
            "stop-timer" => {
                only(node, &["timer"])?;
                Ok(Action::StopTimer(
                    self.timer(required(node, "timer")?)?.id.clone(),
                ))
            }
            "setverdict" => {
                only(node, &["value", "reason"])?;
                let verdict = match required(node, "value")? {
                    "none" => Verdict::None,
                    "pass" => Verdict::Pass,
                    "inconclusive" => Verdict::Inconclusive,
                    "fail" => Verdict::Fail,
                    other => return Err(format!("{other} is no verdict")),
                };
                let reason =
                    attribute(node, "reason").map(|text| match Expression::parse(text, names)? {
                        (reason, Kind::Text) => Ok(reason),
                        _ => Err(format!("{text:?} is no text")),
                    });
                Ok(Action::SetVerdict(verdict, reason.transpose()?))
            }
            "if" => {
                only(node, &["cond"])?;
                let condition = truth(required(node, "cond")?, names)?;
                let names = names.clone().where_holds(&condition);
                Ok(Action::If(condition, self.content(node, &names)?))
            }
            "foreach" => {
                only(node, &["array", "item"])?;
                let array = required(node, "array")?;
                let list = Place::parse(array, names)?;
                let list = list.ok_or_else(|| format!("{array:?} is no list of a message"))?;
                let item = required(node, "item")?;
                let names = names.clone().with(item, list.items()?)?;
                let content = self.content(node, &names)?;
                Ok(Action::Each(list, item.to_string(), content))
            }
            other => Err(format!("<{other}> is no content this reads")),
        }
    }
}

/// A component as it runs.
pub(super) struct Machine {
    component: Arc<Component>,
    context: Option<ComponentContext>,
    variables: Vec<Datum>,
    state: usize,
    is_over: bool,
}

impl ComponentMachine for Machine {
    fn start(&mut self, context: ComponentContext) {
        let component = Arc::clone(&self.component);
        let mut variables = Vec::new();
        let given = context.read_module_parameters(|given| {
            for ((id, of), start) in component.variables.iter().zip(&component.starts) {
                variables.push(match start {
                    Start::Value(value) => value.clone(),
                    Start::ModuleParameter => {
                        let Value::Text(text) = given.of(id)? else {
                            return Err(StateRefusal::new(format!("{id} is given no text")));
                        };
                        let value = of.literal(text);
                        value.map_err(|why| StateRefusal::new(format!("{id}: {why}")))?
                    }
                });
            }
            Ok(())
        });
        self.is_over = !given;
        self.variables = variables;
        if given {
            let entered = self.follow(&context, Some(component.initial));
            self.settle(&context, entered);
        }
        self.context = Some(context);
    }

    fn deliver_snapshot(&mut self) {
        let Some(context) = self.context.take() else {
            return;
        };
        let taken = self.step(&context);
        self.settle(&context, taken);
        self.context = Some(context);
    }

    fn terminated(&self) -> bool {
        self.is_over
    }
}

impl Machine {
    /// Ends the component where `done` is a dynamic error, which ends the run (P13).
    fn settle(&mut self, context: &ComponentContext, done: Result<(), String>) {
        if let Err(why) = done {
            let state = &self.component.states[self.state].id;
            let why = StateRefusal::new(format!("{state}: {why}"));
            // The one door of the context to a dynamic error.
            context.read_module_parameters(|_| Err(why));
            self.is_over = true;
        }
    }

    /// The first branch of the state the snapshot enables, taken.
    fn step(&mut self, context: &ComponentContext) -> Result<(), String> {
        let component = Arc::clone(&self.component);
        for branch in &component.states[self.state].branches {
            let enabled = match &branch.on {
                Event::None => false,
                Event::Timeout(timer) => context.timed_out(timer),
                Event::Message(port, None) => context.snapshot_present(port),
                Event::Message(port, Some(bound)) => {
                    let arguments = bound.values(&self.variables);
                    context.with_snapshot(port, |head| {
                        // Octets no codec reads are no message a template matches.
                        let Some(Queued::Message(message)) = head else {
                            return false;
                        };
                        let value = message.value_as::<Datum>();
                        value.is_some_and(|value| bound.template.matches(value, &arguments))
                    })
                }
            };
            if !enabled || !self.allows(branch)? {
                continue;
            }
            let message = match &branch.on {
                Event::Timeout(timer) => {
                    context.timeout(timer);
                    None
                }
                // What a receive of any message takes is not kept, and may be no message at all.
                Event::Message(port, None) => {
                    context.receive_any(port);
                    None
                }
                Event::Message(port, Some(_)) => context.receive(port).value_as::<Datum>().cloned(),
                Event::None => None,
            };
            return self.take(context, branch, message.as_ref());
        }
        Ok(())
    }

    fn allows(&self, branch: &Branch) -> Result<bool, String> {
        match &branch.condition {
            None => Ok(true),
            Some(condition) => condition.holds(&self.variables, &[]),
        }
    }

    fn take(
        &mut self,
        context: &ComponentContext,
        branch: &Branch,
        message: Option<&Datum>,
    ) -> Result<(), String> {
        let taken = message.map(|message| (MESSAGE, message));
        self.run(context, &branch.content, taken.as_slice())?;
        self.follow(context, branch.target)
    }

    /// Enters the state `next`, where a branch leads to one, and goes on by the branches with no
    /// event as long as one is open: a branch that stays may open one too (P4).
    fn follow(
        &mut self,
        context: &ComponentContext,
        mut next: Option<usize>,
    ) -> Result<(), String> {
        let component = Arc::clone(&self.component);
        for _ in 0..EVENTLESS {
            if let Some(at) = next {
                self.state = at;
                self.run(context, &component.states[at].entry, &[])?;
            }
            let state = &component.states[self.state];
            if state.is_final {
                self.is_over = true;
                return Ok(());
            }
            let mut open = None;
            for branch in &state.branches {
                if matches!(branch.on, Event::None) && self.allows(branch)? {
                    open = Some(branch);
                    break;
                }
            }
            let Some(branch) = open else {
                return Ok(());
            };
            self.run(context, &branch.content, &[])?;
            next = branch.target;
        }
        Err("its branches with no event do not end".to_string())
    }

    fn run(
        &mut self,
        context: &ComponentContext,
        content: &[Action],
        taken: &Taken,
    ) -> Result<(), String> {
        for action in content {
            match action {
                Action::Assign(at, value) => {
                    let (id, of) = &self.component.variables[*at];
                    let value = value.value(&self.variables, taken)?.into(of);
                    self.variables[*at] = value.map_err(|why| format!("{id}: {why}"))?;
                }
                Action::Send(port, bound) => {
                    let template = &bound.template;
                    let value = template.build(&bound.values(&self.variables))?;
                    context.send(port, message(&template.record, value));
                }
                Action::StartTimer(timer, Wait::Microseconds(duration)) => {
                    context.start_timer(timer, *duration);
                }
                Action::StartTimer(timer, Wait::Seconds(seconds)) => {
                    let (numerator, denominator) = seconds.seconds(&self.variables)?;
                    context.start_timer_seconds(timer, numerator, denominator);
                }
                Action::StopTimer(timer) => context.stop_timer(timer),
                Action::SetVerdict(verdict, reason) => {
                    let reason = reason.as_ref();
                    let reason = reason.map(|reason| reason.value(&self.variables, taken));
                    let reason = match reason.transpose()? {
                        Some(Scalar::Text(text)) => text,
                        _ => String::new(),
                    };
                    context.setverdict(*verdict, &reason);
                }
                Action::If(condition, content) => {
                    if condition.holds(&self.variables, taken)? {
                        self.run(context, content, taken)?;
                    }
                }
                Action::Each(list, item, content) => {
                    let Some(Held::Value(Datum::List(items))) = list.read(taken)? else {
                        return Err(format!("{item} walks no list"));
                    };
                    for held in items {
                        let mut taken = taken.to_vec();
                        taken.push((item, held));
                        self.run(context, content, &taken)?;
                    }
                }
            }
        }
        Ok(())
    }
}

impl Bound {
    fn values(&self, variables: &[Datum]) -> Vec<Datum> {
        self.arguments
            .iter()
            .map(|at| variables[*at].clone())
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use sce_rust_runtime::test::{
        Clock, Configuration, Crossing, Endpoint, Instant, LogKind, ModuleParameters,
        SystemAdapter, TestCaseResult, TestCaseRun, TestSystemFailure,
    };

    use super::super::source::tests::written;
    use super::super::{decode, encode};
    use super::*;

    /// A component with the port `ut` and the timer `t` of a second, whose variables, states and
    /// first state these are.
    fn component(data: &str, states: &str) -> Result<Component, String> {
        let body = format!(
            r#"<sce:import kind="test-port-type" src="../ports/tmp_port.scxml" as="Port"/>
               <sce:import kind="enum" src="../../tmp/tmp_upper_pdu_kind.scxml" as="Kind"/>
               <sce:import kind="test-template" src="../templates/confirm_of.scxml" as="ConfirmOf"/>
               <sce:import kind="test-template" src="../templates/send_reset.scxml" as="Reset"/>
               <sce:import kind="test-template" src="../templates/send_close.scxml" as="Close"/>
               <sce:test-port id="ut" type="Port"/>
               <sce:test-timer id="t" duration="1s"/>
               <sce:test-timer id="bare"/>
               <datamodel><data id="n" sce:type="uint8" expr="1"/>
               <data id="seq" sce:type="uint64" expr="1"/>{data}</datamodel>{states}"#
        );
        let more = r#"initial="a" datamodel="sce-static""#;
        Component::read(&written("ats/components", "test-component", more, &body))
    }

    /// What arrives on the port, of the message it takes, each at its millisecond.
    struct Sends {
        port: String,
        takes: String,
        queue: Vec<(i64, Vec<u8>)>,
    }

    impl SystemAdapter for Sends {
        fn start(&mut self) -> Result<Clock, TestSystemFailure> {
            Ok(Clock::Virtual)
        }

        fn send(
            &mut self,
            _: &str,
            crossing: &Crossing,
            now: Instant,
        ) -> Result<(), TestSystemFailure> {
            // A reset is confirmed a millisecond after it, by the number it has.
            if let Crossing::Octets { octets, .. } = crossing {
                let answer = confirm(octets[octets.len() - 1], 0);
                self.queue.push((now / 1000 + 1, answer));
            }
            Ok(())
        }

        fn next_input(
            &mut self,
            _until: Option<Instant>,
        ) -> Result<Option<Instant>, TestSystemFailure> {
            Ok(self.queue.iter().map(|(at, _)| at * 1000).min())
        }

        fn take_inputs_due(
            &mut self,
            now: Instant,
        ) -> Result<Vec<(String, Crossing)>, TestSystemFailure> {
            let (due, later) = self.queue.drain(..).partition(|(at, _)| at * 1000 <= now);
            self.queue = later;
            let due: Vec<(i64, Vec<u8>)> = due;
            let due = due.into_iter().map(|(_, octets)| Crossing::Octets {
                type_name: self.takes.clone(),
                octets,
            });
            Ok(due.map(|crossing| (self.port.clone(), crossing)).collect())
        }

        fn close(self: Box<Self>) -> Result<(), TestSystemFailure> {
            Ok(())
        }
    }

    /// The confirm of the command `number`, of the result `result`.
    fn confirm(number: u8, result: u8) -> Vec<u8> {
        let mut octets = vec![0xa1, 0, 0xa1, 0x67];
        octets.extend(b"confirm");
        octets.extend([0xa2, 0x66]);
        octets.extend(b"result");
        octets.extend([result, 0x6f]);
        octets.extend(b"sequence_number");
        octets.push(number);
        octets
    }

    fn run(
        component: Component,
        queue: Vec<(i64, Vec<u8>)>,
        given: &[(&str, Value)],
    ) -> TestCaseResult {
        let port = component.ports[0].id.clone();
        let takes = component.ports[0].of.takes[0].clone();
        let of_type = |ids: Vec<String>| [("It".to_string(), ids)].into_iter().collect();
        let configuration = Configuration {
            mtc_type: "It".to_string(),
            ports_of_type: of_type(component.ports.iter().map(|port| port.id.clone()).collect()),
            timers_of_type: of_type(
                component
                    .timers
                    .iter()
                    .map(|timer| timer.id.clone())
                    .collect(),
            ),
            mappings: vec![(Endpoint::new("mtc", &*port), port.clone())],
            ..Configuration::default()
        };
        let mut parameters = ModuleParameters::default();
        for (id, value) in given {
            parameters.set(*id, value.clone());
        }
        let component = Arc::new(component);
        TestCaseRun::new(
            configuration,
            Arc::new(move |_| Some(Box::new(component.machine()) as Box<dyn ComponentMachine>)),
            Box::new(Sends { port, takes, queue }),
            Some(i64::try_from(Duration::from_secs(60).as_micros()).unwrap()),
            parameters,
        )
        .with_codecs(sce_rust_runtime::test::Codecs { decode, encode })
        .run()
        .expect("an adapter that fails at nothing")
    }

    fn reason(result: &TestCaseResult, kind: LogKind) -> &str {
        let line = result.log.iter().find(|line| line.kind == kind);
        &line.expect("a line of the log").detail
    }

    #[test]
    fn a_port_type_lists_a_codec_s_messages_and_those_that_are_their_octets() {
        let read = |message: &str| {
            let import = r#"<sce:import kind="codec" src="../../tmp/tmp_upper.scxml" as="Upper"/>"#;
            let body = format!("{import}{message}");
            PortType::read(&written("ats/ports", "test-port-type", "", &body))
        };
        let port = read(
            r#"<sce:message type="Upper" direction="inout"/>
               <sce:message type="octets" max-size="16" direction="out"/>"#,
        );
        let port = port.unwrap();
        assert_eq!(port.takes, ["tmp_upper"]);
        assert_eq!(port.sends, ["tmp_upper", "octets_16"]);
        let unbounded = read(r#"<sce:message type="octets" direction="out"/>"#);
        assert!(unbounded.unwrap_err().contains("max-size"));
        let bounded = read(r#"<sce:message type="Upper" max-size="16" direction="out"/>"#);
        assert!(bounded.unwrap_err().contains("a bound of its own"));
    }

    #[test]
    fn a_component_sends_waits_and_judges() {
        let states = r#"
            <state id="a">
              <onentry>
                <assign location="seq" expr="seq + 6"/>
                <send type="http://sce.dev/ext/test-port" target="ut" sce:test-template="Reset"
                      sce:template-args="seq"/>
                <sce:start-timer timer="t"/>
              </onentry>
              <transition sce:receive="ut" sce:test-template="ConfirmOf" sce:template-args="other"
                          target="b">
                <sce:setverdict value="fail"/>
              </transition>
              <transition sce:receive="ut" sce:test-template="ConfirmOf" sce:template-args="seq"
                          cond="n === 2" target="b">
                <sce:setverdict value="fail"/>
              </transition>
              <transition sce:receive="ut" sce:test-template="ConfirmOf" sce:template-args="seq"
                          target="b">
                <if cond="_event.data.pdu.kind === Kind.indication">
                  <sce:setverdict value="fail"/>
                </if>
                <if cond="_event.data.pdu.kind === Kind.confirm">
                  <assign location="other" expr="_event.data.pdu.sequence_number"/>
                </if>
                <assign location="n" expr="n + 1"/>
                <sce:stop-timer timer="t"/>
              </transition>
              <transition sce:timeout="t" target="b"/>
            </state>
            <state id="b">
              <transition cond="other === 7 &amp;&amp; n === 2" target="c">
                <sce:setverdict value="pass" reason="name"/>
              </transition>
            </state>
            <final id="c"/>"#;
        let data = r#"<data id="other" sce:type="uint64" expr="0"/>
                      <data id="name" sce:type="string[8]" sce:module-parameter="true"/>"#;
        let component = component(data, states).unwrap();
        assert_eq!(component.module_parameters().collect::<Vec<_>>(), ["name"]);
        let given = [("name", Value::Text("as given".to_string()))];
        let result = run(component, Vec::new(), &given);
        assert_eq!(result.verdict, Verdict::Pass, "{:?}", result.log);
        assert!(reason(&result, LogKind::Verdict).contains("as given"));
        assert_eq!(
            result.ended_at, 1000,
            "the timer that was stopped is not waited for"
        );
    }

    #[test]
    fn a_branch_of_no_target_stays_and_a_timer_ends_the_wait() {
        let states = r#"
            <state id="a">
              <onentry><sce:start-timer timer="bare" duration="50ms"/></onentry>
              <transition cond="n === 16" target="b"><sce:setverdict value="inconclusive"/></transition>
              <transition sce:receive="ut"><assign location="n" expr="n * 2"/></transition>
              <transition sce:timeout="bare" cond="n === 8" target="b">
                <sce:setverdict value="pass"/>
              </transition>
              <transition sce:timeout="bare" target="b"><sce:setverdict value="fail"/></transition>
            </state>
            <final id="b"/>"#;
        let sends = [10, 20, 30].map(|at| (at, confirm(1, 0)));
        let result = run(component("", states).unwrap(), sends.to_vec(), &[]);
        assert_eq!((result.verdict, result.ended_at), (Verdict::Pass, 50_000));
        let result = run(component("", states).unwrap(), sends[..2].to_vec(), &[]);
        assert_eq!(result.verdict, Verdict::Fail);
        // The branch with no event is taken as soon as a branch that stays opens it.
        let sends = [10, 20, 30, 40].map(|at| (at, confirm(1, 0)));
        let result = run(component("", states).unwrap(), sends.to_vec(), &[]);
        assert_eq!(
            (result.verdict, result.ended_at),
            (Verdict::Inconclusive, 40_000)
        );
    }

    #[test]
    fn a_timer_takes_its_time_from_the_module_parameters() {
        let states = r#"
            <state id="a">
              <onentry><sce:start-timer timer="bare" durationexpr="(lease / count + 500) / 1000"/></onentry>
              <transition sce:timeout="bare" target="b"><sce:setverdict value="pass"/></transition>
            </state>
            <final id="b"/>"#;
        let data = r#"<data id="lease" sce:type="uint32" sce:module-parameter="true"/>
                      <data id="count" sce:type="uint8" sce:module-parameter="true"/>"#;
        let given = |count: &str| {
            let text = |value: &str| Value::Text(value.to_string());
            [("lease", text("10000")), ("count", text(count))]
        };
        let result = run(component(data, states).unwrap(), Vec::new(), &given("3"));
        assert_eq!(result.verdict, Verdict::Pass, "{:?}", result.log);
        assert_eq!(result.ended_at, 3_833_333, "rounded once, and down");
        let result = run(component(data, states).unwrap(), Vec::new(), &given("0"));
        assert_eq!(result.verdict, Verdict::Error, "{:?}", result.log);
        assert!(reason(&result, LogKind::Error).contains("divides by zero"));
    }

    #[test]
    fn a_list_of_the_message_is_walked_item_by_item() {
        let body = r#"
            <sce:import kind="test-port-type" src="../ports/wire_port.scxml" as="Port"/>
            <sce:import kind="codec" src="../../codecs/wire/stream_batch.scxml" as="StreamBatch"/>
            <sce:import kind="test-template" src="../templates/open_syn_any.scxml" as="OpenSyn"/>
            <sce:test-port id="link" type="Port"/>
            <datamodel><data id="n" sce:type="uint64" expr="1"/></datamodel>
            <state id="a">
              <transition sce:receive="link" sce:test-template="OpenSyn" target="b">
                <foreach array="_event.data.batch.messages" item="message">
                  <if cond="message.arm.arm === transport_message_arm_tag.close">
                    <assign location="n" expr="0"/>
                  </if>
                  <if cond="message.arm.arm === transport_message_arm_tag.open">
                    <assign location="n" expr="n * 2 + message.arm.initial_sn"/>
                  </if>
                </foreach>
              </transition>
            </state>
            <state id="b">
              <transition cond="n === 7" target="c"><sce:setverdict value="pass"/></transition>
              <transition target="c"><sce:setverdict value="fail"/></transition>
            </state>
            <final id="c"/>"#;
        let more = r#"initial="a" datamodel="sce-static""#;
        let component = Component::read(&written("ats/components", "test-component", more, body));
        // An OpenSyn of the sequence number 5.
        let sends = vec![(10, vec![5, 0, 0x02, 1, 5, 1, 0xaa])];
        let result = run(component.unwrap(), sends, &[]);
        assert_eq!(result.verdict, Verdict::Pass, "{:?}", result.log);
    }

    #[test]
    fn what_goes_wrong_in_a_component_ends_the_run_with_error() {
        let start = |content: &str| {
            format!(
                r#"<state id="a"><onentry>{content}</onentry>
                   <transition cond="n &lt; 2" target="b"/></state><final id="b"/>"#
            )
        };
        let given = |value: Value| vec![("read", value)];
        let read = r#"<data id="read" sce:type="uint8" sce:module-parameter="true"/>"#;
        for (data, states, given, why) in [
            (
                "",
                start(r#"<assign location="n" expr="n * 256"/>"#),
                vec![],
                "a: n: 256 is past",
            ),
            (
                "",
                start(r#"<assign location="n" expr="n / 0"/>"#),
                vec![],
                "is no number",
            ),
            (
                "",
                r#"<state id="a"><transition target="a"/></state>"#.to_string(),
                vec![],
                "do not end",
            ),
            (read, start(""), vec![], "'read'"),
            (
                read,
                start(""),
                given(Value::Text("256".to_string())),
                "read: \"256\"",
            ),
            (
                read,
                start(""),
                given(Value::Bool(true)),
                "read is given no text",
            ),
        ] {
            let result = run(component(data, &states).unwrap(), Vec::new(), &given);
            assert_eq!(result.verdict, Verdict::Error, "{why}");
            let said = reason(&result, LogKind::Error);
            assert!(said.contains(why), "{why}: {said}");
        }
    }

    #[test]
    fn a_component_that_does_not_hold_together_is_refused() {
        let states = |body: &str| format!(r#"<state id="a">{body}</state><final id="b"/>"#);
        let entry = |content: &str| states(&format!("<onentry>{content}</onentry>"));
        let given = r#"<data id="given" sce:type="uint8" sce:module-parameter="true"/>"#;
        let taken = |content: &str| {
            states(&format!(
                r#"<transition sce:receive="ut" sce:test-template="ConfirmOf"
                    sce:template-args="seq">{content}</transition>"#
            ))
        };
        let send = r#"<send type="http://sce.dev/ext/test-port" target="ut""#;
        for (body, why) in [
            (states(r#"<transition target="c"/>"#), "c is no state"),
            (
                states(r#"<transition sce:receive="link"/>"#),
                "link is no port",
            ),
            (states(r#"<transition sce:timeout="u"/>"#), "u is no timer"),
            (
                states(r#"<transition sce:receive="ut" sce:timeout="t"/>"#),
                "more than one event",
            ),
            (states(r#"<transition cond="n"/>"#), "no truth value"),
            (states(r#"<transition event="x"/>"#), "states event"),
            (states("<onexit/>"), "<onexit> is no part"),
            (r#"<final id="b"/>"#.to_string(), "a is no state"),
            (
                states(r#"<transition sce:receive="ut" sce:test-template="Close"/>"#),
                "its port does not carry",
            ),
            (
                states(r#"<transition sce:receive="ut" sce:test-template="ConfirmOf"/>"#),
                "not given the values",
            ),
            (
                states(
                    r#"<transition sce:receive="ut" sce:test-template="ConfirmOf"
                                   sce:template-args="n"/>"#,
                ),
                "not given the values",
            ),
            (
                states(
                    r#"<transition sce:receive="ut"><assign location="seq"
                         expr="_event.data.pdu.sequence_number"/></transition>"#,
                ),
                "is no expression",
            ),
            (
                taken(r#"<assign location="seq" expr="_event.data.pdu.sequence_number"/>"#),
                "proves the case",
            ),
            (taken(r#"<if cond="n"/>"#), "no truth value"),
            (taken("<if/>"), "states no cond"),
            (
                taken(r#"<foreach array="n" item="m"/>"#),
                "no list of a message",
            ),
            (
                taken(r#"<foreach array="_event.data.pdu" item="m"/>"#),
                "no list to walk",
            ),
            (
                states(
                    r#"<transition sce:receive="ut" sce:test-template="ConfirmOf"
                         sce:template-args="seq" sce:value-redirect="n := pdu"/>"#,
                ),
                "states value-redirect",
            ),
            (
                entry(r#"<assign location="m" expr="1"/>"#),
                "m is no variable",
            ),
            (
                entry(r#"<assign location="n" expr="true"/>"#),
                "a value it cannot hold",
            ),
            (
                entry(r#"<assign location="given" expr="1"/>"#),
                "a module parameter",
            ),
            (
                entry(r#"<sce:start-timer timer="bare"/>"#),
                "bare has no time",
            ),
            (
                entry(r#"<sce:start-timer timer="t" duration="1h"/>"#),
                "no duration",
            ),
            (
                entry(r#"<sce:start-timer timer="t" duration="1s" durationexpr="1"/>"#),
                "two times",
            ),
            (
                entry(r#"<sce:start-timer timer="t" durationexpr="given / n"/>"#),
                "n is no integer module parameter",
            ),
            (
                entry(r#"<sce:start-timer timer="t" durationexpr="given / other"/>"#),
                "is no expression",
            ),
            (
                entry(r#"<sce:start-timer timer="t" durationexpr="given % 2"/>"#),
                "no part of a duration",
            ),
            (
                entry(r#"<sce:setverdict value="error"/>"#),
                "error is no verdict",
            ),
            (
                entry(r#"<sce:setverdict value="pass" reason="n"/>"#),
                "n\" is no text",
            ),
            (entry("<raise/>"), "<raise> is no content"),
            (
                entry(&format!(
                    r#"{send} sce:test-template="ConfirmOf" sce:template-args="seq"/>"#
                )),
                "its port does not carry",
            ),
            (entry(r#"<send type="x" target="ut"/>"#), "elsewhere"),
        ] {
            let refused = component(given, &body).unwrap_err();
            assert!(refused.contains(why), "{body}: {refused}");
        }
        let refused = component(r#"<data id="x" sce:type="uint8"/>"#, &states("")).unwrap_err();
        assert!(refused.contains("x starts with nothing"), "{refused}");
    }
}
