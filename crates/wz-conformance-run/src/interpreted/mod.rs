// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The test cases as their documents say them: the machine that carries the documents of the suite
//! (`conformance/suite/`) to a verdict.
//!
//! A test case is written once, in the documents of SCE's test profile, and nothing here names one.
//! The units SCE generates of the same documents are to take the place of this module whole: what
//! it gives the rest of the crate is one [`Executable`] of a prepared test case.

mod cbor;
mod component;
mod control;
mod expression;
mod source;
mod template;
mod value;
mod wire;

use std::collections::BTreeMap;
use std::sync::{Arc, OnceLock};

use sce_rust_runtime::json::Value;
use sce_rust_runtime::test::{
    CodecRefusal, Codecs, ComponentMachine, Configuration, Crossing, Endpoint, Message,
    ModuleParameters, PortMessage, SystemPort, TestCase, TracePayload, TraceRefusal,
};
use wz_conformance_suite::ats::{case_needs, case_path, committed_suite_document, SUITE_PATH};
use wz_conformance_suite::documents::DOCUMENTS;
use wz_conformance_suite::structure::Structure;

use crate::catalog::Prepared;
use crate::execute::{Channel, Executable, TestLink};
use crate::AdapterControl;

use cbor::Cbor;
use component::{Component, PortType};
use source::{attribute, is, only, required, Source};
use value::{message, Datum, Record, Type};
use wire::Wire;

const PORTS: &str = "ats/ports/";
/// The name of the main test component of every configuration.
const MTC: &str = "mtc";

/// The type name of the messages that are their octets, which no codec writes or reads.
const OCTETS: &str = "octets";

/// The name of the messages that are their octets, at most `most` of them.
fn octets_of(most: usize) -> String {
    format!("{OCTETS}_{most}")
}

/// Whether `name` is one [`octets_of`] gives.
fn is_octets(name: &str) -> bool {
    let most = name
        .strip_prefix(OCTETS)
        .and_then(|rest| rest.strip_prefix('_'));
    most.is_some_and(|most| most.parse::<usize>().is_ok())
}

/// The codec of a message a system port carries.
#[derive(Debug)]
struct Codec {
    path: String,
    record: Arc<Record>,
    form: Form,
}

#[derive(Debug)]
enum Form {
    Positional(Arc<Wire>),
    Cbor(Cbor),
}

impl Codec {
    fn read(path: &str) -> Result<Self, String> {
        let source = Source::read(path, "codec")?;
        let (form, record) = match attribute(source.root(), "encoding") {
            None => {
                let wire = Wire::read(&source)?;
                let record = wire.record().map_err(|why| source.wrong(why))?;
                (Form::Positional(wire), record)
            }
            Some("cbor") => {
                let cbor = Cbor::read(&source)?;
                let record = cbor.record();
                (Form::Cbor(cbor), record)
            }
            Some(other) => return Err(source.wrong(format!("the encoding {other} is not read"))),
        };
        Ok(Codec {
            path: path.to_string(),
            record,
            form,
        })
    }

    fn name(&self) -> &str {
        &self.record.name
    }

    fn record(&self) -> Arc<Record> {
        Arc::clone(&self.record)
    }

    fn decode(&self, octets: &[u8]) -> Result<Datum, String> {
        match &self.form {
            Form::Positional(wire) => wire.decode(octets),
            Form::Cbor(cbor) => cbor.decode(octets),
        }
    }

    fn encode(&self, value: &Datum) -> Result<Vec<u8>, String> {
        match &self.form {
            Form::Positional(wire) => wire.encode(value),
            Form::Cbor(cbor) => cbor.encode(value),
        }
    }
}

