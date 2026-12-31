// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The members of a zenoh document a pico config takes: each of zenoh's to the numbered key of
//! zenoh-pico's config that spells the same setting (`config.h.in`), read by the walker of
//! `zext_config_apply_document` and `zext_config_apply_file` (`crate::config_policy`) with no tree
//! kept (`docs/design/pico-config-file.md`).
//!
//! One table, [`TOP`] and the objects below it, holds every name the reader walks: a member mapped
//! to a key, with the form of its value; a member zenoh has and a pico session has no counterpart
//! of, stepped over, its name kept for the log of the open ([`Unread`]); a member that asks for a
//! protection no session here gives, which the open refuses (`crate::protections`); and a member
//! stated only by `null` (or the one text that states nothing), refused otherwise because a session
//! would open on something else than it states. A name the table does not hold is refused, as zenoh's `Config` refuses one (`#[serde(deny_unknown_fields)]`,
//! zenoh-config 1.10.2 `src/lib.rs`), and so is a member stated twice.
//!
//! zenoh's mode-dependent form, an object of `router`, `peer` and `client`, is read where zenoh
//! takes it: the value of the session's mode is written, the document's `mode`, else the mode the
//! config holds, else `client`, pico's default.
//!
//! The same table holds the members of `zext`, wz's own, `scouting/gossip` and the waits of
//! `transport/link/tx/queue/congestion_control`, which no key of zenoh-pico's spells: each is read
//! into the rows of the document by its form ([`ReadsRows`], `crate::config_policy`'s reader of
//! each). One loop ([`Walk::read`]) reads the members of every object the table holds, the objects of ids the build's own tables name among
//! them, and hands a member of one word or number on as it read it, so one walk reads the whole
//! document, a member stated twice and a name the table does not hold refused alike wherever they
//! lie. A runtime's document is walked for its `zext` member alone, every other member a session's
//! and stepped over.
//!
//! A list of locators is kept where it starts in the document and read again where its values
//! are written, one value a locator, so nothing of it is copied and its length is the config's to
//! bound: `connect/endpoints` writes each to the key zenoh-pico's insert pushes, which the open
//! dials every one of, and `listen/endpoints` one, the one the config holds; in a build with
//! `session-groups` the groups it names beside that one are joined beside it
//! (`Written::listened_beside`).

use wz_session_core::bounded::{BoundedVec, Static};
use wz_session_core::caps;
use wz_session_core::group_locator::{parse_group_locator, read_udp_endpoint};
use wz_session_core::id_order::{place_of, IdAt};
use wz_session_core::json5::number_as_u64;
use wz_session_core::json5_lex::{Json5Keyword, Json5Str, Lexer, TextRoom};
#[cfg(feature = "listen-set")]
use wz_session_core::json5_rows::{after_element, next_element, open_list};
use wz_session_core::json5_rows::{after_member, open_object, read_whole, Refused};
#[cfg(feature = "listen-set")]
use wz_session_core::limits::SessionLimits;
#[cfg(feature = "listen-set")]
use wz_session_core::listen_shares::{ListenShare, ListenShares};
use wz_session_core::locator_directory::LocatorText;
use wz_session_core::locator_grammar::PairRule;
use wz_session_core::policy_document::EXT_MEMBER;
use wz_session_core::WhatAmI;

use crate::config::{
    ValueText, Z_CONFIG_CONNECT_KEY, Z_CONFIG_LISTEN_KEY, Z_CONFIG_MODE_DEFAULT, Z_CONFIG_MODE_KEY,
};
use crate::endpoint::Side;
#[cfg(feature = "log-sink")]
use crate::protections::states;
use crate::protections::Guard;
use crate::result::{ZResult, Z_ERR_CONFIG_INVALID_VALUE};
#[cfg(feature = "log-sink")]
use crate::told_names::Told;

use crate::config::{
    ADD_TIMESTAMP_KEY, MULTICAST_LOCATOR_KEY, MULTICAST_SCOUTING_KEY, SCOUTING_TIMEOUT_KEY,
};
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

/// What the reader does with a member's value: with `M` the members of an object, and `T` the one
/// text a member may state for nothing.
#[derive(Clone, Copy)]
enum Does<M, T> {
    /// An object, or where the flag is set `null`, which states nothing in the place of one, as the
    /// zenoh-c ABI's reader of the same document takes it: `zext`.
    Object(Names<M>, bool),
    /// A value that states nothing: `null`, or the one text named. Any other is refused.
    Unset(Option<T>),
    /// An object of zenoh's that is stepped over as [`Leaf::Over`] is, or as the guard named is,
    /// whatever it holds: the open tells each of these names by its own path, and any other name or
    /// value by the object's.
    Over(M, Option<Guard>),
    Leaf(Leaf),
}

/// What the reader does with a value that holds no members of the table.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Leaf {
    /// A value written to a pico key; with `per_mode`, zenoh's mode-dependent form is read too.
    Key { key: u8, form: Form, per_mode: bool },
    /// zenoh's, which a pico session has no counterpart of: stepped over, and the open says so of
    /// one that states something ([`Unread`]).
    Over,
    /// zenoh's, which asks for a protection: stepped over, and the open judges what it asks
    /// (`crate::protections`).
    Guard(Guard),
    /// A word or a whole number, handed to the document's rows ([`ReadsRows::take`]).
    Value(ValueForm),
    /// A value read into the document's rows by its form ([`ReadsRows::read_rows`]).
    #[cfg(wz_document_rows)]
    Rows(RowsForm),
    /// `zext/listen-entries`: the listener entries of the listen list, kept as the document's
    /// text beside its keys and resolved with the listen list they name
    /// ([`DocumentKeys::listen_set`]).
    #[cfg(feature = "listen-set")]
    ListenEntries,
}

/// What the names of an object are.
#[derive(Clone, Copy)]
enum Names<M> {
    /// Members of the table, each once.
    Members(M),
    /// Ids the build's own tables hold, each stating one value of the form
    /// ([`ReadsRows::take`]).
    Ids(ValueForm),
}

/// What is done with a member as the table is written.
type Node = Does<&'static [Member], &'static str>;

/// The same as it is placed: an object's members and the one text by their places in [`TABLE`].
type Read = Does<Members, IdAt>;

/// A member of one word or whole number, or an object of such, which no key of a config holds:
/// what each may state is `crate::config_policy`'s reader's.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ValueForm {
    /// `zext/version`.
    Version,
    /// `zext/transport`.
    Transport,
    /// `zext/profile`.
    Profile,
    /// `zext/owned-address`.
    OwnedAddress,
    /// `zext/policies`, of a policy's id and its value's.
    Policies,
    /// `zext/limits`, of a limit's id and its value.
    Limits,
    /// `transport/link/tx/queue/congestion_control/drop/wait_before_drop`, in microseconds.
    WaitBeforeDrop,
    /// `transport/link/tx/queue/congestion_control/drop/max_wait_before_drop_fragments`, in
    /// microseconds.
    MaxWaitBeforeDropFragments,
    /// `transport/link/tx/queue/congestion_control/block/wait_before_close`, in microseconds.
    WaitBeforeClose,
}

/// The path of each member of a config's document that states something of the config, each name
/// parted from the next by a `/`: an object of ids is one. A member read into rows by a reader of
/// its own is named, and its members are not.
#[cfg(test)]
pub(crate) fn stating_members() -> Vec<String> {
    fn below(path: &str, members: &[Member], all: &mut Vec<String>) {
        for member in members {
            let path = if path.is_empty() {
                String::from(member.name)
            } else {
                std::format!("{path}/{}", member.name)
            };
            match member.node {
                Node::Object(Names::Members(members), _) => below(&path, members, all),
                Node::Object(Names::Ids(_), _) => all.push(path),
                Node::Unset(_) | Node::Over(..) | Node::Leaf(Leaf::Over | Leaf::Guard(_)) => {}
                Node::Leaf(_) => all.push(path),
            }
        }
    }
    let mut all = Vec::new();
    below("", TOP, &mut all);
    all
}

impl ValueForm {
    /// Whether the member is a stretch of time zenoh's config holds as an `i64` of microseconds.
    const fn is_micros(self) -> bool {
        matches!(
            self,
            Self::WaitBeforeDrop | Self::MaxWaitBeforeDropFragments | Self::WaitBeforeClose
        )
    }
}

/// The value of such a member, as the document writes it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum OneValue<'a> {
    /// A string, its escapes resolved.
    Word(&'a str),
    /// A whole number.
    Whole(u64),
}

/// A member with a grammar of its own read into the rows of the document, which no key of a
/// config holds: what each form is, and what it refuses, is `crate::config_policy`'s reader's.
#[cfg(wz_document_rows)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum RowsForm {
    /// `zext/key-ids`.
    #[cfg(feature = "key-wire-forms")]
    KeyIds,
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
    /// `value` of the member of `form`: the one of the object's named `id`, or the member's own,
    /// whose `id` is empty.
    fn take(&mut self, form: ValueForm, id: &str, value: OneValue<'_>) -> Result<(), Refused>;

    /// The member of `guard`, whose `value` was read past once, at most `depth` deep.
    fn guards(&mut self, guard: Guard, value: Lexer<'t>, depth: usize);

    /// The member at `place` in the table, or past it one the table does not hold, states
    /// something no reader reads.
    #[cfg(feature = "log-sink")]
    fn passes(&mut self, place: usize);

    /// The value of a member of `form`, next in `lex`.
    #[cfg(wz_document_rows)]
    fn read_rows(&mut self, form: RowsForm, lex: &mut Lexer<'t>) -> Result<(), Refused>;
}

/// The list a locator of a document stands in, which tells what an open asks it for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Listed {
    /// The endpoints to connect to.
    Connect,
    /// The endpoints to listen on.
    Listen,
}

/// The form of a mapped value and how it is written.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Form {
    /// `client` or `peer`; pico has no router role.
    Mode,
    /// An array of locators.
    Endpoints(Listed),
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
    Node::Leaf(Leaf::Key {
        key,
        form,
        per_mode,
    })
}

