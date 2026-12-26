// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The expressions of the components: over whole numbers, truth values and texts, the variables of
//! the component, the message a branch took (`_event.data`) and the item of a list it walks.

use std::sync::Arc;

use super::value::{Datum, Enum, Type};

/// The name of the message a branch took.
pub(super) const MESSAGE: &str = "_event.data";

/// What the names in an expression stand for.
#[derive(Clone, Debug, Default)]
pub(super) struct Names<'a> {
    variables: &'a [(String, Type)],
    /// The enums, each by the name its variants are written after.
    enums: &'a [(String, Arc<Enum>)],
    /// The message, and the items of the lists walked around the expression.
    roots: Vec<(String, Type)>,
    facts: Vec<Fact>,
}

/// What a test around an expression proves of a place, by the text of it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Fact {
    /// The union there is of this case.
    Case(String, String),
    /// The optional value there is present.
    Present(String),
}

/// What the message and the items hold as the content of a branch runs.
pub(super) type Taken<'a> = [(&'a str, &'a Datum)];

impl<'a> Names<'a> {
    pub(super) fn of(variables: &'a [(String, Type)], enums: &'a [(String, Arc<Enum>)]) -> Self {
        Names {
            variables,
            enums,
            ..Names::default()
        }
    }

    pub(super) fn with(mut self, root: &str, of: Type) -> Result<Self, String> {
        let is_taken = |(name, _): &(String, Type)| name == root;
        if self.roots.iter().any(is_taken) || self.variables.iter().any(is_taken) {
            return Err(format!("{root} names something already"));
        }
        self.roots.push((root.to_string(), of));
        Ok(self)
    }

    pub(super) fn where_holds(mut self, condition: &Expression) -> Self {
        self.facts.extend(condition.proves());
        self
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Scalar {
    Number(i128),
    Bool(bool),
    Text(String),
    /// A value that is only compared: octets, a variant of an enum.
    Other(Datum),
}

/// What an expression gives.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Kind {
    Number,
    Bool,
    Text,
    Octets,
    Variant(Arc<Enum>),
}

#[derive(Debug)]
pub(super) enum Expression {
    Literal(Scalar),
    Variant(Arc<Enum>, String),
    /// No value, which an optional one is compared with.
    Null,
    Variable(usize),
    Read(Place),
    Not(Box<Expression>),
    /// How many octets or items a byte string or a list holds.
    Length(Place),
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

/// A place in a message or an item: a field of a record or of the case of a union, a union's tag,
/// the value of an optional one.
#[derive(Debug, PartialEq, Eq)]
pub(super) struct Place {
    text: String,
    root: String,
    steps: Vec<Step>,
    pub(super) of: Type,
    /// Whether the value may be absent.
    is_optional: bool,
}

#[derive(Debug, PartialEq, Eq)]
enum Step {
    Field(String),
    /// The tag of a union, which says its case.
    Tag,
}

impl Place {
    /// `text` as `root.field.field`, where the message or an item begins it.
    pub(super) fn parse(text: &str, names: &Names) -> Result<Option<Self>, String> {
        let root = names.roots.iter().find_map(|(root, of)| {
            let rest = text.strip_prefix(root.as_str())?;
            let is_whole = rest.is_empty() || rest.starts_with('.');
            is_whole.then_some((root, of, rest))
        });
        let Some((root, of, rest)) = root else {
            return Ok(None);
        };
        let mut place = Place {
            text: root.clone(),
            root: root.clone(),
            steps: Vec::new(),
            of: of.clone(),
            is_optional: false,
        };
        for name in rest.split('.').skip(1) {
            place.step(name, &names.facts)?;
        }
        Ok(Some(place))
    }

    fn step(&mut self, name: &str, facts: &[Fact]) -> Result<(), String> {
        let text = format!("{}.{name}", self.text);
        if self.is_optional {
            if name != "value" || !facts.contains(&Fact::Present(self.text.clone())) {
                return Err(format!(
                    "{text}: no test around it proves {} there",
                    self.text
                ));
            }
            // The value stands where the optional one does, so it is read as the same place.
            self.is_optional = false;
            return Ok(());
        }
        let field = match &self.of {
            Type::Record(record) => record.field(name),
            Type::Union(union) if union.tag == name => {
                self.steps.push(Step::Tag);
                (self.text, self.of) = (text, Type::Enum(union.tags.clone()));
                return Ok(());
            }
            Type::Union(union) => {
                let proven = facts.iter().find_map(|fact| match fact {
                    Fact::Case(place, case) if *place == self.text => union.case(case),
                    _ => None,
                });
                let record = proven.ok_or_else(|| {
                    format!("{text}: no test around it proves the case of {}", self.text)
                })?;
                record.field(name)
            }
            _ => None,
        };
        let field = field.ok_or_else(|| format!("{text}: nothing is there"))?;
        self.steps.push(Step::Field(name.to_string()));
        (self.of, self.is_optional) = (field.of.clone(), field.optional);
        self.text = text;
        Ok(())
    }

