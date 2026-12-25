// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The expressions of the components: over whole numbers, truth values and texts, the variables of
//! the component, and the message a branch took (`_event.data`).

use super::value::{Datum, Type};

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Scalar {
    Number(i128),
    Bool(bool),
    Text(String),
    /// A value that is only compared: octets, a variant of an enum.
    Other(Datum),
}

/// What an expression gives.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Kind {
    Number,
    Bool,
    Text,
    Other,
}

#[derive(Debug)]
pub(super) enum Expression {
    Literal(Scalar),
    Variable(usize),
    Message(Place),
    Not(Box<Expression>),
    Of(Operator, Box<(Expression, Expression)>),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Operator {
    Or,
    And,
    Equal,
    Unequal,
    Less,
    AtMost,
    Greater,
    AtLeast,
    Plus,
    Minus,
    Times,
    Over,
    Rest,
}

/// A place in a message: a field of a record, the case of a union, an element of a list.
#[derive(Debug, PartialEq, Eq)]
pub(super) struct Place(Vec<Step>);

#[derive(Debug, PartialEq, Eq)]
enum Step {
    Named(String),
    At(usize),
}

impl Place {
    /// `text` as `field.case[0].field`.
    pub(super) fn parse(text: &str) -> Result<Self, String> {
        let mut steps = Vec::new();
        for part in text.split('.') {
            let mut pieces = part.split('[');
            let name = pieces.next().unwrap_or_default();
            if name.is_empty() {
                return Err(format!("{text:?} names no place in a message"));
            }
            steps.push(Step::Named(name.to_string()));
            for piece in pieces {
                let at = piece.strip_suffix(']').and_then(|at| at.parse().ok());
                steps.push(Step::At(
                    at.ok_or_else(|| format!("{text:?} names no place in a message"))?,
                ));
            }
        }
        Ok(Place(steps))
    }

    pub(super) fn of<'a>(&self, message: &'a Datum) -> Result<&'a Datum, String> {
        self.0.iter().try_fold(message, |value, step| {
            let held = match (step, value) {
                (Step::Named(name), Datum::Case(case, record)) if name == case => Some(&**record),
                (Step::Named(name), value @ Datum::Record(_)) => value.field(name),
                (Step::At(at), Datum::List(items)) => items.get(*at),
                _ => None,
            };
            held.ok_or_else(|| format!("the message holds nothing at {self}"))
        })
    }

    pub(super) fn type_in(&self, message: &Type) -> Result<Type, String> {
        self.0.iter().try_fold(message.clone(), |of, step| {
            let held = match (step, &of) {
                (Step::Named(name), Type::Union(union)) => {
                    union.case(name).map(|record| Type::Record(record.clone()))
                }
                (Step::Named(name), Type::Record(record)) => {
                    record.field(name).map(|field| field.of.clone())
                }
                (Step::At(_), Type::List(of, _)) => Some((**of).clone()),
                _ => None,
            };
            held.ok_or_else(|| format!("no message holds anything at {self}"))
        })
    }
}

impl std::fmt::Display for Place {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        for (at, step) in self.0.iter().enumerate() {
            match step {
                Step::Named(name) if at == 0 => write!(f, "{name}")?,
                Step::Named(name) => write!(f, ".{name}")?,
                Step::At(at) => write!(f, "[{at}]")?,
            }
        }
        Ok(())
    }
}

/// The operators by how tightly they bind, the loosest first, each longer spelling before one it
/// begins with.
const LEVELS: [&[(&str, Operator)]; 6] = [
    &[("||", Operator::Or)],
    &[("&&", Operator::And)],
    &[("===", Operator::Equal), ("!==", Operator::Unequal)],
    &[
        ("<=", Operator::AtMost),
        (">=", Operator::AtLeast),
        ("<", Operator::Less),
        (">", Operator::Greater),
    ],
    &[("+", Operator::Plus), ("-", Operator::Minus)],
    &[
        ("*", Operator::Times),
        ("/", Operator::Over),
        ("%", Operator::Rest),
    ],
];