const fn object(members: &'static [Member]) -> Node {
    Node::Object(Names::Members(members), false)
}

const fn ids(form: ValueForm) -> Node {
    Node::Object(Names::Ids(form), false)
}

const OVER: Node = Node::Leaf(Leaf::Over);

/// An object of zenoh's of `members`, which a build that tells no log steps over by its name alone.
const fn over(members: &'static [Member]) -> Node {
    if cfg!(feature = "log-sink") {
        Node::Over(members, None)
    } else {
        OVER
    }
}

const fn guard(guard: Guard) -> Node {
    Node::Leaf(Leaf::Guard(guard))
}

/// The object of `guard`, of which `members` are the names that ask for no protection: any other
/// refuses the open, which names it itself.
const fn guard_of(guarded: Guard, members: &'static [Member]) -> Node {
    if cfg!(feature = "log-sink") {
        Node::Over(members, Some(guarded))
    } else {
        guard(guarded)
    }
}

/// `scouting/gossip`, read where a peer gossips, and zenoh's otherwise.
#[cfg(feature = "gossip")]
const GOSSIP: Node = Node::Leaf(Leaf::Rows(RowsForm::Gossip));
#[cfg(not(feature = "gossip"))]
const GOSSIP: Node = over(&[
    member("enabled", OVER),
    member("multihop", OVER),
    member("target", OVER),
    member("autoconnect", OVER),
    member("autoconnect_strategy", OVER),
]);

/// The names of the `zext` member, wz's own. A member of a capability the build leaves out is
/// not among them, so it is refused by its name as any name the table does not hold.
const ZEXT: &[Member] = &[
    member("version", Node::Leaf(Leaf::Value(ValueForm::Version))),
    member("transport", Node::Leaf(Leaf::Value(ValueForm::Transport))),
    member("profile", Node::Leaf(Leaf::Value(ValueForm::Profile))),
    member("policies", ids(ValueForm::Policies)),
    member("limits", ids(ValueForm::Limits)),
    #[cfg(feature = "key-wire-forms")]
    member("key-ids", Node::Leaf(Leaf::Rows(RowsForm::KeyIds))),
    member(
        "owned-address",
        Node::Leaf(Leaf::Value(ValueForm::OwnedAddress)),
    ),
    #[cfg(feature = "entity-link-table")]
    member("link-sets", Node::Leaf(Leaf::Rows(RowsForm::LinkSets))),
    #[cfg(feature = "session-groups")]
    member("groups", Node::Leaf(Leaf::Rows(RowsForm::Groups))),
    #[cfg(feature = "config-e2e")]
    member("e2e", Node::Leaf(Leaf::Rows(RowsForm::E2e))),
    #[cfg(feature = "listen-set")]
    member("listen-entries", Node::Leaf(Leaf::ListenEntries)),
];

/// The names of the document's object.
const TOP: &[Member] = &[
    member(EXT_MEMBER, Node::Object(Names::Members(ZEXT), true)),
    member("id", Node::Unset(None)),
    member("metadata", OVER),
    member("mode", key(Z_CONFIG_MODE_KEY, Form::Mode, false)),
    member("region_name", OVER),
    member("gateway", over(&[member("south", OVER)])),
    member("connect", object(CONNECT)),
    member("listen", object(LISTEN)),
    member("open", over(OPEN_CONDITIONS)),
    member("scouting", object(SCOUTING)),
    member("timestamping", object(TIMESTAMPING)),
    member("queries_default_timeout", OVER),
    member("routing", over(ROUTING)),
    member(
        "aggregation",
        over(&[member("subscribers", OVER), member("publishers", OVER)]),
    ),
    member(
        "qos",
        over(&[member("publication", OVER), member("network", OVER)]),
    ),
    member("transport", object(TRANSPORT)),
    member("adminspace", over(ADMIN_SPACE)),
    member("namespace", Node::Unset(None)),
    member("downsampling", OVER),
    member(
        "access_control",
        guard_of(Guard::AccessControl, ACCESS_CONTROL),
    ),
    member("low_pass_filter", guard(Guard::LowPassFilter)),
    member("stats", over(&[member("filters", OVER)])),
    member(
        "plugins_loading",
        over(&[member("enabled", OVER), member("search_dirs", OVER)]),
    ),
    member("plugins", OVER),
];

/// `open`.
const OPEN_CONDITIONS: &[Member] = &[member(
    "return_conditions",
    over(&[member("connect_scouted", OVER), member("declares", OVER)]),
)];

const ROUTING: &[Member] = &[
    member(
        "router",
        over(&[
            member("peers_failover_brokering", OVER),
            member("linkstate", over(&[member("transport_weights", OVER)])),
        ]),
    ),
    member("peer", OVER),
    member("interests", over(&[member("timeout", OVER)])),
];

const ADMIN_SPACE: &[Member] = &[
    ENABLED,
    member(
        "permissions",
        over(&[member("read", OVER), member("write", OVER)]),
    ),
];

/// Those of `access_control` that a config whose `enabled` is off may state.
const ACCESS_CONTROL: &[Member] = &[
    member("default_permission", OVER),
    member("rules", OVER),
    member("subjects", OVER),
    member("policies", OVER),
];

const ENABLED: Member = member("enabled", OVER);

/// `connect/retry` and `listen/retry`.
const RETRY: Node = over(&[
    member("period_init_ms", OVER),
    member("period_max_ms", OVER),
    member("period_increase_factor", OVER),
]);

const CONNECT: &[Member] = &[
    member("timeout_ms", key(CONNECT_TIMEOUT_KEY, Form::Int32, true)),
    member(
        "endpoints",
        key(Z_CONFIG_CONNECT_KEY, Form::Endpoints(Listed::Connect), true),
    ),
    member(
        "exit_on_failure",
        key(CONNECT_EXIT_ON_FAILURE_KEY, Form::Bool, true),
    ),
    member("retry", RETRY),
];

const LISTEN: &[Member] = &[
    member("timeout_ms", key(LISTEN_TIMEOUT_KEY, Form::Int32, true)),
    member(
        "endpoints",
        key(Z_CONFIG_LISTEN_KEY, Form::Endpoints(Listed::Listen), true),
    ),
    member(
        "exit_on_failure",
        key(LISTEN_EXIT_ON_FAILURE_KEY, Form::Bool, true),
    ),
    member("retry", RETRY),
];

const SCOUTING: &[Member] = &[
    member("timeout", key(SCOUTING_TIMEOUT_KEY, Form::Millis, false)),
    member("delay", OVER),
    member("multicast", object(MULTICAST)),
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
    member("ttl", OVER),
    member("autoconnect", OVER),
    member("autoconnect_strategy", OVER),
    member("listen", OVER),
];

const TIMESTAMPING: &[Member] = &[
    member("enabled", key(ADD_TIMESTAMP_KEY, Form::Bool, true)),
    member("drop_future_timestamp", OVER),
];

const TRANSPORT: &[Member] = &[
    member("unicast", over(UNICAST)),
    member("multicast", over(MULTICAST_TRANSPORT)),
    member("link", object(LINK)),
    member("shared_memory", over(SHARED_MEMORY)),
    member("auth", guard(Guard::Auth)),
];

const UNICAST: &[Member] = &[
    member("open_timeout", OVER),
    member("accept_timeout", OVER),
    member("accept_pending", OVER),
    member("max_sessions", OVER),
    member("max_links", OVER),
    member("lowlatency", OVER),
    member("qos", over(&[ENABLED])),
    member("compression", over(&[ENABLED])),
];

const MULTICAST_TRANSPORT: &[Member] = &[
    member("join_interval", OVER),
    member("max_sessions", OVER),
    member("qos", over(&[ENABLED])),
    member("compression", over(&[ENABLED])),
];

const SHARED_MEMORY: &[Member] = &[
    ENABLED,
    member("mode", OVER),
    member(
        "transport_optimization",
        over(&[
            ENABLED,
            member("pool_size", OVER),
            member("message_size_threshold", OVER),
            member("messages", OVER),
        ]),
    ),
];

const LINK: &[Member] = &[
    member("protocols", guard(Guard::Protocols)),
    member("tx", object(TX)),
    member(
        "rx",
        over(&[
            member("buffer_size", OVER),
            member("max_message_size", OVER),
        ]),
    ),
    member(
        "tls",
        guard_of(
            Guard::Tls,
            &[
                member("verify_name_on_connect", OVER),
                member("so_sndbuf", OVER),
                member("so_rcvbuf", OVER),
            ],
        ),
    ),
    member(
        "tcp",
        over(&[member("so_sndbuf", OVER), member("so_rcvbuf", OVER)]),
    ),
    member("unixpipe", over(&[member("file_access_mask", OVER)])),
];

const TX: &[Member] = &[
    member("sequence_number_resolution", OVER),
    member("lease", OVER),
    member("keep_alive", OVER),
    member("batch_size", OVER),
    member("queue", object(QUEUE)),
    member("threads", OVER),
];

const QUEUE: &[Member] = &[
    member("size", over(QUEUE_SIZE)),
    member("congestion_control", object(CONGESTION_CONTROL)),
    member("batching", over(&[ENABLED, member("time_limit", OVER)])),
    member("allocation", over(&[member("mode", OVER)])),
];

/// The queue of each priority.
const QUEUE_SIZE: &[Member] = &[
    member("control", OVER),
    member("real_time", OVER),
    member("interactive_high", OVER),
    member("interactive_low", OVER),
    member("data_high", OVER),
    member("data", OVER),
    member("data_low", OVER),
    member("background", OVER),
];

const CONGESTION_CONTROL: &[Member] =
    &[member("drop", object(DROP)), member("block", object(BLOCK))];

