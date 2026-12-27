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
//! declaration, and whether a null block asks for that background form. A kind that writes its own
//! handle has one function, which takes the door's values as they came (in registers, with no
//! record of them written for it) and keeps what differs from kind to kind. A kind whose handle is
//! its row of the session's tables, with a publisher's and a querier's the loan of its key, is
//! data ([`EntityFacts`]), every such kind declared by one body ([`declare_by`]) from its facts.

use core::ffi::c_void;
use core::hint::cold_path;
use core::mem::MaybeUninit;
use core::ptr::NonNull;

use wz_capi_port::{EntityRow, LetGo};
use wz_session_core::link_restriction::{EntityLinks, RowLinks};
use wz_session_core::placed::{ValuePlace, ValueWritten};
use wz_session_core::policy::EntityKeyDeclaration;

use crate::session_ext::EntityKeys;
use wz_session_core::sample::EncodingRef;
pub(crate) use wz_session_core::session_tables::own_key::KeyedKind;
use wz_session_core::session_tables::own_key::{FilterAsk, KeyStated, OwnKeyRule};
use wz_session_core::session_tables::KEY_LOAN_WORDS;
use wz_session_core::session_zid::SessionZid;
use wz_session_core::WhatAmI;

use crate::abi::z_loaned_keyexpr_t;
use crate::door_links::DoorLinks;
use crate::encoding::OwnedEncoding;
use crate::entity_handle::{BlockWord, EntityHandle};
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

/// A listener's order of the engine, the one move typed by the kind: the moved closure adopted (null
/// for a kind that takes none), the options read where they lie (null for pico's defaults), the
/// session's engine, and for a background door the hold its session's close waits on, which the
/// order's callback lets go of after the closure, written where its caller keeps it until the engine
/// takes it; or the refusal of a locality option the enum does not name
/// (`crate::locality::FieldRefusal`), the closure let go of and nothing declared.
///
/// Its callback is a valid moved closure of the kind, null for a token, and its options are null or
/// valid options of the kind.
pub(crate) type OrderOf =
    for<'o> unsafe fn(
        *mut c_void,
        *const c_void,
        &EngineHold,
        Option<LetGo>,
        OrderPlace<'o>,
    ) -> Result<OrderWritten<'o>, crate::locality::FieldRefusal>;

/// Where a listener's order is written ([`OrderOf`]).
pub(crate) type OrderPlace<'o> = ValuePlace<'o, Option<Order>>;

/// A listener's order at its place: the engine takes it from there, and one it leaves goes as this
/// does.
pub(crate) type OrderWritten<'o> = ValueWritten<'o, Option<Order>>;

/// A filter's ask of the engine, the one move typed by the kind: the options read where they lie
/// (null for pico's defaults), the encoding taken from them, the session's handle, the one node
/// its door admitted (`None` for every node) and where the ask is written, which the engine fills
/// and its row is written from; or the code of what the session does not admit, nothing declared.
///
/// Its options are null or valid options of the kind.
pub(crate) type FilterOf = for<'k, 's> unsafe fn(
    *const c_void,
    Option<EncodingRef<'k>>,
    &PicoSessionHandle,
    Option<SessionZid>,
    FilterPlace<'k, 's>,
) -> Result<RowAsk<'k, 's>, ZResult>;

/// Where a filter's ask is written ([`FilterOf`]).
pub(crate) type FilterPlace<'k, 's> = &'s mut MaybeUninit<FilterAsk<'k>>;

/// The declaration of a kind that writes its own handle: the session and the key the door was
/// handed, the closure it moved in (null for a kind that takes none), the options read where they
/// lie (null for pico's defaults), the block it writes the handle into (null for a background door),
/// which it leaves as it found it when it refuses, and what its door stated beside the options
/// ([`Stated`]), admitted, or the code an admission answered, which the kind refuses with once it
/// has let go of what the options moved in.
///
/// Its arguments are those of [`declare`], for a closure, options and a block of the kind.
#[cfg(any(feature = "connectivity", test))]
pub(crate) type DeclareInto = unsafe fn(
    *const z_loaned_session_t,
    *const z_loaned_keyexpr_t,
    *mut c_void,
    *const c_void,
    *mut c_void,
    Stated<'_>,
) -> Result<(), ZResult>;

/// What a kind does of its own when it is declared, handed by its door beside the door's row.
///
/// A row that held the function would hold an address, which the loader of a shared library writes;
/// a match over the kinds would name every kind's function in the one body every door shares, and a
/// program that declares one kind would link them all. A door names its own kind's alone.
#[derive(Clone, Copy)]
pub(crate) enum Moves {
    /// The order of a kind whose row keeps the moved closure, or nothing for a token.
    Listener(OrderOf),
    /// The ask of a kind whose row keeps what every write or get of the entity is sent with. Its
    /// handle keeps the loan of its key ([`FilterHandle`]).
    Filter(FilterOf),
    /// The declaration of a kind that writes its own handle.
    #[cfg(any(feature = "connectivity", test))]
    Written(DeclareInto),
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
    /// The door a refusal is answered at.
    pub(crate) door: Door,
    /// Where a filter's options hold their moved encoding ([`encoding_place`]), which the door takes
    /// before anything else; `None` for a listener or a token.
    pub(crate) encoding_at: Option<u16>,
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

