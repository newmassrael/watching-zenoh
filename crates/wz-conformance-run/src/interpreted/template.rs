// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The templates of the messages (`ats/templates/`): what a send builds and a receive matches.

use std::sync::Arc;

use super::source::{attribute, elements, is, numbered, only, required, Node, Source};
use super::value::{Datum, Field, Type};
use super::{octets_of, record_of};

#[derive(Debug)]
pub(super) struct Template {
    /// The name of the message it is of: that of its record, or of its octets.
    pub(super) record: String,
    pub(super) parameters: Vec<(String, Type)>,
    root: Matcher,
}

#[derive(Debug)]
struct Matcher {
    form: Form,
    /// The least and the most a text, a byte string or a list holds.
    least: Option<usize>,
    most: Option<usize>,
    if_present: bool,
}

#[derive(Debug)]
enum Form {
    Specific(Operand),
    Record(Vec<(String, Matcher)>),
    List(Vec<Matcher>),
    /// The case of a union, whose record holds no field where there is no matcher.
    Case(String, Option<Box<Matcher>>),
    OneOf(Vec<Matcher>),
    NoneOf(Vec<Matcher>),
    AnyValue,
    AnyValueOrNone,
    Range(Option<Operand>, Option<Operand>),
    Omit,
    /// Another template, its parameters bound to these of this one.
    Of(Arc<Template>, Vec<usize>),
}

#[derive(Debug)]
enum Operand {
    Value(Datum),
    Parameter(usize),
}

impl Template {
    pub(super) fn read(path: &str) -> Result<Arc<Self>, String> {
        let source = Source::read(path, "test-template")?;
        let read = Template::load(&source).map_err(|why| source.wrong(why))?;
        Ok(Arc::new(read))
    }

    fn load(source: &Source) -> Result<Self, String> {
        let of = required(source.root(), "type")?;
        let (name, of) = if let Some(alias) = of.strip_prefix("record:") {
            let record = record_of(&source.import(alias)?.path)?;
            (record.name.clone(), Type::Record(record))
        } else {
            match Type::parse(source, of)?.0 {
                Type::Octets(most) => (octets_of(most), Type::Octets(most)),
                _ => return Err(format!("is over {of}, which is no message")),
            }
        };
        let (parameters, matchers): (Vec<_>, Vec<_>) = source
            .body()
            .into_iter()
            .partition(|node| node.has_tag_name("data"));
        let parameters = parameters.into_iter().map(|node| {
            only(node, &["id", "type", "direction"])?;
            let (of, _) = Type::parse(source, required(node, "type")?)?;
            Ok((required(node, "id")?.to_string(), of))
        });
        let parameters = parameters.collect::<Result<Vec<_>, String>>()?;
        let [root] = matchers[..] else {
            return Err("holds not one matcher".to_string());
        };
        let reading = Reading {
            source,
            parameters: &parameters,
        };
        let root = reading.matcher(root, &of, false)?;
        Ok(Template {
            record: name,
            parameters,
            root,
        })
    }

    pub(super) fn matches(&self, value: &Datum, arguments: &[Datum]) -> bool {
        self.root.matches(Some(value), arguments)
    }

    /// The one value the template matches; refused for a template that matches more.
    pub(super) fn build(&self, arguments: &[Datum]) -> Result<Datum, String> {
        self.root
            .build(arguments)?
            .ok_or_else(|| "it builds nothing".to_string())
    }

    /// Whether it matches one value alone, so that a send may name it.
    pub(super) fn is_specific(&self) -> bool {
        self.root.is_specific()
    }
}

struct Reading<'a> {
    source: &'a Source,
    parameters: &'a [(String, Type)],
}