/// The path of every message of the kind `kind` the port types of the suite carry, each once.
fn carried(kind: &str) -> Result<Vec<String>, String> {
    let mut paths = Vec::new();
    for (path, _) in DOCUMENTS.iter().filter(|(path, _)| path.starts_with(PORTS)) {
        let port = Source::read(path, "test-port-type")?;
        for import in port.imports() {
            let import = port.import(required(import, "as")?)?;
            if import.kind == kind && !paths.contains(&import.path) {
                paths.push(import.path);
            }
        }
    }
    Ok(paths)
}

/// The codec of every message the port types of the suite carry as octets, read once: the
/// runtime's codec door is a function, which holds none.
fn codecs() -> Result<&'static [Codec], String> {
    static CODECS: OnceLock<Result<Vec<Codec>, String>> = OnceLock::new();
    let codecs = CODECS.get_or_init(|| {
        let paths = carried("codec")?;
        paths.iter().map(|path| Codec::read(path)).collect()
    });
    codecs.as_deref().map_err(String::clone)
}

/// The path and the record of every message the port types carry as a value, read once.
fn schemas() -> Result<&'static [(String, Arc<Record>)], String> {
    type Schemas = Vec<(String, Arc<Record>)>;
    static SCHEMAS: OnceLock<Result<Schemas, String>> = OnceLock::new();
    let schemas = SCHEMAS.get_or_init(|| {
        let read = carried("event-schema")?.into_iter().map(|path| {
            let record = Record::read(&Source::read(&path, "event-schema")?)?;
            Ok((path, Arc::new(record)))
        });
        read.collect()
    });
    schemas.as_deref().map_err(String::clone)
}

/// The record of the message whose document is `path`.
fn record_of(path: &str) -> Result<Arc<Record>, String> {
    if let Ok(codec) = codec(path) {
        return Ok(codec.record());
    }
    let record = schemas()?.iter().find(|(schema, _)| schema == path);
    let record = record.map(|(_, record)| Arc::clone(record));
    record.ok_or_else(|| format!("{path} is no message of a port"))
}

/// The record of the message `name`.
fn record_named(name: &str) -> Result<Arc<Record>, String> {
    if let Ok(codec) = codec_named(name) {
        return Ok(codec.record());
    }
    let record = schemas()?.iter().find(|(_, record)| record.name == name);
    let record = record.map(|(_, record)| Arc::clone(record));
    record.ok_or_else(|| format!("{name} is no message of a port"))
}

fn codec(path: &str) -> Result<&'static Codec, String> {
    let codec = codecs()?.iter().find(|codec| codec.path == path);
    codec.ok_or_else(|| format!("{path} is the codec of no message of a port"))
}

fn codec_named(name: &str) -> Result<&'static Codec, String> {
    let codec = codecs()?.iter().find(|codec| codec.name() == name);
    codec.ok_or_else(|| format!("{name} is the codec of no message of a port"))
}

fn decode(type_name: &str, octets: &[u8]) -> Option<Result<Message, CodecRefusal>> {
    let codec = codec_named(type_name).ok()?;
    let value = codec.decode(octets);
    Some(value.map(|value| message(codec.name(), value)))
}

/// A message that is its octets is encoded as them.
fn encode(message: &Message) -> Option<Result<Vec<u8>, CodecRefusal>> {
    let value = message.value_as::<Datum>()?;
    if let Datum::Octets(octets) = value {
        return Some(Ok(octets.clone()));
    }
    let codec = codec_named(message.type_name()).ok()?;
    Some(codec.encode(value))
}

/// The message `name` of a port type, which crosses as its octets or as its value.
fn port_message(name: &str) -> PortMessage {
    if codec_named(name).is_ok() || is_octets(name) {
        PortMessage::octets(name)
    } else {
        PortMessage::value(name)
    }
}

