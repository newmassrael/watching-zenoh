// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
//! The process's runtime variable, `ZENOH_RUNTIME`, read for the one count the pool of owners
//! takes from it (`owners`): the worker threads of the runtime upstream's receive tasks run on.
//! Upstream reads the variable once, at the first use of its runtimes, as RON with the implicit
//! `Some` extension (`commons/zenoh-runtime/src/lib.rs` @ `pub const ZENOH_RUNTIME_ENV`), and
//! panics on a text it cannot read; the pool reads it at the first open of the process and refuses
//! that open and every one after it instead.
//!
//! The text is read as RON reads it for this one shape: whitespace, line and nested block
//! comments, raw identifiers, the optional names of the two structs, trailing commas, and unsigned
//! counts in any base RON writes, with underscores. What RON would read and this does not, an
//! integer suffix, a byte literal or an extension attribute in the text, is refused by its
//! position: no configuration of the runtimes needs one.

use core::fmt;
use core::num::NonZeroUsize;

/// The variable's name.
pub(crate) const NAME: &core::ffi::CStr = c"ZENOH_RUNTIME";

/// Why the runtime variable is not a configuration of the runtimes this build runs. Each position
/// is the byte of the text where reading stopped.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RuntimeVariableRefused {
    /// The text is not UTF-8.
    NotUnicode,
    /// The text is not RON of the configuration's shape from here.
    Syntax {
        /// Where.
        at: usize,
    },
    /// A name that is no runtime's role, no parameter of one, or not the name of the struct
    /// expected there.
    UnknownName {
        /// Where.
        at: usize,
    },
    /// A role or a parameter named a second time.
    Twice {
        /// Where.
        at: usize,
    },
    /// A count below zero or past what a `usize` holds.
    OutOfRange {
        /// Where.
        at: usize,
    },
    /// A count of zero threads, which upstream refuses to build its runtime with (`tokio` refuses
    /// a runtime of no worker or no blocking thread).
    NoThreads {
        /// Where.
        at: usize,
    },
    /// More receive workers than the build holds owners for (`CONFIG_WZ_LIMIT_MOST_RECEIVE_OWNERS`):
    /// refused, not narrowed to them.
    PastPlaces {
        /// The workers the text names.
        workers: usize,
        /// The most the build holds.
        most: usize,
    },
}

impl fmt::Display for RuntimeVariableRefused {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("ZENOH_RUNTIME is not a valid runtime configuration: ")?;
        match self {
            Self::NotUnicode => f.write_str("the text is not UTF-8"),
            Self::Syntax { at } => write!(f, "unexpected text at byte {at}"),
            Self::UnknownName { at } => write!(f, "unknown name at byte {at}"),
            Self::Twice { at } => write!(f, "a name given twice at byte {at}"),
            Self::OutOfRange { at } => write!(f, "a count out of range at byte {at}"),
            Self::NoThreads { at } => write!(f, "a count of zero threads at byte {at}"),
            Self::PastPlaces { workers, most } => {
                write!(
                    f,
                    "{workers} receive workers, past the {most} this build holds"
                )
            }
        }
    }
}

/// The worker count the variable's text `text` names for the runtime the receive tasks run on:
/// the `rx` runtime's, or that of the runtime `rx` hands over to, which is not followed
/// further, as upstream's pool hands over once (`commons/zenoh-runtime/src/lib.rs` @
/// `let zrt = match param.handover {`). `None` where the variable is not set or names no
/// count for that runtime.
pub(crate) fn receive_workers(
    text: Option<&[u8]>,
) -> Result<Option<NonZeroUsize>, RuntimeVariableRefused> {
    let Some(text) = text else {
        return Ok(None);
    };
    let text = core::str::from_utf8(text).map_err(|_| RuntimeVariableRefused::NotUnicode)?;
    let roles = Reader { text, at: 0 }.document()?;
    let runs_on = roles
        .of(Role::Rx)
        .and_then(|rx| rx.handover)
        .unwrap_or(Role::Rx);
    Ok(roles.of(runs_on).and_then(|param| param.workers))
}

/// A runtime of upstream's pool, by its name in the configuration.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Role {
    App,
    Acc,
    Tx,
    Rx,
    Net,
}

impl Role {
    const COUNT: usize = 5;

    fn named(name: &str) -> Option<Self> {
        match name {
            "app" => Some(Role::App),
            "acc" => Some(Role::Acc),
            "tx" => Some(Role::Tx),
            "rx" => Some(Role::Rx),
            "net" => Some(Role::Net),
            _ => None,
        }
    }

