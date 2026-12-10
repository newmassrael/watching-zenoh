// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The members of a zenoh document a pico config takes, beside its `zext` member: each to the
//! numbered key of zenoh-pico's config that spells the same setting (`config.h.in`), read by the
//! walker of `zext_config_apply_document` and `zext_config_apply_file` (`crate::config_policy`)
//! with no tree kept (`docs/design/pico-config-file.md`).
//!
//! One table, [`TOP`] and the objects below it, holds every name the reader walks: a member mapped
//! to a key, with the form of its value; a member zenoh has and a pico session has no counterpart
//! of, stepped over; and a member stated only by `null` (or the one text that states nothing),
//! refused otherwise because a session would open on something else than it states. A name the
//! table does not hold is refused, as zenoh's `Config` refuses one (`#[serde(deny_unknown_fields)]`,
//! zenoh-config 1.10.2 `src/lib.rs`), and so is a member stated twice.
//!
//! zenoh's mode-dependent form, an object of `router`, `peer` and `client`, is read where zenoh
//! takes it: the value of the session's mode is written, the document's `mode`, else the mode the
//! config holds, else `client`, pico's default.
//!
//! A list of locators is kept where it starts in the document and read again where its values
//! are written, one value a locator, so nothing of it is copied and its length is the config's to
//! bound: `connect/endpoints` writes each to the key zenoh-pico's insert pushes, which the open
//! dials every one of, and `listen/endpoints` one, the one the config holds; in a build with
//! `session-groups` the groups it names beside that one are joined beside it
//! (`Written::listened_beside`).

use wz_session_core::json5::number_as_u64;
use wz_session_core::json5_lex::{Json5Keyword, Json5Str, Lexer};

use crate::config::{
    ValueText, Z_CONFIG_CONNECT_KEY, Z_CONFIG_LISTEN_KEY, Z_CONFIG_MODE_DEFAULT, Z_CONFIG_MODE_KEY,
};
use crate::config_policy::{after_member, next_member, open_object, Refused};
use crate::result::{ZResult, Z_ERR_CONFIG_INVALID_VALUE};

/// pico `Z_CONFIG_MULTICAST_SCOUTING_KEY` (`config.h.in`): whether the open scouts for a peer.
const MULTICAST_SCOUTING_KEY: u8 = 0x45;
/// pico `Z_CONFIG_MULTICAST_LOCATOR_KEY`: the scouting group, a `udp/` locator.
const MULTICAST_LOCATOR_KEY: u8 = 0x46;
/// pico `Z_CONFIG_SCOUTING_TIMEOUT_KEY`: the scout's budget in milliseconds.
const SCOUTING_TIMEOUT_KEY: u8 = 0x47;
/// pico `Z_CONFIG_ADD_TIMESTAMP_KEY`: whether a sent sample is stamped.
const ADD_TIMESTAMP_KEY: u8 = 0x4A;
/// pico `Z_CONFIG_CONNECT_TIMEOUT_KEY`: how long the open dials, in milliseconds.
const CONNECT_TIMEOUT_KEY: u8 = 0x57;
/// pico `Z_CONFIG_CONNECT_EXIT_ON_FAILURE_KEY`.
const CONNECT_EXIT_ON_FAILURE_KEY: u8 = 0x58;
/// pico `Z_CONFIG_LISTEN_TIMEOUT_KEY`.
const LISTEN_TIMEOUT_KEY: u8 = 0x59;
/// pico `Z_CONFIG_LISTEN_EXIT_ON_FAILURE_KEY`.
const LISTEN_EXIT_ON_FAILURE_KEY: u8 = 0x5A;

/// The members of zenoh's mode-dependent form, in the order a resolved row keeps them.
const MODES: [&str; 3] = ["router", "peer", "client"];

/// One name of an object the reader walks, and what it does with the member's value.
#[derive(Clone, Copy)]
struct Member {
    name: &'static str,
    node: Node,
}