/// What a message of a record holds: the octets of a codec's, the value of any other.
fn input(
    _system_port: &str,
    type_name: &str,
    payload: &TracePayload,
) -> Result<Crossing, TraceRefusal> {
    match payload {
        TracePayload::Octets(octets) if codec_named(type_name).is_ok() => Ok(Crossing::Octets {
            type_name: type_name.to_string(),
            octets: octets.clone(),
        }),
        TracePayload::Octets(_) => Err(TraceRefusal::octets_of_no_codec(type_name)),
        TracePayload::Value(_) if codec_named(type_name).is_ok() => Err(TraceRefusal::new(
            format!("'{type_name}' is a codec type, and is recorded as its octets"),
        )),
        TracePayload::Value(value) => {
            let of = record_named(type_name).map_err(TraceRefusal::new)?;
            let value = Type::Record(of).held(value).map_err(TraceRefusal::new)?;
            Ok(Crossing::Value(message(type_name, value)))
        }
    }
}

/// What a test configuration document says.
#[derive(Debug)]
struct Setting {
    components: BTreeMap<String, Arc<Component>>,
    /// The system ports, each with its type.
    ports: Vec<(String, PortType)>,
    configuration: Configuration,
}

impl Setting {
    fn read(source: &Source) -> Result<Self, String> {
        Setting::load(source).map_err(|why| source.wrong(why))
    }

    fn load(source: &Source) -> Result<Self, String> {
        let mut setting = Setting {
            components: BTreeMap::new(),
            ports: Vec::new(),
            configuration: Configuration::default(),
        };
        for node in source.body() {
            if is(node, "mtc") {
                only(node, &["type"])?;
                let of = required(node, "type")?;
                setting.configuration.mtc_type = of.to_string();
                setting.component(source, of)?;
            } else if is(node, "system-port") {
                only(node, &["id", "type"])?;
                let of = source.imported(required(node, "type")?, "test-port-type")?;
                let port = (required(node, "id")?.to_string(), PortType::read(&of)?);
                setting.ports.push(port);
            } else if is(node, "map") {
                only(node, &["component", "port", "system-port"])?;
                let (component, port) = (required(node, "component")?, required(node, "port")?);
                let system_port = required(node, "system-port")?;
                if component != MTC {
                    return Err(format!(
                        "maps a port of {component}, which it does not create"
                    ));
                }
                if setting.ports.iter().all(|(id, _)| id != system_port) {
                    return Err(format!("{system_port} is no system port"));
                }
                let end = Endpoint::new(component, port);
                let mappings = &mut setting.configuration.mappings;
                mappings.push((end, system_port.to_string()));
            } else {
                let name = node.tag_name().name();
                return Err(format!("<{name}> is no part of a configuration this reads"));
            }
        }
        Ok(setting)
    }

    fn component(&mut self, source: &Source, of: &str) -> Result<(), String> {
        let component = Component::read(&source.imported(of, "test-component")?)?;
        let ports = component.ports.iter().map(|port| port.id.clone()).collect();
        let timers = component.timers.iter().map(|timer| timer.id.clone());
        let configuration = &mut self.configuration;
        configuration.ports_of_type.insert(of.to_string(), ports);
        let timers = timers.collect();
        configuration.timers_of_type.insert(of.to_string(), timers);
        self.components.insert(of.to_string(), Arc::new(component));
        Ok(())
    }

    /// The system ports as the runtime is told of them. A map of these documents hands its adapter
    /// nothing.
    fn system_ports(&self) -> Vec<SystemPort> {
        let of = |names: &[String]| names.iter().map(|name| port_message(name)).collect();
        let ports = self.ports.iter().map(|(id, port)| SystemPort {
            id: id.clone(),
            inputs: of(&port.takes),
            outputs: of(&port.sends),
            map_params: Vec::new(),
        });
        ports.collect()
    }

    /// The record of what comes in on the system port `id`.
    fn inbound(&self, id: &str) -> Result<String, String> {
        let port = self.ports.iter().find(|(port, _)| port == id);
        match port.map(|(_, of)| &of.takes[..]) {
            Some([one]) => Ok(one.clone()),
            Some(_) => Err(format!("{id} takes not one message")),
            None => Err(format!("{id} is no system port")),
        }
    }