    fn index(self) -> usize {
        match self {
            Role::App => 0,
            Role::Acc => 1,
            Role::Tx => 2,
            Role::Rx => 3,
            Role::Net => 4,
        }
    }
}

/// What a role's parameters name that the pool reads.
#[derive(Debug, Clone, Copy, Default)]
struct Param {
    workers: Option<NonZeroUsize>,
    handover: Option<Role>,
}

/// The roles the text names, each with its parameters.
#[derive(Default)]
struct Roles([Option<Param>; Role::COUNT]);

impl Roles {
    fn of(&self, role: Role) -> Option<Param> {
        self.0.get(role.index()).copied().flatten()
    }
}

/// An identifier read, its text without the raw prefix.
struct Name<'t> {
    text: &'t str,
    at: usize,
    raw: bool,
}

/// RON's whitespace (`ron/src/parse.rs` @ `pub const fn is_whitespace_char`).
fn blank(c: char) -> bool {
    matches!(
        c,
        ' ' | '\t'
            | '\n'
            | '\r'
            | '\x0B'
            | '\x0C'
            | '\u{85}'
            | '\u{200E}'
            | '\u{200F}'
            | '\u{2028}'
            | '\u{2029}'
    )
}

/// A character of a raw identifier past its prefix, of those an ASCII name has.
fn raw_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || matches!(c, '_' | '.' | '+' | '-')
}

/// The text and the byte reading has reached, always at a character's start.
struct Reader<'t> {
    text: &'t str,
    at: usize,
}

