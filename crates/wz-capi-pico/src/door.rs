// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The doors that declare an entity of a session, as rows of one body.
//!
//! zenoh-pico's declaration doors each take the closure, read the options or their defaults and
//! call the session's one declare of the kind (`vendor/zenoh-pico/src/api/api.c` @
//! `_z_closure_sample_t closure = callback->_this._val;`), and its background door is the owned
//! door with no out-parameter (`@ return z_declare_subscriber(zs, NULL, keyexpr, callback, options);`).
//! Here the moves every such door makes are one body, [`declare`], and a door is a
//! [`DeclareRow`]: whether a closure is moved in, the bytes of the owned block, the kind's
//! declaration, and whether it is a background door. A kind that writes its own handle has one
//! function, which takes the door's values as they came (in registers, with no record of them
//! written for it) and keeps what differs from kind to kind. A kind whose handle is its row
//! of the session's tables, with a publisher's and a querier's the loan of its key, is data
//! ([`EntityFacts`]), every such kind declared by one body ([`declare_by`]) from its facts.

use core::ffi::c_void;

use core::ptr::NonNull;

use wz_capi_port::{EntityRow, LetGo};
use wz_session_core::link_restriction::{EntityLinks, RowLinks};
use wz_session_core::policy::EntityKeyDeclaration;

use crate::session_ext::EntityKeys;
use wz_session_core::sample::EncodingRef;
pub(crate) use wz_session_core::session_tables::own_key::KeyedKind;
use wz_session_core::session_tables::own_key::{KeyStated, OwnKeyRule};
use wz_session_core::session_tables::KEY_LOAN_WORDS;
use wz_session_core::session_zid::SessionZid;
use wz_session_core::WhatAmI;

use crate::abi::z_loaned_keyexpr_t;
use crate::door_links::DoorLinks;
use crate::encoding::OwnedEncoding;
use crate::entity_handle::EntityHandle;
use crate::keyexpr::DeclaredKeyexpr;
use crate::publication::DoorNode;
use crate::refusal::Door;
use crate::result::{ZResult, Z_ERR_GENERIC, Z_ERR_NULL, Z_OK};
use crate::session::{z_loaned_session_t, EngineHold, Order, PicoSessionHandle, RowAsk};
use crate::write_filter::{FilterHandle, WriteFilter};

/// Whether an entity's retraction names its own key beside its id.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Retraction {
    /// In every role: a token, whose retraction pico makes on the key it was announced on
    /// (`vendor/zenoh-pico/src/net/liveliness.c` @
    /// `_z_declaration_t declaration = _z_make_undecl_token(id, &wireexpr);`).
    #[cfg(feature = "liveliness")]
    NamingKey,
    /// In every role but a client's ([`crate::keyexpr::retraction_names_key`]): a subscriber and
    /// a queryable.
    ByRole,
    /// Never: a liveliness subscriber's Interest ends by its id alone, and so does the one a
    /// publisher's and a querier's write filter asks.
    ById,
}

impl Retraction {
    /// Whether the retraction names the key on a session whose role is `role`; `None` for a
    /// declaration that knows no role of a kind whose retraction reads it, which declares nothing.
    pub(crate) fn names_key(self, role: Option<WhatAmI>) -> Option<bool> {
        match self {
            #[cfg(feature = "liveliness")]
            Self::NamingKey => Some(true),
            Self::ByRole => role.map(crate::keyexpr::retraction_names_key),
            Self::ById => Some(false),
        }
    }
}

/// The kinds whose row keeps the moved closure, or nothing for a token, each with an order of its
/// own ([`Self::order`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ListenerKind {
    /// A subscriber.
    Subscriber,
    /// A queryable.
    #[cfg(feature = "queryable")]
    Queryable,
    /// A history cache's queryable.
    #[cfg(all(feature = "queryable", feature = "replay-cache"))]
    HistoryQueryable,
    /// A liveliness subscriber.
    #[cfg(feature = "liveliness")]
    LivelinessSubscriber,
    /// A token.
    #[cfg(feature = "liveliness")]
    Token,
    /// A kind no session reaches, whose order a door never asks.
    #[cfg(test)]
    Unreached,
}

impl ListenerKind {
    /// The kind's order of the engine, the one move typed by the kind: the moved closure adopted
    /// (null for a kind that takes none), the options read where they lie (null for pico's
    /// defaults), the session's engine, and for a background door the hold its session's close
    /// waits on, which the order's callback lets go of after the closure; or the refusal of a
    /// locality option the enum does not name (`crate::locality::FieldRefusal`), the closure let
    /// go of and nothing declared.
    ///
    /// # Safety
    /// `callback` is a valid moved closure of the kind, null for a token; `options` is null or
    /// valid options of the kind.
    // Out of line where there are kinds to choose from: the orders' frames are none of the
    // declaration's, which goes on into the engine once an order is made.
    #[cfg_attr(any(feature = "queryable", feature = "liveliness"), inline(never))]
    unsafe fn order(
        self,
        callback: *mut c_void,
        options: *const c_void,
        engine: &EngineHold,
        then: Option<LetGo>,
    ) -> Result<Order, crate::locality::FieldRefusal> {
        // SAFETY: the caller's, for the kind of each arm.
        unsafe {
            match self {
                Self::Subscriber => {
                    crate::pubsub::subscriber_order(callback, options, engine, then)
                }
                #[cfg(feature = "queryable")]
                Self::Queryable => crate::query::queryable_order(callback, options, engine, then),
                #[cfg(all(feature = "queryable", feature = "replay-cache"))]
                Self::HistoryQueryable => {
                    crate::query::history_queryable_order(callback, options, engine, then)
                }
                #[cfg(feature = "liveliness")]
                Self::LivelinessSubscriber => {
                    crate::liveliness::liveliness_subscriber_order(callback, options, engine, then)
                }
                #[cfg(feature = "liveliness")]
                Self::Token => crate::liveliness::token_order(callback, options, engine, then),
                #[cfg(test)]
                Self::Unreached => unreachable!("a refused session asks the kind for no order"),
            }
        }
    }
}

/// The kinds whose row keeps what every write or get of the entity is sent with, each with an ask
/// of its own ([`Self::ask`]). Their handle keeps the loan of its key ([`FilterHandle`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum FilterKind {
    /// A publisher.
    Publisher,
    /// A querier.
    #[cfg(feature = "query")]
    Querier,
}

impl FilterKind {
    /// Where the kind's options hold their moved encoding, which the door takes before anything
    /// else.
    const fn encoding_at(self) -> usize {
        use crate::option_fields::field_at;
        match self {
            Self::Publisher => {
                field_at!(crate::pubsub::z_publisher_options_t, encoding: *mut c_void)
            }
            #[cfg(feature = "query")]
            Self::Querier => {
                field_at!(crate::querier::z_querier_options_t, encoding: *mut c_void)
            }
        }
    }

    /// The kind's ask of the engine, the one move typed by the kind: the options read where they
    /// lie (null for pico's defaults), the encoding taken from them, the session's handle and the
    /// one node its door admitted (`None` for every node), or the code of what the session does
    /// not admit, nothing declared.
    ///
    /// # Safety
    /// `options` is null or valid options of the kind.
    // Out of line as [`ListenerKind::order`] is.
    #[cfg_attr(feature = "query", inline(never))]
    unsafe fn ask<'k>(
        self,
        options: *const c_void,
        encoding: Option<EncodingRef<'k>>,
        handle: &PicoSessionHandle,
        node: Option<SessionZid>,
    ) -> Result<RowAsk<'k, 'static>, ZResult> {
        // SAFETY: the caller's, for the kind of each arm.
        unsafe {
            match self {
                Self::Publisher => crate::pubsub::publisher_asks(options, encoding, handle, node),
                #[cfg(feature = "query")]
                Self::Querier => crate::querier::querier_asks(options, encoding, handle, node),
            }
        }
    }
}