const DROP: &[Member] = &[
    member(
        "wait_before_drop",
        Node::Leaf(Leaf::Value(ValueForm::WaitBeforeDrop)),
    ),
    member(
        "max_wait_before_drop_fragments",
        Node::Leaf(Leaf::Value(ValueForm::MaxWaitBeforeDropFragments)),
    ),
];

const BLOCK: &[Member] = &[member(
    "wait_before_close",
    Node::Leaf(Leaf::Value(ValueForm::WaitBeforeClose)),
)];

/// What a table takes for members and for every object below them.
struct Room {
    /// The keys they write.
    keys: usize,
    members: usize,
    /// The bytes of their names and of the texts their unset members take, each counted where it is
    /// written: the most the table's text takes.
    text: usize,
    /// The objects one within another, where they go deepest.
    within: usize,
    /// Those stepped over one within another ([`Node::Over`]), where they go deepest.
    #[cfg(feature = "log-sink")]
    over: usize,
}

impl Room {
    const fn of(members: &[Member]) -> Self {
        let Some((first, rest)) = members.split_first() else {
            return Self {
                keys: 0,
                members: 0,
                text: 0,
                within: 0,
                #[cfg(feature = "log-sink")]
                over: 0,
            };
        };
        let mut all = Self::of(rest);
        all.members = all.members.saturating_add(1);
        all.text = all.text.saturating_add(first.name.len());
        match first.node {
            Node::Object(names, _) => {
                let below = Self::of(match names {
                    Names::Members(members) => members,
                    Names::Ids(_) => &[],
                });
                all.keys = all.keys.saturating_add(below.keys);
                all.members = all.members.saturating_add(below.members);
                all.text = all.text.saturating_add(below.text);
                if all.within <= below.within {
                    all.within = below.within.saturating_add(1);
                }
                #[cfg(feature = "log-sink")]
                if all.over < below.over {
                    all.over = below.over;
                }
            }
            // The walk opens none of them.
            Node::Over(members, _) => {
                let below = Self::of(members);
                all.members = all.members.saturating_add(below.members);
                all.text = all.text.saturating_add(below.text);
                #[cfg(feature = "log-sink")]
                if all.over <= below.over {
                    all.over = below.over.saturating_add(1);
                }
            }
            Node::Leaf(Leaf::Key { .. }) => all.keys = all.keys.saturating_add(1),
            Node::Unset(Some(text)) => all.text = all.text.saturating_add(text.len()),
            Node::Unset(None) | Node::Leaf(_) => {}
        }
        all
    }
}

/// What the table takes for [`TOP`] and the objects below it.
const ROOM: Room = Room::of(TOP);

/// The keys the table writes, each once: the rows a document's keys are kept in.
const KEYS: usize = ROOM.keys;

/// The members of one object of [`TABLE`]: the place of the first, and how many.
#[derive(Clone, Copy)]
struct Members {
    at: u8,
    len: u8,
}

/// The members the reader walks, [`TOP`] and the objects below it, placed with no pointer in
/// them: every object's members in one array, each object's together, and every name in one
/// text. A table of pointers is written by the loader wherever the library is placed, at each
/// load; this one is read where it lies (`docs/size/steps/reloc-free.md` 3.4.1).
struct Table<const M: usize, const T: usize> {
    /// The name of each member, by where it lies in `text`.
    names: [IdAt; M],
    /// What is done with the value of each, at the place of its name.
    reads: [Read; M],
    text: [u8; T],
}

impl<const M: usize, const T: usize> Table<M, T> {
    /// A table with nothing placed.
    const EMPTY: Self = Self {
        names: [IdAt::NONE; M],
        reads: [Read::Leaf(Leaf::Over); M],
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

    /// The place in the table of the member of `of` named `name`.
    fn place(&self, of: Members, name: &str) -> Option<usize> {
        let at = usize::from(of.at);
        let names = self.names.get(at..at.saturating_add(usize::from(of.len)))?;
        place_of(&self.text, names, name.as_bytes())
    }

    /// The name of the member at `place`, nothing past the last.
    #[cfg(feature = "log-sink")]
    fn name(&self, place: usize) -> &str {
        let name = self
            .names
            .get(place)
            .and_then(|name| name.of_text(&self.text));
        name.and_then(|name| core::str::from_utf8(name).ok())
            .unwrap_or_default()
    }
}

#[cfg(feature = "log-sink")]
impl Members {
    /// Whether the member at `place` is one of them.
    fn hold(self, place: usize) -> bool {
        place
            .checked_sub(usize::from(self.at))
            .is_some_and(|nth| nth < usize::from(self.len))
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
            let Some((placing, name)) = self.name(member.name, place) else {
                return None;
            };
            let Some((placing, read)) = placing.read(member.node) else {
                return None;
            };
            self = placing;
            let Some((_, [name_slot, ..])) = self.table.names.split_at_mut_checked(place) else {
                return None;
            };
            *name_slot = name;
            let Some((_, [read_slot, ..])) = self.table.reads.split_at_mut_checked(place) else {
                return None;
            };
            *read_slot = read;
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
        Some(match node {
            Node::Object(Names::Members(members), or_null) => {
                let Some((placing, members)) = self.object(members) else {
                    return None;
                };
                (placing, Read::Object(Names::Members(members), or_null))
            }
            Node::Object(Names::Ids(form), or_null) => {
                (self, Read::Object(Names::Ids(form), or_null))
            }
            Node::Over(members, guard) => {
                let Some((placing, members)) = self.object(members) else {
                    return None;
                };
                (placing, Read::Over(members, guard))
            }
            Node::Unset(Some(text)) => {
                let Some((placing, text)) = self.name(text, 0) else {
                    return None;
                };
                (placing, Read::Unset(Some(text)))
            }
            Node::Unset(None) => (self, Read::Unset(None)),
            Node::Leaf(leaf) => (self, Read::Leaf(leaf)),
        })
    }