struct Parser<'a> {
    whole: &'a str,
    rest: &'a str,
    variables: &'a [(String, Type)],
}

impl Expression {
    /// `text` over `variables`, and what it gives. `message` is the record of the message a branch
    /// took, for the content of one.
    pub(super) fn parse(
        text: &str,
        variables: &[(String, Type)],
        message: Option<&Type>,
    ) -> Result<(Self, Kind), String> {
        let mut parser = Parser {
            whole: text,
            rest: text,
            variables,
        };
        let expression = parser.level(0)?;
        if !parser.rest.trim().is_empty() {
            return Err(parser.wrong());
        }
        let kind = expression.kind(variables, message);
        let kind = kind.map_err(|why| format!("{text:?}: {why}"))?;
        Ok((expression, kind))
    }

    fn kind(&self, variables: &[(String, Type)], message: Option<&Type>) -> Result<Kind, String> {
        let of = |held: &Type| match held {
            Type::Integer(_) => Ok(Kind::Number),
            Type::Bool => Ok(Kind::Bool),
            Type::Text(_) => Ok(Kind::Text),
            Type::Octets(_) | Type::Enum(_) => Ok(Kind::Other),
            Type::List(..) | Type::Record(_) | Type::Union(_) => {
                Err("reads what is no one value".to_string())
            }
        };
        match self {
            Expression::Literal(Scalar::Number(_)) => Ok(Kind::Number),
            Expression::Literal(Scalar::Bool(_)) => Ok(Kind::Bool),
            Expression::Literal(Scalar::Text(_)) => Ok(Kind::Text),
            Expression::Literal(Scalar::Other(_)) => Ok(Kind::Other),
            Expression::Variable(at) => of(&variables[*at].1),
            Expression::Message(place) => {
                let message = message.ok_or("reads a message where none was taken")?;
                of(&place.type_in(message)?)
            }
            Expression::Not(held) => match held.kind(variables, message)? {
                Kind::Bool => Ok(Kind::Bool),
                _ => Err("denies what is no truth value".to_string()),
            },
            Expression::Of(operator, sides) => {
                let left = sides.0.kind(variables, message)?;
                let right = sides.1.kind(variables, message)?;
                let (asked, gives) = match operator {
                    Operator::Or | Operator::And => (Kind::Bool, Kind::Bool),
                    Operator::Equal | Operator::Unequal => (left, Kind::Bool),
                    Operator::Less | Operator::AtMost | Operator::Greater | Operator::AtLeast => {
                        (Kind::Number, Kind::Bool)
                    }
                    Operator::Plus
                    | Operator::Minus
                    | Operator::Times
                    | Operator::Over
                    | Operator::Rest => (Kind::Number, Kind::Number),
                };
                if (left, right) != (asked, asked) {
                    return Err(format!("joins {left:?} and {right:?} by {operator:?}"));
                }
                Ok(gives)
            }
        }
    }