impl Reading<'_> {
    fn matcher(&self, node: Node<'_>, of: &Type, optional: bool) -> Result<Matcher, String> {
        let read = |known: &[&str]| {
            only(
                node,
                &[&["field", "length-min", "length-max", "ifpresent"], known].concat(),
            )
        };
        let name = node.tag_name().name();
        let unfit = || format!("<{name}> stands where a value of another type does");
        let items = || {
            let items = elements(node).map(|item| self.matcher(item, of, false));
            items.collect::<Result<Vec<_>, _>>()
        };
        let form = match name {
            "specific" => {
                read(&["value", "param"])?;
                Form::Specific(self.operand(node, of)?)
            }
            "record-match" => {
                read(&[])?;
                let Type::Record(record) = of else {
                    return Err(unfit());
                };
                Form::Record(self.fields(node, &record.fields)?)
            }
            "list-match" => {
                read(&[])?;
                let Type::List(of, most) = of else {
                    return Err(unfit());
                };
                let items = elements(node).map(|item| self.matcher(item, of, false));
                let items = items.collect::<Result<Vec<_>, _>>()?;
                if items.len() > *most {
                    return Err(format!("a list of more than {most}"));
                }
                Form::List(items)
            }
            "union-match" => {
                read(&["variant"])?;
                let Type::Union(union) = of else {
                    return Err(unfit());
                };
                let variant = required(node, "variant")?;
                let record = union.case(variant);
                let record = record.ok_or_else(|| format!("{variant} is no case there"))?;
                let held = elements(node).next();
                if held.is_none() && !record.fields.is_empty() {
                    return Err(format!("nothing matches the record of {variant}"));
                }
                let of = Type::Record(Arc::clone(record));
                let held = held
                    .map(|held| self.matcher(held, &of, false))
                    .transpose()?;
                Form::Case(variant.to_string(), held.map(Box::new))
            }
            "value-list" => {
                read(&[])?;
                Form::OneOf(items()?)
            }
            "complement" => {
                read(&[])?;
                Form::NoneOf(items()?)
            }
            "any-value" => {
                read(&[])?;
                Form::AnyValue
            }
            "any-value-or-none" | "omit" if !optional => {
                return Err(format!("<{name}> of what is always there"));
            }
            "any-value-or-none" => {
                read(&[])?;
                Form::AnyValueOrNone
            }
            "omit" => {
                read(&[])?;
                Form::Omit
            }
            "value-range" => {
                read(&[])?;
                if !matches!(of, Type::Integer(_)) {
                    return Err(unfit());
                }
                let end = |name: &str| {
                    let end = elements(node).find(|end| is(*end, name));
                    end.map(|end| self.operand(end, of)).transpose()
                };
                Form::Range(end("lower")?, end("upper")?)
            }
            "template-ref" => {
                read(&["template", "args"])?;
                self.referenced(node, of)?
            }
            other => return Err(format!("<{other}> is no matcher this reads")),
        };
        let length = |name| -> Result<Option<usize>, String> {
            let length = numbered(node, name)?;
            if length.is_some() && !matches!(of, Type::Text(_) | Type::Octets(_) | Type::List(..)) {
                return Err(format!("{name} of what has no length"));
            }
            Ok(length.and_then(|length| usize::try_from(length).ok()))
        };
        Ok(Matcher {
            form,
            least: length("length-min")?,
            most: length("length-max")?,
            if_present: match attribute(node, "ifpresent") {
                None => false,
                Some("true") if optional => true,
                Some(_) => return Err("ifpresent of what is always there".to_string()),
            },
        })
    }

    /// The matcher of every field of a record, each once.
    fn fields(&self, node: Node<'_>, of: &[Field]) -> Result<Vec<(String, Matcher)>, String> {
        let mut out: Vec<(String, Matcher)> = Vec::new();
        for held in elements(node) {
            let id = required(held, "field")?;
            let field = of.iter().find(|field| field.id == id);
            let field = field.ok_or_else(|| format!("{id} is no field of the record"))?;
            if out.iter().any(|(seen, _)| seen == id) {
                return Err(format!("{id} is matched twice"));
            }
            let matcher = self.matcher(held, &field.of, field.optional);
            out.push((
                id.to_string(),
                matcher.map_err(|why| format!("{id}: {why}"))?,
            ));
        }
        let unmatched = of
            .iter()
            .find(|field| out.iter().all(|(seen, _)| *seen != field.id));
        match unmatched {
            None => Ok(out),
            Some(field) => Err(format!("nothing matches {}", field.id)),
        }
    }

    fn parameter(&self, name: &str, of: &Type) -> Result<usize, String> {
        let at = self.parameters.iter().position(|(id, _)| id == name);
        let at = at.ok_or_else(|| format!("{name} is no parameter"))?;
        if self.parameters[at].1 != *of {
            return Err(format!("{name} is of another type than what it stands for"));
        }
        Ok(at)
    }

    fn operand(&self, node: Node<'_>, of: &Type) -> Result<Operand, String> {
        match (attribute(node, "value"), attribute(node, "param")) {
            (Some(value), None) => of.literal(value).map(Operand::Value),
            (None, Some(name)) => self.parameter(name, of).map(Operand::Parameter),
            _ => Err("states not one of a value and a parameter".to_string()),
        }
    }

    fn referenced(&self, node: Node<'_>, of: &Type) -> Result<Form, String> {
        let template = self.source.import(required(node, "template")?)?;
        let template = Template::read(&template.path)?;
        if !matches!(of, Type::Record(record) if record.name == template.record) {
            return Err("refers to a template of another message".to_string());
        }
        let names = attribute(node, "args").unwrap_or_default();
        let names: Vec<&str> = names.split_whitespace().collect();
        if names.len() != template.parameters.len() {
            return Err("binds not every parameter of the template it names".to_string());
        }
        let bound = names.iter().zip(&template.parameters);
        let bound = bound.map(|(name, (_, of))| self.parameter(name, of));
        Ok(Form::Of(
            Arc::clone(&template),
            bound.collect::<Result<_, _>>()?,
        ))
    }
}

