// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A script's argparse, declared as a table and read as CPython 3.12's `argparse` reads an argv:
//! the options and positionals a script adds (`store_true`, one value, `nargs="?"`,
//! `nargs="+"`, `nargs="*"`), a `type=int` or `type=float` check, a `default`, its mutually exclusive
//! groups, an option abbreviated to a unique prefix, `--`, the help `-h` prints (with
//! `add_help=False` and `RawDescriptionHelpFormatter`), `parse_known_args`, and every
//! `ap.error` text with exit 2. The parse follows `_parse_known_args` step for
//! step (an argv sorted into options and arguments first, then consumed in turn), so its quirks
//! are argparse's too.
//!
//! Differences, each a case the table does not let a port state:
//! 1. The width help and usage wrap at is `COLUMNS` less 2 when `COLUMNS` is a positive integer,
//!    else 78. Python asks the terminal of its stdout when `COLUMNS` is unset; a gate's stdout
//!    is a pipe wherever it is judged, where Python takes 80 too.
//! 2. No `choices`, `action="append"`, `nargs` beyond none, one, `?`, `+` and `*`, and no
//!    subparsers: a script that has them keeps its own `main`. A `type` other than `int` and
//!    `float` (`pathlib.Path`) cannot refuse a string, so the table leaves the value a string and
//!    the port converts it; a `default` the script computes at run time is the port's too, given
//!    when the value is absent.
//! 3. A help string may use `%%` and `%(prog)s`, `%(dest)s`, `%(metavar)s`, `%(const)s`,
//!    `%(default)s` and `%(required)s`; another key is the port's error and panics.

use std::collections::{BTreeMap, HashSet};

use crate::py;
use crate::pyre::{Re, A, NONE};

/// Where argparse stops the script: what it printed and its exit code (the help, 0; an
/// `ap.error`, 2).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Exit {
    pub stdout: String,
    pub stderr: String,
    pub code: u8,
}

impl Exit {
    /// `ArgumentParser.error`: the usage and `<prog>: error: <message>` on stderr, exit 2.
    fn error(usage: &str, prog: &str, message: &str) -> Exit {
        Exit {
            stdout: String::new(),
            stderr: format!("{usage}\n{prog}: error: {message}\n"),
            code: 2,
        }
    }
}

/// What an argument takes, as its `action` and `nargs` say.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// `action="store_true"`: no argument; true when given.
    Flag,
    /// `nargs=None`: exactly one argument.
    Value,
    /// `nargs="?"`: one argument or none. An option given bare takes `constant` (`const=`); a
    /// positional not given is absent.
    Optional { constant: Option<&'static str> },
    /// `nargs="+"`: one argument or more.
    Many,
    /// `nargs="*"`: any number of arguments, none included.
    Any,
}

/// The `type=` that can refuse an argument; the value is kept as written.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Conv {
    Text,
    /// `type=int`: [`py::int`] must read it.
    Int,
    /// `type=float`: [`py::float`] must read it.
    Float,
}

/// One `add_argument`.
#[derive(Clone, Copy, Debug)]
pub struct Arg {
    /// The option strings (`["--list"]`, `["-v", "--verbose"]`); none for a positional.
    pub flags: &'static [&'static str],
    /// `dest`, as argparse derives it (`--a-b` is `a_b`): the name the value is read back by,
    /// one per table.
    pub dest: &'static str,
    pub kind: Kind,
    pub help: Option<&'static str>,
    pub metavar: Option<&'static str>,
    /// `required=True` of an option; a positional of [`Kind::Value`] is required by its kind.
    pub required: bool,
    pub conv: Conv,
    /// `default=` as a string, the value of an argument not given.
    pub default: Option<&'static str>,
}

impl Arg {
    pub const fn flag(flags: &'static [&'static str], dest: &'static str) -> Arg {
        Arg {
            flags,
            dest,
            kind: Kind::Flag,
            help: None,
            metavar: None,
            required: false,
            conv: Conv::Text,
            default: None,
        }
    }

    pub const fn value(flags: &'static [&'static str], dest: &'static str) -> Arg {
        Arg {
            kind: Kind::Value,
            ..Arg::flag(flags, dest)
        }
    }

    pub const fn optional(
        flags: &'static [&'static str],
        dest: &'static str,
        constant: Option<&'static str>,
    ) -> Arg {
        Arg {
            kind: Kind::Optional { constant },
            ..Arg::flag(flags, dest)
        }
    }

    /// A positional that takes one argument.
    pub const fn positional(dest: &'static str) -> Arg {
        Arg::value(&[], dest)
    }

    /// `nargs="*"`.
    pub const fn any(flags: &'static [&'static str], dest: &'static str) -> Arg {
        Arg {
            kind: Kind::Any,
            ..Arg::flag(flags, dest)
        }
    }

    /// `nargs="+"`.
    pub const fn many(flags: &'static [&'static str], dest: &'static str) -> Arg {
        Arg {
            kind: Kind::Many,
            ..Arg::flag(flags, dest)
        }
    }

    /// `type=int`.
    pub const fn int(self) -> Arg {
        Arg {
            conv: Conv::Int,
            ..self
        }
    }

    /// `type=float`.
    pub const fn float(self) -> Arg {
        Arg {
            conv: Conv::Float,
            ..self
        }
    }

    /// `default=text`.
    pub const fn default(self, text: &'static str) -> Arg {
        Arg {
            default: Some(text),
            ..self
        }
    }

    pub const fn help(self, text: &'static str) -> Arg {
        Arg {
            help: Some(text),
            ..self
        }
    }

    pub const fn metavar(self, name: &'static str) -> Arg {
        Arg {
            metavar: Some(name),
            ..self
        }
    }

    pub const fn required(self) -> Arg {
        Arg {
            required: true,
            ..self
        }
    }

    fn is_positional(&self) -> bool {
        self.flags.is_empty()
    }

    fn is_required(&self) -> bool {
        if self.is_positional() {
            matches!(self.kind, Kind::Value | Kind::Many)
        } else {
            self.required
        }
    }

    /// `_get_action_name`: what an error calls it.
    fn name(&self) -> String {
        if !self.is_positional() {
            self.flags.join("/")
        } else {
            self.metavar.unwrap_or(self.dest).to_string()
        }
    }

    fn metavar_or_default(&self) -> String {
        match self.metavar {
            Some(name) => name.to_string(),
            None if self.is_positional() => self.dest.to_string(),
            None => self.dest.to_uppercase(),
        }
    }

    /// `_format_args`.
    fn format_args(&self) -> String {
        let name = self.metavar_or_default();
        match self.kind {
            Kind::Flag => String::new(),
            Kind::Value => name,
            Kind::Optional { .. } => format!("[{name}]"),
            Kind::Many => format!("{name} [{name} ...]"),
            Kind::Any => format!("[{name} ...]"),
        }
    }

    /// `_format_action_invocation`.
    fn invocation(&self) -> String {
        if self.is_positional() {
            return self.metavar_or_default();
        }
        if self.kind == Kind::Flag {
            return self.flags.join(", ");
        }
        let args = self.format_args();
        let each: Vec<String> = self.flags.iter().map(|f| format!("{f} {args}")).collect();
        each.join(", ")
    }

    /// The argument's nargs pattern (`_get_nargs_pattern`), an option's without `-`.
    fn nargs_pattern(&self) -> &'static str {
        match (self.kind, self.is_positional()) {
            (Kind::Flag, _) => "()",
            (Kind::Value, false) => "(A)",
            (Kind::Optional { .. }, false) => "(A?)",
            (Kind::Value, true) => "(-*A-*)",
            (Kind::Optional { .. }, true) => "(-*A?-*)",
            (Kind::Many, false) => "(A[A]*)",
            (Kind::Many, true) => "(-*A[A-]*)",
            (Kind::Any, false) => "([A]*)",
            (Kind::Any, true) => "(-*[A-]*)",
        }
    }

    /// `_get_value`'s check of one argument string.
    fn convert(&self, text: &str) -> Result<(), String> {
        let (name, read) = match self.conv {
            Conv::Text => return Ok(()),
            Conv::Int => ("int", py::is_int(text)),
            Conv::Float => ("float", py::float(text).is_some()),
        };
        if read {
            Ok(())
        } else {
            Err(format!("invalid {name} value: {}", py::py_repr_str(text)))
        }
    }
}

/// One `add_mutually_exclusive_group`: its members by `dest`, in the order they were added.
#[derive(Clone, Copy, Debug)]
pub struct Group {
    pub dests: &'static [&'static str],
    pub required: bool,
}

/// A script's `ArgumentParser`: its description, its arguments in the order it adds them (`-h`
/// comes first, as argparse adds it, unless `add_help=False`), its mutually exclusive groups and
/// its epilog, and whether the description and epilog are printed as written
/// (`formatter_class=RawDescriptionHelpFormatter`) rather than filled.
#[derive(Clone, Copy, Debug)]
pub struct Cli {
    pub description: Option<&'static str>,
    pub args: &'static [Arg],
    pub groups: &'static [Group],
    pub epilog: Option<&'static str>,
    pub add_help: bool,
    pub raw_description: bool,
}

impl Cli {
    /// A parser of `args`, with `-h` and the default formatter, no description, groups or
    /// epilog.
    pub const fn new(args: &'static [Arg]) -> Cli {
        Cli {
            description: None,
            args,
            groups: &[],
            epilog: None,
            add_help: true,
            raw_description: false,
        }
    }

    pub const fn description(self, text: &'static str) -> Cli {
        Cli {
            description: Some(text),
            ..self
        }
    }