    /// What the declaration of an entity of the kind states of its key, on a session whose
    /// `entity-key-declaration` is `keys`: `held` the declaration the
    /// caller's key is, `announced` whether the entity is announced on it, `owner` of the loan of its
    /// key ([`crate::keyexpr::row_owner`]), and `needs_link` as [`declare_by`] reads it. `retracts` is
    /// what [`Retraction::names_key`] answers for the kind.
    #[inline(always)]
    fn stated(
        &self,
        keys: EntityKeys,
        retracts: bool,
        held: Option<wz_capi_port::HeldDeclaration>,
        announced: bool,
        owner: *const (),
        needs_link: bool,
    ) -> KeyStated {
        KeyStated {
            cut: self.key_rule(keys).own,
            held,
            retracts,
            announced,
            gated: true,
            needs_link,
            owner,
        }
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
    Written,
    /// An entity whose handle is its row, declared from its facts; the handle, its session's
    /// engine and its row ([`EntityHandle`]), is written whole as the
    /// block, and none for a background door, whose row keeps the closure and lets it go itself.
    Entity(EntityFacts),
}

/// What a declaring door states beside its upstream options, as it hands it to the body it shares
/// with its upstream twin: the set of links the entity is limited to and, from a publisher's
/// door, the one node it is declared for, each as its admission left it. An upstream door states
/// neither ([`Stated::NONE`]). Each is lent where its door read it, so no door copies one for the
/// body.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Stated<'a> {
    /// The set of links, admitted, or the code of its refusal.
    pub(crate) links: &'a DoorLinks,
    /// What a publisher's door states alone.
    pub(crate) publisher: &'a PublisherStated,
}

impl Stated<'static> {
    /// Nothing stated: every link and every node.
    pub(crate) const NONE: Self = Self {
        links: &DoorLinks::NONE,
        publisher: &PublisherStated::NONE,
    };
}

impl<'a> Stated<'a> {
    /// A set of links and no node: what every door on a set but a publisher's states.
    #[cfg(feature = "switch-doors")]
    pub(crate) const fn on(links: &'a DoorLinks) -> Self {
        Self {
            links,
            publisher: &PublisherStated::NONE,
        }
    }
}

/// What a publisher's door states beside its options and its set of links: every other door's is
/// [`PublisherStated::NONE`].
#[derive(Clone, Copy, Debug)]
pub(crate) struct PublisherStated {
    /// The node, admitted, or the code of its refusal.
    pub(crate) node: DoorNode,
    /// The room the publisher is to have for its metadata.
    #[cfg(feature = "publisher-metadata")]
    pub(crate) metadata: crate::publisher_record::MetadataRoom,
    /// The matching listeners reserved for the publisher.
    #[cfg(feature = "publisher-metadata")]
    pub(crate) matching_listeners: u32,
}

impl PublisherStated {
    /// Every node, no room and no listener.
    pub(crate) const NONE: Self = Self::of(DoorNode::NONE);

    /// Whether it states a room or a listener to keep.
    #[cfg(feature = "publisher-metadata")]
    fn reserves(&self) -> bool {
        self.metadata != crate::publisher_record::MetadataRoom::NONE || self.matching_listeners != 0
    }

    /// `node` alone, no room and no listener.
    pub(crate) const fn of(node: DoorNode) -> Self {
        Self {
            node,
            #[cfg(feature = "publisher-metadata")]
            metadata: crate::publisher_record::MetadataRoom::NONE,
            #[cfg(feature = "publisher-metadata")]
            matching_listeners: 0,
        }
    }
}

/// One door that declares an entity: its row of the one body [`declare`].
pub(crate) struct DeclareRow {
    /// Whether the door moves a closure in, which it refuses when null.
    pub(crate) takes_closure: bool,
    /// The bytes of the owned block the door writes the handle into; none is written for a
    /// background door.
    pub(crate) out_bytes: u16,
    /// The kind's declaration.
    pub(crate) declare: Declare,
    /// Whether the door refuses a null block. Where it does not, a null one asks for the
    /// background form, the declaration no handle is kept of.
    pub(crate) needs_block: bool,
}

// A row holds no address, so a shared library's loader writes none.
const _: () = assert!(align_of::<DeclareRow>() < align_of::<*const c_void>());

/// The body of every door that declares an entity. The owned block is nulled first, as pico nulls it
/// before it declares (`querier->_val = _z_querier_null();`), so every refusal leaves it null; then a
/// null block, where the row needs one, and a null closure, where it takes one, are refused before
/// anything is declared, the closure consumed; then the row's kind declares and writes its handle
/// into the owned block, none for a background door.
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
    moves: Moves,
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
    unsafe {
        body(
            row,
            moves,
            zs,
            out,
            keyexpr,
            callback,
            options,
            Stated::NONE,
        )
    }
}

/// [`declare`] of a door that states something beside its upstream options (`stated`): the row's
/// kind is handed it as its admissions left it and refuses with the code of a refused one, what
/// the call moved in let go of and the owned block left null, as on every refusal. Every door that
/// states a set comes here ([`Stated::on`]), and a publisher's, which may state a node beside it.
///
/// # Safety
/// As [`declare`]'s.
#[cfg(any(
    feature = "publication-options",
    feature = "publisher-metadata",
    feature = "switch-doors"
))]
#[inline(never)]
#[allow(clippy::too_many_arguments)]
pub(crate) unsafe fn declare_stated(
    row: &DeclareRow,
    moves: Moves,
    zs: *const z_loaned_session_t,
    out: *mut c_void,
    keyexpr: *const z_loaned_keyexpr_t,
    callback: *mut c_void,
    options: *const c_void,
    stated: Stated<'_>,
) -> ZResult {
    // SAFETY: the caller's.
    unsafe { declare_with(row, moves, zs, out, keyexpr, callback, options, stated) }
}