    /// `name` in the text: where the text holds it already, whole or as part of another name,
    /// there, else written after the text written so far. The name is that of the row at `place`.
    const fn name(mut self, name: &str, place: usize) -> Option<(Self, IdAt)> {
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
        Some((self, IdAt::new(at, bytes.len(), place)))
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
const MEMBERS: usize = ROOM.members;

/// The bytes of the table's text, a name written once wherever it is named.
const TEXT: usize = match Table::<MEMBERS, { ROOM.text }>::of(TOP) {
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

/// Write the path of the member at `place` in the table: the names of the objects it lies in and its
/// own, each parted from the next by a `/`.
#[cfg(feature = "log-sink")]
fn write_path(place: usize, told: &mut Told<'_>) {
    let within = TABLE.reads.iter().position(|read| match read {
        Read::Object(Names::Members(members), _) | Read::Over(members, _) => members.hold(place),
        _ => false,
    });
    if let Some(object) = within {
        write_path(object, told);
        told.push("/");
    }
    told.push(TABLE.name(place));
}

/// The members a document states and no reader reads, for the log: a bit for each that may be one
/// ([`may_be_unread`]), in the table's order, so what is told is the document's own names and none
/// of its values.
#[cfg(feature = "log-sink")]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Unread([u64; UNREAD_BITS.div_ceil(64)]);

/// The place of a member the table does not hold, which a runtime's document may state.
const NO_MEMBER: usize = usize::MAX;

/// The bit in [`Unread`] of such a member, past those of the table.
#[cfg(feature = "log-sink")]
const NO_NAME: usize = {
    let mut bits = 0usize;
    if let Some((table, _)) = &PLACED {
        let mut place = 0usize;
        let mut reads: &[Read] = &table.reads;
        while let Some((read, after)) = reads.split_first() {
            if may_be_unread(place, read) {
                bits = bits.saturating_add(1);
            }
            place = place.saturating_add(1);
            reads = after;
        }
    }
    bits
};

#[cfg(feature = "log-sink")]
const UNREAD_BITS: usize = NO_NAME + 1;

/// Whether the member at `place`, read as `read`, may be one no reader reads: one stepped over, and
/// any of the document's own object, which a runtime's document may state for a session.
#[cfg(feature = "log-sink")]
const fn may_be_unread(place: usize, read: &Read) -> bool {
    place < TOP.len()
        || matches!(
            read,
            Read::Over(..) | Read::Leaf(Leaf::Over | Leaf::Guard(_))
        )
}

/// The places in the table of the members [`Unread`] tells, in the order of their bits.
#[cfg(feature = "log-sink")]
fn unread_places() -> impl Iterator<Item = usize> {
    let members = TABLE.reads.iter().enumerate();
    members
        .filter(|(place, read)| may_be_unread(*place, read))
        .map(|(place, _)| place)
}

#[cfg(feature = "log-sink")]
impl Unread {
    /// The member at `place` is one of them, or one the table does not hold.
    pub(crate) fn note(&mut self, place: usize) {
        let bit = unread_places()
            .position(|told| told == place)
            .unwrap_or(NO_NAME);
        if let Some(half) = self.0.get_mut(bit / 64) {
            *half |= 1u64.rotate_left((bit % 64) as u32);
        }
    }

    /// These and those of `held`.
    pub(crate) fn with(mut self, held: Self) -> Self {
        for (word, held) in self.0.iter_mut().zip(held.0) {
            *word |= held;
        }
        self
    }

    /// The member of `guard` is one of them.
    pub(crate) fn note_guard(&mut self, guard: Guard) {
        let place = TABLE.reads.iter().position(|read| match read {
            Read::Leaf(Leaf::Guard(of)) | Read::Over(_, Some(of)) => *of == guard,
            _ => false,
        });
        if let Some(place) = place {
            self.note(place);
        }
    }

    /// Tell the log they are what `before` says: nothing where there are none.
    pub(crate) fn tell(self, before: &str) {
        if self != Self::default() {
            crate::told_names::tell_names(before, &mut |told| {
                for bit in self.bits() {
                    Self::write_name(bit, told);
                    told.end_name();
                }
            });
        }
    }

    /// The bits of them, in the table's order.
    fn bits(self) -> impl Iterator<Item = usize> {
        (0..UNREAD_BITS).filter(move |bit| {
            let word = self.0.get(bit / 64).copied().unwrap_or(0);
            word.rotate_right((bit % 64) as u32) & 1 != 0
        })
    }

    /// Write the name of the one of `bit`.
    fn write_name(bit: usize, told: &mut Told<'_>) {
        match unread_places().nth(bit) {
            Some(place) => write_path(place, told),
            None => told.push("a name zenoh's config has not"),
        }
    }

    /// Their names, in the table's order.
    #[cfg(test)]
    fn names(self) -> Vec<String> {
        self.bits()
            .map(|bit| crate::told_names::name_of(bit, Self::write_name))
            .collect()
    }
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
        let stated =
            read_stated(self.form, self.per_mode, &mut lex, MEMBER_DEPTH).map_err(code_of)?;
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

    /// Whether the document writes the listen key, whose whole value its list then is.
    #[cfg(any(feature = "session-groups", feature = "listen-set"))]
    pub(crate) fn writes_listen(&self) -> bool {
        self.rows.iter().any(|(key, _)| *key == Z_CONFIG_LISTEN_KEY)
    }

    /// The group locators of the listen list beside the one the listen key takes, in the list's
    /// order: none when the list names one locator or none. One the heap has no room to read is
    /// answered as refused, since it may be a group.
    #[cfg(feature = "session-groups")]
    pub(crate) fn listened_beside(
        &self,
    ) -> impl Iterator<Item = Result<alloc::string::String, ZResult>> + '_ {
        let (list, kept) = self.beside.unzip();
        let kept = kept.flatten();
        let beside = Locators(list.map(Lexer::new))
            .enumerate()
            .filter(move |(at, _)| Some(*at) != kept)
            .filter_map(|(_, value)| match value {
                Value::Locator(locator) => Some(decoded(locator)),
                _ => None,
            });
        // The unicast locators of the list are the key's own rows.
        #[cfg(feature = "listen-set")]
        let beside = beside.filter(|read| {
            read.as_ref()
                .map_or(true, |text| crate::session::is_group_endpoint(text))
        });
        beside
    }

    /// The shares of the listen key's addresses, in their order, where the document writes the
    /// key: each address of a listener entry that states a budget shares it, every other takes
    /// from the session's. None where the document leaves the key as the config holds it.
    #[cfg(feature = "listen-set")]
    pub(crate) fn listen_shares(&self) -> Option<ListenShares> {
        if !self.writes_listen() {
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
        self.rows.push(row).map_err(|_| Refused::Value)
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
            return Err(Refused::Value);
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
                    .ok_or(Refused::Value)?;
                mark(&mut seen, at)?;
                match at {
                    0 if lex.at_string() => endpoint = Some(lex.string()?),
                    1 => {
                        lex.consume(b'[', "[ opening a list of locators")?;
                        binds = Some(lex.clone());
                        while let Some(bind) = next_locator(lex)? {
                            judge_locator(Listed::Listen, bind)?;
                        }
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
                            .ok_or(Refused::Value)?;
                    }
                    _ => return Err(Refused::Value),
                }
                after_member(lex)?;
            }
            let endpoint = endpoint.ok_or(Refused::Value)?;
            self.entries
                .push(EntryStated {
                    endpoint,
                    binds,
                    accept_pending,
                })
                .map_err(|_| Refused::Value)?;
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
            let text = decoded(locator)?;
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

/// `locator` decoded: `Z_ERR_CONFIG_INVALID_VALUE` for one that does not decode, and
/// `_Z_ERR_SYSTEM_OUT_OF_MEMORY` where the heap has no room for its text.
#[cfg(any(feature = "session-groups", feature = "listen-set"))]
pub(crate) fn decoded(locator: Json5Str<'_>) -> Result<alloc::string::String, ZResult> {
    wz_session_core::json5_rows::decoded(locator).map_err(code_of)
}

/// The code a door answers a refusal of a document's reader with.
pub(crate) fn code_of(refused: Refused) -> ZResult {
    match refused {
        Refused::Value => Z_ERR_CONFIG_INVALID_VALUE,
        Refused::NoRoom => crate::result::Z_ERR_SYSTEM_OUT_OF_MEMORY,
    }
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

/// The objects the reader is within at once where the table goes deepest, the document's own the
/// first. So no object of the table is refused for its depth, and the loop asks none.
const OPEN: usize = ROOM.within + 1;

const _: () = assert!(
    OPEN <= caps::CONFIG_DOCUMENT_DEPTH,
    "a document may nest as deep as the objects of the table"
);

/// The room a text of the document written with an escape is decoded into to be matched against
/// what the reader knows: longer than every name, id and value it matches
/// ([`Json5Str::text_in`]).
pub(crate) const KNOWN_TEXT_MAX: usize = 64;

/// Room for one such text.
pub(crate) type KnownRoom = TextRoom<KNOWN_TEXT_MAX>;

/// What the reader does with the value of the member of `members` named `name`, and that member's
/// place, or `None` for a name the table does not hold there; the name is matched against each
/// where the document holds it.
// Out of line: the room lies beside the reading of the member's value, not under it.
#[inline(never)]
fn find(members: Members, name: Json5Str<'_>) -> Option<(usize, Read)> {
    let mut room = KnownRoom::new();
    let place = TABLE.place(members, name.text_in(&mut room)?)?;
    let read = *TABLE.reads.get(place)?;
    Some((place.saturating_sub(usize::from(members.at)), read))
}

/// Whether `text`, its escapes resolved, is `known`, a text of the table.
// Out of line, as `find` is.
#[inline(never)]
fn is_text(text: Json5Str<'_>, known: IdAt) -> bool {
    let mut room = KnownRoom::new();
    text.text_in(&mut room)
        .is_some_and(|text| place_of(&TABLE.text, &[known], text.as_bytes()).is_some())
}

/// One walk of a document: the keys a config's document fills, none for a runtime's, and the
/// reader of its rows.
struct Walk<'w, 't, R: ?Sized> {
    keys: Option<&'w mut DocumentKeys<'t>>,
    rows: &'w mut R,
}

/// An object the reader is within: what its names are, and which of the table's were read.
#[derive(Clone, Copy)]
struct Within {
    names: Names<Members>,
    seen: u64,
}

impl<'t, R: ReadsRows<'t> + ?Sized> Walk<'_, 't, R> {
    /// The document's object, next in `lex`, and every object of the table within it, to the
    /// `}` of the document's: the one loop that reads a member's name, finds what is done with its
    /// value and reads it, each member of the table at most once. Without `keys`, a runtime's
    /// document, a member of the document's own object but `zext` is a session's: stepped over and
    /// still checked, whatever its name.
    fn read(&mut self, lex: &mut Lexer<'t>) -> Result<(), Refused> {
        open_object(lex)?;
        let top = Within {
            names: Names::Members(TOP_MEMBERS),
            seen: 0,
        };
        let mut open = [top; OPEN];
        let mut within = 0usize;
        loop {
            let Some(name) = lex.next_member()? else {
                let Some(outer) = within.checked_sub(1) else {
                    return Ok(());
                };
                within = outer;
                after_member(lex)?;
                continue;
            };
            let object = open.get_mut(within).ok_or(Refused::Value)?;
            let (read, id, place) = match object.names {
                Names::Ids(form) => (Read::Leaf(Leaf::Value(form)), Some(name), 0),
                Names::Members(members) => {
                    let found = find(members, name);
                    let or_null = matches!(found, Some((_, Read::Object(_, true))));
                    let place = found.map_or(NO_MEMBER, |(at, _)| {
                        at.saturating_add(usize::from(members.at))
                    });
                    if within == 0 && self.keys.is_none() && !or_null {
                        (Read::Leaf(Leaf::Over), None, place)
                    } else {
                        let (at, read) = found.ok_or(Refused::Value)?;
                        // `null` for `zext` states nothing and is not counted, as the zenoh-c
                        // ABI's reader of the same document keeps the last value of a member
                        // stated twice.
                        if !or_null || lex.peek() == Some(b'{') {
                            mark(&mut object.seen, at)?;
                        }
                        (read, None, place)
                    }
                }
            };
            #[cfg(not(feature = "log-sink"))]
            let _ = place;
            let depth = MEMBER_DEPTH.saturating_sub(within);
            match read {
                Read::Object(names, _) if lex.peek() == Some(b'{') => {
                    lex.bump();
                    within = within.saturating_add(1);
                    *open.get_mut(within).ok_or(Refused::Value)? = Within { names, seen: 0 };
                    continue;
                }
                Read::Object(_, or_null) => {
                    if !or_null || !read_null(lex)? {
                        return Err(Refused::Value);
                    }
                }
                Read::Unset(text) => read_unset(text, lex)?,
                Read::Over(..) | Read::Leaf(Leaf::Over | Leaf::Guard(_)) => {
                    let guard = match read {
                        Read::Over(_, guard) => guard,
                        Read::Leaf(Leaf::Guard(guard)) => Some(guard),
                        _ => None,
                    };
                    let value = lex.clone();
                    lex.skip_value(depth)?;
                    // The list of links is read, of those the config names.
                    #[cfg(feature = "log-sink")]
                    if guard != Some(Guard::Protocols)
                        && self.steps_over(read, place, value.clone(), depth).is_err()
                    {
                        self.rows.passes(place);
                    }
                    if let Some(guard) = guard {
                        self.rows.guards(guard, value, depth);
                    }
                }
                Read::Leaf(Leaf::Key {
                    key,
                    form,
                    per_mode,
                }) => {
                    let keys = self.keys.as_deref_mut().ok_or(Refused::Value)?;
                    keys.read_key(key, form, per_mode, lex, depth)?;
                }
                Read::Leaf(Leaf::Value(form)) => self.read_one(form, id, lex)?,
                #[cfg(wz_document_rows)]
                Read::Leaf(Leaf::Rows(form)) => self.rows.read_rows(form, lex)?,
                #[cfg(feature = "listen-set")]
                Read::Leaf(Leaf::ListenEntries) => {
                    let keys = self.keys.as_deref_mut().ok_or(Refused::Value)?;
                    keys.read_entries(lex, depth)?;
                }
            }
            after_member(lex)?;
        }
    }

    /// Hand the rows the place of each member that `value`, the value of the one at `place`, states
    /// and no reader reads: a name the table holds by its own, anything else by that of the object it
    /// is in. The value was read, at most `depth` deep, so it is refused nothing here.
    // Out of line, as `find` is.
    #[cfg(feature = "log-sink")]
    #[inline(never)]
    fn steps_over(
        &mut self,
        mut read: Read,
        mut place: usize,
        mut value: Lexer<'t>,
        depth: usize,
    ) -> Result<(), Refused> {
        let mut open = [(Members { at: 0, len: 0 }, place); ROOM.over];
        let mut within = 0usize;
        loop {
            match read {
                Read::Over(members, _) if value.peek() == Some(b'{') => {
                    value.bump();
                    *open.get_mut(within).ok_or(Refused::Value)? = (members, place);
                    within = within.saturating_add(1);
                }
                _ => {
                    let depth = depth.saturating_sub(within);
                    if states(value.clone(), depth)? {
                        self.rows.passes(place);
                    }
                    value.skip_value(depth)?;
                    after_member(&mut value)?;
                }
            }
            (read, place) = loop {
                let Some(outer) = within.checked_sub(1) else {
                    return Ok(());
                };
                let (members, object) = *open.get(outer).ok_or(Refused::Value)?;
                if let Some(name) = value.next_member()? {
                    break match find(members, name) {
                        Some((at, read)) => (read, at.saturating_add(usize::from(members.at))),
                        None => (Read::Leaf(Leaf::Over), object),
                    };
                }
                within = outer;
                after_member(&mut value)?;
            };
        }
    }

    /// The word or the whole number next in `lex`, handed to the rows as `form`'s, of the id
    /// `named` where an object of ids states it.
    // Out of line, as `find` is.
    #[inline(never)]
    fn read_one(
        &mut self,
        form: ValueForm,
        named: Option<Json5Str<'t>>,
        lex: &mut Lexer<'t>,
    ) -> Result<(), Refused> {
        let (mut id_room, mut word_room) = (KnownRoom::new(), KnownRoom::new());
        let id = match named {
            Some(name) => name.text_in(&mut id_room).ok_or(Refused::Value)?,
            None => "",
        };
        let value = if lex.at_string() {
            OneValue::Word(
                lex.string()?
                    .text_in(&mut word_room)
                    .ok_or(Refused::Value)?,
            )
        } else if form.is_micros() {
            OneValue::Whole(read_micros(lex)?)
        } else {
            OneValue::Whole(read_whole(lex)?)
        };
        self.rows.take(form, id, value)
    }
}

/// A stretch of time that no session outlives, in microseconds: the most an `i64` holds.
const NO_END_US: u64 = i64::MAX as u64;

/// The number next, as zenoh reads a stretch of time its config holds as an `i64` of microseconds:
/// cut toward zero to a whole number, one past the `i64` as the most it holds, and a negative one as
/// a wait with no end (`io/zenoh-transport/src/manager.rs` @ `fn duration_from_i64us(`).
fn read_micros(lex: &mut Lexer<'_>) -> Result<u64, Refused> {
    if !lex.at_number() {
        return Err(Refused::Value);
    }
    micros_of(lex.number()?).ok_or(Refused::Value)
}

/// [`read_micros`] of the text of a number; `None` for one zenoh's reader refuses: a hexadecimal one
/// that has a sign or more than 32 bits, and one a double does not hold.
fn micros_of(text: &str) -> Option<u64> {
    if let Some(hex) = text.strip_prefix("0x").or_else(|| text.strip_prefix("0X")) {
        return u32::from_str_radix(hex, 16).ok().map(u64::from);
    }
    let (negative, size) = match text.strip_prefix('-') {
        Some(size) => (true, size),
        None => (false, text.strip_prefix('+').unwrap_or(text)),
    };
    let micros = match size {
        "NaN" => 0,
        "Infinity" => NO_END_US,
        _ => whole_part(size)?.min(NO_END_US),
    };
    Some(if negative && micros != 0 {
        NO_END_US
    } else {
        micros
    })
}

/// The whole part of the decimal number `size`, which has no sign, the most a `u64` holds for one
/// past it; `None` for one of more digits than a double has places.
fn whole_part(size: &str) -> Option<u64> {
    const MOST_PLACES: usize = 309;
    let (digits, exponent) = size.split_once(['e', 'E']).unwrap_or((size, "0"));
    let (whole, fraction) = digits.split_once('.').unwrap_or((digits, ""));
    let places =
        i64::from(exponent.parse::<i32>().ok()?).saturating_add_unsigned(whole.len() as u64);
    let mut digits = whole.chars().chain(fraction.chars());
    let (mut value, mut held) = (0u64, 0usize);
    for _ in 0..places {
        let digit = match digits.next() {
            Some(digit) => digit.to_digit(10)?,
            None if value == 0 => break,
            None => 0,
        };
        value = value.saturating_mul(10).saturating_add(u64::from(digit));
        if value != 0 {
            held = held.saturating_add(1);
        }
        if held > MOST_PLACES {
            return None;
        }
    }
    Some(value)
}

/// `null`, zenoh's spelling of a value left unset, read: `true`; `false`, with nothing read, for
/// a value that is no keyword; `Refused` for `true` or `false`, which no value read here is.
pub(crate) fn read_null(lex: &mut Lexer<'_>) -> Result<bool, Refused> {
    if !at_keyword(lex) {
        return Ok(false);
    }
    match lex.keyword()? {
        Json5Keyword::Null => Ok(true),
        Json5Keyword::True | Json5Keyword::False => Err(Refused::Value),
    }
}

/// A value that states nothing, next in `lex`: `null`, or the text of the table `text` names;
/// any other is refused.
fn read_unset(text: Option<IdAt>, lex: &mut Lexer<'_>) -> Result<(), Refused> {
    let unset = read_null(lex)?
        || match text {
            Some(text) if lex.at_string() => is_text(lex.string()?, text),
            _ => false,
        };
    unset.then_some(()).ok_or(Refused::Value)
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
    Walk { keys, rows }.read(lex)?;
    lex.skip_trivia()?;
    if lex.at_end() {
        Ok(())
    } else {
        Err(Refused::Value)
    }
}

/// The name at `at` of an object is read; a second reading is refused, as zenoh refuses a field
/// stated twice.
fn mark(seen: &mut u64, at: usize) -> Result<(), Refused> {
    let bit = u32::try_from(at)
        .ok()
        .and_then(|at| 1u64.checked_shl(at))
        .ok_or(Refused::Value)?;
    if *seen & bit != 0 {
        return Err(Refused::Value);
    }
    *seen |= bit;
    Ok(())
}

/// Whether the next value is a keyword: `true`, `false` or `null`.
pub(crate) fn at_keyword(lex: &Lexer<'_>) -> bool {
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
        // zenoh takes `null` for a value left unset, and for a mode's list of endpoints, but not
        // for the list of every mode, which it holds with no word for one it was not given.
        if matches!(form, Form::Endpoints(_)) && at_keyword(lex) {
            return Err(Refused::Value);
        }
        return Ok(Stated::One(read_value(form, lex, depth)?));
    }
    let inner = depth.checked_sub(1).ok_or(Refused::Value)?;
    open_object(lex)?;
    let mut values = [Value::Nothing; 3];
    let mut seen = 0u64;
    while let Some(name) = lex.next_member()? {
        let at = WhatAmI::NAMES
            .iter()
            .position(|mode| name.eq_str(mode))
            .ok_or(Refused::Value)?;
        mark(&mut seen, at)?;
        let slot = values.get_mut(at).ok_or(Refused::Value)?;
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
            _ => Err(Refused::Value),
        };
    }
    match form {
        Form::Mode if lex.at_string() => {
            let mode = lex.string()?;
            ["client", "peer"]
                .into_iter()
                .find(|known| mode.eq_str(known))
                .map(Value::Literal)
                .ok_or(Refused::Value)
        }
        Form::Endpoints(list) if depth > 0 && lex.peek() == Some(b'[') => read_endpoints(list, lex),
        Form::Int32 if lex.at_number() => {
            let number = signed_of(lex.number()?).ok_or(Refused::Value)?;
            i32::try_from(number).map_err(|_| Refused::Value)?;
            Ok(Value::Number(number))
        }
        Form::Millis => i64::try_from(read_whole(lex)?)
            .map(Value::Number)
            .map_err(|_| Refused::Value),
        Form::GroupAddress if lex.at_string() => {
            let group = Value::Group(lex.string()?);
            judge_group_address(group)?;
            Ok(group)
        }
        _ => Err(Refused::Value),
    }
}

/// Whether `group`, the address of a scouting group as its key takes it, is one a scout asks, by
/// the one reading a scout and an open's lookup read the key by (`crate::scout`).
fn judge_group_address(group: Value<'_>) -> Result<(), Refused> {
    let mut text = LocatorText::new();
    group.write_text(&mut text).map_err(|_| Refused::Value)?;
    #[cfg(feature = "open-table-tool")]
    if crate::open_table::values::is_the_devices_to_fill(&text) {
        return Ok(());
    }
    read_udp_endpoint(&text, PairRule::OF_THE_BUILD)
        .map(|_| ())
        .map_err(|_| Refused::Value)
}

/// Whether `locator` is an endpoint of `list` some open of this build takes, by the open's own
/// judgement of it: a group to join by the reading its join is made of, and every other by the
/// one judgement of an open's endpoints (`crate::endpoint::checked`), which refuses the open for a
/// text it refuses. A `udp/` endpoint that names an interface is a group's to listen on alone: to
/// connect to it is one dialled out of that interface, or the group of a session that joins one it
/// connects to. What only the session tells (its role, `listen-port-zero`, whether its transport
/// carries datagrams) stays the open's to refuse. A `?` or a `#` with nothing after it is
/// taken, as the open reads it as none written; one that writes a value the open would read as none
/// or as another's ([`loses_no_value`]) is refused.
fn judge_locator(list: Listed, locator: Json5Str<'_>) -> Result<(), Refused> {
    let written;
    let text = match locator.plain() {
        Some(text) => text,
        None => {
            written = wz_session_core::json5_rows::decoded(locator)?;
            &written
        }
    };
    // A text a table leaves to the device is an endpoint once the device filled it, which the open
    // of the table judges as any other; an open of this config itself refuses it.
    #[cfg(feature = "open-table-tool")]
    if crate::open_table::values::is_the_devices_to_fill(text) {
        return Ok(());
    }
    if !loses_no_value(text) {
        return Err(Refused::Value);
    }
    let takes = |side| crate::endpoint::checked(text, side).is_ok();
    let group = crate::session::is_group_endpoint(text);
    let joins = || parse_group_locator(text, PairRule::OF_THE_BUILD).is_ok();
    let taken = match list {
        Listed::Connect => takes(Side::Dial) || takes(Side::Peer) || (group && joins()),
        Listed::Listen if group => joins(),
        Listed::Listen => takes(Side::Listen {
            port_zero: true,
            udp: true,
        }),
    };
    taken.then_some(()).ok_or(Refused::Value)
}

/// Whether each value the metadata and the config of `endpoint` write is under a name and in its own
/// span. A pair of no name is one no link reads, which pico's reading ends at
/// (`vendor/zenoh-pico/src/protocol/config.c` @ `if (found == false) {`). A `?` after the `#` opens
/// no metadata: here it would be of the value before it, and pico reads the whole into the address
/// (`vendor/zenoh-pico/src/link/endpoint.c` @
/// `const char *p_end = (char *)memchr(p_start, (int)LOCATOR_METADATA_SEPARATOR, curr_len);`),
/// whose port it then refuses. zenoh takes neither.
fn loses_no_value(endpoint: &str) -> bool {
    let nameless = |span: &str| {
        span.as_bytes()
            .split(|byte| *byte == b';')
            .any(|pair| pair.first() == Some(&b'='))
    };
    let (before, config) = endpoint.split_once('#').unwrap_or((endpoint, ""));
    let metadata = before.split_once('?').map(|(_, metadata)| metadata);
    !nameless(metadata.unwrap_or_default())
        && !nameless(config)
        && (metadata.is_some() || !config.contains('?'))
}

/// An array of locators, each a string the open reads ([`judge_locator`]): its text and how many
/// it names. A list of none states nothing.
fn read_endpoints<'t>(list: Listed, lex: &mut Lexer<'t>) -> Result<Value<'t>, Refused> {
    lex.consume(b'[', "[ opening a list of locators")?;
    let from = lex.clone();
    let mut count = 0usize;
    while let Some(locator) = next_locator(lex)? {
        judge_locator(list, locator)?;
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
        return Err(Refused::Value);
    }
    let locator = lex.string()?;
    lex.skip_trivia()?;
    match lex.peek() {
        Some(b',') => lex.bump(),
        Some(b']') => {}
        _ => return Err(Refused::Value),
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

    /// Every member of the table is heard, refused or told: one no reader reads is named in the log
    /// by its own path where it states something, and by nothing where it states none; a list of
    /// links is the open's to judge. Turned red by a member added to the table that is stepped over
    /// without its name kept, by one told under another's name, or by a default told of.
    #[cfg(feature = "log-sink")]
    #[test]
    fn no_member_no_reader_reads_is_silent() {
        fn within(path: &str, value: &str) -> String {
            let opened = path.split('/').map(|name| std::format!("{{ {name}: "));
            let closed = " }".repeat(path.split('/').count());
            opened.collect::<String>() + value + &closed
        }
        let told = |document: &str| {
            let mut keys = DocumentKeys::new();
            let mut forms = Forms::default();
            read_document(&mut Lexer::new(document), Some(&mut keys), &mut forms).expect(document);
            let mut told = forms.1.names().join(" ");
            if !told.is_empty() {
                told.push(' ');
            }
            told
        };
        let mut passed = 0;
        for (place, read) in TABLE.reads.iter().enumerate().take(MEMBERS) {
            if !matches!(
                read,
                Read::Over(..) | Read::Leaf(Leaf::Over | Leaf::Guard(_))
            ) {
                continue;
            }
            passed += 1;
            let path = crate::told_names::name_of(place, write_path);
            for nothing in ["null", "false", "{}", "[]", "{ a: null, b: { c: false } }"] {
                assert_eq!(told(&within(&path, nothing)), "", "{path}: {nothing}");
            }
            for something in ["1", "true", "'x'", "['x']", "{ a: null, b: { c: 0 } }"] {
                let named = if matches!(read, Read::Leaf(Leaf::Guard(Guard::Protocols))) {
                    String::new()
                } else {
                    std::format!("{path} ")
                };
                assert_eq!(
                    told(&within(&path, something)),
                    named,
                    "{path}: {something}"
                );
            }
        }
        assert!(
            passed > 80,
            "CONTROL: the table's members were asked: {passed}"
        );
    }

    /// A name of zenoh's within an object no reader reads is told by its own path, however its text is
    /// written; one zenoh has not, and a value that is no object, by the object's. None is refused,
    /// nor one stated twice, as nothing of them is read. Turned red by a table of an object left out,
    /// by a path that ends at the object, or by an object of these read as one whose names are.
    #[cfg(feature = "log-sink")]
    #[test]
    fn a_name_no_reader_reads_is_told_to_its_end() {
        for (document, told) in [
            (
                "{ transport: { unicast: { accept_pending: 1, max_links: 2, qos: { enabled: true } } } }",
                "transport/unicast/accept_pending transport/unicast/max_links \
                 transport/unicast/qos/enabled",
            ),
            (
                "{ transport: { unicast: { 'max\\u005flinks': 2, bogus: 1, max_links: 3 } } }",
                "transport/unicast transport/unicast/max_links",
            ),
            ("{ transport: { unicast: 7, }, }", "transport/unicast"),
            (
                "{ transport: { unicast: { qos: 7, open_timeout: null, max_links: 1, }, }, }",
                "transport/unicast/max_links transport/unicast/qos",
            ),
            (
                "{ routing: { router: { linkstate: { transport_weights: [1] }, x: 1 }, \
                   interests: { timeout: 5 } }, qos: { network: [1] } }",
                "qos/network routing/interests/timeout routing/router \
                 routing/router/linkstate/transport_weights",
            ),
            (
                "{ transport: { link: { tls: { verify_name_on_connect: true }, rx: { buffer_size: 1 }, \
                   tx: { queue: { size: { data: 4 } } } } } }",
                "transport/link/rx/buffer_size transport/link/tls/verify_name_on_connect \
                 transport/link/tx/queue/size/data",
            ),
            (
                "{ metadata: { name: 'x' }, plugins: { rest: { port: 1 } } }",
                "metadata plugins",
            ),
        ] {
            let mut keys = DocumentKeys::new();
            let mut forms = Forms::default();
            read_document(&mut Lexer::new(document), Some(&mut keys), &mut forms).expect(document);
            let mut names = forms.1.names();
            names.sort();
            assert_eq!(names.join(" "), told, "{document}");
        }
        // A config holds them for as long as it stands.
        assert_eq!(size_of::<Unread>(), 24);
    }

    /// A runtime's document is told the names of its own object a runtime does not read, one the
    /// table does not hold among them, as such. Turned red by a runtime's walk that keeps no name.
    #[cfg(feature = "log-sink")]
    #[test]
    fn a_runtimes_document_is_told_the_names_it_does_not_read() {
        let mut forms = Forms::default();
        let document = "{ mode: 'peer', bogus: 1, transport: { link: null }, zext: null }";
        read_document(&mut Lexer::new(document), None, &mut forms).expect("JSON5");
        assert_eq!(forms.1.names(), ["mode", "a name zenoh's config has not"]);
    }

    /// Every object of the table, by its path.
    fn objects() -> Vec<(String, &'static [Member])> {
        fn below(
            path: &str,
            members: &'static [Member],
            all: &mut Vec<(String, &'static [Member])>,
        ) {
            all.push((path.into(), members));
            for member in members {
                if let Node::Object(Names::Members(inner), _) | Node::Over(inner, _) = member.node {
                    below(&std::format!("{path}/{}", member.name), inner, all);
                }
            }
        }
        let mut all = Vec::new();
        below("", TOP, &mut all);
        all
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
                if let Node::Leaf(Leaf::Key { key, .. }) = member.node {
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
            assert_eq!(usize::from(placed.len), source.len(), "{path}");
            for (place, member) in (usize::from(placed.at)..).zip(source) {
                let path = alloc::format!("{path}/{}", member.name);
                assert_eq!(TABLE.place(placed, member.name), Some(place), "{path}");
                match (member.node, TABLE.reads[place]) {
                    (Node::Object(names, or_null), Read::Object(placed_names, placed_or_null)) => {
                        assert_eq!(or_null, placed_or_null, "{path}");
                        match (names, placed_names) {
                            (Names::Members(inner), Names::Members(at)) => same(&path, inner, at),
                            (Names::Ids(form), Names::Ids(placed_form)) => {
                                assert_eq!(form, placed_form, "{path}");
                            }
                            _ => panic!("{path} holds other names than the source says"),
                        }
                    }
                    (Node::Over(inner, guard), Read::Over(at, placed_guard)) => {
                        assert_eq!(guard, placed_guard, "{path}");
                        same(&path, inner, at);
                    }
                    (Node::Unset(Some(text)), Read::Unset(Some(name))) => {
                        let found = place_of(&TABLE.text, &[name], text.as_bytes());
                        assert_eq!(found, Some(0), "{path}");
                    }
                    (Node::Unset(None), Read::Unset(None)) => {}
                    (Node::Leaf(leaf), Read::Leaf(placed_leaf)) => {
                        assert_eq!(leaf, placed_leaf, "{path}");
                    }
                    _ => panic!("{path} is read otherwise than the source says"),
                }
            }
        }
        same("", TOP, TOP_MEMBERS);
        assert_eq!(MEMBERS, TABLE.names.len());
        // `listen`, `transport` and `enabled`, among others, are named more than once.
        const { assert!(TEXT < ROOM.text) };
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
                if let Node::Leaf(Leaf::Key { key, .. }) = member.node {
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

    /// What a walk hands its reader of rows.
    #[derive(Clone, Debug, PartialEq, Eq)]
    enum Handed {
        /// A word, of the id of an object of them or of none.
        Word(ValueForm, alloc::string::String, alloc::string::String),
        /// A whole number, as a word is.
        Whole(ValueForm, alloc::string::String, u64),
        /// A member of a grammar of its own, stepped over.
        #[cfg(wz_document_rows)]
        Rows(RowsForm),
    }

    /// Each value a walk hands its reader of rows, in the document's order.
    #[derive(Default)]
    struct Forms(Vec<Handed>, #[cfg(feature = "log-sink")] Unread);

    impl<'t> ReadsRows<'t> for Forms {
        fn guards(&mut self, _: Guard, _: Lexer<'t>, _: usize) {}

        #[cfg(feature = "log-sink")]
        fn passes(&mut self, place: usize) {
            self.1.note(place);
        }

        fn take(&mut self, form: ValueForm, id: &str, value: OneValue<'_>) -> Result<(), Refused> {
            self.0.push(match value {
                OneValue::Word(word) => Handed::Word(form, id.into(), word.into()),
                OneValue::Whole(whole) => Handed::Whole(form, id.into(), whole),
            });
            Ok(())
        }

        #[cfg(wz_document_rows)]
        fn read_rows(&mut self, form: RowsForm, lex: &mut Lexer<'t>) -> Result<(), Refused> {
            self.0.push(Handed::Rows(form));
            Ok(lex.skip_value(MEMBER_DEPTH)?)
        }
    }

    /// What is read from `text` walked as a config's document, and the number of keys it
    /// wrote, or `None` for a document the walk refused.
    fn config_walk(text: &str) -> Option<(Vec<Handed>, usize)> {
        let mut keys = DocumentKeys::new();
        let mut forms = Forms::default();
        read_document(&mut Lexer::new(text), Some(&mut keys), &mut forms).ok()?;
        Some((forms.0, keys.read().len()))
    }

    /// What is read from `text` walked as a runtime's document, or `None` for one refused.
    fn runtime_walk(text: &str) -> Option<Vec<Handed>> {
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
        let node = |name: &str| {
            let member = ZEXT.iter().find(|member| member.name == name)?;
            Some(member.node)
        };
        // The forms of the rows `zext` holds: `scouting/gossip` is a row of its own place.
        #[cfg(any(
            feature = "key-wire-forms",
            feature = "entity-link-table",
            feature = "session-groups",
            feature = "config-e2e"
        ))]
        let form = |name: &str| match node(name)? {
            Node::Leaf(Leaf::Rows(form)) => Some(form),
            _ => panic!("{name} is a member of zext not read into rows"),
        };
        for (name, value) in [
            ("version", ValueForm::Version),
            ("transport", ValueForm::Transport),
            ("profile", ValueForm::Profile),
            ("owned-address", ValueForm::OwnedAddress),
        ] {
            let read = matches!(node(name), Some(Node::Leaf(Leaf::Value(form))) if form == value);
            assert!(read, "{name}");
        }
        for (name, value) in [
            ("policies", ValueForm::Policies),
            ("limits", ValueForm::Limits),
        ] {
            let read =
                matches!(node(name), Some(Node::Object(Names::Ids(form), _)) if form == value);
            assert!(read, "{name}");
        }
        #[cfg(feature = "key-wire-forms")]
        assert_eq!(form("key-ids"), Some(RowsForm::KeyIds));
        #[cfg(not(feature = "key-wire-forms"))]
        assert!(node("key-ids").is_none());
        #[cfg(feature = "entity-link-table")]
        assert_eq!(form("link-sets"), Some(RowsForm::LinkSets));
        #[cfg(not(feature = "entity-link-table"))]
        assert!(node("link-sets").is_none());
        assert!(node("entity-links").is_none());
        #[cfg(feature = "session-groups")]
        assert_eq!(form("groups"), Some(RowsForm::Groups));
        #[cfg(not(feature = "session-groups"))]
        assert!(node("groups").is_none());
        #[cfg(feature = "config-e2e")]
        assert_eq!(form("e2e"), Some(RowsForm::E2e));
        #[cfg(not(feature = "config-e2e"))]
        assert!(node("e2e").is_none());
        #[cfg(not(feature = "listen-set"))]
        assert!(node("listen-entries").is_none());
        assert!(ZEXT.iter().all(|member| match member.node {
            Node::Object(names, _) => matches!(names, Names::Ids(_)),
            Node::Leaf(Leaf::Value(_)) => true,
            #[cfg(wz_document_rows)]
            Node::Leaf(Leaf::Rows(_)) => true,
            #[cfg(feature = "listen-set")]
            Node::Leaf(Leaf::ListenEntries) => member.name == "listen-entries",
            _ => false,
        }));
    }

    /// The waits of `transport/link/tx/queue/congestion_control` are handed on as whole numbers,
    /// and every other member zenoh has on the way to them, whole objects among them, is stepped
    /// over; a name zenoh does not have there, a wait stated twice, or by a word, a truth value or
    /// `null`, is refused. A runtime's document steps over `transport` whole. Turned red by a
    /// `transport` stepped over whole, which takes a wait and says nothing, or by a member of
    /// zenoh's left out of the table.
    #[test]
    fn the_waits_of_a_congested_queue_are_read_from_the_transport_member() {
        let queue = |congestion: &str| {
            alloc::format!(
                "{{ transport: {{ unicast: {{ max_links: 1 }}, multicast: {{}}, auth: {{}},
                    shared_memory: {{ enabled: false }}, link: {{ protocols: ['tcp'], rx: {{}},
                    tls: {{}}, tcp: {{}}, unixpipe: {{}}, tx: {{ lease: 1000, keep_alive: 4,
                    sequence_number_resolution: '32bit', batch_size: 65535, threads: 3,
                    queue: {{ size: {{ data: 2 }}, batching: {{}}, allocation: {{ mode: 'lazy' }},
                    congestion_control: {{ {congestion} }} }} }} }} }} }}"
            )
        };
        let whole = |form, value| Handed::Whole(form, "".into(), value);
        let both = queue(
            "drop: { wait_before_drop: 500000, max_wait_before_drop_fragments: 1 },
             block: { wait_before_close: 700000 }",
        );
        assert_eq!(
            config_walk(&both),
            Some((
                vec![
                    whole(ValueForm::WaitBeforeDrop, 500_000),
                    whole(ValueForm::MaxWaitBeforeDropFragments, 1),
                    whole(ValueForm::WaitBeforeClose, 700_000)
                ],
                0
            ))
        );
        assert_eq!(runtime_walk(&both), Some(vec![]));
        assert_eq!(config_walk(&queue("")), Some((vec![], 0)), "states no wait");
        for refused in [
            "drop: { wait_before_drop: 1, wait_before_drop: 1 }",
            "drop: { wait_before_drop: null }",
            "drop: { max_wait_before_drop_fragments: true }",
            "block: { wait_before_close: 1e999 }",
            "block: null",
            "drop: { wait_before_dorp: 1 }",
            "block: { wait_before_drop: 1 }",
            "drops: {}",
        ] {
            assert_eq!(config_walk(&queue(refused)), None, "{refused}");
        }
        assert_eq!(config_walk("{ transport: { links: {} } }"), None);
        let waits = |text: &str| {
            let wait = config_walk(&queue(&alloc::format!(
                "block: {{ wait_before_close: {text} }}"
            )));
            assert_eq!(
                wait,
                micros_of(text).map(|us| (vec![whole(ValueForm::WaitBeforeClose, us)], 0)),
                "{text}"
            );
        };
        for text in [
            "0",
            "500000",
            "5e5",
            "-1",
            "1.5",
            "0x10",
            "9223372036854775808",
        ] {
            waits(text);
        }
    }