/// What a kind's row keeps past its key, as its door reads it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum AskOf {
    /// The moved closure, or nothing for a token.
    Listener(ListenerKind),
    /// What every write or get of the entity is sent with.
    Filter(FilterKind),
}

/// What a kind whose handle is its row of the session's tables differs by: every such kind is
/// declared from its facts by one body ([`declare_by`]), its door by [`declare`]'s. Plain values: a
/// row that held a function or named another row would be written by the loader in a shared library.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct EntityFacts {
    /// The kind whose rule of `entity-key-declaration` decides how much of the key the entity's
    /// own declaration covers and which key it is announced on ([`Self::key_rule`]).
    pub(crate) keyed: KeyedKind,
    /// Whether its retraction names its key.
    pub(crate) retraction: Retraction,
    /// Whether its handle lends its key (`z_subscriber_keyexpr`, `z_queryable_keyexpr`): the loan
    /// is written in the row's own words when it is declared.
    pub(crate) lends_key: bool,
    /// The door a refusal is answered at.
    pub(crate) door: Door,
    /// What its row keeps past its key.
    pub(crate) ask: AskOf,
}

impl EntityFacts {
    /// The kind the closed key set declares an entity of the kind as, whose row names the set it
    /// is declared on: `None` for a liveliness subscriber, whose key is an Interest's pattern and
    /// no data key, as the session's key gate reads the kind of its order.
    #[cfg(feature = "entity-link-table")]
    pub(crate) const fn gated_kind(&self) -> Option<wz_session_core::key_gate::EntityKind> {
        use wz_session_core::key_gate::EntityKind;
        match self.keyed {
            KeyedKind::Subscriber => Some(EntityKind::Subscriber),
            KeyedKind::Queryable => Some(EntityKind::Queryable),
            KeyedKind::Token => Some(EntityKind::LivelinessToken),
            KeyedKind::LivelinessSubscriber => None,
            KeyedKind::Publisher => Some(EntityKind::Publisher),
            KeyedKind::Querier => Some(EntityKind::Querier),
        }
    }

    /// The rule an entity of the kind declares its key by on a session whose
    /// `entity-key-declaration` is `keys`, as the session carries it
    /// (`crate::session_ext::PicoSessionExt::entity_keys`): the build's rule for the kind, with no
    /// reading of the session, where the build's domain of the policy is one value. The one reading
    /// of the policy at a door; every declaration of a kind reads its rule here.
    pub(crate) const fn key_rule(&self, keys: EntityKeys) -> OwnKeyRule {
        self.rule_under(keys.get())
    }

    /// The rule an entity of the kind declares its key by under the value `keys`.
    const fn rule_under(&self, keys: EntityKeyDeclaration) -> OwnKeyRule {
        keys.rule(self.keyed)
    }

    /// Whether the kind is announced on the caller's key on a session whose
    /// `entity-key-declaration` is `keys`; else on its own declaration.
    pub(crate) fn announced_on_callers(&self, keys: EntityKeys) -> bool {
        self.announced_under(keys.get())
    }

    /// Whether the kind is announced on the caller's key under the value `keys`.
    fn announced_under(&self, keys: EntityKeyDeclaration) -> bool {
        self.rule_under(keys).on_callers_key
    }
}

/// The kinds that write their own handle, each with a declaration of its own ([`Self::declare`]).
#[cfg(any(feature = "connectivity", test))]
#[derive(Clone, Copy)]
pub(crate) enum WrittenKind {
    /// A transport listener.
    #[cfg(feature = "connectivity")]
    TransportListener,
    /// A link listener.
    #[cfg(feature = "connectivity")]
    LinkListener,
    /// A link listener lent wz's link event.
    #[cfg(all(feature = "connectivity", feature = "link-event-cause"))]
    ZextLinkListener,
    /// A kind of a test.
    #[cfg(test)]
    Test(DeclareInto),
}

#[cfg(any(feature = "connectivity", test))]
impl WrittenKind {
    /// The kind's declaration: the session and the key the door was handed, the closure it moved
    /// in (null for a kind that takes none), the options read where they lie (null for pico's
    /// defaults), the block it writes the handle into (null for a background door), which it
    /// leaves as it found it when it refuses, and what its door stated beside the options
    /// ([`Stated`]), admitted, or the code an admission answered, which the kind refuses with once
    /// it has let go of what the options moved in.
    ///
    /// # Safety
    /// As [`declare`]'s, for a closure, options and a block of the kind.
    unsafe fn declare(
        self,
        zs: *const z_loaned_session_t,
        keyexpr: *const z_loaned_keyexpr_t,
        callback: *mut c_void,
        options: *const c_void,
        out: *mut c_void,
        stated: Stated,
    ) -> Result<(), ZResult> {
        // SAFETY: the caller's, for the kind of each arm.
        unsafe {
            match self {
                #[cfg(feature = "connectivity")]
                Self::TransportListener => crate::connectivity::declare_transport_listener_row(
                    zs, keyexpr, callback, options, out, stated,
                ),
                #[cfg(feature = "connectivity")]
                Self::LinkListener => crate::connectivity::declare_link_listener_row(
                    zs, keyexpr, callback, options, out, stated,
                ),
                #[cfg(all(feature = "connectivity", feature = "link-event-cause"))]
                Self::ZextLinkListener => crate::connectivity::declare_zext_link_listener_row(
                    zs, keyexpr, callback, options, out, stated,
                ),
                #[cfg(test)]
                Self::Test(kind) => kind(zs, keyexpr, callback, options, out, stated),
            }
        }
    }
}

/// How a kind's declaration hands the door what its owned block holds.
#[derive(Clone, Copy)]
pub(crate) enum Declare {
    /// A handle of the kind's own, which the kind writes whole into the owned block once declared
    /// (a transport or a link events listener's: its session's engine and its id on the session's
    /// face plane). The entity is no row of the session's tables, so the kind has a
    /// declaration of its own and no facts.
    /// A background door hands its kind no block, and the kind keeps what it declared until its
    /// session's end.
    #[cfg(any(feature = "connectivity", test))]
    Written(WrittenKind),
    /// An entity whose handle is its row, declared from its facts; the handle, its session's
    /// engine and its row ([`EntityHandle`]), is written whole as the
    /// block, and none for a background door, whose row keeps the closure and lets it go itself.
    Entity(EntityFacts),
}

/// What a declaring door states beside its upstream options, as it hands it to the body it shares
/// with its upstream twin: the set of links the entity is limited to and, from a publisher's
/// door, the one node it is declared for, each as its admission left it. An upstream door states
/// neither ([`Stated::NONE`]), and a build whose doors state neither keeps no byte of it.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Stated {
    /// The set of links, admitted, or the code of its refusal.
    pub(crate) links: DoorLinks,
    /// The node, admitted, or the code of its refusal; none from every door but a publisher's.
    pub(crate) node: DoorNode,
    /// The room a publisher is to have for its metadata; none from every door but a publisher's.
    #[cfg(feature = "publisher-metadata")]
    pub(crate) metadata: crate::publisher_record::MetadataRoom,
    /// The matching listeners reserved for a publisher; none from every door but a publisher's.
    #[cfg(feature = "publisher-metadata")]
    pub(crate) matching_listeners: u32,
}

impl Stated {
    /// Nothing stated: every link and every node.
    pub(crate) const NONE: Self = Self {
        links: DoorLinks::NONE,
        node: DoorNode::NONE,
        #[cfg(feature = "publisher-metadata")]
        metadata: crate::publisher_record::MetadataRoom::NONE,
        #[cfg(feature = "publisher-metadata")]
        matching_listeners: 0,
    };

    /// A set of links and no node: what every door on a set but a publisher's states.
    #[cfg(feature = "switch-doors")]
    const fn on(links: DoorLinks) -> Self {
        Self {
            links,
            ..Self::NONE
        }
    }
}