    pub const fn groups(self, groups: &'static [Group]) -> Cli {
        Cli { groups, ..self }
    }

    pub const fn epilog(self, text: &'static str) -> Cli {
        Cli {
            epilog: Some(text),
            ..self
        }
    }

    /// `add_help=False`.
    pub const fn without_help(self) -> Cli {
        Cli {
            add_help: false,
            ..self
        }
    }

    /// `formatter_class=argparse.RawDescriptionHelpFormatter`.
    pub const fn raw_description(self) -> Cli {
        Cli {
            raw_description: true,
            ..self
        }
    }
}

static HELP: Arg = Arg::flag(&["-h", "--help"], "help").help("show this help message and exit");

/// What an argument holds after a parse.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Got {
    Flag(bool),
    Text(Option<String>),
    Many(Option<Vec<String>>),
}

/// The namespace `parse_args` gives back.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Args {
    values: Vec<(&'static str, Got)>,
}

impl Args {
    fn got(&self, dest: &str) -> &Got {
        self.values
            .iter()
            .find(|(d, _)| *d == dest)
            .map(|(_, got)| got)
            .unwrap_or_else(|| panic!("the table has no argument whose dest is {dest}"))
    }

    /// A `store_true` argument.
    pub fn flag(&self, dest: &str) -> bool {
        match self.got(dest) {
            Got::Flag(on) => *on,
            _ => panic!("{dest} takes a value, not a flag"),
        }
    }

    /// An argument that takes a value: its `default` when it was not given, none when it has
    /// none (or was given bare with no `const`).
    pub fn value(&self, dest: &str) -> Option<&str> {
        match self.got(dest) {
            Got::Text(value) => value.as_deref(),
            _ => panic!("{dest} is no one-value argument"),
        }
    }

    /// A `nargs="+"` or `nargs="*"` argument: none when it was not given.
    pub fn values(&self, dest: &str) -> Option<&[String]> {
        match self.got(dest) {
            Got::Many(values) => values.as_deref(),
            _ => panic!("{dest} is no nargs=\"+\" argument"),
        }
    }

    /// A `type=int` argument, as `int()` read it.
    pub fn int(&self, dest: &str) -> Option<i64> {
        self.value(dest).and_then(py::int)
    }

    /// A `type=float` argument, as `float()` read it.
    pub fn float(&self, dest: &str) -> Option<f64> {
        self.value(dest).and_then(py::float)
    }
}

/// `HelpFormatter`'s width: `COLUMNS` less 2 when it is a positive integer, else 78.
pub fn width() -> usize {
    let columns = std::env::var("COLUMNS")
        .ok()
        .and_then(|c| c.trim().parse::<i64>().ok())
        .filter(|&c| c > 0)
        .unwrap_or(80);
    usize::try_from(columns - 2).unwrap_or(0)
}

impl Cli {
    /// `parse_args(argv)`: the namespace, or what the script prints and its exit code when it
    /// stops there (the help, exit 0; an `ap.error`, exit 2).
    pub fn parse(&self, prog: &str, argv: &[String]) -> Result<Args, Exit> {
        self.parse_at(prog, argv, width())
    }

    /// `format_usage()`, without its final newline.
    pub fn usage(&self, prog: &str) -> String {
        self.usage_at(prog, width())
    }

    /// `format_help()`.
    pub fn help(&self, prog: &str) -> String {
        self.help_at(prog, width())
    }

    /// `ap.error(message)`: the usage and `<prog>: error: <message>` on stderr, exit 2.
    pub fn error(&self, prog: &str, message: &str) -> Exit {
        self.error_at(prog, message, width())
    }

    /// `parse_known_args(argv)`: the namespace and the arguments it did not know, or what the
    /// script prints and its exit code when it stops there.
    pub fn parse_known(&self, prog: &str, argv: &[String]) -> Result<(Args, Vec<String>), Exit> {
        self.parse_known_at(prog, argv, width())
    }

    /// [`Cli::parse_known`] at a help width of `width` columns (`COLUMNS` less 2).
    pub fn parse_known_at(
        &self,
        prog: &str,
        argv: &[String],
        width: usize,
    ) -> Result<(Args, Vec<String>), Exit> {
        let mut run = Run::new(self, prog, argv, width)?;
        run.consume()?;
        let extras = std::mem::take(&mut run.extras);
        Ok((run.finish()?, extras))
    }

    fn error_at(&self, prog: &str, message: &str, width: usize) -> Exit {
        Exit::error(&self.usage_at(prog, width), prog, message)
    }

    fn actions(&self) -> Vec<&Arg> {
        let help = self.add_help.then_some(&HELP);
        help.into_iter().chain(self.args.iter()).collect()
    }

    /// The groups as indices into [`Cli::actions`].
    fn group_members(&self) -> Vec<(Vec<usize>, bool)> {
        let actions = self.actions();
        self.groups
            .iter()
            .map(|group| {
                let members = group
                    .dests
                    .iter()
                    .map(|dest| {
                        actions
                            .iter()
                            .position(|a| a.dest == *dest)
                            .unwrap_or_else(|| panic!("a group names {dest}, which no argument is"))
                    })
                    .collect();
                (members, group.required)
            })
            .collect()
    }

    /// [`Cli::parse`] at a help width of `width` columns (`COLUMNS` less 2).
    pub fn parse_at(&self, prog: &str, argv: &[String], width: usize) -> Result<Args, Exit> {
        let mut run = Run::new(self, prog, argv, width)?;
        run.consume()?;
        run.finish()
    }

    fn usage_at(&self, prog: &str, width: usize) -> String {
        let prefix = "usage: ";
        let actions = self.actions();
        let groups = self.group_members();
        let optionals: Vec<usize> = (0..actions.len())
            .filter(|&i| !actions[i].is_positional())
            .collect();
        let positionals: Vec<usize> = (0..actions.len())
            .filter(|&i| actions[i].is_positional())
            .collect();
        let all: Vec<usize> = optionals.iter().chain(&positionals).copied().collect();
        let action_usage = actions_usage(&actions, &all, &groups);
        let usage = [prog, action_usage.as_str()]
            .iter()
            .filter(|s| !s.is_empty())
            .copied()
            .collect::<Vec<_>>()
            .join(" ");
        let text_width = width;
        if len(prefix) + len(&usage) <= text_width {
            return format!("{prefix}{usage}");
        }
        let part = Re::new(r"\(.*?\)+(?=\s|$)|\[.*?\]+(?=\s|$)|\S+", NONE);
        let opt_parts = part.findall(&actions_usage(&actions, &optionals, &groups));
        let pos_parts = part.findall(&actions_usage(&actions, &positionals, &groups));
        let get_lines = |parts: &[String], indent: &str, prefix: Option<&str>| -> Vec<String> {
            let mut lines: Vec<String> = Vec::new();
            let mut line: Vec<&str> = Vec::new();
            let indent_len = len(indent);
            let mut line_len = match prefix {
                Some(p) => len(p) as i64 - 1,
                None => indent_len as i64 - 1,
            };
            for part in parts {
                if line_len + 1 + len(part) as i64 > text_width as i64 && !line.is_empty() {
                    lines.push(format!("{indent}{}", line.join(" ")));
                    line.clear();
                    line_len = indent_len as i64 - 1;
                }
                line.push(part);
                line_len += len(part) as i64 + 1;
            }
            if !line.is_empty() {
                lines.push(format!("{indent}{}", line.join(" ")));
            }
            if prefix.is_some() {
                if let Some(first) = lines.first_mut() {
                    *first = first.chars().skip(indent_len).collect();
                }
            }
            lines
        };
        let lines: Vec<String> = if (len(prefix) + len(prog)) as f64 <= 0.75 * text_width as f64 {
            let indent = " ".repeat(len(prefix) + len(prog) + 1);
            let with_prog = |parts: &[String]| {
                std::iter::once(prog.to_string())
                    .chain(parts.iter().cloned())
                    .collect::<Vec<_>>()
            };
            if !opt_parts.is_empty() {
                let mut lines = get_lines(&with_prog(&opt_parts), &indent, Some(prefix));
                lines.extend(get_lines(&pos_parts, &indent, None));
                lines
            } else if !pos_parts.is_empty() {
                get_lines(&with_prog(&pos_parts), &indent, Some(prefix))
            } else {
                vec![prog.to_string()]
            }
        } else {
            let indent = " ".repeat(len(prefix));
            let parts: Vec<String> = opt_parts.iter().chain(&pos_parts).cloned().collect();
            let mut lines = get_lines(&parts, &indent, None);
            if lines.len() > 1 {
                lines = get_lines(&opt_parts, &indent, None);
                lines.extend(get_lines(&pos_parts, &indent, None));
            }
            std::iter::once(prog.to_string()).chain(lines).collect()
        };
        format!("{prefix}{}", lines.join("\n"))
    }

    /// [`Cli::help`] at a help width of `width` columns (`COLUMNS` less 2).
    pub fn help_at(&self, prog: &str, width: usize) -> String {
        let actions = self.actions();
        let max_help_position = 24usize.min((width as i64 - 20).max(4) as usize);
        let section_indent = 2;
        let action_max_length = actions
            .iter()
            .map(|a| len(&a.invocation()) + section_indent)
            .max()
            .unwrap_or(0);
        let mut parts: Vec<String> = vec![format!("{}\n\n", self.usage_at(prog, width))];
        if let Some(description) = self.description {
            parts.push(format_text(description, prog, width, self.raw_description));
        }
        let sections = [("positional arguments", true), ("options", false)];
        for (title, positional) in sections {
            let items: String = actions
                .iter()
                .filter(|a| a.is_positional() == positional)
                .map(|a| {
                    format_action(
                        a,
                        prog,
                        width,
                        section_indent,
                        action_max_length,
                        max_help_position,
                    )
                })
                .collect();
            if !items.is_empty() {
                parts.push(format!("\n{title}:\n{items}\n"));
            }
        }
        if let Some(epilog) = self.epilog {
            parts.push(format_text(epilog, prog, width, self.raw_description));
        }
        let joined = parts.concat();
        let collapsed = Re::new(r"\n\n\n+", NONE).sub_str(&joined, "\n\n");
        format!("{}\n", collapsed.trim_matches('\n'))
    }
}