impl<'t> Reader<'t> {
    fn rest(&self) -> &'t str {
        self.text.get(self.at..).unwrap_or_default()
    }

    fn syntax(&self) -> RuntimeVariableRefused {
        RuntimeVariableRefused::Syntax { at: self.at }
    }

    fn eat(&mut self, c: char) -> bool {
        let found = self.rest().starts_with(c);
        if found {
            self.at = self.at.saturating_add(c.len_utf8());
        }
        found
    }

    fn eat_required(&mut self, c: char) -> Result<(), RuntimeVariableRefused> {
        if self.eat(c) {
            Ok(())
        } else {
            Err(self.syntax())
        }
    }

    /// Past whitespace and comments.
    fn skip_blank(&mut self) -> Result<(), RuntimeVariableRefused> {
        loop {
            let rest = self.rest();
            self.at = self
                .at
                .saturating_add(rest.find(|c| !blank(c)).unwrap_or(rest.len()));
            let rest = self.rest();
            if let Some(line) = rest.strip_prefix("//") {
                let line_len = line.find('\n').unwrap_or(line.len());
                self.at = self.at.saturating_add(2).saturating_add(line_len);
            } else if rest.starts_with("/*") {
                self.block_comment()?;
            } else {
                return Ok(());
            }
        }
    }

    /// Past a block comment, which nests as RON's do.
    fn block_comment(&mut self) -> Result<(), RuntimeVariableRefused> {
        let start = self.at;
        self.at = self.at.saturating_add(2);
        let mut depth = 1usize;
        while depth > 0 {
            let rest = self.rest();
            let Some(next) = rest.find(['/', '*']) else {
                return Err(RuntimeVariableRefused::Syntax { at: start });
            };
            self.at = self.at.saturating_add(next);
            let rest = self.rest();
            if rest.starts_with("/*") {
                depth = depth.saturating_add(1);
                self.at = self.at.saturating_add(2);
            } else if rest.starts_with("*/") {
                depth = depth.saturating_sub(1);
                self.at = self.at.saturating_add(2);
            } else {
                self.at = self.at.saturating_add(1);
            }
        }
        Ok(())
    }

    /// An identifier, raw (`r#`) or not, where one starts.
    fn name(&mut self) -> Option<Name<'t>> {
        let at = self.at;
        let rest = self.rest();
        let (raw, body) = match rest.strip_prefix("r#") {
            Some(body) => (true, body),
            None => (false, rest),
        };
        let len = if raw {
            body.find(|c| !raw_char(c)).unwrap_or(body.len())
        } else if body.starts_with(|c: char| c == '_' || c.is_ascii_alphabetic()) {
            body.find(|c: char| !(c == '_' || c.is_ascii_alphanumeric()))
                .unwrap_or(body.len())
        } else {
            0
        };
        let text = body.get(..len).filter(|text| !text.is_empty())?;
        self.at = self
            .at
            .saturating_add(len)
            .saturating_add(if raw { 2 } else { 0 });
        Some(Name { text, at, raw })
    }

    /// The opening of a struct, its name `name` written before it or not at all.
    fn open_struct(&mut self, name: &str) -> Result<(), RuntimeVariableRefused> {
        if let Some(found) = self.name() {
            if found.text != name {
                return Err(RuntimeVariableRefused::UnknownName { at: found.at });
            }
            self.skip_blank()?;
        }
        self.eat_required('(')
    }

    /// The name of a struct's next field and its colon, or `None` at the struct's end.
    fn field(&mut self) -> Result<Option<Name<'t>>, RuntimeVariableRefused> {
        self.skip_blank()?;
        if self.eat(')') {
            return Ok(None);
        }
        let name = self.name().ok_or_else(|| self.syntax())?;
        self.skip_blank()?;
        self.eat_required(':')?;
        self.skip_blank()?;
        Ok(Some(name))
    }

    /// Past a field's value: whether another field may follow (a comma) or the struct ended.
    fn after_field(&mut self) -> Result<bool, RuntimeVariableRefused> {
        self.skip_blank()?;
        if self.eat(',') {
            return Ok(true);
        }
        self.eat_required(')')?;
        Ok(false)
    }

    /// The whole text: the roles' struct and nothing after it.
    fn document(mut self) -> Result<Roles, RuntimeVariableRefused> {
        self.skip_blank()?;
        self.open_struct("AbstractRuntimeParam")?;
        let mut roles = Roles::default();
        while let Some(name) = self.field()? {
            let role = Role::named(name.text)
                .ok_or(RuntimeVariableRefused::UnknownName { at: name.at })?;
            let slot = roles
                .0
                .get_mut(role.index())
                .ok_or(RuntimeVariableRefused::UnknownName { at: name.at })?;
            if slot.is_some() {
                return Err(RuntimeVariableRefused::Twice { at: name.at });
            }
            *slot = Some(self.param()?);
            if !self.after_field()? {
                break;
            }
        }
        self.skip_blank()?;
        if self.at == self.text.len() {
            Ok(roles)
        } else {
            Err(self.syntax())
        }
    }

    /// One role's parameters.
    fn param(&mut self) -> Result<Param, RuntimeVariableRefused> {
        self.open_struct("RuntimeParamHelper")?;
        let mut param = Param::default();
        let (mut workers, mut blocking, mut handover) = (false, false, false);
        while let Some(name) = self.field()? {
            let seen = match name.text {
                "worker_threads" => &mut workers,
                "max_blocking_threads" => &mut blocking,
                "handover" => &mut handover,
                _ => return Err(RuntimeVariableRefused::UnknownName { at: name.at }),
            };
            if core::mem::replace(seen, true) {
                return Err(RuntimeVariableRefused::Twice { at: name.at });
            }
            match name.text {
                "handover" => param.handover = self.handover()?,
                text => {
                    let at = self.at;
                    let count = NonZeroUsize::new(self.count()?)
                        .ok_or(RuntimeVariableRefused::NoThreads { at })?;
                    if text == "worker_threads" {
                        param.workers = Some(count);
                    }
                }
            }
            if !self.after_field()? {
                break;
            }
        }
        Ok(param)
    }

    /// The runtime a role hands over to: `None`, `Some(role)`, or the role alone, as the
    /// implicit `Some` extension reads it.
    fn handover(&mut self) -> Result<Option<Role>, RuntimeVariableRefused> {
        let name = self.name().ok_or_else(|| self.syntax())?;
        match (name.raw, name.text) {
            (false, "None") => Ok(None),
            (false, "Some") => {
                self.skip_blank()?;
                self.eat_required('(')?;
                self.skip_blank()?;
                let inner = self.name().ok_or_else(|| self.syntax())?;
                let role = Role::named(inner.text)
                    .ok_or(RuntimeVariableRefused::UnknownName { at: inner.at })?;
                self.skip_blank()?;
                if self.eat(',') {
                    self.skip_blank()?;
                }
                self.eat_required(')')?;
                Ok(Some(role))
            }
            (_, text) => Role::named(text)
                .map(Some)
                .ok_or(RuntimeVariableRefused::UnknownName { at: name.at }),
        }
    }

    /// An unsigned count: an optional sign, then `0b`, `0o`, `0x` or none, then digits of that
    /// base with underscores past the first, as RON reads an integer
    /// (`ron/src/parse.rs` @ `pub fn integer<T: Integer>`).
    fn count(&mut self) -> Result<usize, RuntimeVariableRefused> {
        let at = self.at;
        let below_zero = if self.eat('+') { false } else { self.eat('-') };
        let rest = self.rest();
        let base = match rest.get(..2) {
            Some("0b") => 2,
            Some("0o") => 8,
            Some("0x") => 16,
            _ => 10,
        };
        if base != 10 {
            self.at = self.at.saturating_add(2);
        }
        let rest = self.rest();
        let len = rest
            .find(|c: char| !(c.is_ascii_hexdigit() || c == '_'))
            .unwrap_or(rest.len());
        let digits = rest.get(..len).unwrap_or_default();
        if digits.is_empty() || digits.starts_with('_') {
            return Err(self.syntax());
        }
        let mut value: usize = 0;
        for (offset, c) in digits.char_indices() {
            if c == '_' {
                continue;
            }
            let digit = c.to_digit(base).ok_or(RuntimeVariableRefused::Syntax {
                at: self.at.saturating_add(offset),
            })?;
            value = value
                .checked_mul(base as usize)
                .and_then(|value| value.checked_add(digit as usize))
                .ok_or(RuntimeVariableRefused::OutOfRange { at })?;
        }
        self.at = self.at.saturating_add(len);
        if below_zero && value != 0 {
            return Err(RuntimeVariableRefused::OutOfRange { at });
        }
        Ok(value)
    }
}