    pub(super) fn value(
        &self,
        variables: &[Datum],
        message: Option<&Datum>,
    ) -> Result<Scalar, String> {
        let sides = |sides: &(Expression, Expression)| {
            Ok::<_, String>((
                sides.0.value(variables, message)?,
                sides.1.value(variables, message)?,
            ))
        };
        match self {
            Expression::Literal(value) => Ok(value.clone()),
            Expression::Variable(at) => Ok(Scalar::of(&variables[*at])),
            Expression::Message(place) => {
                let message = message.ok_or("reads a message where none was taken")?;
                Ok(Scalar::of(place.of(message)?))
            }
            Expression::Not(held) => Ok(Scalar::Bool(!held.holds(variables, message)?)),
            Expression::Of(Operator::Or, held) => Ok(Scalar::Bool(
                held.0.holds(variables, message)? || held.1.holds(variables, message)?,
            )),
            Expression::Of(Operator::And, held) => Ok(Scalar::Bool(
                held.0.holds(variables, message)? && held.1.holds(variables, message)?,
            )),
            Expression::Of(Operator::Equal, held) => {
                let (left, right) = sides(held)?;
                Ok(Scalar::Bool(left == right))
            }
            Expression::Of(Operator::Unequal, held) => {
                let (left, right) = sides(held)?;
                Ok(Scalar::Bool(left != right))
            }
            Expression::Of(operator, held) => {
                let (Scalar::Number(left), Scalar::Number(right)) = sides(held)? else {
                    return Err("reckons with what is no number".to_string());
                };
                let number = match operator {
                    Operator::Less => return Ok(Scalar::Bool(left < right)),
                    Operator::AtMost => return Ok(Scalar::Bool(left <= right)),
                    Operator::Greater => return Ok(Scalar::Bool(left > right)),
                    Operator::AtLeast => return Ok(Scalar::Bool(left >= right)),
                    Operator::Plus => left.checked_add(right),
                    Operator::Minus => left.checked_sub(right),
                    Operator::Times => left.checked_mul(right),
                    Operator::Over => left.checked_div(right),
                    _ => left.checked_rem(right),
                };
                let number = number
                    .ok_or_else(|| format!("{operator:?} of {left} and {right} is no number"))?;
                Ok(Scalar::Number(number))
            }
        }
    }

    pub(super) fn holds(
        &self,
        variables: &[Datum],
        message: Option<&Datum>,
    ) -> Result<bool, String> {
        match self.value(variables, message)? {
            Scalar::Bool(held) => Ok(held),
            _ => Err("is no truth value".to_string()),
        }
    }
}

impl Scalar {
    fn of(value: &Datum) -> Self {
        match value {
            Datum::Integer(number) => Scalar::Number(i128::from(*number)),
            Datum::Bool(held) => Scalar::Bool(*held),
            Datum::Text(text) => Scalar::Text(text.clone()),
            other => Scalar::Other(other.clone()),
        }
    }

    /// This as a value of the type `of`, which must hold it.
    pub(super) fn into(self, of: &Type) -> Result<Datum, String> {
        match (self, of) {
            (Scalar::Number(number), Type::Integer(greatest)) => match u64::try_from(number) {
                Ok(held) if held <= *greatest => Ok(Datum::Integer(held)),
                _ => Err(format!("{number} is past its type, up to {greatest}")),
            },
            (Scalar::Bool(held), Type::Bool) => Ok(Datum::Bool(held)),
            (Scalar::Text(text), Type::Text(most)) if text.len() <= *most => Ok(Datum::Text(text)),
            // A text written where octets stand is the octets of its UTF-8.
            (Scalar::Text(text), Type::Octets(most)) if text.len() <= *most => {
                Ok(Datum::Octets(text.into_bytes()))
            }
            (Scalar::Other(Datum::Octets(held)), Type::Octets(most)) if held.len() <= *most => {
                Ok(Datum::Octets(held))
            }
            (Scalar::Other(value @ Datum::Variant(_)), Type::Enum(_)) => Ok(value),
            (held, _) => Err(format!("{held:?} is no value of its type")),
        }
    }
}