impl Operand {
    fn value<'a>(&'a self, arguments: &'a [Datum]) -> &'a Datum {
        match self {
            Operand::Value(value) => value,
            Operand::Parameter(at) => &arguments[*at],
        }
    }
}

fn bound(arguments: &[Datum], to: &[usize]) -> Vec<Datum> {
    to.iter().map(|at| arguments[*at].clone()).collect()
}

impl Matcher {
    fn matches(&self, value: Option<&Datum>, arguments: &[Datum]) -> bool {
        let Some(value) = value else {
            return self.if_present || matches!(self.form, Form::Omit | Form::AnyValueOrNone);
        };
        let length = match value {
            Datum::Text(text) => text.chars().count(),
            Datum::Octets(octets) => octets.len(),
            Datum::List(items) => items.len(),
            _ => 0,
        };
        if self.least.is_some_and(|least| length < least)
            || self.most.is_some_and(|most| length > most)
        {
            return false;
        }
        let any = |items: &[Matcher]| {
            items
                .iter()
                .any(|item| item.matches(Some(value), arguments))
        };
        match (&self.form, value) {
            (Form::Specific(operand), value) => operand.value(arguments) == value,
            (Form::Record(fields), value) => fields
                .iter()
                .all(|(id, matcher)| matcher.matches(value.field(id), arguments)),
            (Form::List(matchers), Datum::List(items)) => {
                matchers.len() == items.len()
                    && matchers
                        .iter()
                        .zip(items)
                        .all(|(matcher, item)| matcher.matches(Some(item), arguments))
            }
            (Form::Case(variant, held), Datum::Case(case, record)) => {
                variant == case
                    && held
                        .iter()
                        .all(|held| held.matches(Some(record), arguments))
            }
            (Form::OneOf(items), _) => any(items),
            (Form::NoneOf(items), _) => !any(items),
            (Form::AnyValue | Form::AnyValueOrNone, _) => true,
            (Form::Range(lower, upper), Datum::Integer(number)) => {
                let end = |end: &Option<Operand>, holds: fn(u64, u64) -> bool| match end {
                    None => true,
                    Some(end) => match end.value(arguments) {
                        Datum::Integer(end) => holds(*number, *end),
                        _ => false,
                    },
                };
                end(lower, |number, end| number >= end) && end(upper, |number, end| number <= end)
            }
            (Form::Of(template, to), value) => template.matches(value, &bound(arguments, to)),
            (Form::Omit | Form::List(_) | Form::Case(..) | Form::Range(..), _) => false,
        }
    }