#[cfg(test)]
mod tests {
    use super::{receive_workers, Role, RuntimeVariableRefused as Refused};
    use crate::prelude::*;
    use core::num::NonZeroUsize;

    fn read(text: &str) -> Result<Option<usize>, Refused> {
        receive_workers(Some(text.as_bytes())).map(|count| count.map(NonZeroUsize::get))
    }

    /// The count is the `rx` runtime's, or that of the runtime `rx` hands over to, once; none
    /// where the variable is not set or names none for that runtime. CONTROL: the variable not
    /// set. Turned red by a handover not followed, followed twice, or a count read off another
    /// role.
    #[test]
    fn the_count_is_the_one_of_the_runtime_the_receive_tasks_run_on() {
        assert_eq!(receive_workers(None), Ok(None), "CONTROL: not set");
        let cases: &[(&str, Option<usize>)] = &[
            ("()", None),
            ("(rx: (worker_threads: 4))", Some(4)),
            ("(rx: (max_blocking_threads: 3))", None),
            ("(app: (worker_threads: 8), tx: (worker_threads: 2))", None),
            (
                "(rx: (worker_threads: 9, handover: app), app: (worker_threads: 3))",
                Some(3),
            ),
            ("(rx: (handover: Some(app)))", None),
            (
                "(rx: (handover: Some(net)), net: (worker_threads: 6))",
                Some(6),
            ),
            ("(rx: (handover: None, worker_threads: 5))", Some(5)),
            ("(rx: (handover: rx, worker_threads: 2))", Some(2)),
            (
                "(rx: (handover: app), app: (handover: tx, worker_threads: 2), \
                 tx: (worker_threads: 7))",
                Some(2),
            ),
        ];
        for (text, want) in cases {
            assert_eq!(read(text), Ok(*want), "{text}");
        }
    }

    /// The forms RON writes this shape in: whitespace, comments that nest, raw identifiers, the
    /// structs' own names, trailing commas, a sign and every base with underscores. Turned red by
    /// a form RON reads that this refuses.
    #[test]
    fn the_text_is_read_in_every_form_ron_writes_this_shape_in() {
        let cases: &[(&str, usize)] = &[
            ("\n\t( rx : ( worker_threads : 3 , ) , )\r\n", 3),
            (
                "(/* a /* nested */ comment */ rx: (worker_threads: 2)) // the end",
                2,
            ),
            ("( // a line\n rx: (worker_threads: 2))", 2),
            ("(r#rx: (r#worker_threads: 2))", 2),
            (
                "AbstractRuntimeParam(rx: RuntimeParamHelper(worker_threads: 2))",
                2,
            ),
            ("(rx: (worker_threads: +2))", 2),
            ("(rx: (worker_threads: 1_000))", 1000),
            ("(rx: (worker_threads: 0x1_0))", 16),
            ("(rx: (worker_threads: 0b11))", 3),
            ("(rx: (worker_threads: 0o17))", 15),
            (
                "(rx: (handover: Some( app , )), app: (worker_threads: 2))",
                2,
            ),
        ];
        for (text, want) in cases {
            assert_eq!(read(text), Ok(Some(*want)), "{text}");
        }
    }