/// [`declare`]'s body with what the door stated (nothing from an upstream door), as
/// [`declare_stated`] reads it.
///
/// # Safety
/// As [`declare`]'s.
#[inline(always)]
#[allow(clippy::too_many_arguments)]
unsafe fn declare_with(
    row: &DeclareRow,
    moves: Moves,
    zs: *const z_loaned_session_t,
    out: *mut c_void,
    keyexpr: *const z_loaned_keyexpr_t,
    callback: *mut c_void,
    options: *const c_void,
    stated: Stated<'_>,
) -> ZResult {
    if !out.is_null() {
        // SAFETY: the caller's: `out` is a writable block of `out_bytes`.
        unsafe { core::ptr::write_bytes(out.cast::<u8>(), 0, usize::from(row.out_bytes)) };
    }
    if (row.needs_block && out.is_null()) || (row.takes_closure && callback.is_null()) {
        cold_path();
        // SAFETY: the caller's: `callback` is null or a valid moved closure, which lies as the
        // block every closure shares.
        unsafe { crate::abi::closure_drop(callback.cast()) };
        if let Declare::Entity(EntityFacts {
            encoding_at: Some(at),
            ..
        }) = &row.declare
        {
            // SAFETY: the caller's: a filter's options hold their moved encoding where its facts
            // say.
            drop(unsafe { moved_encoding(options, usize::from(*at)) });
        }
        return Z_ERR_NULL;
    }
    match &row.declare {
        #[cfg(any(feature = "connectivity", test))]
        Declare::Written => {
            // A listener of the session's own links: a program declares few beside its entities.
            cold_path();
            let Moves::Written(kind) = moves else {
                return Z_ERR_GENERIC;
            };
            // SAFETY: the caller's, which the row's kind relies on: `out` is a writable block of
            // the kind's, or null for a background door.
            if let Err(code) = unsafe { kind(zs, keyexpr, callback, options, out, stated) } {
                return code;
            }
        }
        Declare::Entity(facts) => {
            // SAFETY: the caller's, for the facts' kind: `out` is a writable block at least as large
            // as the kind's handle, or null for a background door.
            let declared = unsafe {
                declare_entity(facts, moves, zs, keyexpr, callback, options, out, stated)
            };
            if let Err(code) = declared {
                cold_path();
                return code;
            }
        }
    }
    Z_OK
}

/// The code a declaration refused before its engine is asked answers, on the path none that goes
/// ahead runs.
#[inline(always)]
fn refused_at_door<E: Into<ZResult>>(why: E) -> ZResult {
    cold_path();
    why.into()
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
    moves: Moves,
    zs: *const z_loaned_session_t,
    keyexpr: *const z_loaned_keyexpr_t,
    callback: *mut c_void,
    options: *const c_void,
    out: *mut c_void,
    stated: Stated<'_>,
) -> Result<(), ZResult> {
    let (encoding, on_closed) = match facts.encoding_at {
        None => (None, crate::session::OnClosed::Refuse),
        // SAFETY: the caller's: a filter's options hold their moved encoding where its facts say.
        Some(at) => (
            unsafe { moved_encoding(options, usize::from(at)) },
            crate::session::OnClosed::Declare,
        ),
    };
    let prologue = || {
        let links = stated.links.admitted_links().map_err(refused_at_door)?;
        let node = stated.publisher.node.admitted().map_err(refused_at_door)?;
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
                // Asked under the declaration's take.
                None,
                #[cfg(feature = "entity-link-table")]
                (facts.gated_kind(), &mut set),
            )
        }
        .map_err(refused_at_door)?;
        #[cfg(feature = "entity-link-table")]
        let links = links.with_set(set);
        Ok((handle, key, links, node))
    };
    let (handle, key, links, node) = match prologue() {
        Ok(found) => found,
        Err(code) => {
            cold_path();
            // SAFETY: the caller's: `callback` is null or a valid moved closure, which lies as the
            // block every closure shares.
            unsafe { crate::abi::closure_drop(callback.cast()) };
            return Err(code);
        }
    };
    let engine = crate::session::engine_held(handle);
    // Read before the ask, whose two arms would each read it.
    // SAFETY: the caller's: `keyexpr` is a live loan, read above.
    let existing = unsafe { crate::keyexpr::declared_of(keyexpr) };
    // A listener's order lies here until the engine takes it, and a refusal leaves it, let go of as
    // this call ends.
    let (mut place, mut filter) = (MaybeUninit::uninit(), MaybeUninit::uninit());
    let mut order;
    let ask = match moves {
        Moves::Listener(order_of) => {
            let then = out.is_null().then(|| {
                // A background door's alone.
                cold_path();
                EngineHold::into_let_go(engine.clone())
            });
            // SAFETY: the caller's, for the facts' kind: the closure is adopted here, once.
            order =
                unsafe { order_of(callback, options, engine, then, ValuePlace::new(&mut place)) }
                    .map_err(refused_at_door)?;
            RowAsk::Listener(&mut order)
        }
        // SAFETY: the caller's, for the facts' kind.
        Moves::Filter(asks) => unsafe {
            asks(
                options,
                encoding.as_ref().map(OwnedEncoding::view),
                handle,
                node,
                &mut filter,
            )
        }
        .map_err(refused_at_door)?,
        #[cfg(any(feature = "connectivity", test))]
        Moves::Written(_) => return Err(Z_ERR_GENERIC),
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
        crate::keyexpr::row_owner(engine),
        true,
    )?;
    if out.is_null() {
        cold_path();
        return Ok(());
    }
    #[cfg(feature = "publisher-metadata")]
    if stated.publisher.reserves() {
        cold_path();
        // A publisher's door alone states either.
        let filter = WriteFilter::declared(declared);
        let reserved =
            crate::publisher_record::Record::reserve(&filter, engine, stated.publisher.metadata)
                .and_then(|()| {
                    filter.reserve_listeners(engine, stated.publisher.matching_listeners)
                });
        if let Err(code) = reserved {
            filter.retract(engine);
            return Err(code);
        }
    }
    // SAFETY: the caller's: `out` is a writable block of the kind's, which holds its handle, a
    // filter's where the kind is one (the size assertion beside each kind's block).
    unsafe { write_handle(out, engine, declared, matches!(moves, Moves::Filter(_))) };
    Ok(())
}