    /// The type of the items, where a list that is always there stands.
    pub(super) fn items(&self) -> Result<Type, String> {
        match &self.of {
            Type::List(of, _) if !self.is_optional => Ok((**of).clone()),
            _ => Err(format!("{} is no list to walk", self.text)),
        }
    }

    /// The value there: none for an optional one that is absent, and refused where the message is
    /// of another case than the place is in.
    pub(super) fn read<'a>(&self, taken: &Taken<'a>) -> Result<Option<Held<'a>>, String> {
        let root = taken.iter().find(|(root, _)| *root == self.root);
        let (_, mut value) = *root.ok_or_else(|| format!("{} was not taken", self.root))?;
        for (at, step) in self.steps.iter().enumerate() {
            let record = match (step, value) {
                (Step::Tag, Datum::Case(case, _)) => return Ok(Some(Held::Tag(case))),
                (Step::Field(_), Datum::Case(_, record)) => record,
                _ => value,
            };
            let (Step::Field(name), Datum::Record(fields)) = (step, record) else {
                return Err(format!("{} is in no such message", self.text));
            };
            let field = fields.iter().find(|(id, _)| id == name);
            let (_, held) = field.ok_or_else(|| format!("{} is of another case", self.text))?;
            value = match held {
                Some(held) => held,
                None if at + 1 == self.steps.len() => return Ok(None),
                None => return Err(format!("{} is absent on the way", self.text)),
            };
        }
        Ok(Some(Held::Value(value)))
    }
}