    /// The adapter control port of the link on the system port `link`, if it has one. That of a
    /// component of one link is of that link. A component of several names each after the link it is
    /// of, `ac_lt1` after `lt1`, and is refused one that names none of them.
    fn control_of(&self, link: &str) -> Result<Option<AdapterControl>, String> {
        let mappings = &self.configuration.mappings;
        let Some((held, _)) = mappings.iter().find(|(_, port)| port == link) else {
            return Ok(None);
        };
        let taking = |message: &str| -> Vec<&String> {
            let of_component = mappings
                .iter()
                .filter(|(end, _)| end.component == held.component);
            let ports = of_component.map(|(_, port)| port);
            ports
                .filter(|id| {
                    let port = self.ports.iter().find(|(port, _)| port == *id);
                    port.is_some_and(|(_, of)| of.takes == [message])
                })
                .collect()
        };
        let controls = taking(control::LINK_CLOSED);
        let links = taking(&self.inbound(link)?);
        let is_of = |control: &str, link: &str| control.strip_prefix("ac_") == Some(link);
        let own = match (&controls[..], &links[..]) {
            ([], _) => None,
            ([port], [_]) => Some(*port),
            (several, [_, _, ..])
                if several
                    .iter()
                    .all(|port| links.iter().any(|link| is_of(port, link))) =>
            {
                several.iter().copied().find(|port| is_of(port, link))
            }
            _ => {
                return Err(format!(
                    "{} has not one link for one adapter control port, nor names it after one",
                    held.component
                ))
            }
        };
        Ok(own.map(|port| control::control(port.clone())))
    }
}

/// The test case `prepared` is of, ready to be executed.
pub(crate) fn executable(prepared: &Prepared) -> Result<Executable, String> {
    let entry = prepared.entry();
    let case = Source::read(&format!("ats/{}", case_path(&entry.id)), "test-case")?;
    let setting = case.imported(
        required(case.root(), "configuration")?,
        "test-configuration",
    )?;
    let setting = Setting::read(&setting)?;
    let mut module_parameters = ModuleParameters::default();
    for (id, value) in prepared.parameters() {
        module_parameters.set(id.as_str(), Value::Text(value.clone()));
    }
    let links = prepared.links().iter().map(|link| {
        Ok(TestLink {
            port: link.name.clone(),
            end: link.end,
            place: link.place.clone(),
            inbound: setting.inbound(&link.name)?,
            control: setting.control_of(&link.name)?,
        })
    });
    let links = links.collect::<Result<_, String>>()?;
    let limits = Structure::committed()?.tmp.limits;
    let upper_tester = case_needs(&entry.id)?.upper_tester.map(|port| {
        Ok::<_, String>(Channel {
            inbound: setting.inbound(&port)?,
            port,
            max_octets: u32::try_from(limits.message).map_err(|e| e.to_string())?,
        })
    });
    let read = setting.components.values();
    let read = read.flat_map(|component| component.module_parameters());
    let read = read.map(ToString::to_string).collect();
    let system_ports = setting.system_ports();
    let components = setting.components;
    let description = attribute(case.root(), "description");
    let description = description.map(|text| text.split_whitespace().collect::<Vec<_>>().join(" "));
    Ok(Executable {
        suite: Source::parse(SUITE_PATH, committed_suite_document()?, "test-suite")?
            .name()?
            .to_string(),
        test_case: TestCase {
            name: case.name()?.to_string(),
            description,
            configuration: setting.configuration,
            machines: Arc::new(move |of| {
                let machine = components.get(of)?.machine();
                Some(Box::new(machine) as Box<dyn ComponentMachine>)
            }),
            module_parameters: read,
            system_ports,
            inputs: input,
            codecs: Codecs { decode, encode },
        },
        guard: entry.guard,
        module_parameters,
        upper_tester: upper_tester.transpose()?,
        links,
    })
}

#[cfg(test)]
mod tests;