/// Write the handle of the entity the session of `engine` declared as `declared`, its row and where
/// the row lends its key, into `out`: a write filter's, which keeps that loan, where `filter`.
///
/// # Safety
/// `out` is a writable block that holds a handle of the kind, whose bytes are no live handle.
#[inline(always)]
unsafe fn write_handle(
    out: *mut c_void,
    engine: &EngineHold,
    declared: (EntityRow, NonNull<[usize; KEY_LOAN_WORDS]>),
    filter: bool,
) {
    // Taken before the kinds part, so one body takes it.
    let held = EngineHold::weak(engine);
    // SAFETY: the caller's.
    unsafe {
        if filter {
            out.cast::<FilterHandle>()
                .write(EntityHandle::of(held, WriteFilter::declared(declared)));
        } else {
            out.cast::<EntityHandle>()
                .write(EntityHandle::of(held, BlockWord::new(declared.0.bits())));
        }
    }
}

/// A session its open prepared, whose engine is not made yet, and what every entity declared into
/// it is declared by, read once for all of them.
#[cfg(feature = "open-declared")]
pub(crate) struct PreparedSession<'a> {
    handle: &'a PicoSessionHandle,
    engine: &'a EngineHold,
    keys: EntityKeys,
    role: WhatAmI,
    rules: wz_capi_coop::PreparedRules,
}

#[cfg(feature = "open-declared")]
impl<'a> PreparedSession<'a> {
    /// The session of `handle`.
    ///
    /// # Safety
    /// The session is prepared (`crate::session::BeforeLinks`) and nothing else reaches it while
    /// the answer is used.
    pub(crate) unsafe fn of(handle: &'a PicoSessionHandle) -> Self {
        let engine = crate::session::engine_held(handle);
        Self {
            handle,
            engine,
            keys: handle.ext.entity_keys(),
            role: crate::write_filter::session_mode(handle),
            // SAFETY: the caller's: the handle holds the first holder of a session prepared and
            // not made.
            rules: unsafe { crate::session::Engine::prepared_rules(engine) },
        }
    }
}

/// Declare an entity into the session `into`, which its open prepared and whose engine is not
/// made yet, as [`declare`] declares one of the same facts into an open session: the entity's row
/// is put in the session's tables, which the engine is then made with, and no lock, link or router
/// is met. States no set of links and no node; the set the entity's own row of the closed key set
/// names is its set, as at every door. The closure is consumed whatever is answered, and the block
/// written once the entity is declared.
///
/// # Safety
/// `into` is still prepared, as [`PreparedSession::of`] read it, and nothing else reaches it;
/// `keyexpr` is null or a live loan, `callback` a valid moved closure of the kind (null for a kind
/// that takes none), `options` null or valid options of it, `out` a writable owned block of it.
// In the frame of the one loop that declares an open's elements, as the engine's half is.
#[cfg(feature = "open-declared")]
#[inline]
pub(crate) unsafe fn declare_prepared(
    (facts, moves): (&EntityFacts, Moves),
    into: &PreparedSession<'_>,
    keyexpr: *const z_loaned_keyexpr_t,
    callback: *mut c_void,
    options: *const c_void,
    out: *mut c_void,
) -> Result<(), ZResult> {
    let encoding = facts
        .encoding_at
        // SAFETY: the caller's: a filter's options hold their moved encoding where its facts say.
        .and_then(|at| unsafe { moved_encoding(options, usize::from(at)) });
    // SAFETY: the caller's.
    let key = match unsafe { crate::keyexpr::key_of(keyexpr) } {
        Ok(key) => key,
        Err(code) => {
            cold_path();
            // SAFETY: the caller's: every closure lies as the block they share.
            unsafe { crate::abi::closure_drop(callback.cast()) };
            return Err(code);
        }
    };
    let &PreparedSession {
        handle,
        engine,
        keys,
        role,
        rules,
    } = into;
    let links = EntityLinks::ANY;
    #[cfg(feature = "entity-link-table")]
    let links = links.with_set(handle.ext.link_sets.entity_set(links.set(), || {
        // SAFETY: the caller's: the handle holds the first holder of a session prepared and not
        // made.
        unsafe { crate::session::Engine::named_link_set_prepared(engine, facts.gated_kind()?, key) }
    }));
    let (mut place, mut filter) = (MaybeUninit::uninit(), MaybeUninit::uninit());
    let mut order;
    let ask = match moves {
        Moves::Listener(order_of) => {
            // SAFETY: the caller's: the closure is adopted here, once.
            order =
                unsafe { order_of(callback, options, engine, None, ValuePlace::new(&mut place)) }
                    .map_err(refused_at_door)?;
            RowAsk::Listener(&mut order)
        }
        // SAFETY: the caller's.
        Moves::Filter(asks) => unsafe {
            asks(
                options,
                encoding.as_ref().map(OwnedEncoding::view),
                handle,
                None,
                &mut filter,
            )
        }
        .map_err(refused_at_door)?,
        #[cfg(any(feature = "connectivity", test))]
        Moves::Written(_) => return Err(Z_ERR_GENERIC),
    };
    let Some(retracts) = facts.retraction.names_key(Some(role)) else {
        cold_path();
        return Err(Z_ERR_GENERIC);
    };
    let stated = facts.stated(
        keys,
        retracts,
        // No declaration of a session not opened stands for the caller's key to name.
        None,
        facts.announced_on_callers(keys),
        crate::keyexpr::row_owner(engine),
        false,
    );
    // SAFETY: the caller's: the handle holds the first holder of a session prepared and not made.
    let declared =
        unsafe { crate::session::Engine::declare_prepared(engine, rules, key, stated, links, ask) };
    let declared = match declared {
        Ok(declared) => declared,
        Err(refused) => {
            cold_path();
            return Err(crate::refusal::declare_refusal_code(
                refused,
                facts.door,
                || Z_ERR_GENERIC,
            ));
        }
    };
    // SAFETY: the caller's: `out` is a writable block of the kind's, which holds its handle, as in
    // `declare_entity`.
    unsafe { write_handle(out, engine, declared, matches!(moves, Moves::Filter(_))) };
    Ok(())
}