/// The declaration of a test's kind ([`WrittenKind::declare`]).
#[cfg(test)]
pub(crate) type DeclareInto = unsafe fn(
    *const z_loaned_session_t,
    *const z_loaned_keyexpr_t,
    *mut c_void,
    *const c_void,
    *mut c_void,
    Stated,
) -> Result<(), ZResult>;

/// One door that declares an entity: its row of the one body [`declare`].
pub(crate) struct DeclareRow {
    /// Whether the door moves a closure in, which it refuses when null.
    pub(crate) takes_closure: bool,
    /// The bytes of the owned block the door writes the handle into; none is written for a
    /// background door.
    pub(crate) out_bytes: u16,
    /// The kind's declaration.
    pub(crate) declare: Declare,
    /// Whether the door keeps no handle: it is handed no block.
    pub(crate) background: bool,
}

// A row holds no address, so a shared library's loader writes none. A test's kind does.
#[cfg(not(test))]
const _: () = assert!(align_of::<DeclareRow>() < align_of::<*const c_void>());

/// The body of every door that declares an entity. An owned door with a null out-parameter, and a
/// door that moves a closure in with none, are refused before anything is taken, the closure still
/// the caller's; then the owned block is nulled, as pico nulls it before it declares
/// (`querier->_val = _z_querier_null();`); then the row's kind declares and writes its handle into
/// the owned block, none for a background door. A refused declaration leaves the block null.
///
/// Out of line in a build that declares many kinds (a query, a queryable or a liveliness plane
/// adds four to eight rows), where one body serves every door. A build of the subscriber and the
/// publisher alone has three rows, and there the body is inlined at each door, where the row is a
/// constant: its fields fold and its kind is called directly with the door's values.
///
/// # Safety
/// `zs` and `keyexpr` are null or live loans; `out` is null or a writable owned block of
/// `row.out_bytes` whose first word is its handle; `callback` is null or a valid moved closure of
/// the row's kind; `options` is null or valid options of the row's kind.
#[cfg_attr(
    any(feature = "query", feature = "queryable", feature = "liveliness"),
    inline(never)
)]
#[cfg_attr(
    not(any(feature = "query", feature = "queryable", feature = "liveliness")),
    inline(always)
)]
pub(crate) unsafe fn declare(
    row: &DeclareRow,
    zs: *const z_loaned_session_t,
    out: *mut c_void,
    keyexpr: *const z_loaned_keyexpr_t,
    callback: *mut c_void,
    options: *const c_void,
) -> ZResult {
    // With doors that state a set or a node the body is theirs, called here with neither, so it
    // is one copy.
    #[cfg(any(
        feature = "publication-options",
        feature = "publisher-metadata",
        feature = "switch-doors"
    ))]
    let body = declare_stated;
    #[cfg(not(any(
        feature = "publication-options",
        feature = "publisher-metadata",
        feature = "switch-doors"
    )))]
    let body = declare_with;
    // SAFETY: the caller's.
    unsafe { body(row, zs, out, keyexpr, callback, options, Stated::NONE) }
}

/// [`declare`] of a door that states a set of links, the entity limited to the set its options'
/// `links` admitted (`links`), or refused with the code that admission answered: what the call
/// moved in let go of by the row's kind and the owned block left null, as on every refusal. Every
/// door that declares on a set and states nothing else comes here, whatever its kind writes as
/// its handle.
///
/// # Safety
/// As [`declare`]'s.
// Out of line: each door on a set would build the statement it hands the body.
#[cfg(feature = "switch-doors")]
#[inline(never)]
pub(crate) unsafe fn declare_on(
    row: &DeclareRow,
    zs: *const z_loaned_session_t,
    out: *mut c_void,
    keyexpr: *const z_loaned_keyexpr_t,
    callback: *mut c_void,
    options: *const c_void,
    links: DoorLinks,
) -> ZResult {
    // SAFETY: the caller's.
    unsafe { declare_stated(row, zs, out, keyexpr, callback, options, Stated::on(links)) }
}

/// [`declare`] of a door that states something beside its upstream options (`stated`): the row's
/// kind is handed it as its admissions left it and refuses with the code of a refused one, what
/// the call moved in let go of and the owned block left null, as on every refusal. A publisher's
/// door, which may state a node beside its set, comes here itself; a door that states a set
/// alone comes through [`declare_on`].
///
/// # Safety
/// As [`declare`]'s.
#[cfg(any(
    feature = "publication-options",
    feature = "publisher-metadata",
    feature = "switch-doors"
))]
#[inline(never)]
pub(crate) unsafe fn declare_stated(
    row: &DeclareRow,
    zs: *const z_loaned_session_t,
    out: *mut c_void,
    keyexpr: *const z_loaned_keyexpr_t,
    callback: *mut c_void,
    options: *const c_void,
    stated: Stated,
) -> ZResult {
    // SAFETY: the caller's.
    unsafe { declare_with(row, zs, out, keyexpr, callback, options, stated) }
}

/// [`declare`]'s body with what the door stated (nothing from an upstream door), as
/// [`declare_stated`] reads it.
///
/// # Safety
/// As [`declare`]'s.
#[inline(always)]
unsafe fn declare_with(
    row: &DeclareRow,
    zs: *const z_loaned_session_t,
    out: *mut c_void,
    keyexpr: *const z_loaned_keyexpr_t,
    callback: *mut c_void,
    options: *const c_void,
    stated: Stated,
) -> ZResult {
    if !row.background && out.is_null() {
        return Z_ERR_NULL;
    }
    if row.takes_closure && callback.is_null() {
        return Z_ERR_NULL;
    }
    if !row.background {
        // SAFETY: the caller's: `out` is a writable block of `out_bytes`.
        unsafe { core::ptr::write_bytes(out.cast::<u8>(), 0, usize::from(row.out_bytes)) };
    }
    match &row.declare {
        #[cfg(any(feature = "connectivity", test))]
        Declare::Written(kind) => {
            // SAFETY: the caller's, which the row's kind relies on: `out` is a writable block of
            // the kind's, or null for a background door.
            if let Err(code) = unsafe { kind.declare(zs, keyexpr, callback, options, out, stated) }
            {
                return code;
            }
        }
        Declare::Entity(facts) => {
            // SAFETY: the caller's, for the facts' kind: `out` is a writable block at least as large
            // as the kind's handle, or null for a background door.
            let declared = unsafe {
                declare_entity(
                    facts,
                    zs,
                    keyexpr,
                    callback,
                    options,
                    out,
                    row.background,
                    stated,
                )
            };
            if let Err(code) = declared {
                return code;
            }
        }
    }
    Z_OK
}

/// The moved encoding of a publisher's or a querier's options, taken, so the caller's slot is empty
/// whatever else the declaration does, as pico steals it at declare
/// (`vendor/zenoh-pico/src/net/primitives.c` @
/// `publisher->_encoding = encoding == NULL ? _z_encoding_null() : _z_encoding_steal(encoding);`);
/// `None` for NULL options and for none.
///
/// # Safety
/// `options` is null or valid options of a kind whose moved encoding lies at `at`.
unsafe fn moved_encoding(options: *const c_void, at: usize) -> Option<OwnedEncoding> {
    if options.is_null() {
        return None;
    }
    // SAFETY: the caller's: the field at `at` is the options' moved encoding.
    unsafe { crate::encoding::take_moved_encoding(crate::option_fields::field(options, at)) }
}