/// What the reader does with a member's value.
#[derive(Clone, Copy)]
enum Node {
    /// An object whose names are these.
    Object(&'static [Member]),
    /// A value written to a pico key; with `per_mode`, zenoh's mode-dependent form is read too.
    Key { key: u8, form: Form, per_mode: bool },
    /// A value that states nothing: `null`, or the one text named. Any other is refused.
    Unset(Option<&'static str>),
    /// zenoh's, which a pico session has no counterpart of: stepped over.
    Over,
}

/// The form of a mapped value and how it is written.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Form {
    /// `client` or `peer`; pico has no router role.
    Mode,
    /// An array of locators.
    Endpoints,
    /// A whole number an `int32_t` holds, as pico reads the timeouts, written in decimal.
    Int32,
    /// A whole number of milliseconds, written in decimal.
    Millis,
    /// `true` or `false`.
    Bool,
    /// `<ip>:<port>`, written as the `udp/` locator pico's key holds.
    GroupAddress,
}

const fn member(name: &'static str, node: Node) -> Member {
    Member { name, node }
}

const fn key(key: u8, form: Form, per_mode: bool) -> Node {
    Node::Key {
        key,
        form,
        per_mode,
    }
}

/// The names of the document's object.
const TOP: &[Member] = &[
    member("id", Node::Unset(None)),
    member("metadata", Node::Over),
    member("mode", key(Z_CONFIG_MODE_KEY, Form::Mode, false)),
    member("region_name", Node::Over),
    member("gateway", Node::Over),
    member("connect", Node::Object(CONNECT)),
    member("listen", Node::Object(LISTEN)),
    member("open", Node::Over),
    member("scouting", Node::Object(SCOUTING)),
    member("timestamping", Node::Object(TIMESTAMPING)),
    member("queries_default_timeout", Node::Over),
    member("routing", Node::Over),
    member("aggregation", Node::Over),
    member("qos", Node::Over),
    member("transport", Node::Over),
    member("adminspace", Node::Over),
    member("namespace", Node::Unset(None)),
    member("downsampling", Node::Over),
    member("access_control", Node::Over),
    member("low_pass_filter", Node::Over),
    member("stats", Node::Over),
    member("plugins_loading", Node::Over),
    member("plugins", Node::Over),
];

const CONNECT: &[Member] = &[
    member("timeout_ms", key(CONNECT_TIMEOUT_KEY, Form::Int32, true)),
    member(
        "endpoints",
        key(Z_CONFIG_CONNECT_KEY, Form::Endpoints, true),
    ),
    member(
        "exit_on_failure",
        key(CONNECT_EXIT_ON_FAILURE_KEY, Form::Bool, true),
    ),
    member("retry", Node::Over),
];

const LISTEN: &[Member] = &[
    member("timeout_ms", key(LISTEN_TIMEOUT_KEY, Form::Int32, true)),
    member("endpoints", key(Z_CONFIG_LISTEN_KEY, Form::Endpoints, true)),
    member(
        "exit_on_failure",
        key(LISTEN_EXIT_ON_FAILURE_KEY, Form::Bool, true),
    ),
    member("retry", Node::Over),
];

const SCOUTING: &[Member] = &[
    member("timeout", key(SCOUTING_TIMEOUT_KEY, Form::Millis, false)),
    member("delay", Node::Over),
    member("multicast", Node::Object(MULTICAST)),
    member("gossip", Node::Over),
];

const MULTICAST: &[Member] = &[
    member("enabled", key(MULTICAST_SCOUTING_KEY, Form::Bool, false)),
    member(
        "address",
        key(MULTICAST_LOCATOR_KEY, Form::GroupAddress, false),
    ),
    // The scouting group's locator takes no interface part here, so only zenoh's own choice is
    // taken.
    member("interface", Node::Unset(Some("auto"))),
    member("ttl", Node::Over),
    member("autoconnect", Node::Over),
    member("autoconnect_strategy", Node::Over),
    member("listen", Node::Over),
];

const TIMESTAMPING: &[Member] = &[
    member("enabled", key(ADD_TIMESTAMP_KEY, Form::Bool, true)),
    member("drop_future_timestamp", Node::Over),
];

/// The keys the table writes, each once: the rows a document's keys are kept in.
const KEYS: usize = keys_below(TOP);

/// The lists of locators a document may state: one a member of that form, three where zenoh's
/// mode-dependent form states one for each mode.
const LISTS: usize = lists_below(TOP);

/// The lists of locators stated below `members`.
const fn lists_below(members: &[Member]) -> usize {
    let Some((first, rest)) = members.split_first() else {
        return 0;
    };
    let here = match first.node {
        Node::Object(inner) => lists_below(inner),
        Node::Key {
            form: Form::Endpoints,
            per_mode,
            ..
        } => {
            if per_mode {
                MODES.len()
            } else {
                1
            }
        }
        Node::Key { .. } | Node::Unset(_) | Node::Over => 0,
    };
    here.saturating_add(lists_below(rest))
}

/// The keys written below `members`.
const fn keys_below(members: &[Member]) -> usize {
    let Some((first, rest)) = members.split_first() else {
        return 0;
    };
    let here = match first.node {
        Node::Object(inner) => keys_below(inner),
        Node::Key { .. } => 1,
        Node::Unset(_) | Node::Over => 0,
    };
    here.saturating_add(keys_below(rest))
}

/// A value read for a key, kept as the document's text so nothing is copied before it is written.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Value<'t> {
    /// `null`, an empty list, or a mode-dependent object without the session's mode.
    Nothing,
    Literal(&'static str),
    Number(i64),
    /// The address of a scouting group, written behind `udp/`.
    Group(Json5Str<'t>),
    /// A list of locators, by its place among the document's lists, and how many it names.
    Endpoints {
        list: usize,
        count: usize,
    },
    /// One locator of a list, as written.
    Locator(Json5Str<'t>),
}

impl ValueText for Value<'_> {
    fn write_text(&self, out: &mut dyn core::fmt::Write) -> core::fmt::Result {
        match *self {
            Value::Nothing => Ok(()),
            Value::Literal(text) => out.write_str(text),
            Value::Number(number) => write!(out, "{number}"),
            Value::Group(address) => {
                out.write_str("udp/")?;
                address.decode_into(out).map_err(|_| core::fmt::Error)
            }
            Value::Locator(locator) => locator.decode_into(out).map_err(|_| core::fmt::Error),
            // A list is written as its locators ([`Written::values`]), never whole.
            Value::Endpoints { .. } => Err(core::fmt::Error),
        }
    }
}

/// A key's value as the document states it: one, or one for each mode (`MODES`' order).
#[derive(Clone, Copy)]
enum Stated<'t> {
    One(Value<'t>),
    PerMode([Value<'t>; 3]),
}

/// What a document's members other than `zext` state, as rows of keys and the document's text:
/// the walker fills them, and [`Self::written`] resolves them for the config.
pub(crate) struct DocumentKeys<'t> {
    rows: [(u8, Stated<'t>); KEYS],
    len: usize,
    /// The names of the document's object read so far, by their place in [`TOP`].
    top_seen: u64,
    lists: Lists<'t>,
}

/// The lists of locators a document states, each kept as a lexer past its `[`, so a list is read
/// again where it is written and nothing of it is copied.
struct Lists<'t> {
    at: [Option<Lexer<'t>>; LISTS],
    len: usize,
}

impl<'t> Lists<'t> {
    /// Keeps `list`, and its place among the lists.
    fn keep(&mut self, list: Lexer<'t>) -> Result<usize, Refused> {
        let at = self.len;
        *self.at.get_mut(at).ok_or(Refused)? = Some(list);
        self.len = at.saturating_add(1);
        Ok(at)
    }
}

/// The locators of a list the reader read already, read again from its first.
#[derive(Clone)]
struct Locators<'t>(Option<Lexer<'t>>);

impl<'t> Iterator for Locators<'t> {
    type Item = Value<'t>;

    fn next(&mut self) -> Option<Value<'t>> {
        let lex = self.0.as_mut()?;
        let locator = next_locator(lex).ok().flatten();
        if locator.is_none() {
            self.0 = None;
        }
        locator.map(Value::Locator)
    }
}

/// The values a document writes to a config's keys, resolved for the session's mode.
pub(crate) struct Written<'k, 't> {
    rows: [(u8, Value<'t>); KEYS],
    len: usize,
    lists: &'k Lists<'t>,
    /// The listen list of more than one locator, by its place among the lists, and the place in
    /// it of the one the listen key takes: its other locators are groups joined beside the key's.
    #[cfg(feature = "session-groups")]
    beside: Option<(usize, usize)>,
}

impl<'t> Written<'_, 't> {
    /// The values to write, key by key, as the config's write of several keys takes them: a list
    /// of locators as one value a locator, in the order the list names them.
    pub(crate) fn values(&self) -> impl Iterator<Item = (u8, Value<'t>)> + Clone + '_ {
        let rows = self.rows.get(..self.len).unwrap_or_default();
        let lists: &Lists<'t> = self.lists;
        rows.iter().flat_map(move |&(key, value)| {
            let list = match value {
                Value::Endpoints { list, .. } => lists.at.get(list).cloned().flatten(),
                _ => None,
            };
            let one = list.is_none().then_some(value);
            one.into_iter()
                .chain(Locators(list))
                .map(move |value| (key, value))
        })
    }

    /// The group locators of the listen list beside the one the listen key takes, in the list's
    /// order: none when the list names one locator or none.
    #[cfg(feature = "session-groups")]
    pub(crate) fn listened_beside(&self) -> impl Iterator<Item = Json5Str<'t>> + '_ {
        let (list, kept) = self.beside.unzip();
        let list = list.and_then(|list| self.lists.at.get(list).cloned().flatten());
        Locators(list)
            .enumerate()
            .filter(move |(at, _)| Some(*at) != kept)
            .filter_map(|(_, value)| match value {
                Value::Locator(locator) => Some(locator),
                _ => None,
            })
    }
}

impl<'t> DocumentKeys<'t> {
    /// Rows that state nothing.
    pub(crate) fn new() -> Self {
        Self {
            rows: [(0, Stated::One(Value::Nothing)); KEYS],
            len: 0,
            top_seen: 0,
            lists: Lists {
                at: core::array::from_fn(|_| None),
                len: 0,
            },
        }
    }

    /// The member `name` of the document's object, whose value is next and may nest `depth`
    /// deep: read, stepped over, or refused for a name zenoh's config does not have or one read
    /// already.
    pub(crate) fn read_top(
        &mut self,
        name: Json5Str<'t>,
        lex: &mut Lexer<'t>,
        depth: usize,
    ) -> Result<(), Refused> {
        let (at, member) = find(TOP, name)?;
        mark(&mut self.top_seen, at)?;
        self.read_node(member.node, lex, depth)
    }

    fn read_node(&mut self, node: Node, lex: &mut Lexer<'t>, depth: usize) -> Result<(), Refused> {
        match node {
            Node::Over => Ok(lex.skip_value(depth)?),
            Node::Unset(states_nothing) => {
                if at_keyword(lex) {
                    return match lex.keyword()? {
                        Json5Keyword::Null => Ok(()),
                        Json5Keyword::True | Json5Keyword::False => Err(Refused),
                    };
                }
                match states_nothing {
                    Some(text) if lex.at_string() && lex.string()?.eq_str(text) => Ok(()),
                    _ => Err(Refused),
                }
            }
            Node::Object(members) => {
                let inner = depth.checked_sub(1).ok_or(Refused)?;
                open_object(lex)?;
                let mut seen = 0u64;
                while let Some(name) = next_member(lex)? {
                    let (at, member) = find(members, name)?;
                    mark(&mut seen, at)?;
                    self.read_node(member.node, lex, inner)?;
                    after_member(lex)?;
                }
                Ok(())
            }
            Node::Key {
                key,
                form,
                per_mode,
            } => {
                let stated = read_stated(form, per_mode, lex, depth, &mut self.lists)?;
                let row = self.rows.get_mut(self.len).ok_or(Refused)?;
                *row = (key, stated);
                self.len = self.len.saturating_add(1);
                Ok(())
            }
        }
    }

    /// The rows read.
    fn read(&self) -> &[(u8, Stated<'t>)] {
        self.rows.get(..self.len).unwrap_or_default()
    }

    /// The place in listen list `list` of the locator the listen key takes, and the locator: its
    /// one unicast locator, else its first group (`crate::session::is_group_endpoint`). A list of
    /// two unicast locators is refused, as the key holds one.
    #[cfg(feature = "session-groups")]
    fn listen_kept(&self, list: usize) -> Result<(usize, Json5Str<'t>), ZResult> {
        let mut first_group = None;
        let mut unicast = None;
        let list = self.lists.at.get(list).cloned().flatten();
        for (at, value) in Locators(list).enumerate() {
            let Value::Locator(locator) = value else {
                continue;
            };
            let mut text = alloc::string::String::new();
            locator
                .decode_into(&mut text)
                .map_err(|_| Z_ERR_CONFIG_INVALID_VALUE)?;
            if crate::session::is_group_endpoint(&text) {
                first_group = first_group.or(Some((at, locator)));
            } else if unicast.replace((at, locator)).is_some() {
                return Err(Z_ERR_CONFIG_INVALID_VALUE);
            }
        }
        unicast.or(first_group).ok_or(Z_ERR_CONFIG_INVALID_VALUE)
    }

    /// The values the rows write, each for the session's mode: the document's `mode`, else
    /// `held_mode`, the mode the config holds, else `client`. A list of more than one locator for
    /// that mode is refused with `Z_ERR_CONFIG_INVALID_VALUE` but under [`Z_CONFIG_CONNECT_KEY`],
    /// the one key zenoh-pico's insert pushes: the config holds one value of every other key. In a
    /// build with `session-groups`, the listen list may name several groups beside at most one
    /// unicast locator: the key takes the unicast one, else the first group, and the other groups
    /// are joined beside it ([`Written::listened_beside`]), as zenoh opens a transport for each
    /// multicast listen endpoint.
    pub(crate) fn written(&self, held_mode: Option<&str>) -> Result<Written<'_, 't>, ZResult> {
        let stated_mode = self.read().iter().find_map(|(key, stated)| match stated {
            Stated::One(Value::Literal(mode)) if *key == Z_CONFIG_MODE_KEY => Some(*mode),
            _ => None,
        });
        let mode = stated_mode.or(held_mode).unwrap_or(Z_CONFIG_MODE_DEFAULT);
        let at = MODES.iter().position(|known| *known == mode);
        let mut written = Written {
            rows: [(0, Value::Nothing); KEYS],
            len: 0,
            lists: &self.lists,
            #[cfg(feature = "session-groups")]
            beside: None,
        };
        for &(key, stated) in self.read() {
            let value = match stated {
                Stated::One(value) => value,
                Stated::PerMode(values) => at
                    .and_then(|at| values.get(at))
                    .copied()
                    .unwrap_or(Value::Nothing),
            };
            let value = match value {
                Value::Nothing => continue,
                #[cfg(feature = "session-groups")]
                Value::Endpoints { list, count } if count > 1 && key == Z_CONFIG_LISTEN_KEY => {
                    let (kept, locator) = self.listen_kept(list)?;
                    written.beside = Some((list, kept));
                    Value::Locator(locator)
                }
                Value::Endpoints { count, .. } if count > 1 && key != Z_CONFIG_CONNECT_KEY => {
                    return Err(Z_ERR_CONFIG_INVALID_VALUE)
                }
                value => value,
            };
            let row = written
                .rows
                .get_mut(written.len)
                .ok_or(Z_ERR_CONFIG_INVALID_VALUE)?;
            *row = (key, value);
            written.len = written.len.saturating_add(1);
        }
        Ok(written)
    }
}

/// The member of `members` named `name` and its place, or `Refused` for a name zenoh does not
/// have there.
fn find(
    members: &'static [Member],
    name: Json5Str<'_>,
) -> Result<(usize, &'static Member), Refused> {
    members
        .iter()
        .enumerate()
        .find(|(_, member)| name.eq_str(member.name))
        .ok_or(Refused)
}

/// The name at `at` of an object is read; a second reading is refused, as zenoh refuses a field
/// stated twice.
fn mark(seen: &mut u64, at: usize) -> Result<(), Refused> {
    let bit = u32::try_from(at)
        .ok()
        .and_then(|at| 1u64.checked_shl(at))
        .ok_or(Refused)?;
    if *seen & bit != 0 {
        return Err(Refused);
    }
    *seen |= bit;
    Ok(())
}

/// Whether the next value is a keyword: `true`, `false` or `null`.
fn at_keyword(lex: &Lexer<'_>) -> bool {
    !lex.at_string() && !lex.at_number() && matches!(lex.peek(), Some(b't' | b'f' | b'n'))
}

/// A key's value of `form`, in zenoh's mode-dependent form too where `per_mode` admits it.
fn read_stated<'t>(
    form: Form,
    per_mode: bool,
    lex: &mut Lexer<'t>,
    depth: usize,
    lists: &mut Lists<'t>,
) -> Result<Stated<'t>, Refused> {
    if !per_mode || lex.peek() != Some(b'{') {
        return Ok(Stated::One(read_value(form, lex, depth, lists)?));
    }
    let inner = depth.checked_sub(1).ok_or(Refused)?;
    open_object(lex)?;
    let mut values = [Value::Nothing; 3];
    let mut seen = 0u64;
    while let Some(name) = next_member(lex)? {
        let at = MODES
            .iter()
            .position(|mode| name.eq_str(mode))
            .ok_or(Refused)?;
        mark(&mut seen, at)?;
        let slot = values.get_mut(at).ok_or(Refused)?;
        *slot = read_value(form, lex, inner, lists)?;
        after_member(lex)?;
    }
    Ok(Stated::PerMode(values))
}

/// One value of `form`; `null` states nothing.
fn read_value<'t>(
    form: Form,
    lex: &mut Lexer<'t>,
    depth: usize,
    lists: &mut Lists<'t>,
) -> Result<Value<'t>, Refused> {
    if at_keyword(lex) {
        return match (lex.keyword()?, form) {
            (Json5Keyword::Null, _) => Ok(Value::Nothing),
            (Json5Keyword::True, Form::Bool) => Ok(Value::Literal("true")),
            (Json5Keyword::False, Form::Bool) => Ok(Value::Literal("false")),
            _ => Err(Refused),
        };
    }
    match form {
        Form::Mode if lex.at_string() => {
            let mode = lex.string()?;
            ["client", "peer"]
                .into_iter()
                .find(|known| mode.eq_str(known))
                .map(Value::Literal)
                .ok_or(Refused)
        }
        Form::Endpoints if depth > 0 && lex.peek() == Some(b'[') => read_endpoints(lex, lists),
        Form::Int32 if lex.at_number() => {
            let number = signed_of(lex.number()?).ok_or(Refused)?;
            i32::try_from(number).map_err(|_| Refused)?;
            Ok(Value::Number(number))
        }
        Form::Millis if lex.at_number() => number_as_u64(lex.number()?)
            .and_then(|number| i64::try_from(number).ok())
            .map(Value::Number)
            .ok_or(Refused),
        Form::GroupAddress if lex.at_string() => Ok(Value::Group(lex.string()?)),
        _ => Err(Refused),
    }
}

/// An array of locators, each a string: kept among `lists` where it starts, and how many it
/// names. A list of none states nothing.
fn read_endpoints<'t>(lex: &mut Lexer<'t>, lists: &mut Lists<'t>) -> Result<Value<'t>, Refused> {
    lex.consume(b'[', "[ opening a list of locators")?;
    let from = lex.clone();
    let mut count = 0usize;
    while next_locator(lex)?.is_some() {
        count = count.saturating_add(1);
    }
    if count == 0 {
        return Ok(Value::Nothing);
    }
    let list = lists.keep(from)?;
    Ok(Value::Endpoints { list, count })
}

/// The next locator of a list whose `[` is read, past the `,` after it, or `None` past its `]`.
fn next_locator<'t>(lex: &mut Lexer<'t>) -> Result<Option<Json5Str<'t>>, Refused> {
    lex.skip_trivia()?;
    if lex.peek() == Some(b']') {
        lex.bump();
        return Ok(None);
    }
    if !lex.at_string() {
        return Err(Refused);
    }
    let locator = lex.string()?;
    lex.skip_trivia()?;
    match lex.peek() {
        Some(b',') => lex.bump(),
        Some(b']') => {}
        _ => return Err(Refused),
    }
    Ok(Some(locator))
}

