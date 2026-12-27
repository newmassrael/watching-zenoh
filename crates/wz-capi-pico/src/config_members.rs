// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The members of a zenoh document a pico config takes: each of zenoh's to the numbered key of
//! zenoh-pico's config that spells the same setting (`config.h.in`), read by the walker of
//! `zext_config_apply_document` and `zext_config_apply_file` (`crate::config_policy`) with no tree
//! kept (`docs/design/pico-config-file.md`).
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
//! The same table holds the members of `zext`, wz's own, and `scouting/gossip`, which no key of
//! zenoh-pico's spells: each is read into the rows of the document by its form
//! ([`ReadsRows`], `crate::config_policy`'s reader of each), so one walk reads the whole document,
//! a member stated twice and a name the table does not hold refused alike wherever they lie. A
//! runtime's document is walked for its `zext` member alone, every other member a session's and
//! stepped over.
//!
//! A list of locators is kept where it starts in the document and read again where its values
//! are written, one value a locator, so nothing of it is copied and its length is the config's to
//! bound: `connect/endpoints` writes each to the key zenoh-pico's insert pushes, which the open
//! dials every one of, and `listen/endpoints` one, the one the config holds; in a build with
//! `session-groups` the groups it names beside that one are joined beside it
//! (`Written::listened_beside`).

use wz_session_core::bounded::{BoundedVec, Static};
use wz_session_core::caps;
use wz_session_core::json5::number_as_u64;
use wz_session_core::json5_lex::{Json5Keyword, Json5Str, Lexer, TextRoom};
#[cfg(feature = "listen-set")]
use wz_session_core::json5_rows::{after_element, next_element, open_list};
use wz_session_core::json5_rows::{after_member, open_object, read_whole, Refused};
#[cfg(feature = "listen-set")]
use wz_session_core::limits::SessionLimits;
#[cfg(feature = "listen-set")]
use wz_session_core::listen_shares::{ListenShare, ListenShares};
use wz_session_core::policy_document::EXT_MEMBER;
use wz_session_core::WhatAmI;

use crate::config::{
    ValueText, Z_CONFIG_CONNECT_KEY, Z_CONFIG_LISTEN_KEY, Z_CONFIG_MODE_DEFAULT, Z_CONFIG_MODE_KEY,
};
use crate::result::{ZResult, Z_ERR_CONFIG_INVALID_VALUE};

use crate::config::{MULTICAST_LOCATOR_KEY, MULTICAST_SCOUTING_KEY, SCOUTING_TIMEOUT_KEY};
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

/// One name of an object the reader walks, and what it does with the member's value, as the
/// table is written: read while the build is compiled, which places it as [`TABLE`].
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
    /// A value read into the document's rows by its form ([`ReadsRows`]).
    Rows(RowsForm),
    /// An object of members read into the rows, or `null`, which states nothing as the zenoh-c
    /// ABI's reader of the same document takes it: `zext`.
    RowsObject(&'static [Member]),
    /// `zext/listen-entries`: the listener entries of the listen list, kept as the document's
    /// text beside its keys and resolved with the listen list they name
    /// ([`DocumentKeys::listen_set`]).
    #[cfg(feature = "listen-set")]
    ListenEntries,
}

/// A member read into the rows of the document, which no key of a config holds: what each form
/// is, and what it refuses, is `crate::config_policy`'s reader's.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum RowsForm {
    /// `zext/version`.
    Version,
    /// `zext/transport`.
    Transport,
    /// `zext/profile`.
    Profile,
    /// `zext/policies`.
    Policies,
    /// `zext/limits`.
    Limits,
    /// `zext/key-ids`.
    #[cfg(feature = "key-wire-forms")]
    KeyIds,
    /// `zext/owned-address`.
    OwnedAddress,
    /// `zext/link-sets`.
    #[cfg(feature = "entity-link-table")]
    LinkSets,
    /// `zext/groups`.
    #[cfg(feature = "session-groups")]
    Groups,
    /// `zext/e2e`.
    #[cfg(feature = "config-e2e")]
    E2e,
    /// `scouting/gossip`.
    #[cfg(feature = "gossip")]
    Gossip,
}