/// The declaration of a door of a kind whose handle is its row: a filter's moved encoding taken
/// first, then the set of links and the node the door stated read, then the session and the key
/// read and judged, the moved closure consumed on every path as pico's is (adopted by the kind's
/// order, or dropped with its block nulled when a statement or the session refuses first), the
/// entity declared from its facts on that set ([`declare_by`]), and its handle written into `out`,
/// none for a background door, whose closure holds its session's count open until its row lets it
/// go. A closed session refuses a kind that keeps a callback before the key is read, and is met by
/// the declaration of a filter, as zenoh-pico's is. A publisher whose door stated room for its
/// metadata or matching listeners of its own is refused, and goes as it came, where the session has
/// none left.
///
/// # Safety
/// As [`declare`]'s, for a closure and options of the facts' kind.
#[allow(clippy::too_many_arguments)]
unsafe fn declare_entity(
    facts: &EntityFacts,
    zs: *const z_loaned_session_t,
    keyexpr: *const z_loaned_keyexpr_t,
    callback: *mut c_void,
    options: *const c_void,
    out: *mut c_void,
    background: bool,
    stated: Stated,
) -> Result<(), ZResult> {
    let (encoding, on_closed) = match facts.ask {
        AskOf::Listener(_) => (None, crate::session::OnClosed::Refuse),
        // SAFETY: the caller's: a filter's options hold their moved encoding where its kind says.
        AskOf::Filter(kind) => (
            unsafe { moved_encoding(options, kind.encoding_at()) },
            crate::session::OnClosed::Declare,
        ),
    };
    let prologue = || {
        let links = stated.links.admitted_links()?;
        let node = stated.node.admitted()?;
        // A door that stated no set takes the one the entity's own row of the closed key set
        // names, found by the kind the key set declares the entity as, read by the rule the
        // door stated.
        #[cfg(feature = "entity-link-table")]
        let mut set = links.set();
        // SAFETY: the caller's: `zs` and `keyexpr` are null or live loans.
        let (handle, key) = unsafe {
            crate::session::declaration_prologue(
                zs,
                keyexpr,
                on_closed,
                crate::session::Told::of_keyed(facts.keyed),
                #[cfg(feature = "entity-link-table")]
                (facts.gated_kind(), &mut set),
            )
        }?;
        #[cfg(feature = "entity-link-table")]
        let links = links.with_set(set);
        Ok((handle, key, links, node))
    };
    let (handle, key, links, node) = match prologue() {
        Ok(found) => found,
        Err(code) => {
            // SAFETY: the caller's: `callback` is null or a valid moved closure, which lies as the
            // block every closure shares.
            unsafe { crate::abi::closure_drop(callback.cast()) };
            return Err(code);
        }
    };
    // SAFETY: the caller's, for the facts' kind; `keyexpr` is a live loan.
    unsafe {
        declare_read(
            facts,
            handle,
            key,
            crate::keyexpr::declared_of(keyexpr),
            (links, node),
            callback,
            options,
            encoding.as_ref().map(OwnedEncoding::view),
            out,
            background,
            #[cfg(feature = "publisher-metadata")]
            stated,
        )
    }
}

/// The declaration of an entity of `facts`' kind on the session `handle` once its door read the
/// session and the key `key` (`existing` when the caller's key is already a declaration), limited
/// to `links` and addressed to `node`: the kind's order adopted from `callback`, or its ask made
/// from `options` and `encoding`, then the entity declared ([`declare_by`]) and its handle written
/// into `out`, none for a background door. A composite declares each publisher it keeps by it, on
/// the set it took for its own key, as zenoh-pico's advanced publisher declares each by
/// `z_declare_publisher`.
///
/// # Safety
/// As [`declare`]'s, for a closure and options of the facts' kind.
// Out of line where an advanced publisher declares the publishers it keeps by it beside the doors.
#[cfg_attr(feature = "advanced", inline(never))]
#[allow(clippy::too_many_arguments)]
pub(crate) unsafe fn declare_read(
    facts: &EntityFacts,
    handle: &PicoSessionHandle,
    key: &str,
    existing: Option<&DeclaredKeyexpr>,
    (links, node): (EntityLinks, Option<SessionZid>),
    callback: *mut c_void,
    options: *const c_void,
    encoding: Option<EncodingRef<'_>>,
    out: *mut c_void,
    background: bool,
    #[cfg(feature = "publisher-metadata")] stated: Stated,
) -> Result<(), ZResult> {
    let engine = crate::session::engine_held(handle);
    // A listener's order lies here until the engine takes it, and a refusal leaves it, let go of as
    // this call ends.
    let mut order;
    let ask = match facts.ask {
        AskOf::Listener(kind) => {
            let then = background.then(|| EngineHold::into_let_go(engine.clone()));
            // SAFETY: the caller's, for the facts' kind: the closure is adopted here, once.
            order = Some(unsafe { kind.order(callback, options, engine, then) }?);
            RowAsk::Listener(&mut order)
        }
        // SAFETY: the caller's, for the facts' kind.
        AskOf::Filter(kind) => unsafe { kind.ask(options, encoding, handle, node) }?,
    };
    let keys = handle.ext.entity_keys();
    let declared = declare_by(
        facts,
        engine,
        keys,
        Some(crate::write_filter::session_mode(handle)),
        key,
        existing,
        facts.announced_on_callers(keys),
        ask,
        links,
    )?;
    if background {
        return Ok(());
    }
    match facts.ask {
        AskOf::Listener(_) => {
            let handle = if facts.lends_key {
                EntityHandle::declared(engine, declared.0)
            } else {
                EntityHandle::keyless(engine, declared.0)
            };
            // SAFETY: the caller's: `out` is a writable block at least as large as a handle
            // (`TypeFacts::of_entity` holds every entity kind's block to it).
            unsafe { out.cast::<EntityHandle>().write(handle) };
        }
        AskOf::Filter(_) => {
            let filter = WriteFilter::declared(engine, declared);
            #[cfg(feature = "publisher-metadata")]
            if let Err(code) =
                crate::publisher_record::Record::reserve(&filter, engine, stated.metadata)
                    .and_then(|()| filter.reserve_listeners(engine, stated.matching_listeners))
            {
                filter.retract(engine);
                return Err(code);
            }
            // SAFETY: the caller's: `out` is a writable block of the kind's, which holds a filter's
            // handle (the size assertion beside each kind's block).
            unsafe {
                out.cast::<FilterHandle>()
                    .write(EntityHandle::of(engine, filter))
            };
        }
    }
    Ok(())
}

/// Declare an entity of `facts`' kind on `engine`, whose `entity-key-declaration` is `keys` and
/// whose role is `role`, on `keyexpr`
/// (`existing` when the caller's key is already a declaration, which is shared rather than declared
/// again), announced on the caller's key, named by `existing`, where `announced`, as `ask` asks of
/// its row, limited to the links of `links`, which its door admitted by the session's policy
/// (`Any` for a door that states none): the engine's one declaration, which declares the entity's
/// own key and then records and announces the entity to the nodes behind those links. Answers its
/// row and where the row lends its key, the session's engine not yet written as the loan's owner
/// (`crate::keyexpr::write_row_owner`). A refusal answers pico's code for its cause at the facts'
/// door, a callback left in its order's place, and so does a declaration that knows no role of a
/// kind whose retraction reads one; a set the engine cannot honour answers `ZEXT_ERR_UNSUPPORTED`
/// (`refusal::refusal_code`).
// Out of line where an advanced publisher's parts declare by it beside the doors.
#[cfg_attr(feature = "advanced", inline(never))]
#[allow(clippy::too_many_arguments)]
pub(crate) fn declare_by(
    facts: &EntityFacts,
    engine: &crate::session::Engine,
    keys: EntityKeys,
    role: Option<WhatAmI>,
    keyexpr: &str,
    existing: Option<&DeclaredKeyexpr>,
    announced: bool,
    ask: RowAsk<'_, '_>,
    links: EntityLinks,
) -> Result<(EntityRow, NonNull<[usize; KEY_LOAN_WORDS]>), ZResult> {
    let Some(retracts) = facts.retraction.names_key(role) else {
        return Err(Z_ERR_GENERIC);
    };
    let stated = KeyStated {
        cut: facts.key_rule(keys).own,
        held: existing
            .and_then(|existing| existing.held_on(engine, RowLinks::keeping(links.set()))),
        retracts,
        announced,
        gated: true,
    };
    engine
        .declare_row(keyexpr, stated, links, ask)
        .map_err(|refused| crate::refusal::declare_refusal_code(refused, facts.door))
}