/// A whole number's text as an `i64`, its sign read before the digits `number_as_u64` reads.
fn signed_of(text: &str) -> Option<i64> {
    match text.strip_prefix('-') {
        Some(magnitude) => i64::try_from(number_as_u64(magnitude)?).ok()?.checked_neg(),
        None => i64::try_from(number_as_u64(text)?).ok(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every object the reader walks.
    #[cfg(feature = "link-tcp")]
    fn objects() -> [(&'static str, &'static [Member]); 6] {
        [
            ("", TOP),
            ("connect", CONNECT),
            ("listen", LISTEN),
            ("scouting", SCOUTING),
            ("scouting/multicast", MULTICAST),
            ("timestamping", TIMESTAMPING),
        ]
    }

    /// Each object holds each name once and fewer names than the mask that marks them read has
    /// bits, and each key is written by one member: a second member writing one key would read as
    /// one value stated twice. Turned red by a row added twice, or a table past 64 names.
    #[test]
    #[cfg(feature = "link-tcp")]
    fn the_table_names_each_member_and_each_key_once() {
        let mut keys = Vec::new();
        for (path, members) in objects() {
            assert!(members.len() <= 64, "{path}");
            for (at, member) in members.iter().enumerate() {
                assert!(
                    !members[..at].iter().any(|other| other.name == member.name),
                    "{path}/{}",
                    member.name
                );
                if let Node::Key { key, .. } = member.node {
                    assert!(!keys.contains(&key), "{path}/{}", member.name);
                    keys.push(key);
                }
            }
        }
        assert_eq!(keys.len(), KEYS);
    }

    /// The keys the table writes are pico's own numbers, and none is the limits key, whose value a
    /// door judges. Turned red by a key number moved.
    #[test]
    #[cfg(feature = "link-tcp")]
    fn the_keys_are_picos_own() {
        assert_eq!(
            [
                Z_CONFIG_MODE_KEY,
                Z_CONFIG_CONNECT_KEY,
                Z_CONFIG_LISTEN_KEY,
                MULTICAST_SCOUTING_KEY,
                MULTICAST_LOCATOR_KEY,
                SCOUTING_TIMEOUT_KEY,
                ADD_TIMESTAMP_KEY,
                CONNECT_TIMEOUT_KEY,
                CONNECT_EXIT_ON_FAILURE_KEY,
                LISTEN_TIMEOUT_KEY,
                LISTEN_EXIT_ON_FAILURE_KEY,
            ],
            [0x40, 0x41, 0x42, 0x45, 0x46, 0x47, 0x4A, 0x57, 0x58, 0x59, 0x5A]
        );
        #[cfg(feature = "scout")]
        assert_eq!(
            (MULTICAST_LOCATOR_KEY, SCOUTING_TIMEOUT_KEY),
            (
                crate::scout::Z_CONFIG_MULTICAST_LOCATOR_KEY,
                crate::scout::Z_CONFIG_SCOUTING_TIMEOUT_KEY
            )
        );
        for (path, members) in objects() {
            for member in members {
                if let Node::Key { key, .. } = member.node {
                    assert_ne!(
                        key,
                        crate::config_limits::ZEXT_CONFIG_LIMITS_KEY,
                        "{path}/{}",
                        member.name
                    );
                }
            }
        }
    }

    /// A whole number's text reads with its sign, and a number past an `i64` reads as none.
    #[test]
    fn a_signed_number_reads_with_its_sign() {
        assert_eq!(signed_of("-1"), Some(-1));
        assert_eq!(signed_of("0"), Some(0));
        assert_eq!(signed_of("+7"), Some(7));
        assert_eq!(signed_of("0x10"), Some(16));
        assert_eq!(signed_of("-9223372036854775808"), None);
        assert_eq!(signed_of("1.5"), None);
    }
}