    /// A stretch of time is read as zenoh reads an `i64` of microseconds: cut toward zero, whatever
    /// its form, one past the `i64` as the most it holds and a negative one as no end. Turned red by a
    /// fraction or an exponent refused or rounded, a negative one read as its size, or a zero of
    /// either sign read as no end.
    #[test]
    fn a_wait_in_microseconds_is_read_as_zenoh_reads_it() {
        for (text, read) in [
            ("0", Some(0)),
            ("-0", Some(0)),
            ("500000", Some(500_000)),
            ("+500000", Some(500_000)),
            ("5e5", Some(500_000)),
            ("5E+5", Some(500_000)),
            (".5e6", Some(500_000)),
            ("5000000e-1", Some(500_000)),
            ("500000.9", Some(500_000)),
            ("500000.", Some(500_000)),
            ("0.9", Some(0)),
            ("-0.9", Some(0)),
            ("-1", Some(NO_END_US)),
            ("-1e-1", Some(0)),
            ("0x7a120", Some(500_000)),
            ("0XFFFFFFFF", Some(0xffff_ffff)),
            ("0x100000000", None),
            ("-0x1", None),
            ("9223372036854775807", Some(NO_END_US)),
            ("9223372036854775808", Some(NO_END_US)),
            ("99999999999999999999999", Some(NO_END_US)),
            ("1e300", Some(NO_END_US)),
            ("1e999", None),
            ("0e999", Some(0)),
            ("1e-999", Some(0)),
            ("Infinity", Some(NO_END_US)),
            ("-Infinity", Some(NO_END_US)),
            ("NaN", Some(0)),
        ] {
            assert_eq!(micros_of(text), read, "{text}");
        }
    }