/// The bytes of an owned block of type `T`, as a row states them.
pub(crate) const fn out_bytes<T>() -> u16 {
    let size = core::mem::size_of::<T>();
    assert!(
        size >= core::mem::size_of::<*mut c_void>() && size <= u16::MAX as usize,
        "an owned block holds its handle and its size fits a row"
    );
    size as u16
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::cell::Cell;
    use wz_session_core::link_restriction::LinkRestriction;

    /// The handle a kind writes, which the tests never read through.
    const PLACE: usize = 0x5150;

    // Each counter is the calling thread's own: the tests run at once, each on its own thread, and
    // every kind and release below is called on the thread of the test whose door called it, so
    // one test's reading is never moved by another's call.
    std::thread_local! {
        static ASKED: Cell<usize> = const { Cell::new(0) };
        static BACKGROUND: Cell<usize> = const { Cell::new(0) };
        /// What the set a kind that writes its own handle was handed read: every link, the mask
        /// of a set, or none for a refused admission.
        static HANDED: Cell<usize> = const { Cell::new(1) };
        /// What the node a kind that writes its own handle was handed read: the node, none, or
        /// the code of a refused admission.
        static NODE: Cell<Result<Option<wz_session_core::session_zid::SessionZid>, ZResult>> =
            const { Cell::new(Err(Z_OK)) };
        static CLOSURE_DROPS: Cell<usize> = const { Cell::new(0) };
    }

    /// A kind that takes a closure and writes its own handle: counts it was asked, notes whether
    /// its door keeps no handle (it is handed no block), refuses a null session, and writes
    /// `PLACE` as its handle into the block it was handed, if any.
    unsafe fn owning_kind(
        zs: *const z_loaned_session_t,
        _keyexpr: *const z_loaned_keyexpr_t,
        _callback: *mut c_void,
        _options: *const c_void,
        out: *mut c_void,
        _stated: Stated,
    ) -> Result<(), ZResult> {
        ASKED.set(ASKED.get() + 1);
        BACKGROUND.set(usize::from(out.is_null()));
        if zs.is_null() {
            return Err(crate::result::Z_ERR_GENERIC);
        }
        if !out.is_null() {
            // SAFETY: the caller's: `out` is a writable block of at least a word.
            unsafe { out.cast::<usize>().write(PLACE) };
        }
        Ok(())
    }

    /// A stand-in for a live session: the kinds of these tests read only whether it is null.
    const SESSION: *const z_loaned_session_t =
        core::ptr::without_provenance::<z_loaned_session_t>(0x10);

    const OWNED: DeclareRow = DeclareRow {
        takes_closure: true,
        out_bytes: out_bytes::<[usize; 3]>(),
        declare: Declare::Written(WrittenKind::Test(owning_kind)),
        background: false,
    };

    /// A kind that writes its own handle: notes the set and the node its door handed it, refuses
    /// with the code of a refused one, and writes `PLACE` as its handle.
    unsafe fn writing_kind(
        _zs: *const z_loaned_session_t,
        _keyexpr: *const z_loaned_keyexpr_t,
        _callback: *mut c_void,
        _options: *const c_void,
        out: *mut c_void,
        stated: Stated,
    ) -> Result<(), ZResult> {
        let admitted = stated.links.admitted();
        let handed = match admitted {
            Ok(LinkRestriction::Any) => usize::MAX,
            Ok(LinkRestriction::Only(mask)) => mask as usize,
            Err(_) => 0,
        };
        HANDED.set(handed);
        NODE.set(stated.node.admitted());
        admitted?;
        stated.node.admitted()?;
        // SAFETY: the caller's: `out` is a writable block of at least a word.
        unsafe { out.cast::<usize>().write(PLACE) };
        Ok(())
    }

    const WRITTEN: DeclareRow = DeclareRow {
        takes_closure: false,
        out_bytes: out_bytes::<[usize; 2]>(),
        declare: Declare::Written(WrittenKind::Test(writing_kind)),
        background: false,
    };

    /// A kind that writes its own handle is handed no set by its upstream door and, by a door on a
    /// set, the set that door admitted, or the code its admission answered, which it refuses
    /// with, its block left null. Turned red by a body on a set that hands its kind no set, or
    /// that writes over a refused block.
    #[test]
    fn a_kind_that_writes_its_handle_is_handed_its_doors_set() {
        let mut out = [0xAAusize; 3];
        // SAFETY: a live block of this frame; the kind reads no pointer but `out`.
        let rc = unsafe {
            declare(
                &WRITTEN,
                SESSION,
                out.as_mut_ptr().cast(),
                core::ptr::null(),
                core::ptr::null_mut(),
                core::ptr::null(),
            )
        };
        assert_eq!(rc, Z_OK);
        assert_eq!(HANDED.get(), usize::MAX, "no set: every link");
        assert_eq!(out, [PLACE, 0, 0xAA]);
        #[cfg(feature = "switch-doors")]
        {
            /// `declare_on` of `row` on `links`, into a fresh block of four words.
            fn on(row: &DeclareRow, links: DoorLinks) -> (ZResult, [usize; 4]) {
                let mut out = [0xAAusize; 4];
                // SAFETY: a live block of this frame; the kinds read no pointer but `out`.
                let rc = unsafe {
                    declare_on(
                        row,
                        SESSION,
                        out.as_mut_ptr().cast(),
                        core::ptr::null(),
                        core::ptr::without_provenance_mut::<c_void>(0x20),
                        core::ptr::null(),
                        links,
                    )
                };
                (rc, out)
            }
            let set = DoorLinks::of(Ok(LinkRestriction::Only(0b10)));
            assert_eq!(on(&WRITTEN, set), (Z_OK, [PLACE, 0, 0xAA, 0xAA]));
            assert_eq!(HANDED.get(), 0b10, "the set the door admitted");
            let off = crate::result::ZEXT_ERR_POLICY_OFF;
            assert_eq!(
                on(&WRITTEN, DoorLinks::of(Err(off))),
                (off, [0, 0, 0xAA, 0xAA])
            );
            assert_eq!(HANDED.get(), 0, "the refusal handed on");
        }
    }

    /// A kind that writes its own handle is handed no node by its upstream door and by a door on
    /// a set, and by a door that states one the node that door admitted, or the code its
    /// admission answered, which it refuses with, its block left null. Turned red by a body that
    /// hands its kind no node for a door that stated one, a node for a door that stated none, or
    /// that writes over a refused block.
    #[cfg(any(
        feature = "publication-options",
        feature = "publisher-metadata",
        feature = "switch-doors"
    ))]
    #[test]
    fn a_kind_that_writes_its_handle_is_handed_its_doors_node() {
        /// `declare_stated` of the written row for `node`, into a fresh block of four words.
        fn stating(node: DoorNode) -> (ZResult, [usize; 4]) {
            let mut out = [0xAAusize; 4];
            let stated = Stated {
                node,
                ..Stated::NONE
            };
            // SAFETY: a live block of this frame; the kind reads no pointer but `out`.
            let rc = unsafe {
                declare_stated(
                    &WRITTEN,
                    SESSION,
                    out.as_mut_ptr().cast(),
                    core::ptr::null(),
                    core::ptr::null_mut(),
                    core::ptr::null(),
                    stated,
                )
            };
            (rc, out)
        }
        let mut out = [0xAAusize; 3];
        // SAFETY: a live block of this frame; the kind reads no pointer but `out`.
        let rc = unsafe {
            declare(
                &WRITTEN,
                SESSION,
                out.as_mut_ptr().cast(),
                core::ptr::null(),
                core::ptr::null_mut(),
                core::ptr::null(),
            )
        };
        assert_eq!(rc, Z_OK);
        assert_eq!(NODE.get(), Ok(None), "an upstream door states no node");
        #[cfg(feature = "switch-doors")]
        {
            let set = DoorLinks::of(Ok(LinkRestriction::Only(0b10)));
            // SAFETY: as above.
            let rc = unsafe {
                declare_on(
                    &WRITTEN,
                    SESSION,
                    out.as_mut_ptr().cast(),
                    core::ptr::null(),
                    core::ptr::null_mut(),
                    core::ptr::null(),
                    set,
                )
            };
            assert_eq!(rc, Z_OK);
            assert_eq!(NODE.get(), Ok(None), "a door on a set states no node");
        }
        let node = wz_session_core::session_zid::SessionZid::new(&[0xc7, 0xd1]).expect("a zid");
        assert_eq!(
            stating(DoorNode::of(Ok(Some(node)))),
            (Z_OK, [PLACE, 0, 0xAA, 0xAA])
        );
        assert_eq!(NODE.get(), Ok(Some(node)), "the node the door admitted");
        let off = crate::result::ZEXT_ERR_POLICY_OFF;
        assert_eq!(
            stating(DoorNode::of(Err(off))),
            (off, [0, 0, 0xAA, 0xAA]),
            "a refused node leaves the block null"
        );
        assert_eq!(NODE.get(), Err(off), "the refusal handed on");
    }

    /// An owned door with no out-parameter, and a door that moves a closure in with none, are
    /// refused before the kind is asked. Turned red by a body that asks the kind first.
    #[test]
    fn a_door_refused_for_its_arguments_asks_no_kind() {
        let asked = ASKED.get();
        let mut out = [0xAAusize; 4];
        // SAFETY: no pointer is read but for null.
        let (no_out, no_closure) = unsafe {
            (
                declare(
                    &OWNED,
                    SESSION,
                    core::ptr::null_mut(),
                    core::ptr::null(),
                    core::ptr::without_provenance_mut::<c_void>(0x20),
                    core::ptr::null(),
                ),
                declare(
                    &OWNED,
                    SESSION,
                    out.as_mut_ptr().cast(),
                    core::ptr::null(),
                    core::ptr::null_mut(),
                    core::ptr::null(),
                ),
            )
        };
        assert_eq!((no_out, no_closure), (Z_ERR_NULL, Z_ERR_NULL));
        assert_eq!(ASKED.get(), asked, "no kind asked");
        assert_eq!(
            out, [0xAAusize; 4],
            "a door refused for its arguments writes nothing"
        );
    }

    /// An owned door nulls its block, then its kind writes its handle there; a kind's refusal
    /// leaves the block null. Turned red by a body that writes the handle without
    /// nulling the block (the `0xAA` words stay), writes past it, or leaves a refused block as it
    /// was.
    #[test]
    fn an_owned_declaration_nulls_its_block_then_writes_its_handle() {
        let mut out = [0xAAusize; 4];
        // SAFETY: a live block of this frame; the kind reads no pointer.
        let rc = unsafe {
            declare(
                &OWNED,
                SESSION,
                out.as_mut_ptr().cast(),
                core::ptr::null(),
                core::ptr::without_provenance_mut::<c_void>(0x20),
                core::ptr::null(),
            )
        };
        assert_eq!(rc, Z_OK);
        assert_eq!(BACKGROUND.get(), 0, "an owned door keeps a handle");
        assert_eq!(
            out,
            [PLACE, 0, 0, 0xAA],
            "the handle, the block nulled, nothing past it"
        );

        let mut out = [0xAAusize; 4];
        // SAFETY: as above; the kind refuses a null session.
        let rc = unsafe {
            declare(
                &OWNED,
                core::ptr::null(),
                out.as_mut_ptr().cast(),
                core::ptr::null(),
                core::ptr::without_provenance_mut::<c_void>(0x20),
                core::ptr::null(),
            )
        };
        assert_eq!(rc, crate::result::Z_ERR_GENERIC);
        assert_eq!(
            out,
            [0, 0, 0, 0xAA],
            "a refused declaration leaves its block null"
        );
    }

    /// A background door asks its kind with no block, which tells it the door keeps no handle,
    /// and writes none itself. Turned red by a body that nulls a block for a background row (it
    /// writes through null), or that asks no kind.
    #[test]
    fn a_background_declaration_hands_its_kind_no_block() {
        let row = DeclareRow {
            takes_closure: false,
            out_bytes: out_bytes::<[usize; 4]>(),
            declare: Declare::Written(WrittenKind::Test(owning_kind)),
            background: true,
        };
        let asked = ASKED.get();
        // SAFETY: no out-parameter; the kind reads no pointer.
        let rc = unsafe {
            declare(
                &row,
                SESSION,
                core::ptr::null_mut(),
                core::ptr::null(),
                core::ptr::null_mut(),
                core::ptr::null(),
            )
        };
        assert_eq!(rc, Z_OK);
        assert_eq!(ASKED.get(), asked + 1, "the kind is asked");
        assert_eq!(BACKGROUND.get(), 1, "with no block");
    }

    /// Facts of a kind no session reaches in these tests.
    const UNREACHED: EntityFacts = EntityFacts {
        keyed: KeyedKind::Subscriber,
        retraction: Retraction::ByRole,
        lends_key: true,
        door: Door::Entity,
        ask: AskOf::Listener(ListenerKind::Unreached),
    };

    unsafe extern "C" fn count_drop(_context: *mut c_void) {
        CLOSURE_DROPS.set(CLOSURE_DROPS.get() + 1);
    }

    unsafe extern "C" fn never_called() {}

    /// A door of a kind whose handle is its row, refused by its session (null here) before its
    /// kind is asked, consumes the moved closure as pico does: its drop runs once and its block is
    /// left null; the owned block is left null, and a background door, handed none, writes
    /// nothing. Turned red by a body that asks the kind's order first, leaves the closure the
    /// caller's, or writes a handle for a refusal.
    #[test]
    fn an_entity_door_its_session_refuses_drops_the_closure_and_writes_no_handle() {
        let owned = DeclareRow {
            takes_closure: true,
            out_bytes: out_bytes::<[usize; 3]>(),
            declare: Declare::Entity(UNREACHED),
            background: false,
        };
        let background = DeclareRow {
            takes_closure: true,
            out_bytes: out_bytes::<[usize; 3]>(),
            declare: Declare::Entity(UNREACHED),
            background: true,
        };
        for (row, out) in [(&owned, true), (&background, false)] {
            let drops = CLOSURE_DROPS.get();
            let mut closure = crate::abi::ClosureBlock {
                context: core::ptr::without_provenance_mut::<c_void>(0x30),
                call: never_called as unsafe extern "C" fn() as *const c_void,
                drop: Some(count_drop),
            };
            let mut block = [0xAAusize; 4];
            let out_ptr = if out {
                block.as_mut_ptr().cast()
            } else {
                core::ptr::null_mut()
            };
            // SAFETY: a live block and closure of this frame; the session is null.
            let rc = unsafe {
                declare(
                    row,
                    core::ptr::null(),
                    out_ptr,
                    core::ptr::null(),
                    core::ptr::from_mut(&mut closure).cast(),
                    core::ptr::null(),
                )
            };
            assert_eq!(rc, Z_ERR_NULL, "a null session is refused");
            assert_eq!(CLOSURE_DROPS.get(), drops + 1, "the closure dropped once");
            assert!(closure.call.is_null(), "and its block nulled");
            let expected = if out { [0, 0, 0, 0xAA] } else { [0xAA; 4] };
            assert_eq!(block, expected, "no handle written");
        }
    }

    /// One body declares each kind from its own facts' row: a subscriber's own declaration covers
    /// its key's non-wild prefix and a liveliness subscriber's the whole key, each counted once by
    /// the entity's record, so a hold the program takes of the same key is the second. Turned red
    /// by a body that reads the prefix rule from another kind's facts (the program's hold would
    /// declare the key anew, a count of one).
    #[cfg(all(feature = "peer", feature = "liveliness"))]
    #[test]
    #[cfg_attr(
        miri,
        ignore = "the test opens a session on the host's network, a free port and its \
                  sockets, which the interpreter does not have"
    )]
    #[cfg(feature = "link-tcp")]
    fn one_body_declares_each_kind_with_its_own_facts() {
        use crate::liveliness::z_liveliness_declare_subscriber;
        use crate::pubsub::{
            z_closure_sample, z_closure_sample_move, z_declare_subscriber,
            z_owned_closure_sample_t, z_owned_subscriber_t, z_subscriber_drop, z_subscriber_move,
        };
        use crate::session::{
            engine_held, listening_on_loopback, session_handle, z_session_drop, z_session_loan,
            z_session_move,
        };

        let mut session = listening_on_loopback();
        // SAFETY: the session is live and owned by this frame.
        let loaned = unsafe { z_session_loan(&session) };
        // SAFETY: as above.
        let handle = unsafe { session_handle(loaned) }.expect("an open session has its handle");
        let engine = engine_held(handle).clone();
        let key = "demo/d1/*";
        let caller = z_loaned_keyexpr_t::borrowed(key.as_ptr(), key.len());
        // SAFETY: owned blocks of zero bits are null.
        let mut subscriber: z_owned_subscriber_t = unsafe { core::mem::zeroed() };
        // SAFETY: as above.
        let mut liveliness: z_owned_subscriber_t = unsafe { core::mem::zeroed() };
        // SAFETY: every pointer is to a live value of this frame; the closures call nothing; null
        // options are pico's defaults.
        unsafe {
            let mut closure: z_owned_closure_sample_t = core::mem::zeroed();
            assert_eq!(
                z_closure_sample(&mut closure, None, None, core::ptr::null_mut()),
                Z_OK
            );
            assert_eq!(
                z_declare_subscriber(
                    loaned,
                    &mut subscriber,
                    &caller,
                    z_closure_sample_move(&mut closure),
                    core::ptr::null(),
                ),
                Z_OK
            );
            assert_eq!(
                z_closure_sample(&mut closure, None, None, core::ptr::null_mut()),
                Z_OK
            );
            assert_eq!(
                z_liveliness_declare_subscriber(
                    loaned,
                    &mut liveliness,
                    &caller,
                    z_closure_sample_move(&mut closure),
                    core::ptr::null_mut(),
                ),
                Z_OK
            );
        }
        for (own, by) in [
            ("demo/d1", "the subscriber's"),
            (key, "the liveliness subscriber's"),
        ] {
            let held = wz_capi_port::SessionApi::acquire_keyexpr(EngineHold::as_ref(&engine), own)
                .expect("room for a hold");
            // SAFETY: the declaration's row stands while the entity's record holds it, which it
            // does until the entities are dropped below, after the last read of the count.
            let count = unsafe { held.head() }.expect("its row").count();
            assert_eq!(count.holds(), 2, "{by} record and the program's hold");
            held.release(EngineHold::as_ref(&engine));
        }
        // SAFETY: each declared above, let go of once here.
        unsafe {
            z_subscriber_drop(z_subscriber_move(&mut subscriber));
            z_subscriber_drop(z_subscriber_move(&mut liveliness));
        }
        drop(engine);
        // SAFETY: the session is live and owned here, and given up by this call.
        unsafe { z_session_drop(z_session_move(&mut session)) };
    }

    /// Each kind asks the engine by its own order or ask, and a filter's options hold their moved
    /// encoding where the kind says. Turned red by facts that name another kind's order, or by an
    /// offset read of another kind's options.
    #[test]
    fn each_kind_names_its_own_order_and_its_options_encoding() {
        use crate::pubsub::{z_publisher_options_t, PUBLISHER_FACTS, SUBSCRIBER_FACTS};
        assert_eq!(
            SUBSCRIBER_FACTS.ask,
            AskOf::Listener(ListenerKind::Subscriber)
        );
        assert_eq!(PUBLISHER_FACTS.ask, AskOf::Filter(FilterKind::Publisher));
        assert_eq!(
            FilterKind::Publisher.encoding_at(),
            core::mem::offset_of!(z_publisher_options_t, encoding)
        );
        #[cfg(feature = "query")]
        {
            use crate::querier::{z_querier_options_t, QUERIER_FACTS};
            assert_eq!(QUERIER_FACTS.ask, AskOf::Filter(FilterKind::Querier));
            assert_eq!(
                FilterKind::Querier.encoding_at(),
                core::mem::offset_of!(z_querier_options_t, encoding)
            );
        }
        #[cfg(feature = "queryable")]
        assert_eq!(
            crate::query::QUERYABLE_FACTS.ask,
            AskOf::Listener(ListenerKind::Queryable)
        );
        #[cfg(all(feature = "queryable", feature = "replay-cache"))]
        assert_eq!(
            crate::query::HISTORY_QUERYABLE_FACTS.ask,
            AskOf::Listener(ListenerKind::HistoryQueryable)
        );
        #[cfg(feature = "liveliness")]
        {
            use crate::liveliness::{LIVELINESS_SUBSCRIBER_FACTS, TOKEN_FACTS};
            assert_eq!(
                LIVELINESS_SUBSCRIBER_FACTS.ask,
                AskOf::Listener(ListenerKind::LivelinessSubscriber)
            );
            assert_eq!(TOKEN_FACTS.ask, AskOf::Listener(ListenerKind::Token));
        }
    }

    /// Each door of a kind whose handle is its row names its own kind's facts, and each kind reads
    /// its key's rule from them: its own declaration and the key it is announced on as each value
    /// of a session's `entity-key-declaration` gives that kind ([`EntityFacts::key_rule`]); every
    /// kind but the token lends its key. Turned red by a door row that names another kind's facts,
    /// a kind's rule written as another's, or an announce rule read from a row other than the
    /// kind's own or from a value other than the session's.
    #[test]
    fn each_declaring_door_reads_its_own_kinds_rules() {
        let rows: &[(&str, &DeclareRow, EntityFacts, KeyedKind, bool)] = &[
            (
                "z_declare_publisher",
                &crate::pubsub::PUBLISHER,
                crate::pubsub::PUBLISHER_FACTS,
                KeyedKind::Publisher,
                true,
            ),
            #[cfg(feature = "query")]
            (
                "z_declare_querier",
                &crate::querier::QUERIER,
                crate::querier::QUERIER_FACTS,
                KeyedKind::Querier,
                true,
            ),
            (
                "z_declare_subscriber",
                &crate::pubsub::SUBSCRIBER,
                crate::pubsub::SUBSCRIBER_FACTS,
                KeyedKind::Subscriber,
                true,
            ),
            (
                "z_declare_background_subscriber",
                &crate::pubsub::BACKGROUND_SUBSCRIBER,
                crate::pubsub::SUBSCRIBER_FACTS,
                KeyedKind::Subscriber,
                true,
            ),
            #[cfg(feature = "queryable")]
            (
                "z_declare_queryable",
                &crate::query::QUERYABLE,
                crate::query::QUERYABLE_FACTS,
                KeyedKind::Queryable,
                true,
            ),
            #[cfg(feature = "queryable")]
            (
                "z_declare_background_queryable",
                &crate::query::BACKGROUND_QUERYABLE,
                crate::query::QUERYABLE_FACTS,
                KeyedKind::Queryable,
                true,
            ),
            #[cfg(all(feature = "queryable", feature = "replay-cache"))]
            (
                "a history cache's queryable",
                &crate::query::HISTORY_QUERYABLE,
                crate::query::HISTORY_QUERYABLE_FACTS,
                KeyedKind::Queryable,
                true,
            ),
            #[cfg(feature = "liveliness")]
            (
                "z_liveliness_declare_subscriber",
                &crate::liveliness::LIVELINESS_SUBSCRIBER,
                crate::liveliness::LIVELINESS_SUBSCRIBER_FACTS,
                KeyedKind::LivelinessSubscriber,
                true,
            ),
            #[cfg(feature = "liveliness")]
            (
                "the background liveliness subscriber",
                &crate::liveliness::BACKGROUND_LIVELINESS_SUBSCRIBER,
                crate::liveliness::LIVELINESS_SUBSCRIBER_FACTS,
                KeyedKind::LivelinessSubscriber,
                true,
            ),
            #[cfg(feature = "liveliness")]
            (
                "z_liveliness_declare_token",
                &crate::liveliness::TOKEN,
                crate::liveliness::TOKEN_FACTS,
                KeyedKind::Token,
                false,
            ),
        ];
        for &(door, row, kind, keyed, lends_key) in rows {
            let Declare::Entity(facts) = &row.declare else {
                panic!("{door}: a kind whose handle is its row is declared from its facts");
            };
            assert_eq!(*facts, kind, "{door} names its own kind's facts");
            assert_eq!(
                (facts.keyed, facts.lends_key),
                (keyed, lends_key),
                "{door}: its kind and loan"
            );
            for keys in [EntityKeyDeclaration::Zenoh, EntityKeyDeclaration::ZenohPico] {
                let rule = keys.rule(keyed);
                assert_eq!(
                    facts.rule_under(keys),
                    rule,
                    "{door}: its kind's key rule under {keys:?}"
                );
                assert_eq!(
                    facts.announced_under(keys),
                    rule.on_callers_key,
                    "{door} is announced on the caller's key by its own facts under {keys:?}"
                );
            }
        }
    }

    /// The one body lends a declared handle its key by the kind's own facts. The session writes every
    /// row's key in the row's words as it puts the row, so each handle reads its own key there; a
    /// subscriber's, a queryable's and a liveliness subscriber's handle then names its session as the
    /// loan's owner, which a key made of the loan reads, and a token's names none, as no door lends a
    /// token's key. Turned red by a body that reads one kind's facts for every kind: the token's
    /// would leave the others' loans with no owner, a lending kind's would write one for the token.
    #[cfg(all(feature = "peer", feature = "liveliness", feature = "queryable"))]
    #[test]
    #[cfg_attr(
        miri,
        ignore = "the test opens a session on the host's network, a free port and its \
                  sockets, which the interpreter does not have"
    )]
    #[cfg(feature = "link-tcp")]
    fn each_kind_lends_its_key_by_its_own_facts() {
        use crate::liveliness::{
            z_liveliness_declare_subscriber, z_liveliness_declare_token, z_liveliness_token_move,
            z_liveliness_undeclare_token, z_owned_liveliness_token_t,
        };
        use crate::pubsub::{
            z_closure_sample, z_closure_sample_move, z_declare_subscriber,
            z_owned_closure_sample_t, z_owned_subscriber_t, z_subscriber_drop, z_subscriber_move,
        };
        use crate::query::{
            z_closure_query, z_closure_query_move, z_declare_queryable, z_owned_closure_query_t,
            z_owned_queryable_t, z_queryable_drop, z_queryable_move,
        };
        use crate::session::{
            listening_on_loopback, z_session_drop, z_session_loan, z_session_move,
        };

        /// The length of the key the row of the handle in `block` keeps, and whether its loan names
        /// an owner; `(0, false)` for a row that keeps no loan.
        ///
        /// # Safety
        /// `block` is a live entity's owned block.
        unsafe fn lent<T>(block: &T) -> (usize, bool) {
            // SAFETY: the caller's.
            let handle =
                unsafe { crate::entity_handle::entity_of(core::ptr::from_ref(block).cast()) }
                    .expect("a declared entity's block holds its handle");
            let loan = handle.key_loan();
            if loan.is_null() {
                return (0, false);
            }
            // SAFETY: a standing entity's row keeps its loan's words.
            unsafe { ((*loan)._len, !(*loan)._state.is_null()) }
        }

        let mut session = listening_on_loopback();
        // SAFETY: the session is live and owned by this frame.
        let loaned = unsafe { z_session_loan(&session) };
        let key = "demo/d1/*";
        let caller = z_loaned_keyexpr_t::borrowed(key.as_ptr(), key.len());
        let token_key = "demo/d1/token";
        let token_caller = z_loaned_keyexpr_t::borrowed(token_key.as_ptr(), token_key.len());
        // SAFETY: owned blocks of zero bits are null.
        let mut subscriber: z_owned_subscriber_t = unsafe { core::mem::zeroed() };
        // SAFETY: as above.
        let mut liveliness: z_owned_subscriber_t = unsafe { core::mem::zeroed() };
        // SAFETY: as above.
        let mut queryable: z_owned_queryable_t = unsafe { core::mem::zeroed() };
        // SAFETY: as above.
        let mut token: z_owned_liveliness_token_t = unsafe { core::mem::zeroed() };
        // SAFETY: every pointer is to a live value of this frame; the closures call nothing; null
        // options are pico's defaults; each entity is let go of once at the end.
        unsafe {
            let mut sample: z_owned_closure_sample_t = core::mem::zeroed();
            assert_eq!(
                z_closure_sample(&mut sample, None, None, core::ptr::null_mut()),
                Z_OK
            );
            assert_eq!(
                z_declare_subscriber(
                    loaned,
                    &mut subscriber,
                    &caller,
                    z_closure_sample_move(&mut sample),
                    core::ptr::null(),
                ),
                Z_OK
            );
            assert_eq!(
                z_closure_sample(&mut sample, None, None, core::ptr::null_mut()),
                Z_OK
            );
            assert_eq!(
                z_liveliness_declare_subscriber(
                    loaned,
                    &mut liveliness,
                    &caller,
                    z_closure_sample_move(&mut sample),
                    core::ptr::null_mut(),
                ),
                Z_OK
            );
            let mut query: z_owned_closure_query_t = core::mem::zeroed();
            assert_eq!(
                z_closure_query(&mut query, None, None, core::ptr::null_mut()),
                Z_OK
            );
            assert_eq!(
                z_declare_queryable(
                    loaned,
                    &mut queryable,
                    &caller,
                    z_closure_query_move(&mut query),
                    core::ptr::null(),
                ),
                Z_OK
            );
            assert_eq!(
                z_liveliness_declare_token(loaned, &mut token, &token_caller, core::ptr::null()),
                Z_OK
            );

            assert_eq!(
                lent(&subscriber),
                (key.len(), true),
                "a subscriber lends its key"
            );
            assert_eq!(
                lent(&queryable),
                (key.len(), true),
                "a queryable lends its key"
            );
            assert_eq!(
                lent(&liveliness),
                (key.len(), true),
                "a liveliness subscriber lends its key"
            );
            assert_eq!(
                lent(&token),
                (token_key.len(), false),
                "a token's row keeps its key, and no owner is written, as no door lends it"
            );

            z_subscriber_drop(z_subscriber_move(&mut subscriber));
            z_subscriber_drop(z_subscriber_move(&mut liveliness));
            z_queryable_drop(z_queryable_move(&mut queryable));
            assert_eq!(
                z_liveliness_undeclare_token(z_liveliness_token_move(&mut token)),
                Z_OK
            );
            z_session_drop(z_session_move(&mut session));
        }
    }

    /// The retraction rule of each kind: a token names its key in every role, a liveliness
    /// subscriber never, a subscriber and a queryable in every role but a client's, and one that
    /// reads the role is answered none when the declaration knows no role. Turned red by a rule
    /// that reads the role where its kind does not, or defaults one it lacks.
    #[test]
    fn each_retraction_reads_the_role_only_where_its_kind_does() {
        assert_eq!(
            Retraction::ByRole.names_key(Some(WhatAmI::Peer)),
            Some(true)
        );
        assert_eq!(
            Retraction::ByRole.names_key(Some(WhatAmI::Client)),
            Some(false)
        );
        assert_eq!(Retraction::ByRole.names_key(None), None);
        #[cfg(feature = "liveliness")]
        for role in [None, Some(WhatAmI::Client), Some(WhatAmI::Peer)] {
            assert_eq!(Retraction::NamingKey.names_key(role), Some(true));
            assert_eq!(Retraction::ById.names_key(role), Some(false));
        }
    }
}