/// Declare an entity of `facts`' kind on `engine`, whose `entity-key-declaration` is `keys` and
/// whose role is `role`, on `keyexpr`
/// (`existing` when the caller's key is already a declaration, which is shared rather than declared
/// again), announced on the caller's key, named by `existing`, where `announced`, as `ask` asks of
/// its row, limited to the links of `links`, which its door admitted by the session's policy
/// (`Any` for a door that states none): the engine's one declaration, which declares the entity's
/// own key and then records and announces the entity to the nodes behind those links. Answers its
/// row and where the row lends its key, the loan's owner `owner`
/// ([`crate::keyexpr::row_owner`]). Where
/// `needs_link`, one a session whose links are lost cannot tell them is refused with the code of
/// its first send ([`crate::session::Told`]); a part of a composite, whose door asked before the
/// first, states it not. A refusal answers pico's code for its cause at the facts' door, a callback
/// left in its order's place, and so does a declaration that knows no role of a kind whose
/// retraction reads one; a set the engine cannot honour answers `ZEXT_ERR_UNSUPPORTED`
/// (`refusal::declare_refusal_code`).
// In the frame of the door's one body, and of the one body of every composite's parts.
#[inline(always)]
#[allow(clippy::too_many_arguments)]
fn declare_by<'k>(
    facts: &EntityFacts,
    engine: &crate::session::Engine,
    keys: EntityKeys,
    role: Option<WhatAmI>,
    keyexpr: &'k str,
    existing: Option<&DeclaredKeyexpr>,
    announced: bool,
    ask: RowAsk<'k, '_>,
    links: EntityLinks,
    owner: *const (),
    needs_link: bool,
) -> Result<(EntityRow, NonNull<[usize; KEY_LOAN_WORDS]>), ZResult> {
    let Some(retracts) = facts.retraction.names_key(role) else {
        cold_path();
        return Err(Z_ERR_GENERIC);
    };
    let stated = facts.stated(
        keys,
        retracts,
        existing.and_then(|existing| existing.held_on(engine, RowLinks::keeping(links.set()))),
        announced,
        owner,
        needs_link,
    );
    match engine.declare_row(keyexpr, stated, links, ask) {
        Ok(declared) => Ok(declared),
        Err(refused) => {
            cold_path();
            Err(refused_code(refused, facts, existing, engine))
        }
    }
}

/// The code a declaration of `facts`' kind the engine refused is answered with
/// (`refusal::declare_refusal_code`), one the session's lost links cannot tell with its first
/// send's.
// Out of line where composites declare parts, whose body and the door's would each carry it.
#[cfg_attr(feature = "advanced", inline(never))]
fn refused_code(
    refused: wz_capi_port::DeclareRefusal,
    facts: &EntityFacts,
    existing: Option<&DeclaredKeyexpr>,
    engine: &crate::session::Engine,
) -> ZResult {
    crate::refusal::declare_refusal_code(refused, facts.door, || {
        crate::session::Told::of_keyed(facts.keyed)
            .unsent(existing, engine)
            .unwrap_or(Z_ERR_GENERIC)
    })
}

/// What every part of a composite is declared on, which its door read of the session before the first.
#[cfg(any(
    feature = "advanced",
    all(feature = "queryable", feature = "admin-space"),
    all(test, feature = "peer", feature = "link-tcp")
))]
#[derive(Clone, Copy)]
pub(crate) struct PartsOf<'a> {
    /// The session's engine.
    pub(crate) engine: &'a EngineHold,
    /// The session's `entity-key-declaration`.
    pub(crate) keys: EntityKeys,
    /// The session's role; `None` for a composite that keeps none, whose parts are of kinds whose
    /// retraction reads none.
    pub(crate) role: Option<WhatAmI>,
}