/// The reader of the members a document's walk reads into its rows (`crate::config_policy`),
/// each at the depth its place in the document leaves it.
pub(crate) trait ReadsRows<'t> {
    /// The value of a member of `form`, next in `lex`.
    fn read_rows(&mut self, form: RowsForm, lex: &mut Lexer<'t>) -> Result<(), Refused>;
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

/// `scouting/gossip`, read where a peer gossips, and zenoh's otherwise.
#[cfg(feature = "gossip")]
const GOSSIP: Node = Node::Rows(RowsForm::Gossip);
#[cfg(not(feature = "gossip"))]
const GOSSIP: Node = Node::Over;

/// The names of the `zext` member, wz's own. A member of a capability the build leaves out is
/// not among them, so it is refused by its name as any name the table does not hold.
const ZEXT: &[Member] = &[
    member("version", Node::Rows(RowsForm::Version)),
    member("transport", Node::Rows(RowsForm::Transport)),
    member("profile", Node::Rows(RowsForm::Profile)),
    member("policies", Node::Rows(RowsForm::Policies)),
    member("limits", Node::Rows(RowsForm::Limits)),
    #[cfg(feature = "key-wire-forms")]
    member("key-ids", Node::Rows(RowsForm::KeyIds)),
    member("owned-address", Node::Rows(RowsForm::OwnedAddress)),
    #[cfg(feature = "entity-link-table")]
    member("link-sets", Node::Rows(RowsForm::LinkSets)),
    #[cfg(feature = "session-groups")]
    member("groups", Node::Rows(RowsForm::Groups)),
    #[cfg(feature = "config-e2e")]
    member("e2e", Node::Rows(RowsForm::E2e)),
    #[cfg(feature = "listen-set")]
    member("listen-entries", Node::ListenEntries),
];

/// The names of the document's object.
const TOP: &[Member] = &[
    member(EXT_MEMBER, Node::RowsObject(ZEXT)),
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
    member("gossip", GOSSIP),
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

/// The keys written below `members`.
const fn keys_below(members: &[Member]) -> usize {
    let Some((first, rest)) = members.split_first() else {
        return 0;
    };
    let here = match first.node {
        Node::Object(inner) => keys_below(inner),
        Node::Key { .. } => 1,
        Node::Unset(_) | Node::Over | Node::Rows(_) | Node::RowsObject(_) => 0,
        #[cfg(feature = "listen-set")]
        Node::ListenEntries => 0,
    };
    here.saturating_add(keys_below(rest))
}

/// A name of [`TABLE`]: where its bytes start in the table's text, and how many.
#[derive(Clone, Copy)]
struct Name {
    at: u16,
    len: u8,
}

/// The members of one object of [`TABLE`]: the place of the first, and how many.
#[derive(Clone, Copy)]
struct Members {
    at: u8,
    len: u8,
}

/// What the reader does with a member's value, as its [`Node`] says, an object's members and the
/// one text of an unset member named by their places in [`TABLE`].
#[derive(Clone, Copy)]
enum Read {
    Object(Members),
    Key {
        key: u8,
        form: Form,
        per_mode: bool,
    },
    Unset(Option<Name>),
    Over,
    Rows(RowsForm),
    RowsObject(Members),
    #[cfg(feature = "listen-set")]
    ListenEntries,
}

/// A member of [`TABLE`].
#[derive(Clone, Copy)]
struct Placed {
    name: Name,
    read: Read,
}

/// A member of a table not yet placed.
const UNPLACED: Placed = Placed {
    name: Name { at: 0, len: 0 },
    read: Read::Over,
};

/// The members the reader walks, [`TOP`] and the objects below it, placed with no pointer in
/// them: every object's members in one array, each object's together, and every name in one
/// text. A table of pointers is written by the loader wherever the library is placed, at each
/// load; this one is read where it lies (`docs/size/steps/reloc-free.md` 3.4.1).
struct Table<const M: usize, const T: usize> {
    members: [Placed; M],
    text: [u8; T],
}

impl<const M: usize, const T: usize> Table<M, T> {
    /// A table with nothing placed.
    const EMPTY: Self = Self {
        members: [UNPLACED; M],
        text: [0; T],
    };

    /// `top` and the objects below it placed, the first of `top` first, and the bytes of the text
    /// the names took; `None` where the table has room for fewer members, or less text.
    const fn of(top: &[Member]) -> Option<(Self, usize)> {
        let placing = Placing {
            table: Self::EMPTY,
            members: 0,
            text: 0,
        };
        match placing.object(top) {
            Some((placed, _)) if placed.members == M => Some((placed.table, placed.text)),
            _ => None,
        }
    }

    /// The members of an object.
    fn members(&self, of: Members) -> &[Placed] {
        let at = usize::from(of.at);
        self.members
            .get(at..at.saturating_add(usize::from(of.len)))
            .unwrap_or(&[])
    }

    /// A name's bytes.
    fn name(&self, name: Name) -> &[u8] {
        let at = usize::from(name.at);
        self.text
            .get(at..at.saturating_add(usize::from(name.len)))
            .unwrap_or(&[])
    }
}

/// A table being placed: the members and the bytes of its text taken so far.
struct Placing<const M: usize, const T: usize> {
    table: Table<M, T>,
    members: usize,
    text: usize,
}

impl<const M: usize, const T: usize> Placing<M, T> {
    /// `members` placed together after those placed before, then each object below them.
    const fn object(mut self, members: &[Member]) -> Option<(Self, Members)> {
        let at = self.members;
        let Some(end) = at.checked_add(members.len()) else {
            return None;
        };
        if end > M || end > u8::MAX as usize {
            return None;
        }
        self.members = end;
        let mut place = at;
        let mut rest = members;
        while let Some((member, after)) = rest.split_first() {
            let Some((placing, name)) = self.name(member.name) else {
                return None;
            };
            let Some((placing, read)) = placing.read(member.node) else {
                return None;
            };
            self = placing;
            let Some((_, from)) = self.table.members.split_at_mut_checked(place) else {
                return None;
            };
            let Some((slot, _)) = from.split_first_mut() else {
                return None;
            };
            *slot = Placed { name, read };
            place = end.saturating_sub(after.len());
            rest = after;
        }
        Some((
            self,
            Members {
                at: at as u8,
                len: members.len() as u8,
            },
        ))
    }

    /// What `node` reads, its objects and its text placed.
    const fn read(self, node: Node) -> Option<(Self, Read)> {
        match node {
            Node::Object(members) => match self.object(members) {
                Some((placing, members)) => Some((placing, Read::Object(members))),
                None => None,
            },
            Node::RowsObject(members) => match self.object(members) {
                Some((placing, members)) => Some((placing, Read::RowsObject(members))),
                None => None,
            },
            Node::Unset(Some(text)) => match self.name(text) {
                Some((placing, text)) => Some((placing, Read::Unset(Some(text)))),
                None => None,
            },
            Node::Unset(None) => Some((self, Read::Unset(None))),
            Node::Over => Some((self, Read::Over)),
            Node::Key {
                key,
                form,
                per_mode,
            } => Some((
                self,
                Read::Key {
                    key,
                    form,
                    per_mode,
                },
            )),
            Node::Rows(form) => Some((self, Read::Rows(form))),
            #[cfg(feature = "listen-set")]
            Node::ListenEntries => Some((self, Read::ListenEntries)),
        }
    }

    /// `name` in the text: where the text holds it already, whole or as part of another name,
    /// there, else written after the text written so far.
    const fn name(mut self, name: &str) -> Option<(Self, Name)> {
        let bytes = name.as_bytes();
        if bytes.len() > u8::MAX as usize {
            return None;
        }
        let Some((written, _)) = self.table.text.split_at_checked(self.text) else {
            return None;
        };
        let at = match found(written, bytes) {
            Some(at) => at,
            None => {
                let at = self.text;
                let Some((_, room)) = self.table.text.split_at_mut_checked(at) else {
                    return None;
                };
                let Some((room, _)) = room.split_at_mut_checked(bytes.len()) else {
                    return None;
                };
                room.copy_from_slice(bytes);
                self.text = at.saturating_add(bytes.len());
                at
            }
        };
        if at > u16::MAX as usize {
            return None;
        }
        Some((
            self,
            Name {
                at: at as u16,
                len: bytes.len() as u8,
            },
        ))
    }
}

/// Where `text` holds `bytes` first, if it does.
const fn found(text: &[u8], bytes: &[u8]) -> Option<usize> {
    let mut at = 0;
    let mut rest = text;
    loop {
        if starts(rest, bytes) {
            return Some(at);
        }
        let Some((_, after)) = rest.split_first() else {
            return None;
        };
        rest = after;
        at = text.len().saturating_sub(rest.len());
    }
}

/// Whether `text` starts with `bytes`.
const fn starts(text: &[u8], bytes: &[u8]) -> bool {
    let mut text = text;
    let mut bytes = bytes;
    while let Some((byte, after)) = bytes.split_first() {
        let Some((first, rest)) = text.split_first() else {
            return false;
        };
        if *first != *byte {
            return false;
        }
        text = rest;
        bytes = after;
    }
    true
}

/// The members [`TOP`] and the objects below it hold.
const MEMBERS: usize = members_below(TOP);

/// The bytes of every name below [`TOP`], each counted where it is written: the most the table's
/// text takes.
const TEXT_MOST: usize = text_below(TOP);

/// The bytes of the table's text, a name written once wherever it is named.
const TEXT: usize = match Table::<MEMBERS, TEXT_MOST>::of(TOP) {
    Some((_, text)) => text,
    None => 0,
};

/// The table placed, or `None` where it has no room for them, which no build passes.
const PLACED: Option<(Table<MEMBERS, TEXT>, usize)> = Table::of(TOP);

const _: () = assert!(
    PLACED.is_some(),
    "the table of members has room for each of them and their names"
);

/// The table the reader walks.
static TABLE: Table<MEMBERS, TEXT> = match PLACED {
    Some((table, _)) => table,
    None => Table::EMPTY,
};

/// The members of the document's object, placed first.
const TOP_MEMBERS: Members = Members {
    at: 0,
    len: TOP.len() as u8,
};

/// The members below `members`, theirs among them.
const fn members_below(members: &[Member]) -> usize {
    let Some((first, rest)) = members.split_first() else {
        return 0;
    };
    let below = match first.node {
        Node::Object(inner) | Node::RowsObject(inner) => members_below(inner),
        Node::Key { .. } | Node::Unset(_) | Node::Over | Node::Rows(_) => 0,
        #[cfg(feature = "listen-set")]
        Node::ListenEntries => 0,
    };
    below.saturating_add(1).saturating_add(members_below(rest))
}

/// The bytes of the names below `members`, and of the texts their unset members take.
const fn text_below(members: &[Member]) -> usize {
    let Some((first, rest)) = members.split_first() else {
        return 0;
    };
    let below = match first.node {
        Node::Object(inner) | Node::RowsObject(inner) => text_below(inner),
        Node::Unset(Some(text)) => text.len(),
        Node::Key { .. } | Node::Unset(None) | Node::Over | Node::Rows(_) => 0,
        #[cfg(feature = "listen-set")]
        Node::ListenEntries => 0,
    };
    below
        .saturating_add(first.name.len())
        .saturating_add(text_below(rest))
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
    /// A list of locators, its text past the `[`, and how many it names.
    Endpoints {
        list: &'t str,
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
            // A list is written as its locators ([`Written::each_value`]), never whole.
            Value::Endpoints { .. } => Err(core::fmt::Error),
        }
    }
}

/// A key's value as the document states it: one, or one for each mode (`WhatAmI::NAMES`' order).
#[derive(Clone, Copy)]
enum Stated<'t> {
    One(Value<'t>),
    PerMode([Value<'t>; 3]),
}

/// A key a document states, by the text of its value: read once to be checked, as the document is,
/// and again where the key is written ([`Self::for_mode`]), when the session's mode is known. A row
/// is a few words however many modes its value names, so the reading of a document holds no value.
#[derive(Clone, Copy)]
struct KeyAsText<'t> {
    key: u8,
    form: Form,
    per_mode: bool,
    value: &'t str,
}

impl<'t> KeyAsText<'t> {
    /// The value for the mode at `mode` of `WhatAmI::NAMES`: the one the document states, or the
    /// one its mode-dependent form states for that mode.
    fn for_mode(self, mode: Option<usize>) -> Result<Value<'t>, ZResult> {
        let mut lex = Lexer::new(self.value);
        let stated = read_stated(self.form, self.per_mode, &mut lex, MEMBER_DEPTH)
            .map_err(|_| Z_ERR_CONFIG_INVALID_VALUE)?;
        Ok(match stated {
            Stated::One(value) => value,
            Stated::PerMode(values) => mode
                .and_then(|mode| values.get(mode))
                .copied()
                .unwrap_or(Value::Nothing),
        })
    }
}

/// What a document's members other than `zext` state, as rows of keys and the document's text:
/// the walker fills them, and [`Self::written`] resolves them for the config.
pub(crate) struct DocumentKeys<'t> {
    rows: BoundedVec<KeyAsText<'t>, KEYS, Static>,
    /// The objects of `zext/listen-entries`, in the document's order: each names an address of
    /// its own, so a session's addresses bound them.
    #[cfg(feature = "listen-set")]
    entries: BoundedVec<EntryStated<'t>, { caps::MAX_LISTENS }, Static>,
}