    fn is_specific(&self) -> bool {
        self.least.is_none()
            && self.most.is_none()
            && !self.if_present
            && match &self.form {
                Form::Specific(_) | Form::Omit => true,
                Form::Record(fields) => fields.iter().all(|(_, held)| held.is_specific()),
                Form::List(items) => items.iter().all(Matcher::is_specific),
                Form::Case(_, held) => held.iter().all(|held| held.is_specific()),
                Form::Of(template, _) => template.is_specific(),
                Form::OneOf(_)
                | Form::NoneOf(_)
                | Form::AnyValue
                | Form::AnyValueOrNone
                | Form::Range(..) => false,
            }
    }

    fn build(&self, arguments: &[Datum]) -> Result<Option<Datum>, String> {
        let one = |matcher: &Matcher| {
            let built = matcher.build(arguments)?;
            built.ok_or_else(|| "nothing is built where a value stands".to_string())
        };
        Ok(Some(match &self.form {
            Form::Specific(operand) => operand.value(arguments).clone(),
            Form::Omit => return Ok(None),
            Form::Record(fields) => {
                let fields = fields
                    .iter()
                    .map(|(id, matcher)| Ok((id.clone(), matcher.build(arguments)?)));
                Datum::Record(fields.collect::<Result<_, String>>()?)
            }
            Form::List(items) => Datum::List(items.iter().map(one).collect::<Result<_, _>>()?),
            Form::Case(variant, held) => {
                let record = match held {
                    Some(held) => one(held)?,
                    None => Datum::Record(Vec::new()),
                };
                Datum::Case(variant.clone(), Box::new(record))
            }
            Form::Of(template, to) => template.build(&bound(arguments, to))?,
            _ => return Err("it matches more than one value".to_string()),
        }))
    }
}

#[cfg(test)]
mod tests {
    use wz_conformance_suite::documents::DOCUMENTS;

    use super::super::codec_named;
    use super::super::source::tests::written;
    use super::*;

    /// A template over what the upper tester sends, whose datamodel and matcher these are.
    fn template(data: &str, matcher: &str) -> Result<Template, String> {
        let body = format!(
            r#"<sce:import kind="codec" src="../../tmp/tmp_upper.scxml" as="Upper"/>
               <sce:import kind="test-template" src="confirm_of.scxml" as="ConfirmOf"/>
               <sce:import kind="test-template" src="close_of.scxml" as="CloseOf"/>
               <datamodel>{data}</datamodel>{matcher}"#
        );
        let more = r#"sce:type="record:Upper""#;
        Template::load(&written("ats/templates", "test-template", more, &body))
    }

    /// The matcher of a confirm, whose fields are matched by `fields` where it names them.
    fn confirm(fields: &[(&str, &str)]) -> String {
        let plain = [
            (
                "sequence_number",
                "<sce:any-value field='sequence_number'/>",
            ),
            ("result", "<sce:any-value field='result'/>"),
            ("handle", "<sce:any-value-or-none field='handle'/>"),
            ("detail", "<sce:any-value-or-none field='detail'/>"),
            ("answer", "<sce:any-value-or-none field='answer'/>"),
            (
                "timestamp_time",
                "<sce:any-value-or-none field='timestamp_time'/>",
            ),
            (
                "timestamp_id",
                "<sce:any-value-or-none field='timestamp_id'/>",
            ),
        ];
        let matched: String = plain
            .iter()
            .map(|(id, plain)| {
                let own = fields.iter().find(|(field, _)| field == id);
                own.map_or(*plain, |(_, own)| own)
            })
            .collect();
        format!(
            "<sce:record-match><sce:union-match field='pdu' variant='confirm'>\
             <sce:record-match>{matched}</sce:record-match></sce:union-match></sce:record-match>"
        )
    }