    /// One walk reads a config's document: the keys into the keys, the members of `zext` into the
    /// rows in the document's order, and refuses a member stated twice and a name the table does
    /// not hold, in `zext` as at the top. `zext: null` states nothing and is not counted. Turned
    /// red by a walk that counts `zext: null` as a statement, or that steps over a name of
    /// `zext` it does not know.
    #[test]
    fn a_configs_document_is_walked_once_by_the_table() {
        let version = Handed::Whole(ValueForm::Version, "".into(), 1);
        let profile = Handed::Word(ValueForm::Profile, "".into(), "one".into());
        assert_eq!(
            config_walk("{ zext: { version: 1, limits: {} }, mode: \"peer\" }"),
            Some((vec![version], 1))
        );
        assert_eq!(config_walk("{ zext: null }"), Some((vec![], 0)));
        assert_eq!(
            config_walk("{ zext: { profile: 'one' }, zext: null }"),
            Some((vec![profile.clone()], 0))
        );
        assert_eq!(
            config_walk("{ zext: null, zext: { profile: 'one' } }"),
            Some((vec![profile], 0))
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
            Some((vec![Handed::Rows(RowsForm::Gossip)], 1))
        );
        #[cfg(not(feature = "gossip"))]
        assert_eq!(
            config_walk("{ scouting: { timeout: 10, gossip: {} } }"),
            Some((vec![], 1))
        );
    }