    /// What upstream's reader refuses is refused, by the byte where reading stopped. CONTROL: the
    /// same text with a count of one. Turned red by a refusal that goes on with the count, or one
    /// that names another reason or place.
    #[test]
    fn a_text_that_is_no_configuration_of_the_runtimes_is_refused_where_it_stops() {
        assert_eq!(read("(rx: (worker_threads: 1))"), Ok(Some(1)), "CONTROL");
        assert_eq!(
            receive_workers(Some(&[b'(', 0xff, b')'])),
            Err(Refused::NotUnicode)
        );
        let cases: &[(&str, Refused)] = &[
            ("", Refused::Syntax { at: 0 }),
            ("rx: (worker_threads: 1)", Refused::UnknownName { at: 0 }),
            ("(rx: (worker_threads: 1)", Refused::Syntax { at: 24 }),
            ("(rx: (worker_threads: 1)) x", Refused::Syntax { at: 26 }),
            (
                "(rx: (worker_threads: 1) tx: ())",
                Refused::Syntax { at: 25 },
            ),
            ("(, rx: ())", Refused::Syntax { at: 1 }),
            ("(rx (worker_threads: 1))", Refused::Syntax { at: 4 }),
            ("/* not closed (rx: ())", Refused::Syntax { at: 0 }),
            ("(io: ())", Refused::UnknownName { at: 1 }),
            ("(rx: (threads: 2))", Refused::UnknownName { at: 6 }),
            ("Runtimes(rx: ())", Refused::UnknownName { at: 0 }),
            (
                "(rx: Param(worker_threads: 2))",
                Refused::UnknownName { at: 5 },
            ),
            ("(rx: (handover: io))", Refused::UnknownName { at: 16 }),
            (
                "(rx: (handover: Some(io)))",
                Refused::UnknownName { at: 21 },
            ),
            ("(rx: (handover: Some(app))", Refused::Syntax { at: 26 }),
            ("(rx: (), rx: ())", Refused::Twice { at: 9 }),
            (
                "(rx: (worker_threads: 1, worker_threads: 2))",
                Refused::Twice { at: 25 },
            ),
            ("(rx: (worker_threads: 0))", Refused::NoThreads { at: 22 }),
            ("(rx: (worker_threads: -0))", Refused::NoThreads { at: 22 }),
            (
                "(tx: (max_blocking_threads: 0x0))",
                Refused::NoThreads { at: 28 },
            ),
            ("(rx: (worker_threads: -1))", Refused::OutOfRange { at: 22 }),
            (
                "(rx: (worker_threads: 99999999999999999999999))",
                Refused::OutOfRange { at: 22 },
            ),
            ("(rx: (worker_threads: _1))", Refused::Syntax { at: 22 }),
            ("(rx: (worker_threads: 1a))", Refused::Syntax { at: 23 }),
            ("(rx: (worker_threads: 0b2))", Refused::Syntax { at: 24 }),
            ("(rx: (worker_threads: 2usize))", Refused::Syntax { at: 23 }),
        ];
        for (text, want) in cases {
            assert_eq!(read(text), Err(*want), "{text}");
        }
    }

    /// Each runtime of upstream's pool is named by its own word, and no other word names one.
    /// Turned red by a word that names another runtime, or one matched by a part of it.
    #[test]
    fn each_runtime_is_named_by_its_own_word_alone() {
        let words = [
            ("app", Role::App),
            ("acc", Role::Acc),
            ("tx", Role::Tx),
            ("rx", Role::Rx),
            ("net", Role::Net),
        ];
        assert_eq!(words.len(), Role::COUNT);
        for (at, (word, role)) in words.into_iter().enumerate() {
            assert_eq!(Role::named(word), Some(role));
            assert_eq!(role.index(), at, "{word}");
        }
        for word in ["", "App", "ap", "apps", "rxtx"] {
            assert_eq!(Role::named(word), None, "{word}");
        }
    }

    /// The refusal says what upstream's panic says first, and where. Turned red by words that name
    /// neither the variable nor the place.
    #[test]
    fn a_refusal_names_the_variable_and_the_place() {
        let words = Refused::NoThreads { at: 22 }.to_string();
        assert!(words.starts_with("ZENOH_RUNTIME is not a valid runtime configuration"));
        assert!(words.ends_with("at byte 22"), "{words}");
    }
}