/// One object of `zext/listen-entries` as the document states it: the unicast locator of the
/// listen list it names, its list of further addresses kept past its `[`, and the handshakes
/// its addresses admit at once, 0 for an entry that takes from the session's.
#[cfg(feature = "listen-set")]
#[derive(Clone)]
struct EntryStated<'t> {
    endpoint: Json5Str<'t>,
    binds: Option<Lexer<'t>>,
    accept_pending: u16,
}

/// The addresses the listen key takes in a build with `listen-set`, in the order the session
/// binds them, each with the share of its listener entry.
#[cfg(feature = "listen-set")]
type ListenRows<'t> = BoundedVec<(Json5Str<'t>, ListenShare), { caps::MAX_LISTENS }, Static>;

/// The locators of a list the reader read already, read again from its first.
#[cfg(any(feature = "session-groups", feature = "listen-set"))]
#[derive(Clone)]
struct Locators<'t>(Option<Lexer<'t>>);

#[cfg(any(feature = "session-groups", feature = "listen-set"))]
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
pub(crate) struct Written<'t> {
    rows: BoundedVec<(u8, Value<'t>), KEYS, Static>,
    /// The listen list of more than one locator, its text past the `[`, and the place in it of
    /// the one the listen key takes, none where the key takes its unicast locators: its other
    /// groups are joined beside the key's.
    #[cfg(feature = "session-groups")]
    beside: Option<(&'t str, Option<usize>)>,
    /// The addresses the listen key takes, where its list names a unicast locator.
    #[cfg(feature = "listen-set")]
    listens: Option<ListenRows<'t>>,
}

impl<'t> Written<'t> {
    /// Hands `each` the values to write, key by key, as the config's write of several keys takes
    /// them: a list of locators as one value a locator, in the order the list names them. The
    /// first refusal of `each` ends the walk and is answered. One loop, which a writer fills its
    /// own list with, where an iterator of the two levels inlined its lexing at every walk.
    pub(crate) fn each_value<E>(
        &self,
        mut each: impl FnMut(u8, Value<'t>) -> Result<(), E>,
    ) -> Result<(), E> {
        for &(key, value) in self.rows.iter() {
            #[cfg(feature = "listen-set")]
            if key == Z_CONFIG_LISTEN_KEY {
                if let Some(rows) = self.listens.as_ref() {
                    for &(locator, _) in rows.iter() {
                        each(key, Value::Locator(locator))?;
                    }
                    continue;
                }
            }
            let Value::Endpoints { list, .. } = value else {
                each(key, value)?;
                continue;
            };
            let mut lex = Lexer::new(list);
            while let Ok(Some(locator)) = next_locator(&mut lex) {
                each(key, Value::Locator(locator))?;
            }
        }
        Ok(())
    }

    /// The group locators of the listen list beside the one the listen key takes, in the list's
    /// order: none when the list names one locator or none.
    #[cfg(feature = "session-groups")]
    pub(crate) fn listened_beside(&self) -> impl Iterator<Item = Json5Str<'t>> + '_ {
        let (list, kept) = self.beside.unzip();
        let kept = kept.flatten();
        let beside = Locators(list.map(Lexer::new))
            .enumerate()
            .filter(move |(at, _)| Some(*at) != kept)
            .filter_map(|(_, value)| match value {
                Value::Locator(locator) => Some(locator),
                _ => None,
            });
        // The unicast locators of the list are the key's own rows.
        #[cfg(feature = "listen-set")]
        let beside = beside.filter(|locator| {
            decoded(*locator).is_ok_and(|text| crate::session::is_group_endpoint(&text))
        });
        beside
    }

    /// The shares of the listen key's addresses, in their order, where the document writes the
    /// key: each address of a listener entry that states a budget shares it, every other takes
    /// from the session's. None where the document leaves the key as the config holds it.
    #[cfg(feature = "listen-set")]
    pub(crate) fn listen_shares(&self) -> Option<ListenShares> {
        if !self.rows.iter().any(|(key, _)| *key == Z_CONFIG_LISTEN_KEY) {
            return None;
        }
        let mut shares = [ListenShare::default(); caps::MAX_LISTENS];
        let rows = self.listens.as_ref().map_or(&[][..], |rows| &rows[..]);
        for (share, (_, row)) in shares.iter_mut().zip(rows) {
            *share = *row;
        }
        ListenShares::of(shares.get(..rows.len()).unwrap_or_default())
    }
}

impl<'t> DocumentKeys<'t> {
    /// Rows that state nothing.
    pub(crate) fn new() -> Self {
        Self {
            rows: BoundedVec::new_static(),
            #[cfg(feature = "listen-set")]
            entries: BoundedVec::new_static(),
        }
    }

    /// Whether the document states nothing the config's keys take: no key, and no listener entry,
    /// which is refused without the listen list it names an address of ([`Self::written`]).
    pub(crate) fn states_nothing(&self) -> bool {
        #[cfg(feature = "listen-set")]
        if !self.entries.is_empty() {
            return false;
        }
        self.rows.is_empty()
    }

    /// The value of `key`, of `form` and in zenoh's mode-dependent form too where `per_mode`
    /// admits it, next in `lex` and nesting at most `depth` deep, kept as a row.
    fn read_key(
        &mut self,
        key: u8,
        form: Form,
        per_mode: bool,
        lex: &mut Lexer<'t>,
        depth: usize,
    ) -> Result<(), Refused> {
        let start = lex.clone();
        read_stated(form, per_mode, lex, depth)?;
        let row = KeyAsText {
            key,
            form,
            per_mode,
            value: lex.since(&start),
        };
        self.rows.push(row).map_err(|_| Refused)
    }

    /// The rows read.
    fn read(&self) -> &[KeyAsText<'t>] {
        &self.rows
    }

    /// `zext/listen-entries`, next in `lex` and nesting at most `depth` deep: a list of objects,
    /// each `{ endpoint, binds, "accept-pending" }`, `endpoint` a string and required, `binds` a
    /// list of locators, `accept-pending` 1 to `MAX_ACCEPT_PENDING`, each member at most once.
    /// What they name is judged where the listen list is written ([`Self::listen_set`]). More
    /// objects than a session listens on addresses are refused, as each names one of its own.
    #[cfg(feature = "listen-set")]
    fn read_entries(&mut self, lex: &mut Lexer<'t>, depth: usize) -> Result<(), Refused> {
        const MEMBERS: [&str; 3] = ["endpoint", "binds", "accept-pending"];
        // The list, each object and its list of binds: three levels.
        if depth < 3 {
            return Err(Refused);
        }
        open_list(lex, depth)?;
        while next_element(lex)? {
            open_object(lex)?;
            let mut seen = 0u64;
            let (mut endpoint, mut binds, mut accept_pending) = (None, None, 0);
            while let Some(name) = lex.next_member()? {
                let at = MEMBERS
                    .iter()
                    .position(|known| name.eq_str(known))
                    .ok_or(Refused)?;
                mark(&mut seen, at)?;
                match at {
                    0 if lex.at_string() => endpoint = Some(lex.string()?),
                    1 => {
                        lex.consume(b'[', "[ opening a list of locators")?;
                        binds = Some(lex.clone());
                        while next_locator(lex)?.is_some() {}
                    }
                    2 => {
                        accept_pending = u16::try_from(read_whole(lex)?)
                            .ok()
                            // The document is read before its session states a limit: an entry is
                            // held to what a session of nothing stated admits.
                            .filter(|&most| {
                                most != 0
                                    && SessionLimits::BUILD
                                        .max_accept_pending()
                                        .admits(usize::from(most))
                            })
                            .ok_or(Refused)?;
                    }
                    _ => return Err(Refused),
                }
                after_member(lex)?;
            }
            let endpoint = endpoint.ok_or(Refused)?;
            self.entries
                .push(EntryStated {
                    endpoint,
                    binds,
                    accept_pending,
                })
                .map_err(|_| Refused)?;
            after_element(lex)?;
        }
        Ok(())
    }

    /// The listen list whose text past the `[` is `list`, resolved with the document's listener
    /// entries: its unicast locators, each followed by the binds of the entry that names it, each
    /// address with the share of its entry, and the place of its first group. Refused with `Z_ERR_CONFIG_INVALID_VALUE`, as the
    /// door refuses every listen list it does not take: more addresses than `MAX_LISTENS`, one
    /// address twice (by its text up to `#`), a bind of another scheme than its entry's locator
    /// or that is a group, an entry that names no unicast locator of the list or one another entry
    /// names, and, without `session-groups`, a group beside a unicast locator or a second group.
    #[cfg(feature = "listen-set")]
    #[allow(clippy::type_complexity)]
    fn listen_set(
        &self,
        list: &'t str,
    ) -> Result<(ListenRows<'t>, Option<(usize, Json5Str<'t>)>), ZResult> {
        let mut rows = ListenRows::new_static();
        let mut named = [false; caps::MAX_LISTENS];
        let mut first_group = None;
        let mut groups = 0usize;
        for (at, value) in Locators(Some(Lexer::new(list))).enumerate() {
            let Value::Locator(locator) = value else {
                continue;
            };
            let text = decoded(locator)?;
            if crate::session::is_group_endpoint(&text) {
                groups = groups.saturating_add(1);
                first_group = first_group.or(Some((at, locator)));
                continue;
            }
            let entry = u8::try_from(rows.len()).map_err(|_| Z_ERR_CONFIG_INVALID_VALUE)?;
            let stated = self
                .entries
                .iter()
                .position(|stated| stated.endpoint.eq_str(&text));
            let (binds, accept_pending) =
                match stated.and_then(|at| Some((at, self.entries.get(at)?))) {
                    Some((at, stated)) => {
                        if let Some(named) = named.get_mut(at) {
                            *named = true;
                        }
                        (stated.binds.clone(), stated.accept_pending)
                    }
                    None => (None, 0),
                };
            let share = ListenShare {
                entry,
                accept_pending,
            };
            push_listen(&mut rows, locator, &text, share)?;
            for bind in Locators(binds) {
                let Value::Locator(bind) = bind else {
                    continue;
                };
                let bind_text = decoded(bind)?;
                if crate::session::is_group_endpoint(&bind_text)
                    || scheme_of(&bind_text) != scheme_of(&text)
                {
                    return Err(Z_ERR_CONFIG_INVALID_VALUE);
                }
                push_listen(&mut rows, bind, &bind_text, share)?;
            }
        }
        let every_entry_named = named.iter().take(self.entries.len()).all(|named| *named);
        let groups_taken =
            cfg!(feature = "session-groups") || groups == 0 || (rows.is_empty() && groups == 1);
        if !every_entry_named || !groups_taken {
            return Err(Z_ERR_CONFIG_INVALID_VALUE);
        }
        Ok((rows, first_group))
    }

    /// The locator the listen key takes of the listen list whose text past the `[` is `list`, and
    /// its place there: its one unicast locator, else its first group
    /// (`crate::session::is_group_endpoint`). A list of two unicast locators is refused, as the key
    /// holds one.
    #[cfg(all(feature = "session-groups", not(feature = "listen-set")))]
    fn listen_kept(list: &'t str) -> Result<(usize, Json5Str<'t>), ZResult> {
        let mut first_group = None;
        let mut unicast = None;
        for (at, value) in Locators(Some(Lexer::new(list))).enumerate() {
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
    pub(crate) fn written(&self, held_mode: Option<&str>) -> Result<Written<'t>, ZResult> {
        let mode_row = self.read().iter().find(|row| row.key == Z_CONFIG_MODE_KEY);
        let stated_mode = match mode_row.map(|row| row.for_mode(None)).transpose()? {
            Some(Value::Literal(mode)) => Some(mode),
            _ => None,
        };
        let mode = stated_mode.or(held_mode).unwrap_or(Z_CONFIG_MODE_DEFAULT);
        let at = WhatAmI::NAMES.iter().position(|known| *known == mode);
        let mut written = Written {
            rows: BoundedVec::new_static(),
            #[cfg(feature = "session-groups")]
            beside: None,
            #[cfg(feature = "listen-set")]
            listens: None,
        };
        for row in self.read() {
            let key = row.key;
            let value = match row.for_mode(at)? {
                Value::Nothing => continue,
                // Every unicast locator is the key's, with the binds of its entry; a list of
                // groups alone gives the key its first, as a build without the capability does.
                #[cfg(feature = "listen-set")]
                value @ Value::Endpoints { list, .. } if key == Z_CONFIG_LISTEN_KEY => {
                    let (rows, first_group) = self.listen_set(list)?;
                    let alone = rows.is_empty().then_some(first_group).flatten();
                    #[cfg(feature = "session-groups")]
                    {
                        written.beside = Some((list, alone.map(|(at, _)| at)));
                    }
                    match alone {
                        Some((_, group)) => Value::Locator(group),
                        None => {
                            written.listens = Some(rows);
                            value
                        }
                    }
                }
                #[cfg(all(feature = "session-groups", not(feature = "listen-set")))]
                Value::Endpoints { list, count } if count > 1 && key == Z_CONFIG_LISTEN_KEY => {
                    let (kept, locator) = Self::listen_kept(list)?;
                    written.beside = Some((list, Some(kept)));
                    Value::Locator(locator)
                }
                Value::Endpoints { count, .. } if count > 1 && key != Z_CONFIG_CONNECT_KEY => {
                    return Err(Z_ERR_CONFIG_INVALID_VALUE)
                }
                value => value,
            };
            written
                .rows
                .push((key, value))
                .map_err(|_| Z_ERR_CONFIG_INVALID_VALUE)?;
        }
        // Listener entries name locators of the listen list the document writes.
        #[cfg(feature = "listen-set")]
        if !self.entries.is_empty() && written.listens.is_none() {
            return Err(Z_ERR_CONFIG_INVALID_VALUE);
        }
        Ok(written)
    }
}

/// `locator` decoded, or `Z_ERR_CONFIG_INVALID_VALUE` for one that does not decode.
#[cfg(feature = "listen-set")]
fn decoded(locator: Json5Str<'_>) -> Result<alloc::string::String, ZResult> {
    let mut text = alloc::string::String::new();
    locator
        .decode_into(&mut text)
        .map_err(|_| Z_ERR_CONFIG_INVALID_VALUE)?;
    Ok(text)
}

/// The address of a locator's text: the text up to its first `#`, before which no setting of
/// the endpoint's is written.
#[cfg(feature = "listen-set")]
fn address_of(text: &str) -> &str {
    text.split_once('#').map_or(text, |(address, _)| address)
}

/// The scheme of a locator's text, before its first `/`.
#[cfg(feature = "listen-set")]
fn scheme_of(text: &str) -> Option<&str> {
    text.split_once('/').map(|(scheme, _)| scheme)
}

/// `locator`, whose text is `text`, held after `rows` with `share`, or
/// `Z_ERR_CONFIG_INVALID_VALUE` where its address, its text up to `#`, is one `rows` holds
/// already or `rows` holds `MAX_LISTENS` addresses.
#[cfg(feature = "listen-set")]
fn push_listen<'t>(
    rows: &mut ListenRows<'t>,
    locator: Json5Str<'t>,
    text: &str,
    share: ListenShare,
) -> Result<(), ZResult> {
    for &(held, _) in rows.iter() {
        if address_of(&decoded(held)?) == address_of(text) {
            return Err(Z_ERR_CONFIG_INVALID_VALUE);
        }
    }
    rows.push((locator, share))
        .map_err(|_| Z_ERR_CONFIG_INVALID_VALUE)
}

/// How deep a member of the document's object may nest, the object being the first level: a
/// build whose document depth leaves no room for one fails to compile.
const MEMBER_DEPTH: usize = caps::CONFIG_DOCUMENT_DEPTH - 1;

/// The room a text of the document written with an escape is decoded into to be matched against
/// what the reader knows: longer than every name, id and value it matches
/// ([`Json5Str::text_in`]).
pub(crate) const KNOWN_TEXT_MAX: usize = 64;

/// Room for one such text.
pub(crate) type KnownRoom = TextRoom<KNOWN_TEXT_MAX>;

/// What the reader does with the value of the member of `members` named `name`, and that member's
/// place, or `Refused` for a name the table does not hold there; the name is matched against each
/// where the document holds it.
// Out of line: the room lies beside the reading of the member's value, not under it, once for each
// object the value is in.
#[inline(never)]
fn find(members: Members, name: Json5Str<'_>) -> Result<(usize, Read), Refused> {
    let mut room = KnownRoom::new();
    let name = name.text_in(&mut room).ok_or(Refused)?;
    TABLE
        .members(members)
        .iter()
        .enumerate()
        .find(|(_, member)| {
            // The length first, so only a name as long as the document's is read.
            usize::from(member.name.len) == name.len() && name.as_bytes() == TABLE.name(member.name)
        })
        .map(|(at, member)| (at, member.read))
        .ok_or(Refused)
}

/// Whether `text`, its escapes resolved, is `known`, a text of the table.
// Out of line, as `find` is.
#[inline(never)]
fn is_text(text: Json5Str<'_>, known: Name) -> bool {
    let mut room = KnownRoom::new();
    text.text_in(&mut room)
        .is_some_and(|text| text.as_bytes() == TABLE.name(known))
}

/// One walk of a document: the keys a config's document fills, none for a runtime's, and the
/// reader of its rows.
struct Walk<'w, 't, R: ?Sized> {
    keys: Option<&'w mut DocumentKeys<'t>>,
    rows: &'w mut R,
}

impl<'t, R: ReadsRows<'t> + ?Sized> Walk<'_, 't, R> {
    /// The value of a member that `node` reads, next in `lex` and nesting at most `depth` deep.
    fn read_node(&mut self, node: Read, lex: &mut Lexer<'t>, depth: usize) -> Result<(), Refused> {
        match node {
            Read::Over => Ok(lex.skip_value(depth)?),
            Read::Unset(states_nothing) => {
                if at_keyword(lex) {
                    return match lex.keyword()? {
                        Json5Keyword::Null => Ok(()),
                        Json5Keyword::True | Json5Keyword::False => Err(Refused),
                    };
                }
                match states_nothing {
                    Some(text) if lex.at_string() && is_text(lex.string()?, text) => Ok(()),
                    _ => Err(Refused),
                }
            }
            Read::Object(members) => {
                let inner = depth.checked_sub(1).ok_or(Refused)?;
                open_object(lex)?;
                self.read_members(members, lex, inner)
            }
            Read::RowsObject(members) => {
                if lex.peek() != Some(b'{') {
                    let unset = !lex.at_string()
                        && !lex.at_number()
                        && lex.peek() != Some(b'[')
                        && lex.keyword()? == Json5Keyword::Null;
                    return if unset { Ok(()) } else { Err(Refused) };
                }
                open_object(lex)?;
                self.read_members(members, lex, depth.saturating_sub(1))
            }
            Read::Key {
                key,
                form,
                per_mode,
            } => {
                let keys = self.keys.as_deref_mut().ok_or(Refused)?;
                keys.read_key(key, form, per_mode, lex, depth)
            }
            Read::Rows(form) => self.rows.read_rows(form, lex),
            #[cfg(feature = "listen-set")]
            Read::ListenEntries => {
                let keys = self.keys.as_deref_mut().ok_or(Refused)?;
                keys.read_entries(lex, depth)
            }
        }
    }

    /// The members of an object whose `{` was read, each a name of `members` and each once, and
    /// its `}`: each value nesting at most `depth` deep.
    fn read_members(
        &mut self,
        members: Members,
        lex: &mut Lexer<'t>,
        depth: usize,
    ) -> Result<(), Refused> {
        let mut seen = 0u64;
        while let Some(name) = lex.next_member()? {
            let (at, read) = find(members, name)?;
            // `null` for `zext` states nothing and is not counted, as the zenoh-c ABI's reader
            // of the same document keeps the last value of a member stated twice.
            if !matches!(read, Read::RowsObject(_)) || lex.peek() == Some(b'{') {
                mark(&mut seen, at)?;
            }
            self.read_node(read, lex, depth)?;
            after_member(lex)?;
        }
        Ok(())
    }
}

/// The whole document `lex` holds: an object and nothing after it, at most
/// `CONFIG_DOCUMENT_DEPTH` deep. With `keys`, a config's, each member is read by the table: a
/// key's value into `keys`, the rest into `rows`, and a name the table does not hold refused.
/// Without, a runtime's, its `zext` member is read into `rows` and every other is a session's,
/// stepped over and still checked.
pub(crate) fn read_document<'t, R: ReadsRows<'t> + ?Sized>(
    lex: &mut Lexer<'t>,
    keys: Option<&mut DocumentKeys<'t>>,
    rows: &mut R,
) -> Result<(), Refused> {
    lex.skip_trivia()?;
    open_object(lex)?;
    let mut walk = Walk { keys, rows };
    if walk.keys.is_some() {
        walk.read_members(TOP_MEMBERS, lex, MEMBER_DEPTH)?;
    } else {
        let mut seen = 0u64;
        while let Some(name) = lex.next_member()? {
            match find(TOP_MEMBERS, name) {
                Ok((at, read @ Read::RowsObject(_))) => {
                    if lex.peek() == Some(b'{') {
                        mark(&mut seen, at)?;
                    }
                    walk.read_node(read, lex, MEMBER_DEPTH)?;
                }
                _ => lex.skip_value(MEMBER_DEPTH)?,
            }
            after_member(lex)?;
        }
    }
    lex.skip_trivia()?;
    if lex.at_end() {
        Ok(())
    } else {
        Err(Refused)
    }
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
) -> Result<Stated<'t>, Refused> {
    if !per_mode || lex.peek() != Some(b'{') {
        return Ok(Stated::One(read_value(form, lex, depth)?));
    }
    let inner = depth.checked_sub(1).ok_or(Refused)?;
    open_object(lex)?;
    let mut values = [Value::Nothing; 3];
    let mut seen = 0u64;
    while let Some(name) = lex.next_member()? {
        let at = WhatAmI::NAMES
            .iter()
            .position(|mode| name.eq_str(mode))
            .ok_or(Refused)?;
        mark(&mut seen, at)?;
        let slot = values.get_mut(at).ok_or(Refused)?;
        *slot = read_value(form, lex, inner)?;
        after_member(lex)?;
    }
    Ok(Stated::PerMode(values))
}