/// Declare a part of the composite `of` states, as the door of its kind declares a lone one: whose
/// door asked before the first part whether the session's links stand, with `ask` made by the
/// composite and no block to write a handle into. Answers the part's row for its owner to keep, and
/// where the row lends its key.
// Out of line: each composite declares several parts, every one by this body, which reads of their
// session and their kind what every one of them would hand it.
#[cfg(any(
    feature = "advanced",
    all(feature = "queryable", feature = "admin-space"),
    all(test, feature = "peer", feature = "link-tcp")
))]
#[inline(never)]
pub(crate) fn declare_part<'k>(
    facts: &EntityFacts,
    of: PartsOf<'_>,
    keyexpr: &'k str,
    existing: Option<&DeclaredKeyexpr>,
    ask: RowAsk<'k, '_>,
    links: EntityLinks,
) -> Result<(EntityRow, NonNull<[usize; KEY_LOAN_WORDS]>), ZResult> {
    let PartsOf { engine, keys, role } = of;
    declare_by(
        facts,
        engine,
        keys,
        role,
        keyexpr,
        existing,
        facts.announced_on_callers(keys),
        ask,
        links,
        crate::keyexpr::row_owner(engine),
        false,
    )
}

/// The place `at` of an options struct's moved encoding, as a kind's facts state it.
pub(crate) const fn encoding_place(at: usize) -> Option<u16> {
    assert!(at <= u16::MAX as usize, "an option's place fits a row");
    Some(at as u16)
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
        _stated: Stated<'_>,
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
        declare: Declare::Written,
        needs_block: true,
    };

    /// A kind that writes its own handle: notes the set and the node its door handed it, refuses
    /// with the code of a refused one, and writes `PLACE` as its handle.
    unsafe fn writing_kind(
        _zs: *const z_loaned_session_t,
        _keyexpr: *const z_loaned_keyexpr_t,
        _callback: *mut c_void,
        _options: *const c_void,
        out: *mut c_void,
        stated: Stated<'_>,
    ) -> Result<(), ZResult> {
        let admitted = stated.links.admitted();
        let handed = match admitted {
            Ok(LinkRestriction::Any) => usize::MAX,
            Ok(LinkRestriction::Only(mask)) => mask as usize,
            Err(_) => 0,
        };
        HANDED.set(handed);
        NODE.set(stated.publisher.node.admitted());
        admitted?;
        stated.publisher.node.admitted()?;
        // SAFETY: the caller's: `out` is a writable block of at least a word.
        unsafe { out.cast::<usize>().write(PLACE) };
        Ok(())
    }

    const WRITTEN: DeclareRow = DeclareRow {
        takes_closure: false,
        out_bytes: out_bytes::<[usize; 2]>(),
        declare: Declare::Written,
        needs_block: true,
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
                Moves::Written(writing_kind),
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
            /// `row` declared on `links`, into a fresh block of four words.
            fn on(row: &DeclareRow, links: DoorLinks) -> (ZResult, [usize; 4]) {
                let mut out = [0xAAusize; 4];
                // SAFETY: a live block of this frame; the kinds read no pointer but `out`.
                let rc = unsafe {
                    declare_stated(
                        row,
                        Moves::Written(writing_kind),
                        SESSION,
                        out.as_mut_ptr().cast(),
                        core::ptr::null(),
                        core::ptr::without_provenance_mut::<c_void>(0x20),
                        core::ptr::null(),
                        Stated::on(&links),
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
            let publisher = PublisherStated::of(node);
            // SAFETY: a live block of this frame; the kind reads no pointer but `out`.
            let rc = unsafe {
                declare_stated(
                    &WRITTEN,
                    Moves::Written(writing_kind),
                    SESSION,
                    out.as_mut_ptr().cast(),
                    core::ptr::null(),
                    core::ptr::null_mut(),
                    core::ptr::null(),
                    Stated {
                        publisher: &publisher,
                        ..Stated::NONE
                    },
                )
            };
            (rc, out)
        }
        let mut out = [0xAAusize; 3];
        // SAFETY: a live block of this frame; the kind reads no pointer but `out`.
        let rc = unsafe {
            declare(
                &WRITTEN,
                Moves::Written(writing_kind),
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
                declare_stated(
                    &WRITTEN,
                    Moves::Written(writing_kind),
                    SESSION,
                    out.as_mut_ptr().cast(),
                    core::ptr::null(),
                    core::ptr::null_mut(),
                    core::ptr::null(),
                    Stated::on(&set),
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
    /// refused before the kind is asked, the closure of the first let go of once and the block of
    /// the second left null. Turned red by a body that asks the kind first, one that leaves the
    /// closure with the caller, or one that refuses the closure before it nulls the block.
    #[test]
    fn a_door_refused_for_its_arguments_asks_no_kind() {
        let asked = ASKED.get();
        let drops = CLOSURE_DROPS.get();
        let mut closure = counted_closure();
        let mut out = [0xAAusize; 4];
        // SAFETY: a live closure of this frame; every other pointer is null or not read.
        let (no_out, no_closure) = unsafe {
            (
                declare(
                    &OWNED,
                    Moves::Written(owning_kind),
                    SESSION,
                    core::ptr::null_mut(),
                    core::ptr::null(),
                    core::ptr::from_mut(&mut closure).cast(),
                    core::ptr::null(),
                ),
                declare(
                    &OWNED,
                    Moves::Written(owning_kind),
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
        assert_eq!(CLOSURE_DROPS.get(), drops + 1, "the closure dropped once");
        assert!(closure.call.is_null(), "and its block nulled");
        assert_eq!(
            out,
            [0, 0, 0, 0xAA],
            "a door refused for its arguments leaves its block null"
        );
    }

    /// A door whose row reads a null block as the background form asks its kind with no block, and
    /// with a block writes its handle there. Turned red by a body that refuses the null block or
    /// writes through it, or that takes the row for a background one whatever it is handed.
    #[test]
    fn a_null_block_asks_for_the_background_form_where_its_row_says() {
        let row = DeclareRow {
            takes_closure: false,
            out_bytes: out_bytes::<[usize; 3]>(),
            declare: Declare::Written,
            needs_block: false,
        };
        let mut out = [0xAAusize; 4];
        for (block, background, left) in [
            (core::ptr::null_mut(), 1, [0xAA; 4]),
            (out.as_mut_ptr().cast(), 0, [PLACE, 0, 0, 0xAA]),
        ] {
            BACKGROUND.set(0);
            // SAFETY: a null block or a live one of this frame; the kind reads no pointer.
            let rc = unsafe {
                declare(
                    &row,
                    Moves::Written(owning_kind),
                    SESSION,
                    block,
                    core::ptr::null(),
                    core::ptr::null_mut(),
                    core::ptr::null(),
                )
            };
            assert_eq!(rc, Z_OK);
            assert_eq!(BACKGROUND.get(), background, "asked with no block");
            assert_eq!(out, left);
        }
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
                Moves::Written(owning_kind),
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
                Moves::Written(owning_kind),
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

    /// Facts of a kind no session reaches in these tests.
    const UNREACHED: EntityFacts = EntityFacts {
        keyed: KeyedKind::Subscriber,
        retraction: Retraction::ByRole,
        door: Door::Entity,
        encoding_at: None,
    };

    /// The order of a kind no session of these tests reaches.
    unsafe fn unreached_order<'p>(
        _callback: *mut c_void,
        _options: *const c_void,
        _engine: &EngineHold,
        _then: Option<LetGo>,
        _place: OrderPlace<'p>,
    ) -> Result<OrderWritten<'p>, crate::locality::FieldRefusal> {
        unreachable!("a refused session asks the kind for no order")
    }

    unsafe extern "C" fn count_drop(_context: *mut c_void) {
        CLOSURE_DROPS.set(CLOSURE_DROPS.get() + 1);
    }

    unsafe extern "C" fn never_called() {}

    /// A closure whose drop is counted in `CLOSURE_DROPS`.
    fn counted_closure() -> crate::abi::ClosureBlock {
        crate::abi::ClosureBlock {
            context: core::ptr::without_provenance_mut::<c_void>(0x30),
            call: never_called as unsafe extern "C" fn() as *const c_void,
            drop: Some(count_drop),
        }
    }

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
            needs_block: true,
        };
        let background = DeclareRow {
            takes_closure: true,
            out_bytes: out_bytes::<[usize; 3]>(),
            declare: Declare::Entity(UNREACHED),
            needs_block: false,
        };
        for (row, out) in [(&owned, true), (&background, false)] {
            let drops = CLOSURE_DROPS.get();
            let mut closure = counted_closure();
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
                    Moves::Listener(unreached_order),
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

    /// A part of a composite is declared on what its door read of the session, its order taken by the
    /// engine and its row and its key's loan answered; one that is refused answers its code and
    /// leaves its order where the composite made it. Turned red by a part that reads its session's
    /// role as another, or one refused whose order is let go of.
    #[cfg(all(feature = "peer", feature = "liveliness"))]
    #[test]
    #[cfg_attr(
        miri,
        ignore = "the test opens a session on the host's network, a free port and its \
                  sockets, which the interpreter does not have"
    )]
    #[cfg(feature = "link-tcp")]
    fn a_composites_part_is_declared_on_what_its_door_read() {
        use crate::session::{
            listening_on_loopback, session_handle, z_session_drop, z_session_loan, z_session_move,
        };
        let mut session = listening_on_loopback();
        // SAFETY: the session is live and owned by this frame.
        let handle = unsafe { session_handle(z_session_loan(&session)) }
            .expect("an open session has its handle");
        let read = crate::write_filter::PicoSession::of(handle).parts();
        let knows_no_role = PartsOf { role: None, ..read };
        let part = |facts: &EntityFacts, of, order: &mut Option<Order>| {
            let ask = RowAsk::Listener(order);
            declare_part(facts, of, "demo/part", None, ask, EntityLinks::ANY)
        };
        let mut order = Some(Order::token(()));
        assert_eq!(
            part(&crate::pubsub::SUBSCRIBER_FACTS, knows_no_role, &mut order).map(|_| ()),
            Err(Z_ERR_GENERIC),
            "a kind whose retraction reads the role, on a composite that keeps none"
        );
        assert!(order.is_some(), "a refused part's order is its composite's");
        let (row, loan) = part(&crate::liveliness::TOKEN_FACTS, knows_no_role, &mut order)
            .expect("a token's retraction reads no role");
        assert!(order.is_none(), "the engine took the order");
        // SAFETY: the row keeps its key until it is undeclared below.
        let key = unsafe { wz_session_core::session_tables::KeyLoan::lent_text(loan) };
        assert_eq!(key, "demo/part");
        wz_capi_port::SessionApi::undeclare_entity(EngineHold::as_ref(read.engine), row);
        // SAFETY: the session is live and owned here, and given up by this call.
        unsafe { z_session_drop(z_session_move(&mut session)) };
    }

    /// A filter's facts name where its options hold their moved encoding, and a listener's name no
    /// place. Turned red by facts that name another kind's options, or a listener that takes one.
    #[test]
    fn a_filters_facts_name_where_its_options_hold_the_encoding() {
        use crate::pubsub::{z_publisher_options_t, PUBLISHER_FACTS, SUBSCRIBER_FACTS};
        assert_eq!(
            PUBLISHER_FACTS.encoding_at.map(usize::from),
            Some(core::mem::offset_of!(z_publisher_options_t, encoding))
        );
        assert_eq!(SUBSCRIBER_FACTS.encoding_at, None);
        #[cfg(feature = "query")]
        assert_eq!(
            crate::querier::QUERIER_FACTS.encoding_at.map(usize::from),
            Some(core::mem::offset_of!(
                crate::querier::z_querier_options_t,
                encoding
            ))
        );
        #[cfg(feature = "queryable")]
        assert_eq!(crate::query::QUERYABLE_FACTS.encoding_at, None);
        #[cfg(feature = "liveliness")]
        assert_eq!(crate::liveliness::TOKEN_FACTS.encoding_at, None);
    }

    /// A door whose row says its kind writes its own handle, handed the move of a kind that does
    /// not, is refused with its block left null and nothing asked. Turned red by a body that asks
    /// what it was handed.
    #[test]
    fn a_door_handed_another_forms_move_is_refused() {
        let mut out = [0xAAusize; 4];
        // SAFETY: a live block of this frame; no kind is asked.
        let rc = unsafe {
            declare(
                &OWNED,
                Moves::Listener(unreached_order),
                SESSION,
                out.as_mut_ptr().cast(),
                core::ptr::null(),
                core::ptr::without_provenance_mut::<c_void>(0x20),
                core::ptr::null(),
            )
        };
        assert_eq!(rc, Z_ERR_GENERIC);
        assert_eq!(out, [0, 0, 0, 0xAA]);
    }

    /// Each door of a kind whose handle is its row names its own kind's facts, and each kind reads
    /// its key's rule from them: its own declaration and the key it is announced on as each value
    /// of a session's `entity-key-declaration` gives that kind ([`EntityFacts::key_rule`]). Turned
    /// red by a door row that names another kind's facts, a kind's rule written as another's, or an
    /// announce rule read from a row other than the kind's own or from a value other than the
    /// session's.
    #[test]
    fn each_declaring_door_reads_its_own_kinds_rules() {
        let rows: &[(&str, &DeclareRow, EntityFacts, KeyedKind)] = &[
            (
                "z_declare_publisher",
                &crate::pubsub::PUBLISHER,
                crate::pubsub::PUBLISHER_FACTS,
                KeyedKind::Publisher,
            ),
            #[cfg(feature = "query")]
            (
                "z_declare_querier",
                &crate::querier::QUERIER,
                crate::querier::QUERIER_FACTS,
                KeyedKind::Querier,
            ),
            (
                "z_declare_subscriber",
                &crate::pubsub::SUBSCRIBER,
                crate::pubsub::SUBSCRIBER_FACTS,
                KeyedKind::Subscriber,
            ),
            #[cfg(feature = "queryable")]
            (
                "z_declare_queryable",
                &crate::query::QUERYABLE,
                crate::query::QUERYABLE_FACTS,
                KeyedKind::Queryable,
            ),
            #[cfg(all(feature = "queryable", feature = "replay-cache"))]
            (
                "a history cache's queryable",
                &crate::query::HISTORY_QUERYABLE,
                crate::query::HISTORY_QUERYABLE_FACTS,
                KeyedKind::Queryable,
            ),
            #[cfg(feature = "liveliness")]
            (
                "z_liveliness_declare_subscriber",
                &crate::liveliness::LIVELINESS_SUBSCRIBER,
                crate::liveliness::LIVELINESS_SUBSCRIBER_FACTS,
                KeyedKind::LivelinessSubscriber,
            ),
            #[cfg(feature = "liveliness")]
            (
                "z_liveliness_declare_token",
                &crate::liveliness::TOKEN,
                crate::liveliness::TOKEN_FACTS,
                KeyedKind::Token,
            ),
        ];
        for &(door, row, kind, keyed) in rows {
            let Declare::Entity(facts) = &row.declare else {
                panic!("{door}: a kind whose handle is its row is declared from its facts");
            };
            assert_eq!(*facts, kind, "{door} names its own kind's facts");
            assert_eq!(facts.keyed, keyed, "{door}: its kind");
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

    /// The one body keeps each kind's own key in its row and names its session as the owner of the
    /// key's loan, which a key made of the loan reads. A token's row names it as every kind's does:
    /// no door lends a token's key, so nobody reads it there. Turned red by a declaration that states
    /// no owner, or a row that is given another entity's key.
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
                (token_key.len(), true),
                "a token's row keeps its key and names the owner every kind's does"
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