fn len(s: &str) -> usize {
    s.chars().count()
}

/// `re.sub(r"\s+", " ", text, flags=re.ASCII).strip()`.
fn collapse(text: &str) -> String {
    let spaced = Re::new(r"\s+", A).sub_str(text, " ");
    py::strip(&spaced).to_string()
}

/// `_format_text` at the root: the text filled to the width (or as written, `raw`), then a
/// blank line.
fn format_text(text: &str, prog: &str, width: usize, raw: bool) -> String {
    let text = if text.contains("%(prog)") {
        percent(text, &|key| (key == "prog").then(|| prog.to_string()))
    } else {
        text.to_string()
    };
    if raw {
        return format!("{text}\n\n");
    }
    let lines = py::wrap(&collapse(&text), width.max(11));
    format!("{}\n\n", lines.join("\n"))
}

/// `_format_action` in a section indented by `indent`.
fn format_action(
    action: &Arg,
    prog: &str,
    width: usize,
    indent: usize,
    action_max_length: usize,
    max_help_position: usize,
) -> String {
    let help_position = (action_max_length + 2).min(max_help_position);
    let help_width = width.saturating_sub(help_position).max(11);
    let action_width = help_position as i64 - indent as i64 - 2;
    let header = action.invocation();
    let pad = " ".repeat(indent);
    let help = action.help.unwrap_or("");
    let mut out;
    let mut indent_first = 0;
    if help.is_empty() {
        out = format!("{pad}{header}\n");
    } else if len(&header) as i64 <= action_width {
        let fill = " ".repeat(action_width as usize - len(&header));
        out = format!("{pad}{header}{fill}  ");
    } else {
        out = format!("{pad}{header}\n");
        indent_first = help_position;
    }
    if !py::strip(help).is_empty() {
        let text = expand_help(action, prog);
        if !text.is_empty() {
            let lines = py::wrap(&collapse(&text), help_width);
            for (k, line) in lines.iter().enumerate() {
                let at = if k == 0 { indent_first } else { help_position };
                out.push_str(&format!("{}{line}\n", " ".repeat(at)));
            }
        }
    } else if !out.ends_with('\n') {
        out.push('\n');
    }
    out
}

/// `_expand_help`: the help string formatted with the action's attributes.
fn expand_help(action: &Arg, prog: &str) -> String {
    let help = action.help.unwrap_or("");
    percent(help, &|key| match key {
        "prog" => Some(prog.to_string()),
        "dest" => Some(action.dest.to_string()),
        "metavar" => Some(action.metavar.unwrap_or("None").to_string()),
        "const" => Some(match action.kind {
            Kind::Optional { constant } => constant.unwrap_or("None").to_string(),
            Kind::Flag => "True".to_string(),
            Kind::Value | Kind::Many | Kind::Any => "None".to_string(),
        }),
        "default" => Some(match (action.default, action.kind) {
            (Some(text), _) => text.to_string(),
            (None, Kind::Flag) => "False".to_string(),
            (None, _) => "None".to_string(),
        }),
        "required" => Some(if action.required { "True" } else { "False" }.to_string()),
        _ => None,
    })
}

/// `template % params` for `%%` and `%(key)s`; anything else is the port's error.
fn percent(template: &str, lookup: &dyn Fn(&str) -> Option<String>) -> String {
    let mut out = String::new();
    let mut rest = template;
    while let Some(at) = rest.find('%') {
        out.push_str(&rest[..at]);
        let after = &rest[at + 1..];
        if let Some(tail) = after.strip_prefix('%') {
            out.push('%');
            rest = tail;
            continue;
        }
        let key_end = after.strip_prefix('(').and_then(|inner| inner.find(")s"));
        let Some(end) = key_end else {
            panic!("a help string holds a % argparse cannot format: {template:?}");
        };
        let key = &after[1..1 + end];
        let value = lookup(key).unwrap_or_else(|| {
            panic!("a help string names %({key})s, which no port gives: {template:?}")
        });
        out.push_str(&value);
        rest = &after[1 + end + 2..];
    }
    out.push_str(rest);
    out
}

/// `_format_actions_usage` of `order` (indices into `actions`).
fn actions_usage(actions: &[&Arg], order: &[usize], groups: &[(Vec<usize>, bool)]) -> String {
    let mut in_group: HashSet<usize> = HashSet::new();
    let mut inserts: BTreeMap<usize, String> = BTreeMap::new();
    for (members, required) in groups {
        let Some(start) = order.iter().position(|&a| a == members[0]) else {
            continue;
        };
        let end = start + members.len();
        if order.get(start..end) != Some(members.as_slice()) {
            continue;
        }
        in_group.extend(members.iter().copied());
        let (open, close) = if !required {
            ("[", "]")
        } else if members.len() > 1 {
            ("(", ")")
        } else {
            ("", "")
        };
        if !open.is_empty() {
            inserts
                .entry(start)
                .and_modify(|s| {
                    s.push(' ');
                    s.push_str(open);
                })
                .or_insert_with(|| open.to_string());
            inserts
                .entry(end)
                .and_modify(|s| s.push_str(close))
                .or_insert_with(|| close.to_string());
        }
        for i in start + 1..end {
            inserts.insert(i, "|".to_string());
        }
    }
    let mut parts: Vec<String> = order
        .iter()
        .map(|&i| {
            let action = actions[i];
            if action.is_positional() {
                let part = action.format_args();
                if in_group.contains(&i) && part.starts_with('[') && part.ends_with(']') {
                    return part[1..part.len() - 1].to_string();
                }
                part
            } else {
                let part = if action.kind == Kind::Flag {
                    action.flags[0].to_string()
                } else {
                    format!("{} {}", action.flags[0], action.format_args())
                };
                if !action.required && !in_group.contains(&i) {
                    format!("[{part}]")
                } else {
                    part
                }
            }
        })
        .collect();
    for (&at, insert) in inserts.iter().rev() {
        parts.insert(at, insert.clone());
    }
    let text = parts.join(" ");
    let text = Re::new(r"([\[(]) ", NONE).sub(&text, |m| m.g(1).to_string());
    let text = Re::new(r" ([\])])", NONE).sub(&text, |m| m.g(1).to_string());
    let text = Re::new(r"[\[(] *[\])]", NONE).sub_str(&text, "");
    py::strip(&text).to_string()
}

/// An option an argv string names: its action (none for an option the table does not have),
/// the option string, the separator and the explicit argument (`--x=1`, `-xvalue`).
#[derive(Clone, Debug)]
struct Optional {
    action: Option<usize>,
    option: String,
    sep: Option<String>,
    explicit: Option<String>,
}

/// One `_parse_known_args`.
struct Run<'c> {
    cli: &'c Cli,
    prog: &'c str,
    width: usize,
    actions: Vec<&'c Arg>,
    options: Vec<(&'static str, usize)>,
    conflicts: Vec<Vec<usize>>,
    argv: &'c [String],
    pattern: Vec<char>,
    found: BTreeMap<usize, Optional>,
    values: Vec<Got>,
    seen: HashSet<usize>,
    non_default: HashSet<usize>,
    positionals: Vec<usize>,
    extras: Vec<String>,
}