    /// A config's document is taken in every form of JSON5, and refused where zenoh refuses it, but
    /// for an endpoint pico opens that loses no value by it, which is taken. Turned red by a form of
    /// JSON5 refused, by a `?` or a `#` with nothing after it refused, by an endpoint taken that
    /// writes a value nothing reads, or by `null` for the endpoints of every mode.
    #[test]
    fn a_document_is_taken_unless_it_states_what_nothing_reads() {
        for (text, taken) in [
            (r"{mode:'\x70eer'}", true),
            (r"{mode:'\peer'}", true),
            ("{mode:'pe\\\u{2028}er'}", true),
            (r"{\u006dode:'peer'}", true),
            (r"{metadata:{x:'\v'}}", true),
            ("{metadata:{\u{e9}:1}}", true),
            ("{metadata:{x:[Infinity,-NaN]}}", true),
            ("{// a comment\rmode:'peer'}", true),
            ("\u{b}{\u{a0}mode:'peer'\u{3000}}", true),
            ("{scouting:{timeout:Infinity}}", false),
            ("{connect:{timeout_ms:-Infinity}}", false),
            ("{connect:{timeout_ms:NaN}}", false),
            (r"{mode:'\1'}", false),
            // The grammar's numbers begin with no `0` before a digit, and its strings end on their
            // line: in a member read, and in one stepped over.
            ("{scouting:{timeout:100}}", true),
            ("{scouting:{timeout:0100}}", false),
            ("{metadata:{x:7}}", true),
            ("{metadata:{x:007}}", false),
            ("{metadata:{x:'a\\\nb'}}", true),
            ("{metadata:{x:'a\nb'}}", false),
            ("{metadata:{x:\"a\rb\"}}", false),
            ("{metadata:{'x\n':1}}", false),
            ("{\u{e9}:1}", false),
            ("{connect:{endpoints:['tcp/127.0.0.1:1']}}", true),
            ("{connect:{endpoints:['tcp/127.0.0.1:1#iface=lo']}}", true),
            // Nothing after the separator: pico reads no pair and opens, and no value is written.
            ("{connect:{endpoints:['tcp/127.0.0.1:1#']}}", true),
            ("{connect:{endpoints:['tcp/127.0.0.1:1?']}}", true),
            ("{connect:{endpoints:['tcp/127.0.0.1:1?rel=1#']}}", true),
            ("{connect:{endpoints:['tcp/127.0.0.1:1?#iface=lo']}}", true),
            ("{listen:{endpoints:['tcp/127.0.0.1:1#']}}", true),
            // A pair with no `=`, an empty one among them: pico refuses the open.
            ("{connect:{endpoints:['tcp/127.0.0.1:1#;']}}", false),
            ("{connect:{endpoints:['tcp/127.0.0.1:1?;']}}", false),
            // A value under no name: pico opens and drops it.
            ("{connect:{endpoints:['tcp/127.0.0.1:1#=lo']}}", false),
            (
                "{connect:{endpoints:['tcp/127.0.0.1:1#iface=lo;=1']}}",
                false,
            ),
            ("{connect:{endpoints:['tcp/127.0.0.1:1?=1']}}", false),
            (
                "{connect:{endpoints:['tcp/127.0.0.1:1?rel=1#iface=lo']}}",
                true,
            ),
            // Metadata after the config: pico finds no port in the address and refuses the open.
            (
                "{connect:{endpoints:['tcp/127.0.0.1:1#iface=lo?rel=1']}}",
                false,
            ),
            ("{connect:{endpoints:[]}}", true),
            ("{connect:{endpoints:null}}", false),
            ("{listen:{endpoints:null}}", false),
            ("{connect:{endpoints:{peer:null}}}", true),
            ("{connect:{timeout_ms:null}}", true),
        ] {
            assert_eq!(config_walk(text).is_some(), taken, "{text:?}");
        }
    }