/// What stands at a place: a value, or the case a union is in.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum Held<'a> {
    Value(&'a Datum),
    Tag(&'a str),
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
    names: &'a Names<'a>,
}

impl Expression {
    /// `text` over `names`, and what it gives.
    pub(super) fn parse(text: &str, names: &Names) -> Result<(Self, Kind), String> {
        let mut parser = Parser {
            whole: text,
            rest: text,
            names,
        };
        let expression = parser.level(0)?;
        if !parser.rest.trim().is_empty() {
            return Err(parser.wrong());
        }
        let kind = expression.kind(names.variables);
        let kind = kind.map_err(|why| format!("{text:?}: {why}"))?;
        Ok((expression, kind))
    }

    /// What this, holding, proves of the places it tests.
    fn proves(&self) -> Vec<Fact> {
        let Expression::Of(operator, sides) = self else {
            return Vec::new();
        };
        match (operator, &sides.0, &sides.1) {
            (Operator::And, left, right) => {
                let mut facts = left.proves();
                facts.extend(right.proves());
                facts
            }
            (Operator::Equal, Expression::Read(place), Expression::Variant(_, case)) => {
                // The place of a tag is the union's, a step on.
                let union = place.text.rsplit_once('.').map(|(union, _)| union);
                let is_tag = place.steps.last() == Some(&Step::Tag);
                let union = union.filter(|_| is_tag);
                union.map_or_else(Vec::new, |union| {
                    vec![Fact::Case(union.to_string(), case.clone())]
                })
            }
            (Operator::Unequal, Expression::Read(place), Expression::Null) => {
                vec![Fact::Present(place.text.clone())]
            }
            _ => Vec::new(),
        }
    }

    fn kind(&self, variables: &[(String, Type)]) -> Result<Kind, String> {
        let of = |held: &Type| match held {
            Type::Integer(_) => Ok(Kind::Number),
            Type::Bool => Ok(Kind::Bool),
            Type::Text(_) => Ok(Kind::Text),
            Type::Octets(_) => Ok(Kind::Octets),
            Type::Enum(of) => Ok(Kind::Variant(of.clone())),
            Type::List(..) | Type::Record(_) | Type::Union(_) => {
                Err("reads what is no one value".to_string())
            }
        };
        match self {
            Expression::Literal(Scalar::Number(_)) => Ok(Kind::Number),
            Expression::Literal(Scalar::Bool(_)) => Ok(Kind::Bool),
            Expression::Literal(Scalar::Text(_)) => Ok(Kind::Text),
            Expression::Literal(Scalar::Other(_)) => Ok(Kind::Octets),
            Expression::Variant(of, _) => Ok(Kind::Variant(of.clone())),
            Expression::Null => Err("no value stands where one is reckoned with".to_string()),
            Expression::Variable(at) => of(&variables[*at].1),
            Expression::Read(place) if place.is_optional => {
                Err(format!("{} may be absent", place.text))
            }
            Expression::Read(place) => of(&place.of),
            Expression::Length(place) => match &place.of {
                Type::Octets(_) | Type::List(..) if !place.is_optional => Ok(Kind::Number),
                _ => Err(format!("{} is of no length", place.text)),
            },
            Expression::Not(held) => match held.kind(variables)? {
                Kind::Bool => Ok(Kind::Bool),
                _ => Err("denies what is no truth value".to_string()),
            },
            Expression::Of(Operator::Equal | Operator::Unequal, sides)
                if matches!(sides.1, Expression::Null) =>
            {
                match &sides.0 {
                    Expression::Read(place) if place.is_optional => Ok(Kind::Bool),
                    _ => Err("asks whether what is always there is absent".to_string()),
                }
            }
            Expression::Of(operator, sides) => {
                let left = sides.0.kind(variables)?;
                let right = sides.1.kind(variables)?;
                if (operator, &left, &right) == (&Operator::Plus, &Kind::Text, &Kind::Text) {
                    return Ok(Kind::Text);
                }
                let (asked, gives) = match operator {
                    Operator::Or | Operator::And => (Kind::Bool, Kind::Bool),
                    Operator::Equal | Operator::Unequal => (left.clone(), Kind::Bool),
                    Operator::Less | Operator::AtMost | Operator::Greater | Operator::AtLeast => {
                        (Kind::Number, Kind::Bool)
                    }
                    Operator::Plus
                    | Operator::Minus
                    | Operator::Times
                    | Operator::Over
                    | Operator::Rest => (Kind::Number, Kind::Number),
                };
                if left != asked || right != asked {
                    return Err(format!("joins {left:?} and {right:?} by {operator:?}"));
                }
                Ok(gives)
            }
        }
    }

    /// Refuses what is no number of seconds a timer is started for (P7): integers and integer module
    /// parameters joined by `+`, `-`, `*` and `/`, whose fraction, and its microseconds, stay within
    /// 64 bits whatever the parameters are. `greatest` gives the largest value of one.
    pub(super) fn is_seconds(
        &self,
        greatest: &dyn Fn(usize) -> Result<u64, String>,
    ) -> Result<(), String> {
        // Of the largest values, and with nothing taken away, no part is larger.
        let (numerator, _) = self.fraction(greatest, i64::checked_add)?;
        match numerator.checked_mul(1_000_000) {
            Some(_) => Ok(()),
            None => Err("its microseconds may pass 64 bits".to_string()),
        }
    }

    /// The seconds this is over `variables`, a numerator and a denominator, neither rounded.
    pub(super) fn seconds(&self, variables: &[Datum]) -> Result<(i64, i64), String> {
        let of = |at: usize| match &variables[at] {
            Datum::Integer(number) => Ok(*number),
            _ => Err("reads what is no number".to_string()),
        };
        self.fraction(&of, i64::checked_sub)
    }

    /// The one fraction this is, with `of` each variable and `less` what takes one part from
    /// another. A division by zero anywhere is a denominator of zero.
    fn fraction(
        &self,
        of: &dyn Fn(usize) -> Result<u64, String>,
        less: fn(i64, i64) -> Option<i64>,
    ) -> Result<(i64, i64), String> {
        let held = |part: Option<i64>| part.ok_or_else(|| "a part may pass 64 bits".to_string());
        let whole = |number: i64| (number, 1);
        match self {
            Expression::Literal(Scalar::Number(number)) => {
                held(i64::try_from(*number).ok()).map(whole)
            }
            Expression::Variable(at) => held(i64::try_from(of(*at)?).ok()).map(whole),
            Expression::Of(operator, sides) => {
                let (a, b) = sides.0.fraction(of, less)?;
                let (c, d) = sides.1.fraction(of, less)?;
                let times = |left: i64, right: i64| held(left.checked_mul(right));
                let joined = |by: fn(i64, i64) -> Option<i64>| {
                    Ok((held(by(times(a, d)?, times(c, b)?))?, times(b, d)?))
                };
                match operator {
                    Operator::Plus => joined(i64::checked_add),
                    Operator::Minus => joined(less),
                    Operator::Times => Ok((times(a, c)?, times(b, d)?)),
                    Operator::Over => Ok((times(a, d)?, times(b, c)?)),
                    other => Err(format!("{other:?} is no part of a duration")),
                }
            }
            _ => Err("a duration is of integers and module parameters alone".to_string()),
        }
    }

    pub(super) fn value(&self, variables: &[Datum], taken: &Taken) -> Result<Scalar, String> {
        let sides = |sides: &(Expression, Expression)| {
            Ok::<_, String>((
                sides.0.value(variables, taken)?,
                sides.1.value(variables, taken)?,
            ))
        };
        match self {
            Expression::Literal(value) => Ok(value.clone()),
            Expression::Variant(_, name) => Ok(Scalar::Other(Datum::Variant(name.clone()))),
            Expression::Null => Err("no value stands where one is reckoned with".to_string()),
            Expression::Variable(at) => Ok(Scalar::of(&variables[*at])),
            Expression::Read(place) => match place.read(taken)? {
                Some(Held::Value(value)) => Ok(Scalar::of(value)),
                Some(Held::Tag(case)) => Ok(Scalar::Other(Datum::Variant(case.to_string()))),
                None => Err(format!("{} is absent", place.text)),
            },
            Expression::Length(place) => match place.read(taken)? {
                Some(Held::Value(Datum::Octets(octets))) => {
                    Ok(Scalar::Number(octets.len() as i128))
                }
                Some(Held::Value(Datum::List(items))) => Ok(Scalar::Number(items.len() as i128)),
                _ => Err(format!("{} is of no length", place.text)),
            },
            Expression::Not(held) => Ok(Scalar::Bool(!held.holds(variables, taken)?)),
            Expression::Of(operator, held) if matches!(held.1, Expression::Null) => {
                let Expression::Read(place) = &held.0 else {
                    return Err("asks whether what is always there is absent".to_string());
                };
                let is_absent = place.read(taken)?.is_none();
                Ok(Scalar::Bool(is_absent == (*operator == Operator::Equal)))
            }
            Expression::Of(Operator::Or, held) => Ok(Scalar::Bool(
                held.0.holds(variables, taken)? || held.1.holds(variables, taken)?,
            )),
            Expression::Of(Operator::And, held) => Ok(Scalar::Bool(
                held.0.holds(variables, taken)? && held.1.holds(variables, taken)?,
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
                let (left, right) = match (operator, sides(held)?) {
                    (Operator::Plus, (Scalar::Text(left), Scalar::Text(right))) => {
                        return Ok(Scalar::Text(left + &right));
                    }
                    (_, (Scalar::Number(left), Scalar::Number(right))) => (left, right),
                    _ => return Err("reckons with what is no number".to_string()),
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

    pub(super) fn holds(&self, variables: &[Datum], taken: &Taken) -> Result<bool, String> {
        match self.value(variables, taken)? {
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
        let ends = |c: char| !(c.is_ascii_alphanumeric() || matches!(c, '_' | '.'));
        let (word, rest) = self
            .rest
            .split_at(self.rest.find(ends).unwrap_or(self.rest.len()));
        if let ("len", Some(held)) = (word, rest.strip_prefix('(')) {
            let (text, rest) = held.split_once(')').ok_or_else(|| self.wrong())?;
            let place = Place::parse(text, self.names)?.ok_or_else(|| self.wrong())?;
            self.rest = rest;
            return Ok(Expression::Length(place));
        }
        let expression = if let Some(place) = Place::parse(word, self.names)? {
            Expression::Read(place)
        } else if word.starts_with(|c: char| c.is_ascii_digit()) {
            let number = word.parse().map_err(|_| self.wrong())?;
            Expression::Literal(Scalar::Number(number))
        } else if let "true" | "false" = word {
            Expression::Literal(Scalar::Bool(word == "true"))
        } else if word == "null" {
            Expression::Null
        } else if let Some((name, variant)) = word.split_once('.') {
            let of = self.names.enums.iter().find(|(held, _)| held == name);
            let of = of.filter(|(_, of)| of.variants.iter().any(|(held, _)| held == variant));
            let (_, of) = of.ok_or_else(|| self.wrong())?;
            Expression::Variant(of.clone(), variant.to_string())
        } else {
            let at = self.names.variables.iter().position(|(id, _)| id == word);
            Expression::Variable(at.ok_or_else(|| self.wrong())?)
        };
        self.rest = rest;
        Ok(expression)
    }
}

#[cfg(test)]
mod tests {
    use super::super::value::{Field, Record};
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

    fn names(variables: &[(String, Type)]) -> Names<'_> {
        Names::of(variables, &[])
    }

    fn value(text: &str) -> Result<Scalar, String> {
        let (types, values) = variables();
        let (expression, _) = Expression::parse(text, &names(&types))?;
        expression.value(&values, &[])
    }

    #[test]
    fn a_duration_is_one_fraction_rounded_nowhere() {
        let types = ["lease", "count"].map(|id| (id.to_string(), Type::Integer(65535)));
        let seconds = |text: &str, count: u64| {
            let (expression, _) = Expression::parse(text, &names(&types)).unwrap();
            expression.seconds(&[Datum::Integer(10_000), Datum::Integer(count)])
        };
        for (text, expected) in [
            ("lease", (10_000, 1)),
            ("lease / 1000", (10_000, 1000)),
            ("lease / count * 3", (30_000, 3)),
            ("(lease / count + 500) / 1000", (11_500, 3000)),
            ("lease / count - 1 / 2", (19_997, 6)),
            ("lease / (count / 2)", (20_000, 3)),
            ("1 - lease", (-9_999, 1)),
        ] {
            assert_eq!(seconds(text, 3), Ok(expected), "{text}");
        }
        assert_eq!(seconds("1 + lease / count", 0), Ok((10_000, 0)));
    }

    #[test]
    fn a_duration_that_may_pass_its_width_is_refused() {
        let types = ["half", "whole"].map(|id| (id.to_string(), Type::Integer(u64::MAX)));
        let is_seconds = |text: &str| {
            let (expression, _) = Expression::parse(text, &names(&types)).unwrap();
            let greatest = |at: usize| match at {
                0 => Ok(u64::from(u32::MAX)),
                _ => Err("whole is none".to_string()),
            };
            expression.is_seconds(&greatest)
        };
        assert_eq!(is_seconds("(2000 - half) / 1000 + 1 / 2"), Ok(()));
        for (text, why) in [
            ("half * half", "a part may pass"),
            ("1 / half / half", "a part may pass"),
            // Its numerator is taken from one that is as large.
            ("half * 4096 - half * 4096", "microseconds may pass"),
            ("9223372036854775808", "a part may pass"),
            ("half % 2", "is no part of a duration"),
            ("whole / 2", "whole is none"),
        ] {
            let refused = is_seconds(text).unwrap_err();
            assert!(refused.contains(why), "{text}: {refused}");
        }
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
        for (text, expected) in [("'x'", "x"), ("name + '/' + name", "a b/a b")] {
            assert_eq!(
                value(text),
                Ok(Scalar::Text(expected.to_string())),
                "{text}"
            );
        }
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
            "none.x",
            "null",
            "n === null",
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
            "name + n",
            "name - name",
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
        let (n, _) = Expression::parse("n * n * n", &names(&types)).unwrap();
        let past = [Datum::Integer(u64::MAX), Datum::Bool(true)];
        assert!(n.value(&past, &[]).unwrap_err().contains("is no number"));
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

    /// The record of a batch and what one of an InitSyn of the version 9 holds.
    fn init_syn() -> (Type, Datum) {
        let codec = super::super::codec_named("stream_batch").unwrap();
        let value = codec.decode(&[4, 0, 0x01, 9, 0x02, 0xaa]).unwrap();
        (Type::Record(codec.record()), value)
    }

    #[test]
    fn a_list_a_tag_and_a_field_of_a_proven_case_are_read() {
        let (batch, value) = init_syn();
        let enums = batch.tags().into_iter().map(|of| (of.name.clone(), of));
        let enums: Vec<_> = enums.collect();
        let names = Names::of(&[], &enums);
        let names = names.with(MESSAGE, batch).unwrap();
        let messages = Place::parse("_event.data.batch.messages", &names);
        let messages = messages.unwrap().unwrap();
        let taken = [(MESSAGE, &value)];
        let Some(Held::Value(Datum::List(items))) = messages.read(&taken).unwrap() else {
            panic!("a list");
        };
        let names = names.with("m", messages.items().unwrap()).unwrap();
        assert!(names.clone().with("m", Type::Bool).is_err());

        let of = |case: &str| {
            let text = format!("m.arm.arm === transport_message_arm_tag.{case}");
            Expression::parse(&text, &names).unwrap().0
        };
        let taken = [(MESSAGE, &value), ("m", &items[0])];
        let init = of("transport_init");
        assert_eq!(init.holds(&[], &taken), Ok(true));
        assert_eq!(of("open").holds(&[], &taken), Ok(false));
        assert!(Expression::parse("m.arm.arm === transport_message_arm_tag.none", &names).is_err());
        assert!(Expression::parse("m.arm.arm === none.open", &names).is_err());

        let length = |text: &str| {
            let (length, kind) = Expression::parse(text, &names)?;
            assert_eq!(kind, Kind::Number);
            length.value(&[], &taken)
        };
        let messages = "len(_event.data.batch.messages) + 1";
        assert_eq!(length(messages), Ok(Scalar::Number(2)));
        for of_none in ["len(m.arm)", "len(m)", "len(1)", "len(m.arm"] {
            assert!(length(of_none).is_err(), "{of_none}");
        }

        let version = "m.arm.version === 9";
        let unproven = Expression::parse(version, &names).unwrap_err();
        assert!(unproven.contains("proves the case of m.arm"), "{unproven}");
        let proven = names.clone().where_holds(&init);
        let (version, kind) = Expression::parse(version, &proven).unwrap();
        assert_eq!(kind, Kind::Bool);
        assert_eq!(version.holds(&[], &taken), Ok(true));
        assert!(version.holds(&[], &[]).is_err(), "no item was taken");
        let elsewhere = names.clone().where_holds(&of("open"));
        assert!(Expression::parse("m.arm.version", &elsewhere).is_err());
        let either = "m.arm.arm === transport_message_arm_tag.open || true";
        let either = Expression::parse(either, &names).unwrap().0;
        assert!(Expression::parse("m.arm.lease", &names.where_holds(&either)).is_err());

        for wrong in [
            "_event.data.batch",
            "_event.data.none",
            "_event.data.batch.messages",
        ] {
            assert!(Expression::parse(wrong, &proven).is_err(), "{wrong}");
        }
        assert!(Place::parse("m.arm.version", &proven)
            .unwrap()
            .unwrap()
            .items()
            .is_err());
    }

    #[test]
    fn a_value_that_may_be_absent_is_read_only_where_a_test_proves_it() {
        let field = |id: &str, of: Type, optional: bool| Field {
            id: id.to_string(),
            of,
            optional,
        };
        let record = |fields: Vec<Field>| {
            let name = "written".to_string();
            Type::Record(Arc::new(Record { name, fields }))
        };
        let sizes = record(vec![field("batch_size", Type::Integer(65535), false)]);
        let init = record(vec![
            field("version", Type::Integer(255), false),
            field("sizes", sizes, true),
        ]);
        let names = Names::default().with("init", init).unwrap();
        let init = |sizes: Option<Datum>| {
            let version = ("version".to_string(), Some(Datum::Integer(9)));
            Datum::Record(vec![version, ("sizes".to_string(), sizes)])
        };
        let size = ("batch_size".to_string(), Some(Datum::Integer(512)));
        let (sized, plain) = (init(Some(Datum::Record(vec![size]))), init(None));
        let of = |text: &str| Expression::parse(text, &names).unwrap().0;
        let (there, absent) = (of("init.sizes !== null"), of("init.sizes === null"));
        for (held, is_there) in [(&sized, true), (&plain, false)] {
            assert_eq!(there.holds(&[], &[("init", held)]), Ok(is_there));
            assert_eq!(absent.holds(&[], &[("init", held)]), Ok(!is_there));
        }
        let size = "init.sizes.value.batch_size";
        for unproven in ["init.sizes.batch_size", size] {
            assert!(Expression::parse(unproven, &names).is_err(), "{unproven}");
        }
        let after = names.clone().where_holds(&absent);
        assert!(Expression::parse(size, &after).is_err());
        assert!(Expression::parse("init.version !== null", &names).is_err());
        let proven = names.where_holds(&there);
        let (size, kind) = Expression::parse(size, &proven).unwrap();
        assert_eq!(kind, Kind::Number);
        assert_eq!(
            size.value(&[], &[("init", &sized)]),
            Ok(Scalar::Number(512))
        );
        let absent = size.value(&[], &[("init", &plain)]);
        assert!(absent.unwrap_err().contains("is absent"));
    }
}