impl<'c> Run<'c> {
    fn new(cli: &'c Cli, prog: &'c str, argv: &'c [String], width: usize) -> Result<Self, Exit> {
        let actions = cli.actions();
        let options: Vec<(&'static str, usize)> = actions
            .iter()
            .enumerate()
            .flat_map(|(i, a)| a.flags.iter().map(move |f| (*f, i)))
            .collect();
        let mut conflicts = vec![Vec::new(); actions.len()];
        for (members, _) in cli.group_members() {
            for (k, &member) in members.iter().enumerate() {
                conflicts[member].extend(&members[..k]);
                conflicts[member].extend(&members[k + 1..]);
            }
        }
        let values = actions
            .iter()
            .map(|a| match a.kind {
                Kind::Flag => Got::Flag(false),
                Kind::Many | Kind::Any => Got::Many(None),
                _ => Got::Text(None),
            })
            .collect();
        let positionals = (0..actions.len())
            .filter(|&i| actions[i].is_positional())
            .collect();
        let mut run = Run {
            cli,
            prog,
            width,
            actions,
            options,
            conflicts,
            argv,
            pattern: Vec::new(),
            found: BTreeMap::new(),
            values,
            seen: HashSet::new(),
            non_default: HashSet::new(),
            positionals,
            extras: Vec::new(),
        };
        let mut after_dashes = false;
        for (i, arg) in argv.iter().enumerate() {
            if after_dashes {
                run.pattern.push('A');
            } else if arg == "--" {
                run.pattern.push('-');
                after_dashes = true;
            } else {
                match run.classify(arg) {
                    Err(message) => return Err(run.error(&message)),
                    Ok(None) => run.pattern.push('A'),
                    Ok(Some(found)) => {
                        run.found.insert(i, found);
                        run.pattern.push('O');
                    }
                }
            }
        }
        Ok(run)
    }

    fn error(&self, message: &str) -> Exit {
        self.cli.error_at(self.prog, message, self.width)
    }

    /// An `ArgumentError` of `action`, as `ap.error` prints it.
    fn argument_error(&self, action: usize, message: &str) -> Exit {
        let name = self.actions[action].name();
        self.error(&format!("argument {name}: {message}"))
    }

    fn lookup(&self, option: &str) -> Option<usize> {
        self.options
            .iter()
            .find(|(o, _)| *o == option)
            .map(|(_, i)| *i)
    }

    /// `_parse_optional`: none for an argument, the option it names, or the ambiguity error.
    fn classify(&self, arg: &str) -> Result<Option<Optional>, String> {
        if !arg.starts_with('-') {
            return Ok(None);
        }
        if let Some(action) = self.lookup(arg) {
            return Ok(Some(Optional {
                action: Some(action),
                option: arg.to_string(),
                sep: None,
                explicit: None,
            }));
        }
        if len(arg) == 1 {
            return Ok(None);
        }
        if let Some((option, explicit)) = arg.split_once('=') {
            if let Some(action) = self.lookup(option) {
                return Ok(Some(Optional {
                    action: Some(action),
                    option: option.to_string(),
                    sep: Some("=".to_string()),
                    explicit: Some(explicit.to_string()),
                }));
            }
        }
        let mut tuples = self.option_tuples(arg);
        if tuples.len() > 1 {
            let names: Vec<&str> = tuples.iter().map(|t| t.option.as_str()).collect();
            return Err(format!(
                "ambiguous option: {arg} could match {}",
                names.join(", ")
            ));
        }
        if let Some(one) = tuples.pop() {
            return Ok(Some(one));
        }
        let negative = Re::new(r"^-\d+$|^-\d*\.\d+$", NONE);
        if negative.match_(arg).is_some()
            && !self
                .options
                .iter()
                .any(|(o, _)| negative.match_(o).is_some())
        {
            return Ok(None);
        }
        if arg.contains(' ') {
            return Ok(None);
        }
        Ok(Some(Optional {
            action: None,
            option: arg.to_string(),
            sep: None,
            explicit: None,
        }))
    }

    /// `_get_option_tuples`: every option `arg` may abbreviate.
    fn option_tuples(&self, arg: &str) -> Vec<Optional> {
        if arg.starts_with("--") {
            let (prefix, sep, explicit) = match arg.split_once('=') {
                Some((prefix, explicit)) => {
                    (prefix, Some("=".to_string()), Some(explicit.to_string()))
                }
                None => (arg, None, None),
            };
            return self
                .options
                .iter()
                .filter(|(o, _)| o.starts_with(prefix))
                .map(|(o, i)| Optional {
                    action: Some(*i),
                    option: o.to_string(),
                    sep: sep.clone(),
                    explicit: explicit.clone(),
                })
                .collect();
        }
        let short: String = arg.chars().take(2).collect();
        let short_explicit: String = arg.chars().skip(2).collect();
        let mut out = Vec::new();
        for (o, i) in &self.options {
            if *o == short {
                out.push(Optional {
                    action: Some(*i),
                    option: o.to_string(),
                    sep: Some(String::new()),
                    explicit: Some(short_explicit.clone()),
                });
            } else if o.starts_with(arg) {
                out.push(Optional {
                    action: Some(*i),
                    option: o.to_string(),
                    sep: None,
                    explicit: None,
                });
            }
        }
        out
    }

    /// `_match_argument` of an option against the pattern that follows it.
    fn match_option(&self, action: usize, pattern: &str) -> Result<usize, Exit> {
        let arg = self.actions[action];
        let wanted = Re::new(arg.nargs_pattern(), NONE);
        match wanted.match_(pattern) {
            Some(found) => Ok(found.g(1).len()),
            None if arg.kind == Kind::Many => {
                Err(self.argument_error(action, "expected at least one argument"))
            }
            None => Err(self.argument_error(action, "expected one argument")),
        }
    }

    /// `take_action`.
    fn take(&mut self, action: usize, mut strings: Vec<String>) -> Result<(), Exit> {
        self.seen.insert(action);
        let arg = self.actions[action];
        if arg.is_positional() {
            if let Some(k) = strings.iter().position(|s| s == "--") {
                strings.remove(k);
            }
        }
        for text in &strings {
            if let Err(message) = arg.convert(text) {
                return Err(self.argument_error(action, &message));
            }
        }
        let value = match arg.kind {
            Kind::Flag => Got::Flag(true),
            Kind::Many | Kind::Any => Got::Many(Some(strings)),
            Kind::Optional { constant } if strings.is_empty() => {
                Got::Text(if arg.is_positional() {
                    None
                } else {
                    constant.map(str::to_string)
                })
            }
            _ => Got::Text(strings.into_iter().next()),
        };
        let non_default = match &value {
            Got::Flag(_) => true,
            Got::Text(text) => text.is_some(),
            Got::Many(values) => values.is_some(),
        };
        if non_default {
            self.non_default.insert(action);
            for &other in &self.conflicts[action] {
                if self.non_default.contains(&other) {
                    let name = self.actions[other].name();
                    return Err(
                        self.argument_error(action, &format!("not allowed with argument {name}"))
                    );
                }
            }
        }
        if self.cli.add_help && action == 0 {
            return Err(Exit {
                stdout: self.cli.help_at(self.prog, self.width),
                ..Exit::default()
            });
        }
        self.values[action] = value;
        Ok(())
    }

    /// `consume_optional`: the option at `start` and its arguments; where the next begins.
    fn consume_optional(&mut self, start: usize) -> Result<usize, Exit> {
        let Optional {
            mut action,
            mut option,
            mut sep,
            mut explicit,
        } = self.found[&start].clone();
        let mut taken: Vec<(usize, Vec<String>)> = Vec::new();
        let stop;
        loop {
            let Some(current) = action else {
                self.extras.push(self.argv[start].clone());
                return Ok(start + 1);
            };
            if let Some(given) = explicit.clone() {
                let count = self.match_option(current, "A")?;
                let single_dash = option.chars().nth(1) != Some('-');
                if count == 0 && single_dash && !given.is_empty() {
                    if sep.as_deref().is_some_and(|s| !s.is_empty()) || given.starts_with('-') {
                        let shown = py::py_repr_str(&given);
                        return Err(self.argument_error(
                            current,
                            &format!("ignored explicit argument {shown}"),
                        ));
                    }
                    taken.push((current, Vec::new()));
                    let dash = option.chars().next().unwrap_or('-');
                    let first = given.chars().next().unwrap_or('-');
                    option = format!("{dash}{first}");
                    match self.lookup(&option) {
                        Some(next) => {
                            action = Some(next);
                            let rest: String = given.chars().skip(1).collect();
                            if rest.is_empty() {
                                sep = None;
                                explicit = None;
                            } else if let Some(value) = rest.strip_prefix('=') {
                                sep = Some("=".to_string());
                                explicit = Some(value.to_string());
                            } else {
                                sep = Some(String::new());
                                explicit = Some(rest);
                            }
                        }
                        None => {
                            self.extras.push(format!("{dash}{given}"));
                            stop = start + 1;
                            break;
                        }
                    }
                } else if count == 1 {
                    stop = start + 1;
                    taken.push((current, vec![given]));
                    break;
                } else {
                    let shown = py::py_repr_str(&given);
                    return Err(
                        self.argument_error(current, &format!("ignored explicit argument {shown}"))
                    );
                }
            } else {
                let from = start + 1;
                let rest: String = self.pattern[from..].iter().collect();
                let count = self.match_option(current, &rest)?;
                stop = from + count;
                taken.push((current, self.argv[from..stop].to_vec()));
                break;
            }
        }
        for (current, strings) in taken {
            self.take(current, strings)?;
        }
        Ok(stop)
    }

    /// `consume_positionals`: as many positionals as match from `start`.
    fn consume_positionals(&mut self, mut start: usize) -> Result<usize, Exit> {
        let rest: String = self.pattern[start..].iter().collect();
        let mut counts: Vec<usize> = Vec::new();
        for n in (1..=self.positionals.len()).rev() {
            let wanted: String = self.positionals[..n]
                .iter()
                .map(|&i| self.actions[i].nargs_pattern())
                .collect();
            if let Some(found) = Re::new(&wanted, NONE).match_(&rest) {
                counts = (1..=n).map(|g| found.g(g).len()).collect();
                break;
            }
        }
        for (k, &count) in counts.iter().enumerate() {
            let action = self.positionals[k];
            let strings = self.argv[start..start + count].to_vec();
            start += count;
            self.take(action, strings)?;
        }
        self.positionals.drain(..counts.len());
        Ok(start)
    }

    fn consume(&mut self) -> Result<(), Exit> {
        let mut start = 0;
        let last = self.found.keys().next_back().copied();
        while last.is_some_and(|last| start <= last) {
            let Some(next) = self.found.range(start..).next().map(|(&i, _)| i) else {
                break;
            };
            if start != next {
                let end = self.consume_positionals(start)?;
                if end > start {
                    start = end;
                    continue;
                }
                start = end;
            }
            if !self.found.contains_key(&start) {
                self.extras.extend(self.argv[start..next].iter().cloned());
                start = next;
            }
            start = self.consume_optional(start)?;
        }
        let stop = self.consume_positionals(start)?;
        self.extras.extend(self.argv[stop..].iter().cloned());
        Ok(())
    }

    fn finish(self) -> Result<Args, Exit> {
        let missing: Vec<String> = (0..self.actions.len())
            .filter(|i| !self.seen.contains(i) && self.actions[*i].is_required())
            .map(|i| self.actions[i].name())
            .collect();
        if !missing.is_empty() {
            return Err(self.error(&format!(
                "the following arguments are required: {}",
                missing.join(", ")
            )));
        }
        for (members, required) in self.cli.group_members() {
            if required && !members.iter().any(|m| self.non_default.contains(m)) {
                let names: Vec<String> = members.iter().map(|&m| self.actions[m].name()).collect();
                return Err(self.error(&format!(
                    "one of the arguments {} is required",
                    names.join(" ")
                )));
            }
        }
        if !self.extras.is_empty() {
            return Err(self.error(&format!(
                "unrecognized arguments: {}",
                self.extras.join(" ")
            )));
        }
        let skip = usize::from(self.cli.add_help);
        let seen = &self.seen;
        let values = self
            .actions
            .iter()
            .zip(self.values)
            .enumerate()
            .skip(skip)
            .map(|(i, (a, got))| match (got, a.default) {
                (Got::Text(None), Some(default)) if !seen.contains(&i) => {
                    (a.dest, Got::Text(Some(default.to_string())))
                }
                (got, _) => (a.dest, got),
            })
            .collect();
        Ok(Args { values })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PLAIN: Cli = Cli {
        description: None,
        args: &[
            Arg::flag(&["--check"], "check"),
            Arg::flag(&["--selftest"], "selftest"),
            Arg::optional(&["--list"], "list", Some("")).metavar("LIMIT"),
        ],
        groups: &[],
        epilog: None,
        add_help: true,
        raw_description: false,
    };

    const PROBE: Cli = Cli {
        description: Some("Hold the tree to a rule that a long description states over more than one line of the help, so that it wraps where textwrap wraps it, hyphen-ated words and all."),
        args: &[
            Arg::value(&["--root"], "root")
                .metavar("DIR")
                .help("the tree %(prog)s reads, 100%% of it"),
            Arg::value(&["--mode"], "mode").required().help("how to read it"),
            Arg::flag(&["--check"], "check").help("hold the tree"),
            Arg::flag(&["--selftest"], "selftest").help("drive every rule"),
            Arg::optional(&["--list"], "list", Some(""))
                .metavar("LIMIT")
                .help("print the reads"),
            Arg::flag(&["--json"], "json"),
            Arg::flag(&["--text"], "text").help("a help line long enough that it wraps past the column where the help starts in the options section"),
            Arg::optional(&[], "target", None).help("what to read"),
            Arg::value(&["--a-very-long-option-name-indeed"], "a_very_long_option_name_indeed")
                .metavar("VALUE")
                .help("short"),
        ],
        groups: &[
            Group {
                dests: &["check", "selftest", "list"],
                required: true,
            },
            Group {
                dests: &["json", "text"],
                required: false,
            },
        ],
        epilog: None,
        add_help: true,
        raw_description: false,
    };

    const POS: Cli = Cli {
        description: None,
        args: &[
            Arg::positional("first"),
            Arg::optional(&[], "second", None),
            Arg::flag(&["--flag"], "flag"),
            Arg::value(&["--n"], "n"),
        ],
        groups: &[],
        epilog: None,
        add_help: true,
        raw_description: false,
    };

    const AMB: Cli = Cli {
        description: None,
        args: &[
            Arg::value(&["--list"], "list"),
            Arg::flag(&["--long"], "long"),
        ],
        groups: &[],
        epilog: None,
        add_help: true,
        raw_description: false,
    };

    enum Want {
        Flag(bool),
        Text(Option<&'static str>),
    }

    /// One argv as CPython 3.12's argparse read it, at `COLUMNS=columns`: what it printed, its
    /// exit code, and the namespace when it gave one.
    #[allow(clippy::too_many_arguments)]
    fn case(
        cli: &Cli,
        prog: &str,
        columns: usize,
        argv: &[&str],
        stdout: &str,
        stderr: &str,
        code: u8,
        namespace: &[(&str, Want)],
    ) {
        let argv: Vec<String> = argv.iter().map(|arg| arg.to_string()).collect();
        match cli.parse_at(prog, &argv, columns - 2) {
            Ok(args) => {
                assert_eq!((stdout, stderr, code), ("", "", 0), "{argv:?} parsed");
                for (dest, want) in namespace {
                    match want {
                        Want::Flag(on) => assert_eq!(args.flag(dest), *on, "{argv:?}: {dest}"),
                        Want::Text(text) => assert_eq!(args.value(dest), *text, "{argv:?}: {dest}"),
                    }
                }
            }
            Err(report) => {
                assert_eq!(report.stdout, stdout, "{argv:?}");
                assert_eq!(report.stderr, stderr, "{argv:?}");
                assert_eq!(report.code, code, "{argv:?}");
                assert!(
                    namespace.is_empty(),
                    "{argv:?} stopped, where CPython parsed it"
                );
            }
        }
    }

    #[test]
    fn cli_reads_the_standard_table_as_argparse_does() {
        case(
            &PLAIN,
            "probe_gate.py",
            80,
            &["-h"],
            "usage: probe_gate.py [-h] [--check] [--selftest] [--list [LIMIT]]\n\noptions:\n  -h, --help      show this help message and exit\n  --check\n  --selftest\n  --list [LIMIT]\n",
            "",
            0,
            &[],
        );
        case(
            &PLAIN,
            "probe_gate.py",
            80,
            &["--l=3", "--check"],
            "",
            "",
            0,
            &[
                ("check", Want::Flag(true)),
                ("selftest", Want::Flag(false)),
                ("list", Want::Text(Some("3"))),
            ],
        );
        case(
            &PLAIN,
            "probe_gate.py",
            80,
            &["--li", "X", "--check"],
            "",
            "",
            0,
            &[
                ("check", Want::Flag(true)),
                ("selftest", Want::Flag(false)),
                ("list", Want::Text(Some("X"))),
            ],
        );
        case(
            &PLAIN,
            "probe_gate.py",
            80,
            &["--list", "--check"],
            "",
            "",
            0,
            &[
                ("check", Want::Flag(true)),
                ("selftest", Want::Flag(false)),
                ("list", Want::Text(Some(""))),
            ],
        );
        case(
            &PLAIN,
            "probe_gate.py",
            80,
            &["--check=1"],
            "",
            "usage: probe_gate.py [-h] [--check] [--selftest] [--list [LIMIT]]\nprobe_gate.py: error: argument --check: ignored explicit argument '1'\n",
            2,
            &[],
        );
        case(
            &PLAIN,
            "probe_gate.py",
            80,
            &["--check", "a", "--bogus", "-x", "-1"],
            "",
            "usage: probe_gate.py [-h] [--check] [--selftest] [--list [LIMIT]]\nprobe_gate.py: error: unrecognized arguments: a --bogus -x -1\n",
            2,
            &[],
        );
        case(
            &PLAIN,
            "probe_gate.py",
            80,
            &["-h", "--bogus"],
            "usage: probe_gate.py [-h] [--check] [--selftest] [--list [LIMIT]]\n\noptions:\n  -h, --help      show this help message and exit\n  --check\n  --selftest\n  --list [LIMIT]\n",
            "",
            0,
            &[],
        );
        case(
            &PLAIN,
            "probe_gate.py",
            80,
            &["--bogus", "-h"],
            "usage: probe_gate.py [-h] [--check] [--selftest] [--list [LIMIT]]\n\noptions:\n  -h, --help      show this help message and exit\n  --check\n  --selftest\n  --list [LIMIT]\n",
            "",
            0,
            &[],
        );
        case(
            &PLAIN,
            "probe_gate.py",
            80,
            &["--c", "--s"],
            "",
            "",
            0,
            &[
                ("check", Want::Flag(true)),
                ("selftest", Want::Flag(true)),
                ("list", Want::Text(None)),
            ],
        );
        case(
            &PLAIN,
            "probe_gate.py",
            80,
            &["--list", "-h"],
            "usage: probe_gate.py [-h] [--check] [--selftest] [--list [LIMIT]]\n\noptions:\n  -h, --help      show this help message and exit\n  --check\n  --selftest\n  --list [LIMIT]\n",
            "",
            0,
            &[],
        );
        case(
            &PLAIN,
            "probe_gate.py",
            80,
            &["-hx"],
            "usage: probe_gate.py [-h] [--check] [--selftest] [--list [LIMIT]]\n\noptions:\n  -h, --help      show this help message and exit\n  --check\n  --selftest\n  --list [LIMIT]\n",
            "",
            0,
            &[],
        );
        case(
            &PLAIN,
            "probe_gate.py",
            80,
            &["-h=x"],
            "",
            "usage: probe_gate.py [-h] [--check] [--selftest] [--list [LIMIT]]\nprobe_gate.py: error: argument -h/--help: ignored explicit argument 'x'\n",
            2,
            &[],
        );
        case(
            &PLAIN,
            "probe_gate.py",
            80,
            &["--help=x"],
            "",
            "usage: probe_gate.py [-h] [--check] [--selftest] [--list [LIMIT]]\nprobe_gate.py: error: argument -h/--help: ignored explicit argument 'x'\n",
            2,
            &[],
        );
        case(
            &PLAIN,
            "probe_gate.py",
            80,
            &["--he"],
            "usage: probe_gate.py [-h] [--check] [--selftest] [--list [LIMIT]]\n\noptions:\n  -h, --help      show this help message and exit\n  --check\n  --selftest\n  --list [LIMIT]\n",
            "",
            0,
            &[],
        );
        case(
            &PLAIN,
            "probe_gate.py",
            80,
            &["--check", "--li="],
            "",
            "",
            0,
            &[
                ("check", Want::Flag(true)),
                ("selftest", Want::Flag(false)),
                ("list", Want::Text(Some(""))),
            ],
        );
        case(
            &PLAIN,
            "probe_gate.py",
            80,
            &[],
            "",
            "",
            0,
            &[
                ("check", Want::Flag(false)),
                ("selftest", Want::Flag(false)),
                ("list", Want::Text(None)),
            ],
        );
        case(
            &PLAIN,
            "probe_gate.py",
            80,
            &["--sel"],
            "",
            "",
            0,
            &[
                ("check", Want::Flag(false)),
                ("selftest", Want::Flag(true)),
                ("list", Want::Text(None)),
            ],
        );
        case(
            &PLAIN,
            "probe_gate.py",
            80,
            &["-", "--", "--check"],
            "",
            "usage: probe_gate.py [-h] [--check] [--selftest] [--list [LIMIT]]\nprobe_gate.py: error: unrecognized arguments: - -- --check\n",
            2,
            &[],
        );
    }

    #[test]
    fn cli_reads_groups_values_and_wraps_as_argparse_does() {
        case(
            &PROBE,
            "probe_gate.py",
            80,
            &["-h"],
            "usage: probe_gate.py [-h] [--root DIR] --mode MODE\n                     (--check | --selftest | --list [LIMIT]) [--json | --text]\n                     [--a-very-long-option-name-indeed VALUE]\n                     [target]\n\nHold the tree to a rule that a long description states over more than one line\nof the help, so that it wraps where textwrap wraps it, hyphen-ated words and\nall.\n\npositional arguments:\n  target                what to read\n\noptions:\n  -h, --help            show this help message and exit\n  --root DIR            the tree probe_gate.py reads, 100% of it\n  --mode MODE           how to read it\n  --check               hold the tree\n  --selftest            drive every rule\n  --list [LIMIT]        print the reads\n  --json\n  --text                a help line long enough that it wraps past the column\n                        where the help starts in the options section\n  --a-very-long-option-name-indeed VALUE\n                        short\n",
            "",
            0,
            &[],
        );
        case(
            &PROBE,
            "probe_gate.py",
            40,
            &["-h"],
            "usage: probe_gate.py [-h] [--root DIR]\n                     --mode MODE\n                     (--check | --selftest | --list [LIMIT])\n                     [--json | --text]\n                     [--a-very-long-option-name-indeed VALUE]\n                     [target]\n\nHold the tree to a rule that a long\ndescription states over more than one\nline of the help, so that it wraps\nwhere textwrap wraps it, hyphen-ated\nwords and all.\n\npositional arguments:\n  target          what to read\n\noptions:\n  -h, --help      show this help\n                  message and exit\n  --root DIR      the tree\n                  probe_gate.py reads,\n                  100% of it\n  --mode MODE     how to read it\n  --check         hold the tree\n  --selftest      drive every rule\n  --list [LIMIT]  print the reads\n  --json\n  --text          a help line long\n                  enough that it wraps\n                  past the column\n                  where the help\n                  starts in the\n                  options section\n  --a-very-long-option-name-indeed VALUE\n                  short\n",
            "",
            0,
            &[],
        );
        case(
            &PROBE,
            "probe_gate.py",
            80,
            &[],
            "",
            "usage: probe_gate.py [-h] [--root DIR] --mode MODE\n                     (--check | --selftest | --list [LIMIT]) [--json | --text]\n                     [--a-very-long-option-name-indeed VALUE]\n                     [target]\nprobe_gate.py: error: the following arguments are required: --mode\n",
            2,
            &[],
        );
        case(
            &PROBE,
            "probe_gate.py",
            80,
            &["--mode", "m"],
            "",
            "usage: probe_gate.py [-h] [--root DIR] --mode MODE\n                     (--check | --selftest | --list [LIMIT]) [--json | --text]\n                     [--a-very-long-option-name-indeed VALUE]\n                     [target]\nprobe_gate.py: error: one of the arguments --check --selftest --list is required\n",
            2,
            &[],
        );
        case(
            &PROBE,
            "probe_gate.py",
            80,
            &["--mode", "m", "--check", "--selftest"],
            "",
            "usage: probe_gate.py [-h] [--root DIR] --mode MODE\n                     (--check | --selftest | --list [LIMIT]) [--json | --text]\n                     [--a-very-long-option-name-indeed VALUE]\n                     [target]\nprobe_gate.py: error: argument --selftest: not allowed with argument --check\n",
            2,
            &[],
        );
        case(
            &PROBE,
            "probe_gate.py",
            80,
            &["--mode"],
            "",
            "usage: probe_gate.py [-h] [--root DIR] --mode MODE\n                     (--check | --selftest | --list [LIMIT]) [--json | --text]\n                     [--a-very-long-option-name-indeed VALUE]\n                     [target]\nprobe_gate.py: error: argument --mode: expected one argument\n",
            2,
            &[],
        );
        case(
            &PROBE,
            "probe_gate.py",
            80,
            &["--mode=x", "--root", "--check"],
            "",
            "usage: probe_gate.py [-h] [--root DIR] --mode MODE\n                     (--check | --selftest | --list [LIMIT]) [--json | --text]\n                     [--a-very-long-option-name-indeed VALUE]\n                     [target]\nprobe_gate.py: error: argument --root: expected one argument\n",
            2,
            &[],
        );
        case(
            &PROBE,
            "probe_gate.py",
            80,
            &["--mode", "x", "--check", "--json", "--text"],
            "",
            "usage: probe_gate.py [-h] [--root DIR] --mode MODE\n                     (--check | --selftest | --list [LIMIT]) [--json | --text]\n                     [--a-very-long-option-name-indeed VALUE]\n                     [target]\nprobe_gate.py: error: argument --text: not allowed with argument --json\n",
            2,
            &[],
        );
        case(
            &PROBE,
            "probe_gate.py",
            80,
            &["--mode", "x", "--list", "T", "tgt"],
            "",
            "",
            0,
            &[
                ("root", Want::Text(None)),
                ("mode", Want::Text(Some("x"))),
                ("check", Want::Flag(false)),
                ("selftest", Want::Flag(false)),
                ("list", Want::Text(Some("T"))),
                ("json", Want::Flag(false)),
                ("text", Want::Flag(false)),
                ("target", Want::Text(Some("tgt"))),
                ("a_very_long_option_name_indeed", Want::Text(None)),
            ],
        );
        case(
            &PROBE,
            "probe_gate.py",
            80,
            &["--mode", "x", "--check", "t1", "t2"],
            "",
            "usage: probe_gate.py [-h] [--root DIR] --mode MODE\n                     (--check | --selftest | --list [LIMIT]) [--json | --text]\n                     [--a-very-long-option-name-indeed VALUE]\n                     [target]\nprobe_gate.py: error: unrecognized arguments: t2\n",
            2,
            &[],
        );
        case(
            &PROBE,
            "probe_gate.py",
            80,
            &["--mode", "-1", "--check", "--", "-t"],
            "",
            "",
            0,
            &[
                ("root", Want::Text(None)),
                ("mode", Want::Text(Some("-1"))),
                ("check", Want::Flag(true)),
                ("selftest", Want::Flag(false)),
                ("list", Want::Text(None)),
                ("json", Want::Flag(false)),
                ("text", Want::Flag(false)),
                ("target", Want::Text(Some("-t"))),
                ("a_very_long_option_name_indeed", Want::Text(None)),
            ],
        );
        case(
            &PROBE,
            "probe_gate.py",
            30,
            &["--bad"],
            "",
            "usage: probe_gate.py [-h]\n                     [--root DIR]\n                     --mode\n                     MODE\n                     (--check | --selftest | --list [LIMIT])\n                     [--json | --text]\n                     [--a-very-long-option-name-indeed VALUE]\n                     [target]\nprobe_gate.py: error: the following arguments are required: --mode\n",
            2,
            &[],
        );
        case(
            &PROBE,
            "probe_gate.py",
            80,
            &["--mode", "x", "--check", "--a", "v"],
            "",
            "",
            0,
            &[
                ("root", Want::Text(None)),
                ("mode", Want::Text(Some("x"))),
                ("check", Want::Flag(true)),
                ("selftest", Want::Flag(false)),
                ("list", Want::Text(None)),
                ("json", Want::Flag(false)),
                ("text", Want::Flag(false)),
                ("target", Want::Text(None)),
                ("a_very_long_option_name_indeed", Want::Text(Some("v"))),
            ],
        );
        case(
            &PROBE,
            "probe_gate.py",
            80,
            &["--mode", "x", "--check", "--j"],
            "",
            "",
            0,
            &[
                ("root", Want::Text(None)),
                ("mode", Want::Text(Some("x"))),
                ("check", Want::Flag(true)),
                ("selftest", Want::Flag(false)),
                ("list", Want::Text(None)),
                ("json", Want::Flag(true)),
                ("text", Want::Flag(false)),
                ("target", Want::Text(None)),
                ("a_very_long_option_name_indeed", Want::Text(None)),
            ],
        );
        case(
            &PROBE,
            "probe_gate.py",
            80,
            &["--mode", "x", "--list", "--check"],
            "",
            "usage: probe_gate.py [-h] [--root DIR] --mode MODE\n                     (--check | --selftest | --list [LIMIT]) [--json | --text]\n                     [--a-very-long-option-name-indeed VALUE]\n                     [target]\nprobe_gate.py: error: argument --check: not allowed with argument --list\n",
            2,
            &[],
        );
        case(
            &PROBE,
            "probe_gate.py",
            80,
            &["--mode", "x", "--se", "--root=r", "t"],
            "",
            "",
            0,
            &[
                ("root", Want::Text(Some("r"))),
                ("mode", Want::Text(Some("x"))),
                ("check", Want::Flag(false)),
                ("selftest", Want::Flag(true)),
                ("list", Want::Text(None)),
                ("json", Want::Flag(false)),
                ("text", Want::Flag(false)),
                ("target", Want::Text(Some("t"))),
                ("a_very_long_option_name_indeed", Want::Text(None)),
            ],
        );
    }

    #[test]
    fn cli_reads_positionals_as_argparse_does() {
        case(
            &POS,
            "pos.py",
            80,
            &[],
            "",
            "usage: pos.py [-h] [--flag] [--n N] first [second]\npos.py: error: the following arguments are required: first\n",
            2,
            &[],
        );
        case(
            &POS,
            "pos.py",
            80,
            &["a"],
            "",
            "",
            0,
            &[
                ("first", Want::Text(Some("a"))),
                ("second", Want::Text(None)),
                ("flag", Want::Flag(false)),
                ("n", Want::Text(None)),
            ],
        );
        case(
            &POS,
            "pos.py",
            80,
            &["a", "b", "c"],
            "",
            "usage: pos.py [-h] [--flag] [--n N] first [second]\npos.py: error: unrecognized arguments: c\n",
            2,
            &[],
        );
        case(
            &POS,
            "pos.py",
            80,
            &["--flag", "a", "--n", "3", "b"],
            "",
            "usage: pos.py [-h] [--flag] [--n N] first [second]\npos.py: error: unrecognized arguments: b\n",
            2,
            &[],
        );
        case(
            &POS,
            "pos.py",
            80,
            &["a", "--flag", "b"],
            "",
            "usage: pos.py [-h] [--flag] [--n N] first [second]\npos.py: error: unrecognized arguments: b\n",
            2,
            &[],
        );
        case(
            &POS,
            "pos.py",
            80,
            &["-h"],
            "usage: pos.py [-h] [--flag] [--n N] first [second]\n\npositional arguments:\n  first\n  second\n\noptions:\n  -h, --help  show this help message and exit\n  --flag\n  --n N\n",
            "",
            0,
            &[],
        );
        case(
            &POS,
            "pos.py",
            80,
            &["--flag=x", "a"],
            "",
            "usage: pos.py [-h] [--flag] [--n N] first [second]\npos.py: error: argument --flag: ignored explicit argument 'x'\n",
            2,
            &[],
        );
        case(
            &POS,
            "pos.py",
            80,
            &["--n"],
            "",
            "usage: pos.py [-h] [--flag] [--n N] first [second]\npos.py: error: argument --n: expected one argument\n",
            2,
            &[],
        );
        case(
            &POS,
            "pos.py",
            80,
            &["-", "--"],
            "",
            "",
            0,
            &[
                ("first", Want::Text(Some("-"))),
                ("second", Want::Text(None)),
                ("flag", Want::Flag(false)),
                ("n", Want::Text(None)),
            ],
        );
        case(
            &POS,
            "pos.py",
            80,
            &["a", "b", "--n", "1"],
            "",
            "",
            0,
            &[
                ("first", Want::Text(Some("a"))),
                ("second", Want::Text(Some("b"))),
                ("flag", Want::Flag(false)),
                ("n", Want::Text(Some("1"))),
            ],
        );
        case(
            &POS,
            "pos.py",
            80,
            &["--n", "--flag", "a"],
            "",
            "usage: pos.py [-h] [--flag] [--n N] first [second]\npos.py: error: argument --n: expected one argument\n",
            2,
            &[],
        );
        case(
            &POS,
            "pos.py",
            80,
            &["--", "-a", "-b"],
            "",
            "",
            0,
            &[
                ("first", Want::Text(Some("-a"))),
                ("second", Want::Text(Some("-b"))),
                ("flag", Want::Flag(false)),
                ("n", Want::Text(None)),
            ],
        );
    }

    #[test]
    fn cli_refuses_an_ambiguous_prefix_as_argparse_does() {
        case(
            &AMB,
            "amb.py",
            80,
            &["--l=3"],
            "",
            "usage: amb.py [-h] [--list LIST] [--long]\namb.py: error: ambiguous option: --l=3 could match --list, --long\n",
            2,
            &[],
        );
        case(
            &AMB,
            "amb.py",
            80,
            &["--lo", "--li"],
            "",
            "usage: amb.py [-h] [--list LIST] [--long]\namb.py: error: argument --list: expected one argument\n",
            2,
            &[],
        );
    }

    #[test]
    fn cli_help_expands_percent_keys_and_refuses_an_unknown_one() {
        let arg = Arg::optional(&["--list"], "list", Some("all"))
            .metavar("LIMIT")
            .help("%(dest)s %(metavar)s %(const)s %(default)s %(required)s %(prog)s 5%%");
        assert_eq!(
            expand_help(&arg, "p.py"),
            "list LIMIT all None False p.py 5%"
        );
        let unknown = std::panic::catch_unwind(|| {
            expand_help(&Arg::flag(&["--x"], "x").help("%(choices)s"), "p.py")
        });
        assert!(unknown.is_err());
    }

    const MANY: Cli = Cli::new(&[
        Arg::many(&["--check"], "check")
            .metavar("OUTCOMES")
            .help("judge outcomes files"),
        Arg::value(&["--jobs"], "jobs")
            .int()
            .default("1")
            .help("built at once, %(default)s by default"),
        Arg::value(&["--ratio"], "ratio").float(),
        Arg::value(&["--table"], "table").default("t.toml"),
        Arg::many(&[], "files"),
    ])
    .description("Line one.\n\n  indented   two\n")
    .raw_description();

    const NOHELP: Cli = Cli::new(&[
        Arg::flag(&["--check"], "check"),
        Arg::flag(&["--probe"], "probe"),
        Arg::value(&["--host"], "host"),
    ])
    .groups(&[Group {
        dests: &["check", "probe"],
        required: true,
    }])
    .without_help();

    enum Value {
        B(bool),
        S(Option<&'static str>),
        L(Option<&'static [&'static str]>),
        I(Option<i64>),
        F(Option<f64>),
    }
    use Value::{B, F, I, L, S};

    /// One argv as CPython 3.12's argparse read it at COLUMNS=80 (\`parse_known_args\` when
    /// \`known\`): what it printed, its exit code, the namespace and the extras it gave.
    struct Seen {
        cli: &'static Cli,
        prog: &'static str,
        known: bool,
        argv: &'static [&'static str],
        stdout: &'static str,
        stderr: &'static str,
        code: u8,
        namespace: &'static [(&'static str, Value)],
        extra: Option<&'static [&'static str]>,
    }

    const ANY: Cli = Cli::new(&[
        Arg::flag(&["--check"], "check"),
        Arg::any(&["--prose"], "prose")
            .metavar("FILE")
            .help("grade these"),
        Arg::any(&[], "rest"),
    ]);

    #[test]
    fn cli_reads_nargs_plus_types_defaults_and_known_args_as_argparse_does() {
        let seen = [
            Seen {
                cli: &ANY,
                prog: "any_gate.py",
                known: false,
                argv: &["-h"],
                stdout: "usage: any_gate.py [-h] [--check] [--prose [FILE ...]] [rest ...]\n\npositional arguments:\n  rest\n\noptions:\n  -h, --help          show this help message and exit\n  --check\n  --prose [FILE ...]  grade these\n",
                stderr: "",
                code: 0,
                namespace: &[],
                extra: None,
            },
            Seen {
                cli: &ANY,
                prog: "any_gate.py",
                known: false,
                argv: &["--prose"],
                stdout: "",
                stderr: "",
                code: 0,
                namespace: &[("check", B(false)), ("prose", L(Some(&[]))), ("rest", L(Some(&[])))],
                extra: None,
            },
            Seen {
                cli: &ANY,
                prog: "any_gate.py",
                known: false,
                argv: &["--prose", "a", "b"],
                stdout: "",
                stderr: "",
                code: 0,
                namespace: &[("check", B(false)), ("prose", L(Some(&["a", "b"]))), ("rest", L(Some(&[])))],
                extra: None,
            },
            Seen {
                cli: &ANY,
                prog: "any_gate.py",
                known: false,
                argv: &[],
                stdout: "",
                stderr: "",
                code: 0,
                namespace: &[("check", B(false)), ("prose", L(None)), ("rest", L(Some(&[])))],
                extra: None,
            },
            Seen {
                cli: &ANY,
                prog: "any_gate.py",
                known: false,
                argv: &["x", "y"],
                stdout: "",
                stderr: "",
                code: 0,
                namespace: &[("check", B(false)), ("prose", L(None)), ("rest", L(Some(&["x", "y"])))],
                extra: None,
            },
            Seen {
                cli: &ANY,
                prog: "any_gate.py",
                known: false,
                argv: &["--prose", "a", "--check", "b"],
                stdout: "",
                stderr: "",
                code: 0,
                namespace: &[("check", B(true)), ("prose", L(Some(&["a"]))), ("rest", L(Some(&["b"])))],
                extra: None,
            },
            Seen {
                cli: &ANY,
                prog: "any_gate.py",
                known: false,
                argv: &["--prose=a"],
                stdout: "",
                stderr: "",
                code: 0,
                namespace: &[("check", B(false)), ("prose", L(Some(&["a"]))), ("rest", L(Some(&[])))],
                extra: None,
            },
        Seen {
            cli: &MANY,
            prog: "many_gate.py",
            known: false,
            argv: &["-h"],
            stdout: "usage: many_gate.py [-h] [--check OUTCOMES [OUTCOMES ...]] [--jobs JOBS]\n                    [--ratio RATIO] [--table TABLE]\n                    files [files ...]\n\nLine one.\n\n  indented   two\n\npositional arguments:\n  files\n\noptions:\n  -h, --help            show this help message and exit\n  --check OUTCOMES [OUTCOMES ...]\n                        judge outcomes files\n  --jobs JOBS           built at once, 1 by default\n  --ratio RATIO\n  --table TABLE\n",
            stderr: "",
            code: 0,
            namespace: &[],
            extra: None,
        },
        Seen {
            cli: &MANY,
            prog: "many_gate.py",
            known: false,
            argv: &["--check"],
            stdout: "",
            stderr: "usage: many_gate.py [-h] [--check OUTCOMES [OUTCOMES ...]] [--jobs JOBS]\n                    [--ratio RATIO] [--table TABLE]\n                    files [files ...]\nmany_gate.py: error: argument --check: expected at least one argument\n",
            code: 2,
            namespace: &[],
            extra: None,
        },
        Seen {
            cli: &MANY,
            prog: "many_gate.py",
            known: false,
            argv: &["--check", "a", "b", "x"],
            stdout: "",
            stderr: "usage: many_gate.py [-h] [--check OUTCOMES [OUTCOMES ...]] [--jobs JOBS]\n                    [--ratio RATIO] [--table TABLE]\n                    files [files ...]\nmany_gate.py: error: the following arguments are required: files\n",
            code: 2,
            namespace: &[],
            extra: None,
        },
        Seen {
            cli: &MANY,
            prog: "many_gate.py",
            known: false,
            argv: &["x", "--check", "a", "b"],
            stdout: "",
            stderr: "",
            code: 0,
            namespace: &[("check", L(Some(&["a", "b"]))), ("jobs", I(Some(1))), ("ratio", F(None)), ("table", S(Some("t.toml"))), ("files", L(Some(&["x"])))],
            extra: None,
        },
        Seen {
            cli: &MANY,
            prog: "many_gate.py",
            known: false,
            argv: &["--jobs", "x", "y"],
            stdout: "",
            stderr: "usage: many_gate.py [-h] [--check OUTCOMES [OUTCOMES ...]] [--jobs JOBS]\n                    [--ratio RATIO] [--table TABLE]\n                    files [files ...]\nmany_gate.py: error: argument --jobs: invalid int value: 'x'\n",
            code: 2,
            namespace: &[],
            extra: None,
        },
        Seen {
            cli: &MANY,
            prog: "many_gate.py",
            known: false,
            argv: &["--jobs=3", "y"],
            stdout: "",
            stderr: "",
            code: 0,
            namespace: &[("check", L(None)), ("jobs", I(Some(3))), ("ratio", F(None)), ("table", S(Some("t.toml"))), ("files", L(Some(&["y"])))],
            extra: None,
        },
        Seen {
            cli: &MANY,
            prog: "many_gate.py",
            known: false,
            argv: &["--ratio", "1e3", "y"],
            stdout: "",
            stderr: "",
            code: 0,
            namespace: &[("check", L(None)), ("jobs", I(Some(1))), ("ratio", F(Some(1000.0))), ("table", S(Some("t.toml"))), ("files", L(Some(&["y"])))],
            extra: None,
        },
        Seen {
            cli: &MANY,
            prog: "many_gate.py",
            known: false,
            argv: &["--ratio", "z", "y"],
            stdout: "",
            stderr: "usage: many_gate.py [-h] [--check OUTCOMES [OUTCOMES ...]] [--jobs JOBS]\n                    [--ratio RATIO] [--table TABLE]\n                    files [files ...]\nmany_gate.py: error: argument --ratio: invalid float value: 'z'\n",
            code: 2,
            namespace: &[],
            extra: None,
        },
        Seen {
            cli: &MANY,
            prog: "many_gate.py",
            known: false,
            argv: &["y", "--", "--z"],
            stdout: "",
            stderr: "",
            code: 0,
            namespace: &[("check", L(None)), ("jobs", I(Some(1))), ("ratio", F(None)), ("table", S(Some("t.toml"))), ("files", L(Some(&["y", "--z"])))],
            extra: None,
        },
        Seen {
            cli: &MANY,
            prog: "many_gate.py",
            known: false,
            argv: &[],
            stdout: "",
            stderr: "usage: many_gate.py [-h] [--check OUTCOMES [OUTCOMES ...]] [--jobs JOBS]\n                    [--ratio RATIO] [--table TABLE]\n                    files [files ...]\nmany_gate.py: error: the following arguments are required: files\n",
            code: 2,
            namespace: &[],
            extra: None,
        },
        Seen {
            cli: &MANY,
            prog: "many_gate.py",
            known: false,
            argv: &["--jobs", " 1_0 ", "--table", "u", "p", "q"],
            stdout: "",
            stderr: "",
            code: 0,
            namespace: &[("check", L(None)), ("jobs", I(Some(10))), ("ratio", F(None)), ("table", S(Some("u"))), ("files", L(Some(&["p", "q"])))],
            extra: None,
        },
        Seen {
            cli: &NOHELP,
            prog: "nohelp_gate.py",
            known: false,
            argv: &["-h"],
            stdout: "",
            stderr: "usage: nohelp_gate.py (--check | --probe) [--host HOST]\nnohelp_gate.py: error: one of the arguments --check --probe is required\n",
            code: 2,
            namespace: &[],
            extra: None,
        },
        Seen {
            cli: &NOHELP,
            prog: "nohelp_gate.py",
            known: false,
            argv: &["--check", "-h"],
            stdout: "",
            stderr: "usage: nohelp_gate.py (--check | --probe) [--host HOST]\nnohelp_gate.py: error: unrecognized arguments: -h\n",
            code: 2,
            namespace: &[],
            extra: None,
        },
        Seen {
            cli: &NOHELP,
            prog: "nohelp_gate.py",
            known: false,
            argv: &["--check"],
            stdout: "",
            stderr: "",
            code: 0,
            namespace: &[("check", B(true)), ("probe", B(false)), ("host", S(None))],
            extra: None,
        },
        Seen {
            cli: &NOHELP,
            prog: "nohelp_gate.py",
            known: false,
            argv: &["--pro", "--host", "h"],
            stdout: "",
            stderr: "",
            code: 0,
            namespace: &[("check", B(false)), ("probe", B(true)), ("host", S(Some("h")))],
            extra: None,
        },
        Seen {
            cli: &NOHELP,
            prog: "nohelp_gate.py",
            known: false,
            argv: &["--check", "--probe"],
            stdout: "",
            stderr: "usage: nohelp_gate.py (--check | --probe) [--host HOST]\nnohelp_gate.py: error: argument --probe: not allowed with argument --check\n",
            code: 2,
            namespace: &[],
            extra: None,
        },
        Seen {
            cli: &PLAIN,
            prog: "probe_gate.py",
            known: true,
            argv: &["--check", "--bogus", "x"],
            stdout: "",
            stderr: "",
            code: 0,
            namespace: &[("check", B(true)), ("selftest", B(false)), ("list", S(None))],
            extra: Some(&["--bogus", "x"]),
        },
        Seen {
            cli: &PLAIN,
            prog: "probe_gate.py",
            known: true,
            argv: &["--check"],
            stdout: "",
            stderr: "",
            code: 0,
            namespace: &[("check", B(true)), ("selftest", B(false)), ("list", S(None))],
            extra: Some(&[]),
        },
        Seen {
            cli: &PLAIN,
            prog: "probe_gate.py",
            known: true,
            argv: &["--c=1"],
            stdout: "",
            stderr: "usage: probe_gate.py [-h] [--check] [--selftest] [--list [LIMIT]]\nprobe_gate.py: error: argument --check: ignored explicit argument '1'\n",
            code: 2,
            namespace: &[],
            extra: None,
        },
        ];
        for case in &seen {
            let argv: Vec<String> = case.argv.iter().map(|a| a.to_string()).collect();
            let got = if case.known {
                case.cli
                    .parse_known_at(case.prog, &argv, 78)
                    .map(|(args, extra)| (args, Some(extra)))
            } else {
                case.cli
                    .parse_at(case.prog, &argv, 78)
                    .map(|args| (args, None))
            };
            match got {
                Ok((args, extra)) => {
                    assert_eq!(
                        (case.stdout, case.stderr, case.code),
                        ("", "", 0),
                        "{argv:?}"
                    );
                    let want_extra = case
                        .extra
                        .map(|e| e.iter().map(|a| a.to_string()).collect());
                    assert_eq!(extra, want_extra, "{argv:?}");
                    for (dest, want) in case.namespace {
                        match want {
                            B(on) => assert_eq!(args.flag(dest), *on, "{argv:?} {dest}"),
                            S(text) => assert_eq!(args.value(dest), *text, "{argv:?} {dest}"),
                            L(list) => {
                                let got = args.values(dest).map(|v| v.to_vec());
                                let want = list.map(|l| l.iter().map(|a| a.to_string()).collect());
                                assert_eq!(got, want, "{argv:?} {dest}");
                            }
                            I(n) => assert_eq!(args.int(dest), *n, "{argv:?} {dest}"),
                            F(x) => assert_eq!(args.float(dest), *x, "{argv:?} {dest}"),
                        }
                    }
                }
                Err(stop) => {
                    assert_eq!(stop.stdout, case.stdout, "{argv:?}");
                    assert_eq!(stop.stderr, case.stderr, "{argv:?}");
                    assert_eq!(stop.code, case.code, "{argv:?}");
                    assert!(
                        case.namespace.is_empty(),
                        "{argv:?} stopped, where CPython parsed it"
                    );
                }
            }
        }
    }
}