    /// A runtime's document is walked for its `zext` member alone: every other member is a
    /// session's, stepped over and still checked, a name the table does not hold among them, and
    /// `zext` is held to what a config's is. Turned red by a runtime's walk that reads
    /// `scouting/gossip` or a key, or that refuses a member of zenoh's it does not read.
    #[test]
    fn a_runtimes_document_is_walked_for_its_zext_member_alone() {
        let limit = Handed::Whole(ValueForm::Limits, "a".into(), 1);
        assert_eq!(
            runtime_walk("{ mode: 1, unknown: [], zext: { limits: { a: 1 } } }"),
            Some(vec![limit.clone()])
        );
        assert_eq!(
            runtime_walk("{ scouting: { gossip: { bogus: 1 } }, mode: 1, mode: 2 }"),
            Some(vec![])
        );
        assert_eq!(
            runtime_walk("{ zext: { limits: { a: 1 } }, zext: null }"),
            Some(vec![limit])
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
            fn guards(&mut self, _: Guard, _: Lexer<'t>, _: usize) {}

            #[cfg(feature = "log-sink")]
            fn passes(&mut self, _: usize) {}

            fn take(&mut self, _: ValueForm, _: &str, _: OneValue<'_>) -> Result<(), Refused> {
                Err(Refused::Value)
            }

            #[cfg(wz_document_rows)]
            fn read_rows(&mut self, _: RowsForm, _: &mut Lexer<'t>) -> Result<(), Refused> {
                Err(Refused::Value)
            }
        }
        for text in [
            "{ zext: { version: 1 } }",
            "{ zext: { limits: { a: 1 } } }",
            #[cfg(feature = "key-wire-forms")]
            "{ zext: { 'key-ids': {} } }",
        ] {
            let mut keys = DocumentKeys::new();
            assert!(read_document(&mut Lexer::new(text), Some(&mut keys), &mut Refusing).is_err());
            assert!(read_document(&mut Lexer::new(text), None, &mut Refusing).is_err());
        }
    }

    /// The loop goes on with the object around the one it leaves: its members after an inner
    /// object are its own, still each once, at every depth of the table; an object of ids hands
    /// each id with its value, its escapes resolved, and leaves an id stated twice to the reader
    /// of rows. Turned red by a loop that leaves two objects at one `}`, that forgets which members
    /// of the outer object it read, or that takes the names of one for those of the other.
    #[test]
    fn a_member_after_an_inner_object_is_the_outer_ones() {
        assert_eq!(
            config_walk(
                "{ scouting: { multicast: { enabled: true }, timeout: 10, }, mode: 'peer', }"
            ),
            Some((vec![], 3))
        );
        assert_eq!(
            config_walk(
                r#"{ zext: { policies: { a: "b", "\u0061": 'c' }, limits: { d: 2 }, version: 1 } }"#
            ),
            Some((
                vec![
                    Handed::Word(ValueForm::Policies, "a".into(), "b".into()),
                    Handed::Word(ValueForm::Policies, "a".into(), "c".into()),
                    Handed::Whole(ValueForm::Limits, "d".into(), 2),
                    Handed::Whole(ValueForm::Version, "".into(), 1),
                ],
                0
            ))
        );
        for refused in [
            "{ scouting: { timeout: 10, multicast: { enabled: true }, timeout: 10 } }",
            "{ scouting: { multicast: { enabled: true } }, scouting: {} }",
            "{ scouting: { multicast: { enabled: true }, enabled: true } }",
            "{ zext: { limits: { a: 1 }, limits: { b: 1 } } }",
            "{ zext: { limits: { a: 1 }, a: 1 } }",
            "{ zext: { limits: { a: 1 } }",
            "{ zext: { limits: { a: 1 } } } }",
            "{ zext: { limits: { a: 1 } limits: {} } }",
            "{ zext: { limits: [] } }",
            "{ zext: { limits: null } }",
            "{ zext: { policies: { a: true } } }",
            "{ zext: { version: {} } }",
        ] {
            assert_eq!(config_walk(refused), None, "{refused}");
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