    fn message(fields: &[(&str, Datum)]) -> Datum {
        let ids = [
            "sequence_number",
            "result",
            "handle",
            "detail",
            "answer",
            "timestamp_time",
            "timestamp_id",
        ];
        let fields = ids.iter().map(|id| {
            let held = fields.iter().find(|(field, _)| field == id);
            (id.to_string(), held.map(|(_, value)| value.clone()))
        });
        let record = Datum::Record(fields.collect());
        let union = Datum::Case("confirm".to_string(), Box::new(record));
        Datum::Record(vec![("pdu".to_string(), Some(union))])
    }

    fn of(number: u64, result: &str) -> Vec<(&'static str, Datum)> {
        vec![
            ("sequence_number", Datum::Integer(number)),
            ("result", Datum::Variant(result.to_string())),
        ]
    }

    #[test]
    fn every_template_of_the_suite_is_read() {
        let of_suite = |(path, _): &&(&str, &str)| path.starts_with("ats/templates/");
        let templates: Vec<_> = DOCUMENTS.iter().filter(of_suite).collect();
        assert!(!templates.is_empty());
        for (path, _) in templates {
            let template = Template::read(path).unwrap();
            let sends = path.contains("/send_");
            assert_eq!(template.is_specific(), sends, "{path}");
        }
    }