/// One value of `form`; `null` states nothing.
fn read_value<'t>(form: Form, lex: &mut Lexer<'t>, depth: usize) -> Result<Value<'t>, Refused> {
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
        Form::Endpoints if depth > 0 && lex.peek() == Some(b'[') => read_endpoints(lex),
        Form::Int32 if lex.at_number() => {
            let number = signed_of(lex.number()?).ok_or(Refused)?;
            i32::try_from(number).map_err(|_| Refused)?;
            Ok(Value::Number(number))
        }
        Form::Millis => i64::try_from(read_whole(lex)?)
            .map(Value::Number)
            .map_err(|_| Refused),
        Form::GroupAddress if lex.at_string() => Ok(Value::Group(lex.string()?)),
        _ => Err(Refused),
    }
}

/// An array of locators, each a string: its text and how many it names. A list of none states
/// nothing.
fn read_endpoints<'t>(lex: &mut Lexer<'t>) -> Result<Value<'t>, Refused> {
    lex.consume(b'[', "[ opening a list of locators")?;
    let from = lex.clone();
    let mut count = 0usize;
    while next_locator(lex)?.is_some() {
        count = count.saturating_add(1);
    }
    if count == 0 {
        return Ok(Value::Nothing);
    }
    Ok(Value::Endpoints {
        list: lex.since(&from),
        count,
    })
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
    fn objects() -> [(&'static str, &'static [Member]); 7] {
        [
            ("", TOP),
            ("zext", ZEXT),
            ("connect", CONNECT),
            ("listen", LISTEN),
            ("scouting", SCOUTING),
            ("scouting/multicast", MULTICAST),
            ("timestamping", TIMESTAMPING),
        ]
    }

    /// Each object holds each name once and fewer names than the mask that marks them read has
    /// bits, each name fits the room a name of the document is decoded into to be matched, and
    /// each key is written by one member: a second member writing one key would read as one value
    /// stated twice. Turned red by a row added twice, a table past 64 names, or a name longer than
    /// `KNOWN_TEXT_MAX`.
    #[test]
    fn the_table_names_each_member_and_each_key_once() {
        let mut keys = Vec::new();
        for (path, members) in objects() {
            assert!(members.len() <= 64, "{path}");
            for (at, member) in members.iter().enumerate() {
                assert!(
                    member.name.len() <= KNOWN_TEXT_MAX,
                    "{path}/{}",
                    member.name
                );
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

    /// The table the walk reads holds each object's members as the source writes them, in the same
    /// order: each name, and what is done with its value. Turned red by a member placed at
    /// another's place, an object's members named by the wrong place, or a name by the wrong bytes.
    #[test]
    fn the_placed_table_reads_as_the_source() {
        fn same(path: &str, source: &[Member], placed: Members) {
            let members = TABLE.members(placed);
            assert_eq!(members.len(), source.len(), "{path}");
            for (member, placed) in source.iter().zip(members) {
                let path = alloc::format!("{path}/{}", member.name);
                assert_eq!(TABLE.name(placed.name), member.name.as_bytes(), "{path}");
                match (member.node, placed.read) {
                    (Node::Object(inner), Read::Object(at))
                    | (Node::RowsObject(inner), Read::RowsObject(at)) => same(&path, inner, at),
                    (
                        Node::Key {
                            key,
                            form,
                            per_mode,
                        },
                        Read::Key {
                            key: placed_key,
                            form: placed_form,
                            per_mode: placed_per_mode,
                        },
                    ) => assert!(
                        key == placed_key && form == placed_form && per_mode == placed_per_mode,
                        "{path}"
                    ),
                    (Node::Unset(Some(text)), Read::Unset(Some(name))) => {
                        assert_eq!(TABLE.name(name), text.as_bytes(), "{path}");
                    }
                    (Node::Rows(form), Read::Rows(placed_form)) => {
                        assert_eq!(form, placed_form, "{path}");
                    }
                    (Node::Unset(None), Read::Unset(None)) | (Node::Over, Read::Over) => {}
                    #[cfg(feature = "listen-set")]
                    (Node::ListenEntries, Read::ListenEntries) => {}
                    _ => panic!("{path} is read otherwise than the source says"),
                }
            }
        }
        same("", TOP, TOP_MEMBERS);
        assert_eq!(MEMBERS, TABLE.members.len());
        // `listen`, `transport` and `enabled`, among others, are named more than once.
        const { assert!(TEXT < TEXT_MOST) };
    }

    /// The keys the table writes are pico's own numbers, and none is the limits key, whose value a
    /// door judges. Turned red by a key number moved.
    #[test]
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

    /// The forms a walk hands its reader of rows, in the document's order, each value stepped over.
    #[derive(Default)]
    struct Forms(Vec<RowsForm>);

    impl<'t> ReadsRows<'t> for Forms {
        fn read_rows(&mut self, form: RowsForm, lex: &mut Lexer<'t>) -> Result<(), Refused> {
            self.0.push(form);
            Ok(lex.skip_value(MEMBER_DEPTH)?)
        }
    }

    /// The forms read from `text` walked as a config's document, and the number of keys it
    /// wrote, or `None` for a document the walk refused.
    fn config_walk(text: &str) -> Option<(Vec<RowsForm>, usize)> {
        let mut keys = DocumentKeys::new();
        let mut forms = Forms::default();
        read_document(&mut Lexer::new(text), Some(&mut keys), &mut forms).ok()?;
        Some((forms.0, keys.read().len()))
    }

    /// The forms read from `text` walked as a runtime's document, or `None` for one refused.
    fn runtime_walk(text: &str) -> Option<Vec<RowsForm>> {
        let mut forms = Forms::default();
        read_document(&mut Lexer::new(text), None, &mut forms).ok()?;
        Some(forms.0)
    }

    /// The values a document writes are handed in its order, a list one locator at a time, and the
    /// first refusal of the writer ends the walk and is answered, whether it refuses a value of its
    /// own or one locator of a list. Turned red by a walk that goes on past a refusal, or that hands
    /// a list as one value.
    #[test]
    fn each_value_is_handed_in_order_until_the_first_refusal() {
        let text =
            r#"{ mode: "client", connect: { endpoints: ["tcp/192.0.2.1:1", "tcp/192.0.2.1:2"] } }"#;
        let mut keys = DocumentKeys::new();
        read_document(
            &mut Lexer::new(text),
            Some(&mut keys),
            &mut Forms::default(),
        )
        .expect("the document is read");
        let written = keys.written(None).expect("the document is written");
        let mut whole = Vec::new();
        let walked = written.each_value(|key, value| {
            whole.push((key, matches!(value, Value::Locator(_))));
            Ok::<(), usize>(())
        });
        assert_eq!(walked, Ok(()));
        assert_eq!(
            whole,
            [
                (Z_CONFIG_MODE_KEY, false),
                (Z_CONFIG_CONNECT_KEY, true),
                (Z_CONFIG_CONNECT_KEY, true)
            ]
        );
        for refused_at in 0..whole.len() {
            let mut handed = 0;
            let walked = written.each_value(|_, _| {
                if handed == refused_at {
                    return Err(refused_at);
                }
                handed += 1;
                Ok(())
            });
            assert_eq!((walked, handed), (Err(refused_at), refused_at));
        }
    }

    /// A key's value is the one its document states for the mode the config is written in, the
    /// document's own or the held one, and none where it states none for that mode. Turned red by a
    /// value written in another mode's place, or by one read again from another key's text.
    #[test]
    fn a_key_takes_the_value_stated_for_the_mode_it_is_written_in() {
        let locators = |text: &str, held: Option<&str>| {
            let mut keys = DocumentKeys::new();
            read_document(
                &mut Lexer::new(text),
                Some(&mut keys),
                &mut Forms::default(),
            )
            .expect("the document is read");
            let mut locators = Vec::new();
            let walked = keys
                .written(held)
                .expect("the document is written")
                .each_value(|key, value| {
                    if let (Z_CONFIG_CONNECT_KEY, Value::Locator(locator)) = (key, value) {
                        let mut text = alloc::string::String::new();
                        locator.decode_into(&mut text).map_err(|_| ())?;
                        locators.push(text);
                    }
                    Ok::<(), ()>(())
                });
            assert_eq!(walked, Ok(()));
            locators
        };
        let endpoints = r#"connect: { endpoints: {
            peer: ["tcp/192.0.2.1:1", "tcp/192.0.2.1:2"], client: ["tcp/192.0.2.1:3"], router: null
        } }"#;
        let held = std::format!("{{ {endpoints} }}");
        let stated = |mode: &str| std::format!("{{ {endpoints}, mode: '{mode}' }}");
        let (peer, client) = (["tcp/192.0.2.1:1", "tcp/192.0.2.1:2"], ["tcp/192.0.2.1:3"]);
        assert_eq!(locators(&held, None), client);
        assert_eq!(locators(&held, Some("peer")), peer);
        assert_eq!(locators(&stated("peer"), None), peer);
        assert_eq!(locators(&stated("client"), Some("peer")), client);
        assert!(locators(&held, Some("router")).is_empty());
    }

    /// Each member of `zext` is read by its form where the build carries its capability and
    /// refused by name where it does not. Turned red by a member moved to another form, or one
    /// read by a build without the capability that reads it.
    #[test]
    fn each_zext_member_is_read_by_its_form_or_refused_by_name() {
        let form = |name: &str| match ZEXT.iter().find(|member| member.name == name) {
            Some(Member {
                node: Node::Rows(form),
                ..
            }) => Some(*form),
            None => None,
            Some(_) => panic!("{name} is a member of zext not read into rows"),
        };
        assert_eq!(form("version"), Some(RowsForm::Version));
        assert_eq!(form("transport"), Some(RowsForm::Transport));
        assert_eq!(form("profile"), Some(RowsForm::Profile));
        assert_eq!(form("policies"), Some(RowsForm::Policies));
        assert_eq!(form("limits"), Some(RowsForm::Limits));
        assert_eq!(form("owned-address"), Some(RowsForm::OwnedAddress));
        #[cfg(feature = "key-wire-forms")]
        assert_eq!(form("key-ids"), Some(RowsForm::KeyIds));
        #[cfg(not(feature = "key-wire-forms"))]
        assert_eq!(form("key-ids"), None);
        #[cfg(feature = "entity-link-table")]
        assert_eq!(form("link-sets"), Some(RowsForm::LinkSets));
        #[cfg(not(feature = "entity-link-table"))]
        assert_eq!(form("link-sets"), None);
        assert_eq!(form("entity-links"), None);
        #[cfg(feature = "session-groups")]
        assert_eq!(form("groups"), Some(RowsForm::Groups));
        #[cfg(not(feature = "session-groups"))]
        assert_eq!(form("groups"), None);
        #[cfg(feature = "config-e2e")]
        assert_eq!(form("e2e"), Some(RowsForm::E2e));
        #[cfg(not(feature = "config-e2e"))]
        assert_eq!(form("e2e"), None);
        #[cfg(not(feature = "listen-set"))]
        assert_eq!(form("listen-entries"), None);
        assert!(ZEXT.iter().all(|member| match member.node {
            Node::Rows(_) => true,
            #[cfg(feature = "listen-set")]
            Node::ListenEntries => member.name == "listen-entries",
            _ => false,
        }));
    }

    /// One walk reads a config's document: the keys into the keys, the members of `zext` into the
    /// rows in the document's order, and refuses a member stated twice and a name the table does
    /// not hold, in `zext` as at the top. `zext: null` states nothing and is not counted. Turned
    /// red by a walk that counts `zext: null` as a statement, or that steps over a name of
    /// `zext` it does not know.
    #[test]
    fn a_configs_document_is_walked_once_by_the_table() {
        assert_eq!(
            config_walk("{ zext: { version: 1, limits: {} }, mode: \"peer\" }"),
            Some((vec![RowsForm::Version, RowsForm::Limits], 1))
        );
        assert_eq!(config_walk("{ zext: null }"), Some((vec![], 0)));
        assert_eq!(
            config_walk("{ zext: { profile: 1 }, zext: null }"),
            Some((vec![RowsForm::Profile], 0))
        );
        assert_eq!(
            config_walk("{ zext: null, zext: { profile: 1 } }"),
            Some((vec![RowsForm::Profile], 0))
        );
        for refused in [
            "{ zext: {}, zext: {} }",
            "{ zext: true }",
            "{ zext: [] }",
            "{ zext: { version: 1, version: 1 } }",
            "{ zext: { colour: 1 } }",
            "{ unknown: 1, zext: {} }",
            "{ mode: \"peer\", mode: \"peer\" }",
            "{ zext: {} } {}",
            "[]",
        ] {
            assert_eq!(config_walk(refused), None, "{refused}");
        }
        #[cfg(not(feature = "config-e2e"))]
        assert_eq!(config_walk("{ zext: { e2e: {} } }"), None);
        #[cfg(feature = "gossip")]
        assert_eq!(
            config_walk("{ scouting: { timeout: 10, gossip: {} } }"),
            Some((vec![RowsForm::Gossip], 1))
        );
        #[cfg(not(feature = "gossip"))]
        assert_eq!(
            config_walk("{ scouting: { timeout: 10, gossip: {} } }"),
            Some((vec![], 1))
        );
    }

    /// A runtime's document is walked for its `zext` member alone: every other member is a
    /// session's, stepped over and still checked, a name the table does not hold among them, and
    /// `zext` is held to what a config's is. Turned red by a runtime's walk that reads
    /// `scouting/gossip` or a key, or that refuses a member of zenoh's it does not read.
    #[test]
    fn a_runtimes_document_is_walked_for_its_zext_member_alone() {
        assert_eq!(
            runtime_walk("{ mode: 1, unknown: [], zext: { limits: {} } }"),
            Some(vec![RowsForm::Limits])
        );
        assert_eq!(
            runtime_walk("{ scouting: { gossip: { bogus: 1 } }, mode: 1, mode: 2 }"),
            Some(vec![])
        );
        assert_eq!(
            runtime_walk("{ zext: { limits: {} }, zext: null }"),
            Some(vec![RowsForm::Limits])
        );
        for refused in [
            "{ zext: {}, zext: {} }",
            "{ zext: 1 }",
            "{ zext: { limits: {}, limits: {} } }",
            "{ zext: { other: 1 } }",
            "{ mode: [ }",
            "{ zext: {} } {}",
        ] {
            assert_eq!(runtime_walk(refused), None, "{refused}");
        }
    }

    /// A refusal of the reader of rows refuses the document.
    #[test]
    fn a_refusal_of_the_reader_of_rows_refuses_the_document() {
        struct Refusing;
        impl<'t> ReadsRows<'t> for Refusing {
            fn read_rows(&mut self, _: RowsForm, _: &mut Lexer<'t>) -> Result<(), Refused> {
                Err(Refused)
            }
        }
        let text = "{ zext: { version: 1 } }";
        let mut keys = DocumentKeys::new();
        assert!(read_document(&mut Lexer::new(text), Some(&mut keys), &mut Refusing).is_err());
        assert!(read_document(&mut Lexer::new(text), None, &mut Refusing).is_err());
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