impl Parser<'_> {
    fn wrong(&self) -> String {
        format!(
            "{:?} is no expression this reads, at {:?}",
            self.whole, self.rest
        )
    }

    fn level(&mut self, at: usize) -> Result<Expression, String> {
        let Some(operators) = LEVELS.get(at) else {
            return self.operand();
        };
        let mut left = self.level(at + 1)?;
        'more: loop {
            self.rest = self.rest.trim_start();
            for (spelling, operator) in *operators {
                if let Some(rest) = self.rest.strip_prefix(spelling) {
                    self.rest = rest;
                    let right = self.level(at + 1)?;
                    left = Expression::Of(*operator, Box::new((left, right)));
                    continue 'more;
                }
            }
            return Ok(left);
        }
    }

    fn operand(&mut self) -> Result<Expression, String> {
        self.rest = self.rest.trim_start();
        if let Some(rest) = self.rest.strip_prefix('!') {
            self.rest = rest;
            return Ok(Expression::Not(Box::new(self.operand()?)));
        }
        if let Some(rest) = self.rest.strip_prefix('(') {
            self.rest = rest;
            let held = self.level(0)?;
            let rest = self.rest.trim_start().strip_prefix(')');
            self.rest = rest.ok_or_else(|| self.wrong())?;
            return Ok(held);
        }
        if let Some(rest) = self.rest.strip_prefix('\'') {
            let (text, rest) = rest.split_once('\'').ok_or_else(|| self.wrong())?;
            self.rest = rest;
            return Ok(Expression::Literal(Scalar::Text(text.to_string())));
        }
        let ends = |c: char| !(c.is_ascii_alphanumeric() || matches!(c, '_' | '.' | '[' | ']'));
        let (word, rest) = self
            .rest
            .split_at(self.rest.find(ends).unwrap_or(self.rest.len()));
        let expression = if let Some(place) = word.strip_prefix("_event.data.") {
            Expression::Message(Place::parse(place)?)
        } else if word.starts_with(|c: char| c.is_ascii_digit()) {
            let number = word.parse().map_err(|_| self.wrong())?;
            Expression::Literal(Scalar::Number(number))
        } else if let "true" | "false" = word {
            Expression::Literal(Scalar::Bool(word == "true"))
        } else {
            let at = self.variables.iter().position(|(id, _)| id == word);
            Expression::Variable(at.ok_or_else(|| self.wrong())?)
        };
        self.rest = rest;
        Ok(expression)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn variables() -> (Vec<(String, Type)>, Vec<Datum>) {
        let variables = [
            ("n", Type::Integer(u64::MAX), Datum::Integer(32)),
            ("on", Type::Bool, Datum::Bool(true)),
            ("name", Type::Text(8), Datum::Text("a b".to_string())),
            ("held", Type::Octets(8), Datum::Octets(vec![1, 2])),
        ];
        let types = variables
            .iter()
            .map(|(id, of, _)| (id.to_string(), of.clone()));
        (
            types.collect(),
            variables.iter().map(|(.., value)| value.clone()).collect(),
        )
    }

    fn value(text: &str) -> Result<Scalar, String> {
        let (types, values) = variables();
        let (expression, _) = Expression::parse(text, &types, None)?;
        expression.value(&values, None)
    }

    #[test]
    fn an_expression_has_its_value() {
        for (text, expected) in [
            ("1 + 2 * 3", 7),
            ("(1 + 2) * 3", 9),
            ("10 - 3 - 2", 5),
            ("n / 16 - n / 64 + (n / 16 - n / 64) * 4 + 1", 11),
            ("7 % 4", 3),
            ("2 - 5", -3),
        ] {
            assert_eq!(value(text), Ok(Scalar::Number(expected)), "{text}");
        }
        for (text, expected) in [
            ("n === 32 && on", true),
            ("n !== 32 || !on", false),
            ("!(n < 32) && n <= 32 && n >= 32 && !(n > 32)", true),
            ("name === 'a b'", true),
            ("true === false", false),
            ("held === held", true),
            // The right side is not reckoned where the left decides.
            ("false && 1 / 0 === 1", false),
            ("true || 1 / 0 === 1", true),
        ] {
            assert_eq!(value(text), Ok(Scalar::Bool(expected)), "{text}");
        }
        assert_eq!(value("'x'"), Ok(Scalar::Text("x".to_string())));
    }

    #[test]
    fn what_is_no_expression_or_joins_two_kinds_is_refused() {
        for text in [
            "",
            "1 +",
            "(1",
            "'a",
            "none",
            "1 2",
            "1 = 1",
            "n == 32",
            "_event.data.x",
        ] {
            assert!(value(text).is_err(), "{text}");
        }
        for text in [
            "n === on",
            "n && on",
            "!n",
            "name < name",
            "on + 1",
            "held + 1",
        ] {
            let refused = value(text).unwrap_err();
            assert!(
                refused.contains("joins") || refused.contains("denies"),
                "{text}: {refused}"
            );
        }
    }

    #[test]
    fn a_number_that_is_none_is_an_error_and_not_a_value() {
        for text in ["1 / 0", "1 % 0"] {
            assert!(value(text).unwrap_err().contains("is no number"), "{text}");
        }
        let (types, _) = variables();
        let (n, _) = Expression::parse("n * n * n", &types, None).unwrap();
        let past = [Datum::Integer(u64::MAX), Datum::Bool(true)];
        assert!(n.value(&past, None).unwrap_err().contains("is no number"));
    }

    #[test]
    fn a_value_is_held_to_the_type_it_is_given_to() {
        let into = |value: Scalar, of: Type| value.into(&of);
        assert_eq!(
            into(Scalar::Number(255), Type::Integer(255)),
            Ok(Datum::Integer(255))
        );
        assert!(into(Scalar::Number(256), Type::Integer(255)).is_err());
        assert!(into(Scalar::Number(-1), Type::Integer(255)).is_err());
        assert_eq!(into(Scalar::Bool(true), Type::Bool), Ok(Datum::Bool(true)));
        assert!(into(Scalar::Bool(true), Type::Integer(1)).is_err());
        let text = |text: &str| Scalar::Text(text.to_string());
        assert_eq!(
            into(text("ab"), Type::Text(2)),
            Ok(Datum::Text("ab".to_string()))
        );
        assert!(into(text("abc"), Type::Text(2)).is_err());
        assert_eq!(
            into(text("ab"), Type::Octets(2)),
            Ok(Datum::Octets(b"ab".to_vec()))
        );
        assert!(into(text("abc"), Type::Octets(2)).is_err());
        let held = || Scalar::Other(Datum::Octets(vec![1, 2]));
        assert_eq!(into(held(), Type::Octets(2)), Ok(Datum::Octets(vec![1, 2])));
        assert!(into(held(), Type::Octets(1)).is_err());
    }

    #[test]
    fn a_place_of_a_message_is_read_through_its_unions_and_lists() {
        let codec = super::super::codec_named("stream_batch").unwrap();
        let message = Type::Record(codec.record());
        // A batch of one InitSyn of the version 9.
        let value = codec.decode(&[4, 0, 0x01, 9, 0x02, 0xaa]).unwrap();
        let version = "batch.messages[0].arm.transport_init.version";
        let place = Place::parse(version).unwrap();
        assert_eq!(place.to_string(), version);
        assert_eq!(place.of(&value), Ok(&Datum::Integer(9)));
        assert_eq!(place.type_in(&message), Ok(Type::Integer(255)));

        let text = format!("_event.data.{version} === 9");
        let (expression, kind) = Expression::parse(&text, &[], Some(&message)).unwrap();
        assert_eq!(kind, Kind::Bool);
        assert_eq!(expression.holds(&[], Some(&value)), Ok(true));
        assert!(expression.holds(&[], None).is_err());

        for (absent, is_a_place) in [
            ("batch.messages[1].arm.transport_init.version", true),
            ("batch.messages[0].arm.open.lease", true),
            ("batch.messages[0].arm.transport_init.cookie", true),
            ("batch.none", false),
            ("batch[0]", false),
        ] {
            let place = Place::parse(absent).unwrap();
            assert!(place.of(&value).is_err(), "{absent}");
            assert_eq!(place.type_in(&message).is_ok(), is_a_place, "{absent}");
        }
        for wrong in ["", "a..b", "a[x]", "a[0"] {
            assert!(Place::parse(wrong).is_err(), "{wrong}");
        }
        let whole = Expression::parse("_event.data.batch", &[], Some(&message));
        assert!(whole.unwrap_err().contains("no one value"));
    }
}