    #[test]
    fn a_template_of_octets_is_those_it_writes() {
        let read = |of: &str, matcher: &str| {
            let more = format!(r#"sce:type="{of}""#);
            Template::load(&written("ats/templates", "test-template", &more, matcher))
        };
        let template = read("bytes[4]", r#"<sce:specific value="0200ff10"/>"#).unwrap();
        assert_eq!(template.record, "octets_4");
        assert!(template.is_specific());
        let built = template.build(&[]).unwrap();
        assert_eq!(built, Datum::Octets(vec![2, 0, 0xff, 0x10]));
        let longer = read("bytes[2]", r#"<sce:specific value="0200ff"/>"#);
        assert!(longer.unwrap_err().contains("past the 2"));
        let other = read("string[4]", r#"<sce:specific value="a"/>"#);
        assert!(other.unwrap_err().contains("is no message"));
    }

    #[test]
    fn a_declare_of_a_qos_is_told_apart_beside_one_other_message() {
        // Each undeclares the subscriber 1.
        const DEFAULT: [u8; 5] = [0x9e, 0x21, 0x05, 0x03, 1];
        const OTHER: [u8; 5] = [0x9e, 0x21, 0x08, 0x03, 1];
        const PLAIN: [u8; 3] = [0x1e, 0x03, 1];
        let template = Template::read("ats/templates/declare_of_qos.scxml").unwrap();
        let codec = codec_named(&template.record).unwrap();
        let matches = |messages: &[&[u8]]| {
            let frame = [&[0x25, 0], &messages.concat()[..]].concat();
            let length = u16::try_from(frame.len()).unwrap().to_le_bytes();
            let batch = codec.decode(&[&length[..], &frame].concat()).unwrap();
            template.matches(&batch, &[Datum::Integer(5)])
        };
        assert!(matches(&[&DEFAULT]));
        assert!(matches(&[&DEFAULT, &PLAIN]));
        assert!(matches(&[&OTHER, &DEFAULT]));
        assert!(!matches(&[&OTHER]));
        assert!(!matches(&[&PLAIN, &OTHER]));
        assert!(!matches(&[&PLAIN, &PLAIN, &DEFAULT]));
    }

    #[test]
    fn a_matcher_holds_a_field_to_what_it_says() {
        let text = |text: &str| Datum::Text(text.to_string());
        let ok = |field: &'static str, value: Datum| {
            let mut fields = of(1, "ok");
            fields.push((field, value));
            message(&fields)
        };
        let plain = || message(&of(1, "ok"));
        for (field, matcher, value, expected) in [
            (
                "result",
                "<sce:specific field='result' value='ok'/>",
                plain(),
                true,
            ),
            (
                "result",
                "<sce:specific field='result' value='failed'/>",
                plain(),
                false,
            ),
            (
                "result",
                "<sce:value-list field='result'><sce:specific value='failed'/>\
                 <sce:specific value='ok'/></sce:value-list>",
                plain(),
                true,
            ),
            (
                "result",
                "<sce:complement field='result'><sce:specific value='ok'/></sce:complement>",
                plain(),
                false,
            ),
            ("handle", "<sce:any-value field='handle'/>", plain(), false),
            (
                "handle",
                "<sce:any-value field='handle'/>",
                ok("handle", Datum::Integer(1)),
                true,
            ),
            ("handle", "<sce:omit field='handle'/>", plain(), true),
            (
                "handle",
                "<sce:omit field='handle'/>",
                ok("handle", Datum::Integer(1)),
                false,
            ),
            (
                "handle",
                "<sce:specific field='handle' value='2' ifpresent='true'/>",
                plain(),
                true,
            ),
            (
                "handle",
                "<sce:specific field='handle' value='2' ifpresent='true'/>",
                ok("handle", Datum::Integer(1)),
                false,
            ),
            (
                "handle",
                "<sce:value-range field='handle'><sce:lower value='2'/><sce:upper value='3'/>\
                 </sce:value-range>",
                ok("handle", Datum::Integer(3)),
                true,
            ),
            (
                "handle",
                "<sce:value-range field='handle'><sce:lower value='2'/></sce:value-range>",
                ok("handle", Datum::Integer(1)),
                false,
            ),
            (
                "handle",
                "<sce:value-range field='handle'><sce:upper value='3'/></sce:value-range>",
                ok("handle", Datum::Integer(4)),
                false,
            ),
            (
                "detail",
                "<sce:any-value field='detail' sce:length-min='2' sce:length-max='3'/>",
                ok("detail", text("\u{e9}\u{e9}\u{e9}")),
                true,
            ),
            (
                "detail",
                "<sce:any-value field='detail' sce:length-min='2'/>",
                ok("detail", text("a")),
                false,
            ),
            (
                "answer",
                "<sce:any-value field='answer' sce:length-max='1'/>",
                ok("answer", Datum::Octets(vec![1, 2])),
                false,
            ),
        ] {
            let template = template("", &confirm(&[(field, matcher)]));
            let template = template.unwrap_or_else(|why| panic!("{matcher}: {why}"));
            assert_eq!(
                template.matches(&value, &[]),
                expected,
                "{matcher}: {value:?}"
            );
        }
        let other = Datum::Case(
            "hello_reply".to_string(),
            Box::new(Datum::Record(Vec::new())),
        );
        let other = Datum::Record(vec![("pdu".to_string(), Some(other))]);
        assert!(!template("", &confirm(&[])).unwrap().matches(&other, &[]));
    }

    #[test]
    fn a_parameter_is_bound_through_the_template_that_refers() {
        let data = r#"<data id="other" sce:type="string[9]"/><data id="seq" sce:type="uint64"/>"#;
        let refers = r#"<sce:template-ref template="ConfirmOf" args="seq"/>"#;
        let template = template(data, refers).unwrap();
        let bound = [Datum::Text(String::new()), Datum::Integer(7)];
        assert!(template.matches(&message(&of(7, "failed")), &bound));
        assert!(!template.matches(&message(&of(8, "failed")), &bound));
        assert!(!template.is_specific());
        let refused = template.build(&bound).unwrap_err();
        assert!(refused.contains("more than one value"), "{refused}");
    }

    #[test]
    fn a_template_of_one_value_builds_it() {
        let data = r#"<data id="seq" sce:type="uint64"/>"#;
        let matcher = confirm(&[
            (
                "sequence_number",
                "<sce:specific field='sequence_number' param='seq'/>",
            ),
            ("result", "<sce:specific field='result' value='ok'/>"),
            ("handle", "<sce:omit field='handle'/>"),
            ("detail", "<sce:specific field='detail' value='x'/>"),
            ("answer", "<sce:specific field='answer' value='0a'/>"),
            ("timestamp_time", "<sce:omit field='timestamp_time'/>"),
            ("timestamp_id", "<sce:omit field='timestamp_id'/>"),
        ]);
        let template = template(data, &matcher).unwrap();
        assert!(template.is_specific());
        let built = template.build(&[Datum::Integer(4)]).unwrap();
        let mut fields = of(4, "ok");
        fields.push(("detail", Datum::Text("x".to_string())));
        fields.push(("answer", Datum::Octets(vec![10])));
        assert_eq!(built, message(&fields));
        assert!(template.matches(&built, &[Datum::Integer(4)]));
    }

    #[test]
    fn a_template_that_does_not_hold_together_is_refused() {
        let data = r#"<data id="seq" sce:type="uint64"/>"#;
        let field = |id: &str, matcher: &str| confirm(&[(id, matcher)]);
        for (matcher, why) in [
            (field("handle", ""), "nothing matches handle"),
            (
                field("handle", "<sce:any-value field='none'/>"),
                "none is no field",
            ),
            (
                field("handle", "<sce:any-value field='result'/>"),
                "result is matched twice",
            ),
            (
                field("result", "<sce:omit field='result'/>"),
                "of what is always there",
            ),
            (
                field("result", "<sce:any-value field='result' ifpresent='true'/>"),
                "ifpresent",
            ),
            (
                field("result", "<sce:specific field='result' value='x'/>"),
                "no variant",
            ),
            (
                field("result", "<sce:specific field='result' param='seq'/>"),
                "another type",
            ),
            (
                field("handle", "<sce:specific field='handle' param='x'/>"),
                "no parameter",
            ),
            (
                field("handle", "<sce:specific field='handle'/>"),
                "not one of a value",
            ),
            (
                field("handle", "<sce:any-value field='handle' length-min='1'/>"),
                "no length",
            ),
            (
                field("handle", "<sce:list-match field='handle'/>"),
                "<list-match> stands",
            ),
            (
                field("handle", "<sce:record-match field='handle'/>"),
                "<record-match> stands",
            ),
            (
                field("handle", "<sce:union-match field='handle'/>"),
                "<union-match> stands",
            ),
            (
                field("result", "<sce:value-range field='result'/>"),
                "<value-range> stands",
            ),
            (
                field("handle", "<sce:pattern field='handle'/>"),
                "<pattern> is no matcher",
            ),
            (
                field("handle", "<sce:any-value field='handle' x='1'/>"),
                "states x",
            ),
            (
                confirm(&[]).replace("'confirm'", "'none'"),
                "none is no case",
            ),
            (
                "<sce:record-match><sce:union-match field='pdu' variant='confirm'/>\
                 </sce:record-match>"
                    .to_string(),
                "nothing matches the record of confirm",
            ),
            (
                "<sce:template-ref template='ConfirmOf'/>".to_string(),
                "not every parameter",
            ),
            (
                "<sce:template-ref template='CloseOf' args='seq'/>".to_string(),
                "another message",
            ),
            (String::new(), "not one matcher"),
        ] {
            let refused = template(data, &matcher).unwrap_err();
            assert!(refused.contains(why), "{matcher}: {refused}");
        }
    }
}
