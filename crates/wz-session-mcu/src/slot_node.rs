// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The application of a client node on the slot profile, written ONCE for every platform: the
//! storage it holds, the factory its sessions are made from, the documents it answers with, and
//! the loop that drives it. A platform (the kit's Zephyr image, the Linux process of
//! `deploy/host-slot-node`) is a [`NodePort`]: the few things the loop cannot know, and nothing
//! of the loop itself.
//!
//! The two nodes this replaces were written twice and had begun to differ in what they said,
//! not in what they did: the same set-up (the runtime, the observer, the host, the dialler), the
//! same handshake parameters, and a loop that does the same four things in the same order. A
//! change to the loop (the wake of a mailbox, a counted refusal) had to be made in both, and a
//! gate could not see that it was not.
//!
//! # What a platform supplies
//!
//! | what | where |
//! | --- | --- |
//! | the clock, the entropy, the stack (sockets) and its link | the types `C`, `E`, `T` of [`ClientNode`] |
//! | the node's identity (the zenoh id, the signing secret) | [`NodeIdentity`], filled from the board |
//! | the console, the sleep between two dials, a per-round check | [`NodePort`] |
//! | what the application does each round (a getter, a status line) | [`NodeApp`] |
//! | what a session reports its iterations to | [`SessionLayer`] ([`Answering`] asks nothing) |
//!
//! # What the loop does
//!
//! Each round: run the tasks that are ready, advance the node to the clock, give the application
//! its turn ([`NodeApp::after_tick`], which may end the run), say what changed
//! ([`RoundWatch`]: a session coming or going, a table that refused, the rounds a second), give
//! the platform its check ([`NodePort::observe`]), and sleep if the node holds no session (a node
//! with a socket sleeps in the socket's wait). The observation is a value-in, value-out type with
//! no console in it, so its rules are tested without a socket.
//!
//! # Storage
//!
//! [`NodeStorage`] is every big table the node holds, in ONE `static` whose initial value is all
//! zero bytes, so the linker places it in `.bss` and not in `.data`: one non-zero byte anywhere
//! in a `static` moves all of it. The image states the numbers as const generics; a
//! `const _: () = assert!(..)` beside the `static` holds them to the deploy file.
//!
//! This module does not link `alloc`.

use core::cell::{Cell, RefCell, UnsafeCell};
use core::fmt;
use core::mem::MaybeUninit;
use core::ops::ControlFlow;

use wz_runtime_coop::session_drive::{Accept, Bind, PumpSlots, SlotStack};
use wz_runtime_coop::session_runtime::SessionHandle;
use wz_runtime_coop::{ClockSource, CoopLocalSet, CoopRuntime, CoopTime, RuntimeCell};
use wz_session_core::byte_cells::ByteCells;
use wz_session_core::connect_endpoints::{ConnectEndpoints, ConnectEntry, EndpointText};
use wz_session_core::entropy::EntropySource;
use wz_session_core::limits::SessionLimits;
use wz_session_core::link::BoxedLinkDriver;
use wz_session_core::policy::SessionPolicy;
use wz_session_core::session_init_params::{
    cookie_bytes, KeepAliveConf, LinkRxConf, SessionInitParams, SessionZid, TxQueueConf,
};
use wz_session_core::session_slot::SessionSlots;
use wz_session_core::session_timeouts::SessionTimeouts;
use wz_session_core::signing_key::SigningKey;
use wz_session_core::slot_observer::{ObserverCell, Requesters};
use wz_session_core::text_out::{FixedText, LogPart};
use wz_session_core::zid_hex::write_zenoh_hex;
use wz_session_core::WhatAmI;
use LogPart::{Str, U64};

use crate::app_layer::{NoReplies, SessionEvents, SlotApp, SlotDispatch};
use crate::connect_manager::{DeclaredPeer, EndpointSource, PeerStore};
use crate::latest::{LatestRef, LatestSink};
use crate::slot_client::{
    register_answer, register_document, register_latest, Answer, Declaration, DeclarationKind,
    DocumentSinks, Listening, SlotClientNode,
};
use crate::slot_dial::SessionFactory;
use crate::slot_host::SessionHost;
pub use crate::slot_plane::NoPlane;
use crate::slot_plane::{Plane, PlaneContext, PlaneRunning};

/// The KeepAlives a session of the node sends in a lease.
const KEEP_ALIVE: KeepAliveConf = KeepAliveConf::PICO;

// A constant of the image, not a value an open is handed, so the count every open refuses is refused
// when the image is compiled, under the pace that needs the most of them, whichever the node states.
const _: () = assert!(
    wz_session_core::lease::pace_keeps_lease(
        KEEP_ALIVE.per_lease,
        wz_session_core::policy::KeepAlivePace::Tick
    ),
    "the node's KeepAlives paced by the tick leave its links silent for their lease"
);

/// The longest zenoh id: 16 bytes.
pub const ZID_MAX: usize = 16;
/// The bytes of the secret the node signs its cookies with.
pub const SIGNING_KEY_BYTES: usize = 32;

// ---------------------------------------------------------------------------------------------
// Storage
// ---------------------------------------------------------------------------------------------

/// The node's big tables, in one `static` whose initial value is ALL ZERO BYTES.
///
/// `T` is the stack the node runs over and `E` the entropy a session owns; the numbers are the
/// image's: the runtime's task table (`TASKS` cells of `TASK_BYTES` bytes) and timer table
/// (`TIMERS`), the sessions the node holds at most (`SESSIONS`), and the bytes of one receive
/// buffer (`RX`) and one frame being sent (`TX`).
pub struct NodeStorage<
    C,
    T,
    E,
    const TASKS: usize,
    const TASK_BYTES: usize,
    const TIMERS: usize,
    const SESSIONS: usize,
    const RX: usize,
    const TX: usize,
    const RUN: usize = DEFAULT_RUN_BYTES,
> where
    C: ClockSource + 'static,
    T: SlotStack,
    E: EntropySource + Send + 'static,
{
    /// The runtime and the tables its tasks and timers live in.
    pub runtime: RuntimeCell<C, TASKS, TASK_BYTES, TIMERS>,
    /// The session slots.
    pub sessions: SessionSlots<CoopRuntime<C, T::Driver>, CoopTime<C>, T::Driver, E, SESSIONS>,
    /// The pump cells.
    pub pumps: PumpSlots<C, T::Pump, SESSIONS, T::Driver>,
    /// The observer, with the queryables.
    pub app: SlotApp<DocumentSinks>,
    /// The receive buffers the links claim, one batch long each.
    pub rx: ByteCells<RX, SESSIONS>,
    /// The buffers the links' frames are encoded into, one batch long each.
    pub tx: ByteCells<TX, SESSIONS>,
    /// The machines of the endpoints the node holds, one per endpoint: some 10 KB, which would sit on
    /// the stack of the loop's thread if the node carried them.
    pub peers: PeerStore,
    /// The room the loop's own state is built in, for as long as it runs: the host, the factory and
    /// the node, about 550 bytes that would sit in the frame of the loop, under every call it makes,
    /// if the loop held them as locals.
    pub run: RunArena<RUN>,
}

// SAFETY: the profile's rule, stated on the type: the node is driven by one cooperative loop on
// one thread, which is the only thing that reaches these tables; each member is `Sync` by the
// same rule.
unsafe impl<
        C,
        T,
        E,
        const TASKS: usize,
        const TASK_BYTES: usize,
        const TIMERS: usize,
        const SESSIONS: usize,
        const RX: usize,
        const TX: usize,
        const RUN: usize,
    > Sync for NodeStorage<C, T, E, TASKS, TASK_BYTES, TIMERS, SESSIONS, RX, TX, RUN>
where
    C: ClockSource + 'static,
    T: SlotStack,
    E: EntropySource + Send + 'static,
{
}

impl<
        C,
        T,
        E,
        const TASKS: usize,
        const TASK_BYTES: usize,
        const TIMERS: usize,
        const SESSIONS: usize,
        const RX: usize,
        const TX: usize,
        const RUN: usize,
    > NodeStorage<C, T, E, TASKS, TASK_BYTES, TIMERS, SESSIONS, RX, TX, RUN>
where
    C: ClockSource + 'static,
    T: SlotStack,
    E: EntropySource + Send + 'static,
{
    /// Every table empty; all zero bytes.
    pub const fn new() -> Self {
        Self {
            runtime: RuntimeCell::new(),
            sessions: SessionSlots::new(),
            pumps: PumpSlots::new(),
            app: SlotApp::new(),
            rx: ByteCells::new(),
            tx: ByteCells::new(),
            peers: PeerStore::new(),
            run: RunArena::new(),
        }
    }
}

impl<
        C,
        T,
        E,
        const TASKS: usize,
        const TASK_BYTES: usize,
        const TIMERS: usize,
        const SESSIONS: usize,
        const RX: usize,
        const TX: usize,
        const RUN: usize,
    > Default for NodeStorage<C, T, E, TASKS, TASK_BYTES, TIMERS, SESSIONS, RX, TX, RUN>
where
    C: ClockSource + 'static,
    T: SlotStack,
    E: EntropySource + Send + 'static,
{
    fn default() -> Self {
        Self::new()
    }
}

/// The bytes of [`RunArena`] a [`NodeStorage`] has unless its image states another: room for the
/// host, the factory and the node of a node that accepts a few sessions, with some to spare. An image
/// states its own (the number a build of it needs, in a `const` that the loop checks when it is
/// compiled) to give the rest back.
pub const DEFAULT_RUN_BYTES: usize = 1024;

pub use crate::run_arena::{run_bytes_needed, RunArena};

// ---------------------------------------------------------------------------------------------
// Documents and declarations
// ---------------------------------------------------------------------------------------------

/// A queryable the node answers: every query under `key` is answered with `body`, a JSON text.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Document {
    /// The key the queryable is declared under.
    pub key: &'static str,
    /// What it answers with.
    pub body: &'static str,
}

/// The bytes every document is made of: `MAX` bytes of `x`, so that a document of any length up to
/// `MAX` is a prefix of one `static` and its body (`&'static str`) costs no allocation. The image
/// declares the pool as a `static`; the front end that chose the documents (a command line, a
/// declaration) asks it for each body.
pub struct BodyPool<const MAX: usize>([u8; MAX]);

impl<const MAX: usize> BodyPool<MAX> {
    /// A pool of `x`. Not all zero, so it is in `.rodata` and not `.bss`: it is read-only data.
    pub const fn new() -> Self {
        Self([b'x'; MAX])
    }

    /// The body of `bytes` bytes, or `None` when the pool is shorter. Usable in a `const`, so a
    /// declaration's documents are checked when the image is built.
    pub const fn text(&'static self, bytes: usize) -> Option<&'static str> {
        if bytes > MAX {
            return None;
        }
        let (prefix, _) = self.0.split_at(bytes);
        match core::str::from_utf8(prefix) {
            Ok(text) => Some(text),
            Err(_) => None,
        }
    }
}

impl<const MAX: usize> Default for BodyPool<MAX> {
    fn default() -> Self {
        Self::new()
    }
}

/// The documents a front end chose, as the node registers them, and how many: each `(key, bytes)`
/// is a queryable under `key` that answers with `bytes` bytes of `pool`. The console line, as the
/// reason, when one does not fit the pool.
pub fn documents_of<const N: usize, const MAX: usize>(
    pool: &'static BodyPool<MAX>,
    chosen: &[Option<(&'static str, usize)>; N],
) -> Result<([Document; N], usize), &'static str> {
    let mut out = [Document { key: "", body: "" }; N];
    // As many chosen documents as `chosen` has cells, so at most `N`.
    let mut taken = 0usize;
    for (slot, (key, bytes)) in out.iter_mut().zip(chosen.iter().flatten()) {
        let body = pool
            .text(*bytes)
            .ok_or("wz: FAIL - a document is longer than the body pool")?;
        *slot = Document { key, body };
        taken = taken.wrapping_add(1);
    }
    Ok((out, taken))
}

/// Why a [`SingleEndpoint`] refused the locator it was given.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EndpointRefused {
    /// The locator's text is longer than one row of the connect manager's table.
    TooLong,
    /// The endpoint was set before.
    Twice,
}

impl EndpointRefused {
    /// The console line.
    pub const fn message(self) -> &'static str {
        match self {
            Self::TooLong => "wz: FAIL - the router endpoint is longer than a locator row",
            Self::Twice => "wz: FAIL - the router endpoint was set twice",
        }
    }
}

/// The one endpoint a node dials when it is learned after the program starts (a command line):
/// written once, before the node exists, and read by the connect manager. An endpoint known when
/// the image is built is `connect_manager::StaticEndpoints`, which is checked at compile time.
pub struct SingleEndpoint {
    endpoint: core::cell::OnceCell<EndpointText>,
}

// SAFETY: the profile's rule: one thread runs the program, and the cell is written once, before the
// node that reads it exists.
unsafe impl Sync for SingleEndpoint {}

impl SingleEndpoint {
    /// No endpoint yet: the manager sees an empty list.
    pub const fn new() -> Self {
        Self {
            endpoint: core::cell::OnceCell::new(),
        }
    }

    /// Set the endpoint to `locator`'s text.
    pub fn set(&self, locator: &dyn fmt::Display) -> Result<(), EndpointRefused> {
        use core::fmt::Write;
        let mut text = EndpointText::new();
        write!(text, "{locator}").map_err(|_| EndpointRefused::TooLong)?;
        self.endpoint.set(text).map_err(|_| EndpointRefused::Twice)
    }
}

impl Default for SingleEndpoint {
    fn default() -> Self {
        Self::new()
    }
}

impl EndpointSource for SingleEndpoint {
    fn generation(&self) -> u32 {
        0
    }

    fn endpoints(&self) -> (u32, ConnectEndpoints) {
        let mut out = ConnectEndpoints::new();
        if let Some(text) = self.endpoint.get() {
            let _ = out.push(ConnectEntry::single(text.clone()));
        }
        (0, out)
    }
}

/// Why [`LaunchedPeers`] refused the peers it was given.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LaunchedPeersRefused {
    /// More peers than the cell has places for.
    TooMany,
    /// The peers were set before.
    Twice,
}

impl LaunchedPeersRefused {
    /// The console line.
    pub const fn message(self) -> &'static str {
        match self {
            Self::TooMany => "wz: FAIL - more --peer arguments than the node has places for",
            Self::Twice => "wz: FAIL - the peers were set twice",
        }
    }
}

/// The peers a node holds by their zid that are learned after the program starts (a command line):
/// the same peers [`ClientNode::peers`] takes from a declaration, written once, before the node
/// exists, and read as the list the node holds from its first tick. A peer known when the image is
/// built is a `DeclaredPeer` in a `static` slice, which the declaration checks at compile time.
///
/// `N` is the most it holds. Holding one still needs a dialer that verifies the node it dialled
/// for and room for it in the connect manager (`MAX_PEER_NODES`); a build with neither stops at
/// start and names the peer, as it does for a declared one.
pub struct LaunchedPeers<const N: usize> {
    peers: core::cell::OnceCell<([DeclaredPeer; N], usize)>,
}

// SAFETY: the profile's rule, as for `SingleEndpoint`: one thread runs the program, and the cell is
// written once, before the node that reads it exists.
unsafe impl<const N: usize> Sync for LaunchedPeers<N> {}

impl<const N: usize> LaunchedPeers<N> {
    /// No peers yet: the node holds none.
    pub const fn new() -> Self {
        Self {
            peers: core::cell::OnceCell::new(),
        }
    }

    /// Set the peers to `given`, in order.
    pub fn set(&self, given: &[DeclaredPeer]) -> Result<(), LaunchedPeersRefused> {
        if given.len() > N {
            return Err(LaunchedPeersRefused::TooMany);
        }
        let mut table = [DeclaredPeer {
            zid: [0; wz_session_core::credential_identity::CREDENTIAL_ZID_BYTES],
            locator: "",
        }; N];
        table[..given.len()].copy_from_slice(given);
        self.peers
            .set((table, given.len()))
            .map_err(|_| LaunchedPeersRefused::Twice)
    }

    /// The peers that were set, or none.
    pub fn peers(&'static self) -> &'static [DeclaredPeer] {
        match self.peers.get() {
            Some((table, count)) => &table[..*count],
            None => &[],
        }
    }
}

impl<const N: usize> Default for LaunchedPeers<N> {
    fn default() -> Self {
        Self::new()
    }
}

/// The declarations the node sends on each session, in the order of their registrations: a
/// `&'static [Declaration]` of at most `N`, held in storage the image declares. `N` is the image's
/// number of documents (each is one queryable), so the list is no longer than what it holds.
///
/// The cells start uninitialised, not as a placeholder declaration: a placeholder's key is a
/// pointer, which is not zero, and one non-zero byte would move the `static` from `.bss` to
/// `.data`, which costs its bytes twice (in RAM and in flash).
pub struct Declared<const N: usize> {
    items: UnsafeCell<[MaybeUninit<Declaration>; N]>,
    len: Cell<usize>,
}

// SAFETY: the profile's rule: one thread runs the program, and the list is written only by
// `install_documents`, before the node that reads it exists.
unsafe impl<const N: usize> Sync for Declared<N> {}

impl<const N: usize> Declared<N> {
    /// An empty list.
    pub const fn new() -> Self {
        Self {
            items: UnsafeCell::new([const { MaybeUninit::uninit() }; N]),
            len: Cell::new(0),
        }
    }

    /// Add a declaration. `false` when the list is full.
    fn push(&self, declaration: Declaration) -> bool {
        let at = self.len.get();
        // SAFETY: nothing holds a reference into the list yet (`all` is called after the last
        // push), and one thread runs the program.
        let Some(cell) = (unsafe { &mut *self.items.get() }).get_mut(at) else {
            return false;
        };
        *cell = MaybeUninit::new(declaration);
        // Below `N`, the cell just written.
        self.len.set(at.wrapping_add(1));
        true
    }

    /// The declarations made so far, as the node holds them for the life of the process.
    fn all(&'static self) -> &'static [Declaration] {
        // SAFETY: called once, after the last `push`; nothing writes the list afterwards. The
        // first `len` cells (at most `N`) were written by `push`, and `MaybeUninit<Declaration>`
        // has the layout of a `Declaration`.
        unsafe {
            core::slice::from_raw_parts(self.items.get().cast::<Declaration>(), self.len.get())
        }
    }
}

impl<const N: usize> Default for Declared<N> {
    fn default() -> Self {
        Self::new()
    }
}

/// A subscription the node declares: every sample the router forwards on `key` is kept in a cell,
/// cut to `capacity` bytes.
#[derive(Clone, Copy)]
pub struct Subscription {
    /// The key it is declared under.
    pub key: &'static str,
    /// The cell that keeps the latest sample, and which one it is.
    pub cell: LatestRef,
    /// The bytes of a payload it keeps.
    pub capacity: usize,
}

/// A queryable the node answers from a subscription: every query under `key` is answered with the
/// payload the subscription's cell holds (nothing while the cell is empty).
#[derive(Clone, Copy)]
pub struct Mirror {
    /// The key the queryable is declared under.
    pub key: &'static str,
    /// The cell it answers from.
    pub cell: LatestRef,
}

/// The entities a node declares beside its documents: what it subscribes to, what it answers from
/// those subscriptions, and the liveliness tokens that say it is alive.
#[derive(Clone, Copy)]
pub struct Entities<'a> {
    /// The subscriptions.
    pub subscriptions: &'a [Subscription],
    /// The queryables that answer from them.
    pub mirrors: &'a [Mirror],
    /// The keys of the liveliness tokens it declares on every session. A token holds nothing the
    /// node keeps: the router has it for as long as the session lasts.
    pub tokens: &'a [&'static str],
    /// The lifecycle verbs it binds in band, on one queryable more (`client-verbs`), or `None` for
    /// a node that names no commander. [`ClientNode::start`] names them with the node's zid
    /// before they are registered.
    #[cfg(feature = "client-verbs")]
    pub verbs: Option<&'static crate::admin_fixed::InBandVerbs>,
}

impl Entities<'static> {
    /// A node that declares only its documents.
    pub const NONE: Self = Self {
        subscriptions: &[],
        mirrors: &[],
        tokens: &[],
        #[cfg(feature = "client-verbs")]
        verbs: None,
    };
}

/// Why the node's observer could not be built. The node does not start: it would declare what
/// nothing answers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InstallRefused {
    /// The registry refused a queryable (it is full, or the key does not fit).
    Registry,
    /// The subscriber table refused a subscription (it is full, or the key does not fit).
    Subscriptions,
    /// A liveliness token was asked for by a node built without `declare-token`, which cannot send
    /// it: it would run, and no router would ever hear it.
    Tokens,
    /// More documents than the node can declare.
    TooManyDeclarations,
    /// The observer was built before.
    Twice,
    /// The lifecycle verbs could not be named for the node (its zid, or the key made of it, does
    /// not fit), or were registered before they were named: the node would declare a queryable
    /// that answers under no key of its own.
    #[cfg(feature = "client-verbs")]
    Verbs,
}

impl InstallRefused {
    /// The console line.
    pub const fn message(self) -> &'static str {
        match self {
            Self::Registry => "wz: FAIL - the node's observer refused a queryable",
            Self::Subscriptions => "wz: FAIL - the node's observer refused a subscription",
            Self::Tokens => "wz: FAIL - a liveliness token, and this node cannot declare one",
            Self::TooManyDeclarations => "wz: FAIL - more documents than declarations",
            Self::Twice => "wz: FAIL - the observer was installed twice",
            #[cfg(feature = "client-verbs")]
            Self::Verbs => "wz: FAIL - the node's lifecycle verbs have no key of the node's own",
        }
    }
}

/// Build the observer in `app`, where it stays, hold it to `limits` (the snapshot the node's
/// creator resolved), register a queryable for each of `documents` on it and record its declaration
/// in `declared`.
///
/// Its own function, not inlined into the loop, for the stack: the observer itself is large and
/// is never a value.
#[inline(never)]
pub fn install_documents<const N: usize>(
    app: &'static SlotApp<DocumentSinks>,
    limits: SessionLimits,
    documents: &[Document],
    declared: &Declared<N>,
) -> Result<&'static ObserverCell<DocumentSinks>, InstallRefused> {
    install_entities(app, limits, documents, &Entities::NONE, declared)
}

/// [`install_documents`], and the subscriptions, the queryables that answer from them, the
/// liveliness tokens and the lifecycle verbs. The declarations are recorded in this order: the
/// documents, the mirrors, the verbs, the subscriptions, the tokens.
///
/// The observer is held to `limits` before anything is registered on it, so a registration past a
/// stated quota is refused as one past the build's capacity is. `limits` is taken by value: where
/// the build allows each limit one value it holds no byte and is no argument at all.
#[inline(never)]
pub fn install_entities<const N: usize>(
    app: &'static SlotApp<DocumentSinks>,
    limits: SessionLimits,
    documents: &[Document],
    entities: &Entities<'_>,
    declared: &Declared<N>,
) -> Result<&'static ObserverCell<DocumentSinks>, InstallRefused> {
    let installed = app.install_with(|observer| {
        observer.limit_to(&limits);
        for document in documents {
            register_document(&mut observer.tables.queryables, document.key, document.body)
                .map_err(|_| InstallRefused::Registry)?;
            if !declared.push(Declaration {
                kind: DeclarationKind::Queryable,
                key: document.key,
            }) {
                return Err(InstallRefused::TooManyDeclarations);
            }
        }
        for mirror in entities.mirrors {
            register_answer(
                &mut observer.tables.queryables,
                mirror.key,
                Answer::Latest(mirror.cell),
            )
            .map_err(|_| InstallRefused::Registry)?;
            if !declared.push(Declaration {
                kind: DeclarationKind::Queryable,
                key: mirror.key,
            }) {
                return Err(InstallRefused::TooManyDeclarations);
            }
        }
        // The verbs answer under the node's own key, which naming them made.
        #[cfg(feature = "client-verbs")]
        if let Some(legs) = entities.verbs {
            let key = legs.key().ok_or(InstallRefused::Verbs)?;
            register_answer(&mut observer.tables.queryables, key, Answer::Verbs(legs))
                .map_err(|_| InstallRefused::Registry)?;
            if !declared.push(Declaration {
                kind: DeclarationKind::Queryable,
                key,
            }) {
                return Err(InstallRefused::TooManyDeclarations);
            }
        }
        for subscription in entities.subscriptions {
            let sink = LatestSink::new(
                subscription.cell.slots,
                subscription.cell.index,
                subscription.capacity,
            );
            register_latest(&mut observer.tables.subscribers, subscription.key, sink)
                .map_err(|_| InstallRefused::Subscriptions)?;
            if !declared.push(Declaration {
                kind: DeclarationKind::Subscriber,
                key: subscription.key,
            }) {
                return Err(InstallRefused::TooManyDeclarations);
            }
        }
        // A token is only a declaration: nothing is registered on the observer for it.
        #[cfg(not(feature = "declare-token"))]
        if !entities.tokens.is_empty() {
            return Err(InstallRefused::Tokens);
        }
        #[cfg(feature = "declare-token")]
        for key in entities.tokens {
            if !declared.push(Declaration {
                kind: DeclarationKind::Token,
                key,
            }) {
                return Err(InstallRefused::TooManyDeclarations);
            }
        }
        Ok(())
    });
    match installed {
        Ok((observer, Ok(()))) => Ok(observer),
        Ok((_, Err(why))) => Err(why),
        Err(_) => Err(InstallRefused::Twice),
    }
}

// ---------------------------------------------------------------------------------------------
// Identity and the factory
// ---------------------------------------------------------------------------------------------

/// Who the node claims to be, and the secret it signs its cookies with.
#[derive(Clone)]
pub struct NodeIdentity {
    zid: SessionZid,
    key: SigningKey,
}

impl NodeIdentity {
    /// An identity from `zid` (1 to [`ZID_MAX`] bytes) and the signing secret. `None` when the
    /// zenoh id does not fit, or the secret is not a key.
    pub fn new(zid: &[u8], key: [u8; SIGNING_KEY_BYTES]) -> Option<Self> {
        Some(Self {
            zid: SessionZid::new(zid).ok()?,
            key: SigningKey::from_slice(&key).ok()?,
        })
    }

    /// The zenoh id.
    pub fn zid(&self) -> &[u8] {
        self.zid.as_slice()
    }

    /// The zenoh id as the value a session and a plane are made with.
    pub fn session_zid(&self) -> SessionZid {
        self.zid
    }

    /// The zenoh id in its hex form, in fixed text.
    pub fn zid_hex(&self) -> FixedText<33> {
        let mut text: FixedText<33> = FixedText::new();
        write_zenoh_hex(self.zid(), &mut text);
        text
    }

    /// zenoh 1.x's handshake shape as a client, with a batch the receive slot holds whole, for a
    /// session whose machines read `policy` and whose tables are held to `limits`, the snapshots
    /// the node's creator resolved.
    pub fn params(
        &self,
        batch_size: u16,
        policy: &SessionPolicy,
        limits: &SessionLimits,
    ) -> SessionInitParams {
        self.params_as(WhatAmI::Client, batch_size, policy, limits)
    }

    /// The same shape presented as a peer: what a node that accepts connections says to the
    /// side that opened one, since a stock client refuses another client.
    pub fn accepted_params(
        &self,
        batch_size: u16,
        policy: &SessionPolicy,
        limits: &SessionLimits,
    ) -> SessionInitParams {
        self.params_as(WhatAmI::Peer, batch_size, policy, limits)
    }

    fn params_as(
        &self,
        whatami: WhatAmI,
        batch_size: u16,
        policy: &SessionPolicy,
        limits: &SessionLimits,
    ) -> SessionInitParams {
        SessionInitParams {
            whatami,
            zid: self.zid,
            seq_num_res: wz_session_core::policy::SnResolution::Bits32,
            req_id_res: 2,
            batch_size,
            lease_ms: 10_000,
            keep_alive: KEEP_ALIVE,
            initial_sn: 0,
            cookie: cookie_bytes([]),
            tx_queue: TxQueueConf::of_snapshot(
                policy,
                &wz_session_core::limits::SessionLimits::BUILD,
            ),
            link_rx: LinkRxConf::default(),
            policy: *policy,
            limits: *limits,
            cookie_signing_key: self.key.clone().into(),
            region: None,
        }
    }
}

/// What a session reports its iterations to: the layer the node builds for the session whose
/// handle this is, over the process-wide observer. [`Answering`] is the node that asks nothing; a
/// node that asks (`deploy/host-slot-node`'s getter) wraps the same dispatch in its own.
pub trait SessionLayer<
    C: ClockSource + 'static,
    D: BoxedLinkDriver + ?Sized + 'static = dyn BoxedLinkDriver,
>
{
    /// The application layer of a session, kept in its task.
    type Events: SessionEvents + 'static;

    /// The layer of the session whose handle this is.
    fn events(
        &mut self,
        observer: &'static ObserverCell<DocumentSinks>,
        handle: &SessionHandle<C, D>,
    ) -> Self::Events;
}

/// A node that answers queries and asks none, so it keeps no table of pending gets and the
/// application layer its task holds is a few pointers.
#[derive(Debug, Clone, Copy, Default)]
pub struct Answering;

impl<C: ClockSource + 'static, D: BoxedLinkDriver + ?Sized + 'static> SessionLayer<C, D>
    for Answering
{
    type Events = SlotDispatch<C, NoReplies, NoReplies, DocumentSinks, D>;

    fn events(
        &mut self,
        observer: &'static ObserverCell<DocumentSinks>,
        handle: &SessionHandle<C, D>,
    ) -> Self::Events {
        SlotDispatch::new(
            observer,
            handle.clone(),
            Requesters::<NoReplies, NoReplies>::new(),
        )
    }
}

/// What the node makes its sessions from: the entropy, the parameters and the application layer
/// (the process-wide observer, with the queryables registered on it).
pub struct ClientFactory<E, L> {
    identity: NodeIdentity,
    batch_size: u16,
    policy: SessionPolicy,
    limits: SessionLimits,
    entropy: fn() -> E,
    observer: &'static ObserverCell<DocumentSinks>,
    layer: L,
}

impl<C, D, E, L> SessionFactory<C, D> for ClientFactory<E, L>
where
    C: ClockSource + 'static,
    D: BoxedLinkDriver + ?Sized + 'static,
    E: EntropySource + Send + 'static,
    L: SessionLayer<C, D>,
{
    type Entropy = E;
    type Events = L::Events;

    fn entropy(&mut self) -> E {
        (self.entropy)()
    }

    fn params(&mut self) -> SessionInitParams {
        self.identity
            .params(self.batch_size, &self.policy, &self.limits)
    }

    fn accepted_params(&mut self) -> SessionInitParams {
        self.identity
            .accepted_params(self.batch_size, &self.policy, &self.limits)
    }

    fn events(&mut self, handle: &SessionHandle<C, D>) -> Self::Events {
        self.layer.events(self.observer, handle)
    }
}

// ---------------------------------------------------------------------------------------------
// The loop's observations
// ---------------------------------------------------------------------------------------------

/// How the loop went, for one report: `rounds` in `ms`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LoopReport {
    /// Rounds since the last report.
    pub rounds: u32,
    /// Milliseconds since the last report.
    pub ms: u64,
}

/// What a round changed, for the console. Each field is `None` when nothing moved.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Observed<R> {
    /// The session is now established (`true`) or lost (`false`).
    pub session: Option<bool>,
    /// The refusal counters moved to this.
    pub refused: Option<R>,
    /// The rounds a second, once an interval has passed.
    pub loop_report: Option<LoopReport>,
}

/// What the loop notices from one round to the next, as a value: the session coming and going,
/// the runtime's tables refusing what they cannot hold, and the rounds the loop goes in an
/// interval (the figure that tells a node that sleeps from one that polls).
///
/// `R` is the refusal counters, anything that compares: a table the image sized too small
/// refuses what it cannot hold and counts it, and the count moving is a firmware that is not
/// doing what it was built to.
#[derive(Debug, Clone, Copy)]
pub struct RoundWatch<R: Copy + PartialEq> {
    established: bool,
    refused: R,
    rounds: u32,
    report_every_ms: u64,
    next_report_ms: u64,
    reported_ms: u64,
}

impl<R: Copy + PartialEq> RoundWatch<R> {
    /// A watch that starts with the session lost and `refused` as the counters' value. A
    /// `report_every_ms` of 0 never reports the rounds.
    pub const fn new(refused: R, report_every_ms: u64) -> Self {
        Self {
            established: false,
            refused,
            rounds: 0,
            report_every_ms,
            next_report_ms: 0,
            reported_ms: 0,
        }
    }

    /// One round ended at `now_ms`, with the session `established` or not and the counters at
    /// `refused`.
    pub fn observe(&mut self, now_ms: u64, established: bool, refused: R) -> Observed<R> {
        let mut out = Observed {
            session: None,
            refused: None,
            loop_report: None,
        };
        self.rounds = self.rounds.wrapping_add(1);
        if self.report_every_ms != 0 && now_ms >= self.next_report_ms {
            // The first report only starts the interval; the ones after it say what the node did
            // in it.
            if self.reported_ms != 0 {
                out.loop_report = Some(LoopReport {
                    rounds: self.rounds,
                    ms: now_ms.saturating_sub(self.reported_ms),
                });
            }
            self.rounds = 0;
            self.reported_ms = now_ms;
            self.next_report_ms = now_ms.saturating_add(self.report_every_ms);
        }
        if refused != self.refused {
            self.refused = refused;
            out.refused = Some(refused);
        }
        if established != self.established {
            self.established = established;
            out.session = Some(established);
        }
        out
    }
}

// ---------------------------------------------------------------------------------------------
// The platform and the application
// ---------------------------------------------------------------------------------------------

/// What the loop cannot know about the platform it runs on.
pub trait NodePort {
    /// The name the node's console lines carry ("zephyr-wz-client: session established").
    const NAME: &'static str;

    /// Say one line on the console, made of `line`'s pieces in order. The pieces and not
    /// `fmt::Arguments`: the line is the same bytes (a lane reads `stack: peak N of M bytes` and
    /// `session established, peer ` off the console), and a port that renders them through
    /// [`wz_session_core::text_out::write_parts`] carries no `core::fmt` for it.
    fn log(&mut self, line: &[LogPart<'_>]);

    /// Give the CPU away for `us` microseconds. Called when the node holds no socket (between two
    /// dials of a router that is not up), which would otherwise spin above the network stack's
    /// threads and starve them.
    fn idle(&mut self, us: u32);

    /// The platform's own check, once a round, after the loop has said what changed (the kit's
    /// stack high-water mark). Throttles itself.
    fn observe(&mut self, _now_ms: u64) {}
}

/// What the loop lets the application do with the node between a round's tick and its
/// observations.
pub trait NodeHandle {
    /// Whether some session is established.
    fn is_established(&self) -> bool;

    /// Whether some established session's peer is verified (its claimed zid is the one the key
    /// it proved inside a secure channel names).
    fn peer_verified(&self) -> bool;

    /// Ask every session's drive loop to run its next iteration now: for an application that has
    /// just left something for a session's layer (a query in a
    /// [`GetMailbox`](crate::get_mailbox::GetMailbox)).
    #[cfg(feature = "query-get")]
    fn wake(&self);
}

impl<C, T, B, F, X, const S: usize, const P: usize, const A: usize> NodeHandle
    for SlotClientNode<'_, C, T, B, F, X, S, P, A>
where
    C: ClockSource + 'static,
    T: SlotStack,
    B: Bind<T::Driver>,
    F: SessionFactory<C, T::Driver>,
    X: Accept<T::Driver>,
{
    fn is_established(&self) -> bool {
        SlotClientNode::is_established(self)
    }

    fn peer_verified(&self) -> bool {
        SlotClientNode::peer_verified(self)
    }

    #[cfg(feature = "query-get")]
    fn wake(&self) {
        SlotClientNode::wake(self);
    }
}

/// What the application does each round. The default does nothing, which is a node that only
/// answers.
pub trait NodeApp {
    /// One round, after the node ticked to `now_ms`. `Break(code)` ends the run with that exit
    /// code.
    fn after_tick(&mut self, _now_ms: u64, _node: &dyn NodeHandle) -> ControlFlow<i32> {
        ControlFlow::Continue(())
    }
}

/// A node that only answers.
impl NodeApp for () {}

// ---------------------------------------------------------------------------------------------
// The node
// ---------------------------------------------------------------------------------------------

/// The exit code of a run that could not start because the runtime was started twice.
pub const EXIT_RUNTIME_TWICE: i32 = 3;
/// The exit code of a run that could not start because the observer could not be built.
pub const EXIT_OBSERVER: i32 = 3;
/// The exit code of a run that could not start because a peer the build declares could not be held.
pub const EXIT_DECLARED_PEER: i32 = 4;

/// A client node: everything the loop needs to run, handed over by the platform once.
///
/// The type parameters are the platform's: the clock `C`, the stack `T`, the entropy `E` a
/// session owns, the layer `L` its iterations are reported to, and the acceptor `X` of the
/// connections that arrive; the numbers are [`NodeStorage`]'s, `DOCS` is [`Declared`]'s, and
/// `ACCEPTS` is how many sessions a peer opened the node holds at once (0 for a node that listens
/// on nothing).
pub struct ClientNode<
    'a,
    C,
    T,
    E,
    L,
    X,
    W,
    const TASKS: usize,
    const TASK_BYTES: usize,
    const TIMERS: usize,
    const SESSIONS: usize,
    const RX: usize,
    const TX: usize,
    const RUN: usize,
    const DOCS: usize,
    const ACCEPTS: usize,
> where
    C: ClockSource + Copy + 'static,
    T: SlotStack + Bind<T::Driver> + Clone,
    E: EntropySource + Send + 'static,
    L: SessionLayer<C, T::Driver>,
    X: Accept<T::Driver>,
    W: Plane<C>,
{
    /// The tables.
    pub storage: &'static NodeStorage<C, T, E, TASKS, TASK_BYTES, TIMERS, SESSIONS, RX, TX, RUN>,
    /// The declarations [`install_documents`] fills, one for each of `documents`.
    pub declared: &'static Declared<DOCS>,
    /// The clock the runtime and the loop read.
    pub clock: C,
    /// The stack, built over `storage.rx` and `storage.tx`.
    pub stack: T,
    /// The port it takes connections on, whose links claim their buffers from the same tables
    /// as the stack's, and how many sessions of them it holds ([`Listening::NONE`] for a node
    /// that listens on nothing).
    pub listening: Listening<X, ACCEPTS>,
    /// What the node takes part in beside its sessions: the multicast group
    /// (`slot_group::SlotGroup`, which is `group`'s), or [`NoPlane`] for a node that has none.
    pub plane: W,
    /// Who the node is.
    pub identity: NodeIdentity,
    /// The batch the node advertises.
    pub batch_size: u16,
    /// The value of every policy the node's machines read: the snapshot the platform resolved for
    /// the node, which every session the node makes (dialled, accepted, or of its plane) is made
    /// with. On a target with no operating system every policy the image does not widen is one
    /// value, and such a policy takes no byte here.
    pub policy: SessionPolicy,
    /// The value of every limit the node's tables are held to: the snapshot the platform resolved
    /// for the node ([`SessionLimits::BUILD`] where it resolves nothing). The node's observer is held
    /// to it before anything is registered on it, and every session the node dials or accepts is
    /// made with it, so the peer tables of the session's slot are held to it when the session is
    /// opened. On a target with no operating system every limit the image does not widen is one
    /// value, and such a limit takes no byte here.
    pub limits: SessionLimits,
    /// A fresh entropy source for one session.
    pub entropy: fn() -> E,
    /// The endpoints it dials.
    pub endpoints: &'static dyn EndpointSource,
    /// The peers it holds by their zid beside the endpoints, declared when the build was made
    /// (decision D7 of `docs/session-lifecycle-intent.md`, the third transport): empty for a node
    /// that holds none. Holding one needs a dialer that verifies the node it dialled for and room
    /// for it (`MAX_PEER_NODES`); a build that has neither stops at start and says which peer.
    pub peers: &'static [DeclaredPeer],
    /// What it answers.
    pub documents: &'a [Document],
    /// What it subscribes to, and what it answers from that ([`Entities::NONE`] for a node that
    /// only answers documents). `DOCS` counts the declarations of all of them.
    pub entities: Entities<'a>,
    /// What a session reports to.
    pub layer: L,
    /// How long the loop sleeps between two dials of a router that is not up.
    pub idle_sleep_us: u32,
    /// How often the loop says how many times it went round (0 never).
    pub report_every_ms: u64,
}

impl<
        C,
        T,
        E,
        L,
        X,
        W,
        const TASKS: usize,
        const TASK_BYTES: usize,
        const TIMERS: usize,
        const SESSIONS: usize,
        const RX: usize,
        const TX: usize,
        const RUN: usize,
        const DOCS: usize,
        const ACCEPTS: usize,
    >
    ClientNode<
        '_,
        C,
        T,
        E,
        L,
        X,
        W,
        TASKS,
        TASK_BYTES,
        TIMERS,
        SESSIONS,
        RX,
        TX,
        RUN,
        DOCS,
        ACCEPTS,
    >
where
    C: ClockSource + Copy + 'static,
    T: SlotStack + Bind<T::Driver> + Clone,
    E: EntropySource + Send + 'static,
    // `'static`: the layer and the acceptor are kept in the storage's arena, which outlives the run.
    L: SessionLayer<C, T::Driver> + 'static,
    X: Accept<T::Driver> + 'static,
    W: Plane<C>,
{
    /// Set the node up and run it. Returns only when it cannot start or when the application ends
    /// the run; the value is the process's exit code.
    ///
    /// `ready` is called once the node is built and before its first round, with the zenoh id in
    /// its hex form: the line a lab (or a person at the console) waits for.
    pub fn run<P: NodePort, A: NodeApp>(
        self,
        port: &mut P,
        app: &mut A,
        ready: impl FnOnce(&mut P, &str),
    ) -> i32 {
        match self.start(port, app, ready) {
            Ok(mut running) => running.drive(port),
            Err(code) => code,
        }
    }

    /// Set the node up, and hand back what the loop needs: everything [`Self::run`] does before
    /// its first round. `Err` is the exit code of a node that could not start.
    ///
    /// For the stack: the set-up holds the whole node (the identity, the stack, the factory's
    /// parts, the zid in two forms) as values, and a function that held them while it went round
    /// would carry them under every call the loop makes. The loop is [`NodeLoop::drive`] on what
    /// this returns, and the caller of this function is the one that must not be the loop's: it
    /// returns before the first round, and its frame with it. Inlined into that caller and not a
    /// call of its own, which passed the node (152 bytes) by value across the call and cost 920
    /// bytes of text (`docs/text-ownership.md`).
    // The return type is the node's whole configuration, the platform's types and numbers as the
    // `ClientNode` is made of them, and an alias would name the same nine parameters.
    #[allow(clippy::type_complexity)]
    #[inline(always)]
    pub fn start<P: NodePort, A: NodeApp>(
        self,
        port: &mut P,
        app: A,
        ready: impl FnOnce(&mut P, &str),
    ) -> Result<RunningNode<C, T, E, L, X, W::Running, A, SESSIONS, ACCEPTS>, i32> {
        let Self {
            storage,
            declared,
            clock,
            stack,
            listening,
            plane,
            identity,
            batch_size,
            policy,
            limits,
            entropy,
            endpoints,
            peers,
            documents,
            entities,
            layer,
            idle_sleep_us,
            report_every_ms,
        } = self;

        let Some(runtime) = storage.runtime.start(clock) else {
            port.log(&[Str("wz: FAIL - the runtime was started twice")]);
            return Err(EXIT_RUNTIME_TWICE);
        };
        let local = CoopLocalSet::new(&runtime);
        let zid_text = identity.zid_hex();
        // The plane advertises the node's zid, which the factory is about to take with the identity.
        let zid = identity.session_zid();

        // The verbs are the node's own, so their key names it: its zid, and the mode it is (a
        // client, which `NodeIdentity::params` presents; the peer it shows a node that opened a
        // session to it is that session's handshake and not a second identity).
        #[cfg(feature = "client-verbs")]
        if let Some(legs) = entities.verbs {
            if legs
                .name(zid_text.prefix(), WhatAmI::Client.to_str())
                .is_err()
            {
                port.log(&[Str(InstallRefused::Verbs.message())]);
                return Err(EXIT_OBSERVER);
            }
        }
        // The application's registrations, on the observer the session dispatches to. A node
        // whose registrations were refused would declare what nothing answers: stop instead,
        // with the reason.
        let observer = match install_entities(&storage.app, limits, documents, &entities, declared)
        {
            Ok(observer) => observer,
            Err(why) => {
                port.log(&[Str(why.message())]);
                return Err(EXIT_OBSERVER);
            }
        };

        // The host, the factory and the node are built in the storage's arena, out of line, and
        // the loop holds the node by reference: as locals they were some 550 bytes of this frame,
        // under every call the loop makes.
        let Some(node) = assemble(
            storage,
            CoopLocalSet::new(&runtime),
            stack,
            Assembly {
                identity,
                batch_size,
                policy,
                limits,
                entropy,
                observer,
                layer,
                listening,
                endpoints,
                declarations: declared.all(),
            },
        ) else {
            port.log(&[Str("wz: FAIL - the node's arena was used before")]);
            return Err(EXIT_RUNTIME_TWICE);
        };
        // The peers the build declares are held from the first tick. A node that silently lost
        // one it was built to hold would run and be wrong: stop, and say which.
        if let Err(why) = node.hold_declared(peers, clock.now_us() / 1000) {
            port.log(&[
                Str("wz: FAIL - a declared peer cannot be held: peer "),
                U64(why.index() as u64),
                Str(", "),
                Str(why.reason()),
            ]);
            return Err(EXIT_DECLARED_PEER);
        }
        let plane = plane.start(PlaneContext {
            runtime: runtime.clone(),
            observer,
            zid,
            policy: &policy,
            limits,
        });
        ready(port, zid_text.prefix());

        let watch = RoundWatch::new(
            (runtime.task_refusals(), runtime.timer_refusals()),
            report_every_ms,
        );
        Ok(RunningNode {
            local,
            node,
            plane,
            app,
            clock,
            watch,
            idle_sleep_us,
        })
    }
}

/// A node that is set up and has not yet gone round: what [`ClientNode::start`] hands the loop.
///
/// Small on purpose. It is held by the function that runs the loop, under every call the loop
/// makes, so it keeps only what a round reads: the tasks' pool, the node by reference (it lives
/// in the storage's arena), the plane, the application, the clock and the watch.
pub struct RunningNode<C, T, E, L, X, R, A, const SESSIONS: usize, const ACCEPTS: usize>
where
    C: ClockSource + Copy + 'static,
    T: SlotStack + Bind<T::Driver> + Clone,
    E: EntropySource + Send + 'static,
    L: SessionLayer<C, T::Driver> + 'static,
    X: Accept<T::Driver> + 'static,
{
    local: CoopLocalSet<C>,
    node: &'static mut SlotClientNode<
        'static,
        C,
        T,
        T,
        ClientFactory<E, L>,
        X,
        SESSIONS,
        SESSIONS,
        ACCEPTS,
    >,
    plane: R,
    app: A,
    clock: C,
    watch: RoundWatch<(wz_runtime_coop::executor::Refusals, u32)>,
    idle_sleep_us: u32,
}

/// The loop of a node that has been set up: [`RunningNode`]'s one operation, as a trait so that
/// a platform's function can return the node as `impl NodeLoop<Port>` without naming the
/// seventeen types it is made of.
pub trait NodeLoop<P: NodePort> {
    /// Go round until the application ends the run; the value is the process's exit code.
    fn drive(&mut self, port: &mut P) -> i32;
}

impl<C, T, E, L, X, R, A, P, const SESSIONS: usize, const ACCEPTS: usize> NodeLoop<P>
    for RunningNode<C, T, E, L, X, R, A, SESSIONS, ACCEPTS>
where
    C: ClockSource + Copy + 'static,
    T: SlotStack + Bind<T::Driver> + Clone,
    E: EntropySource + Send + 'static,
    L: SessionLayer<C, T::Driver> + 'static,
    X: Accept<T::Driver> + 'static,
    R: PlaneRunning,
    A: NodeApp,
    P: NodePort,
{
    fn drive(&mut self, port: &mut P) -> i32 {
        // The executor's pass polls every woken task on top of this frame, so the frame holds
        // nothing but the loop: the rest of a round is `round`'s, whose frame is gone before the
        // next pass.
        loop {
            self.local.run_until_idle();
            if let ControlFlow::Break(code) = self.round(port) {
                return code;
            }
        }
    }
}

impl<C, T, E, L, X, R, A, const SESSIONS: usize, const ACCEPTS: usize>
    RunningNode<C, T, E, L, X, R, A, SESSIONS, ACCEPTS>
where
    C: ClockSource + Copy + 'static,
    T: SlotStack + Bind<T::Driver> + Clone,
    E: EntropySource + Send + 'static,
    L: SessionLayer<C, T::Driver> + 'static,
    X: Accept<T::Driver> + 'static,
    R: PlaneRunning,
    A: NodeApp,
{
    /// One round after the executor's pass: the node's and the plane's tick, the application's
    /// turn and what the round says on the console. `Break` carries the exit code of a run the
    /// application ended.
    // Not inlined into the loop: the tick's and the console lines' locals (some 300 bytes) would be
    // in the frame the executor's pass, and every task it polls, runs on top of.
    #[inline(never)]
    fn round<P: NodePort>(&mut self, port: &mut P) -> ControlFlow<i32> {
        let now_ms = self.clock.now_us() / 1000;
        self.node.tick(now_ms);
        self.plane.tick(now_ms);
        if let ControlFlow::Break(code) = self.app.after_tick(now_ms, &*self.node) {
            return ControlFlow::Break(code);
        }
        let runtime = self.local.runtime();
        let counters = (runtime.task_refusals(), runtime.timer_refusals());
        let seen = self
            .watch
            .observe(now_ms, self.node.is_established(), counters);
        if let Some(report) = seen.loop_report {
            port.log(&[
                Str(P::NAME),
                Str(": loop "),
                U64(u64::from(report.rounds)),
                Str(" rounds in "),
                U64(report.ms),
                Str(" ms"),
            ]);
        }
        if let Some((tasks, timers)) = seen.refused {
            port.log(&[
                Str("wz: FAIL - the runtime refused a task or a timer: no cell "),
                U64(u64::from(tasks.no_task_cell)),
                Str(", too large "),
                U64(u64::from(tasks.too_large)),
                Str(", timers "),
                U64(u64::from(timers)),
            ]);
        }
        port.observe(now_ms);
        match seen.session {
            // Whether the router is the holder of the key its zid names: only a secure
            // channel can say yes (decisions D1 and D9).
            Some(true) => port.log(&[
                Str(P::NAME),
                Str(": session established, peer "),
                Str(if self.node.peer_verified() {
                    "verified"
                } else {
                    "not verified"
                }),
            ]),
            Some(false) => port.log(&[Str(P::NAME), Str(": session lost")]),
            None => {}
        }
        // The stack's own wait on a socket is what gives the CPU away while a session is
        // held (its read waits for a datagram). Between two dials of a router that is not up
        // the node holds no socket: it sleeps the tick itself then.
        if !self.node.holds_session() {
            port.idle(self.idle_sleep_us);
        }
        ControlFlow::Continue(())
    }
}

/// An application held by reference is the application: what lets [`ClientNode::run`] lend its
/// `app` to [`ClientNode::start`], which takes it by value.
impl<A: NodeApp + ?Sized> NodeApp for &mut A {
    fn after_tick(&mut self, now_ms: u64, node: &dyn NodeHandle) -> ControlFlow<i32> {
        (**self).after_tick(now_ms, node)
    }
}

/// What the node is made of beyond the storage and the stack, handed to [`assemble`].
struct Assembly<'a, E, L, X, const ACCEPTS: usize> {
    identity: NodeIdentity,
    batch_size: u16,
    policy: SessionPolicy,
    limits: SessionLimits,
    entropy: fn() -> E,
    observer: &'static ObserverCell<DocumentSinks>,
    layer: L,
    listening: Listening<X, ACCEPTS>,
    endpoints: &'static dyn EndpointSource,
    declarations: &'a [Declaration],
}

/// The bytes of [`RunArena`] the loop of a node over these types builds its host, factory and
/// node in: the `RUN` of its [`NodeStorage`], as the compiler lays the three out for the image's
/// types, so that a part that grows is a number that follows and not a build that stops. The
/// type parameters are [`ClientNode`]'s.
pub const fn run_arena_bytes<C, T, E, L, X, const SESSIONS: usize, const ACCEPTS: usize>() -> usize
where
    C: ClockSource + Copy + 'static,
    T: SlotStack + Bind<T::Driver> + Clone,
    E: EntropySource + Send + 'static,
    L: SessionLayer<C, T::Driver> + 'static,
    X: Accept<T::Driver> + 'static,
{
    type Host<C, T, E, const S: usize> = SessionHost<C, T, E, S, S>;
    type Node<C, T, E, L, X, const S: usize, const A: usize> =
        SlotClientNode<'static, C, T, T, ClientFactory<E, L>, X, S, S, A>;
    run_bytes_needed(&[
        (
            core::mem::size_of::<Host<C, T, E, SESSIONS>>(),
            core::mem::align_of::<Host<C, T, E, SESSIONS>>(),
        ),
        (
            core::mem::size_of::<RefCell<ClientFactory<E, L>>>(),
            core::mem::align_of::<RefCell<ClientFactory<E, L>>>(),
        ),
        (
            core::mem::size_of::<Node<C, T, E, L, X, SESSIONS, ACCEPTS>>(),
            core::mem::align_of::<Node<C, T, E, L, X, SESSIONS, ACCEPTS>>(),
        ),
    ])
}

/// Build the loop's host, factory and node in the storage's arena, and lend the node.
///
/// Out of line, for the stack: the three are built here from small arguments, so what is on this
/// frame while they are built (the factory's parts, the node before it is written to its place) is
/// gone when this returns, and the loop that holds the node holds a reference. `None` when the
/// arena cannot hold them, which the `const` below makes a build error for a size the image stated
/// and a run error only for an arena that something else filled.
#[inline(never)]
#[allow(clippy::too_many_arguments, clippy::type_complexity)]
fn assemble<
    C,
    T,
    E,
    L,
    X,
    const TASKS: usize,
    const TASK_BYTES: usize,
    const TIMERS: usize,
    const SESSIONS: usize,
    const RX: usize,
    const TX: usize,
    const RUN: usize,
    const ACCEPTS: usize,
>(
    storage: &'static NodeStorage<C, T, E, TASKS, TASK_BYTES, TIMERS, SESSIONS, RX, TX, RUN>,
    local: CoopLocalSet<C>,
    stack: T,
    parts: Assembly<'static, E, L, X, ACCEPTS>,
) -> Option<
    &'static mut SlotClientNode<
        'static,
        C,
        T,
        T,
        ClientFactory<E, L>,
        X,
        SESSIONS,
        SESSIONS,
        ACCEPTS,
    >,
>
where
    C: ClockSource + Copy + 'static,
    T: SlotStack + Bind<T::Driver> + Clone,
    E: EntropySource + Send + 'static,
    L: SessionLayer<C, T::Driver> + 'static,
    X: Accept<T::Driver> + 'static,
{
    type Host<C, T, E, const S: usize> = SessionHost<C, T, E, S, S>;
    const {
        assert!(
            run_arena_bytes::<C, T, E, L, X, SESSIONS, ACCEPTS>() <= RUN,
            "the storage's run arena is smaller than the host, factory and node the loop builds in it"
        );
    }
    let Assembly {
        identity,
        batch_size,
        policy,
        limits,
        entropy,
        observer,
        layer,
        listening,
        endpoints,
        declarations,
    } = parts;
    let host: &'static Host<C, T, E, SESSIONS> = storage
        .run
        .put(|| SessionHost::new(local, &storage.sessions, &storage.pumps, stack.clone()))?;
    let factory: &'static RefCell<ClientFactory<E, L>> = storage.run.put(|| {
        RefCell::new(ClientFactory {
            identity,
            batch_size,
            policy,
            limits,
            entropy,
            observer,
            layer,
        })
    })?;
    storage.run.put(|| {
        SlotClientNode::new(
            host,
            stack,
            listening,
            factory,
            endpoints,
            &storage.peers,
            SessionTimeouts::from_build(),
            declarations,
        )
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::latest::{LatestCells, LatestSlots};
    use alloc::boxed::Box;
    use wz_session_core::caps::{MAX_QUERYABLES, MAX_SUBSCRIPTIONS};
    use wz_session_core::reliability::Reliability;
    use wz_session_core::sample_kind::SampleKind;
    use wz_session_core::sink::SampleRef;

    /// A watch over counters that are one number, with a report every 5 s.
    fn watch() -> RoundWatch<u32> {
        RoundWatch::new(0, 5_000)
    }

    #[test]
    fn a_declared_refusal_says_the_words_debug_gave_it() {
        use crate::connect_manager::{DeclaredRefusal, NodeRefusal};
        use wz_session_core::locator_directory::DirectoryRefusal;

        let all = [
            DeclaredRefusal::Locator(2, DirectoryRefusal::LocatorTooLong),
            DeclaredRefusal::Locator(2, DirectoryRefusal::Full),
            DeclaredRefusal::Locator(2, DirectoryRefusal::LifetimeOfAnotherSource),
            DeclaredRefusal::Node(2, NodeRefusal::Unverifiable),
            DeclaredRefusal::Node(2, NodeRefusal::NoRoom),
            DeclaredRefusal::Undialable(2),
        ];
        for why in all {
            // `Locator(2, Full)` is the kind, the index and the refusal: the reason is the kind and
            // the refusal, the index is its own number. `Undialable(2)` is a node that no hint
            // could be dialled for, and its line is the one it had as a refusal of the node.
            let debug = alloc::format!("{why:?}");
            if matches!(why, DeclaredRefusal::Undialable(_)) {
                assert_eq!(why.reason(), "Node NoDialableLocator", "{debug}");
                assert_eq!(why.index(), 2, "{debug}");
                continue;
            }
            let words = alloc::format!("{} {}", debug.split('(').next().unwrap(), {
                let inner = debug.rsplit(", ").next().unwrap();
                inner.trim_end_matches(')')
            });
            assert_eq!(why.reason(), words, "{debug}");
            assert_eq!(why.index(), 2, "{debug}");
        }
    }

    #[test]
    fn a_round_that_changes_nothing_says_nothing() {
        let mut watch = RoundWatch::new(0u32, 0);
        for ms in [0, 1, 2, 10_000] {
            let seen = watch.observe(ms, false, 0);
            assert_eq!(
                seen,
                Observed {
                    session: None,
                    refused: None,
                    loop_report: None
                }
            );
        }
    }

    #[test]
    fn the_session_coming_and_going_is_said_once_each() {
        let mut watch = watch();
        assert_eq!(watch.observe(1, true, 0).session, Some(true));
        assert_eq!(watch.observe(2, true, 0).session, None);
        assert_eq!(watch.observe(3, false, 0).session, Some(false));
        assert_eq!(watch.observe(4, false, 0).session, None);
    }

    #[test]
    fn a_refusal_counter_that_moves_is_said_with_its_new_value_and_only_then() {
        let mut watch = watch();
        assert_eq!(watch.observe(1, false, 0).refused, None);
        assert_eq!(watch.observe(2, false, 3).refused, Some(3));
        assert_eq!(watch.observe(3, false, 3).refused, None);
        assert_eq!(watch.observe(4, false, 4).refused, Some(4));
    }

    #[test]
    fn the_rounds_are_reported_every_interval_and_the_first_only_starts_it() {
        let mut watch = watch();
        // The first report only starts the interval, even though it is due.
        assert_eq!(watch.observe(1_000, false, 0).loop_report, None);
        // Not yet due.
        assert_eq!(watch.observe(1_001, false, 0).loop_report, None);
        assert_eq!(watch.observe(5_999, false, 0).loop_report, None);
        // Due: the rounds since the interval began (this one included) and the time it took.
        assert_eq!(
            watch.observe(6_000, false, 0).loop_report,
            Some(LoopReport {
                rounds: 3,
                ms: 5_000
            })
        );
        // The next interval counts from the report.
        assert_eq!(watch.observe(6_001, false, 0).loop_report, None);
        assert_eq!(
            watch.observe(11_000, false, 0).loop_report,
            Some(LoopReport {
                rounds: 2,
                ms: 5_000
            })
        );
    }

    #[test]
    fn a_report_interval_of_zero_never_reports() {
        let mut watch = RoundWatch::new(0u32, 0);
        for ms in (1..20).map(|n| n * 5_000) {
            assert_eq!(watch.observe(ms, false, 0).loop_report, None);
        }
    }

    #[test]
    fn the_round_counter_wraps_instead_of_failing() {
        let mut watch = RoundWatch::new(0u32, 0);
        watch.rounds = u32::MAX;
        let _ = watch.observe(1, false, 0);
        assert_eq!(watch.rounds, 0);
    }

    #[test]
    fn an_identity_takes_one_to_sixteen_bytes_of_zenoh_id() {
        let key = [7u8; SIGNING_KEY_BYTES];
        assert!(NodeIdentity::new(&[], key).is_none());
        assert!(NodeIdentity::new(&[1; ZID_MAX + 1], key).is_none());
        for len in [1, 8, ZID_MAX] {
            let identity = NodeIdentity::new(&[0xab; ZID_MAX][..len], key).unwrap();
            assert_eq!(identity.zid(), &[0xab; ZID_MAX][..len]);
        }
    }

    #[test]
    fn the_handshake_is_a_client_of_the_batch_the_platform_states() {
        let identity = NodeIdentity::new(&[1, 2, 3, 4], [9u8; SIGNING_KEY_BYTES]).unwrap();
        let params = identity.params(1472, &SessionPolicy::defaults(), &SessionLimits::BUILD);
        assert_eq!(params.whatami, WhatAmI::Client);
        assert_eq!(
            params.zid,
            wz_session_core::session_zid::SessionZid::from_array([1, 2, 3, 4])
        );
        assert_eq!(params.batch_size, 1472);
        assert_eq!(params.lease_ms, 10_000);
        assert_eq!(
            params.seq_num_res,
            wz_session_core::policy::SnResolution::Bits32
        );
        assert_eq!(params.req_id_res, 2);
        assert_eq!(params.initial_sn, 0);
    }

    #[test]
    fn a_session_a_peer_opened_is_met_as_a_peer_and_is_otherwise_the_same() {
        let identity = NodeIdentity::new(&[1, 2, 3, 4], [9u8; SIGNING_KEY_BYTES]).unwrap();
        let policy = SessionPolicy::defaults();
        let dialled = identity.params(1472, &policy, &SessionLimits::BUILD);
        let accepted = identity.accepted_params(1472, &policy, &SessionLimits::BUILD);
        // A stock client refuses another client, so the mode is the one thing that differs.
        assert_eq!(accepted.whatami, WhatAmI::Peer);
        assert_eq!(dialled.whatami, WhatAmI::Client);
        assert_eq!(accepted.zid, dialled.zid);
        assert_eq!(accepted.batch_size, dialled.batch_size);
        assert_eq!(accepted.lease_ms, dialled.lease_ms);
        assert_eq!(accepted.seq_num_res, dialled.seq_num_res);
        assert_eq!(accepted.req_id_res, dialled.req_id_res);
        assert_eq!(accepted.initial_sn, dialled.initial_sn);
    }

    /// A session the node makes reads the snapshot the node's creator handed it and not the build:
    /// each value of `tx-expiry-keeps-session` the build's domain holds, selected and handed in,
    /// is the value the dialled and the accepted sessions carry, in their snapshot and in the
    /// queue made from it.
    #[test]
    fn the_sessions_the_node_makes_carry_the_snapshot_it_is_handed() {
        use wz_session_core::policy::TxExpiryKeepsSession;
        let identity = NodeIdentity::new(&[1, 2, 3, 4], [9u8; SIGNING_KEY_BYTES]).unwrap();
        let mut built = 0;
        for keeps in [false, true] {
            let mut policy = SessionPolicy::defaults();
            if policy
                .select_tx_expiry_keeps_session(TxExpiryKeepsSession::from(keeps))
                .is_err()
            {
                // The build's domain leaves this value out: no creator can hand it.
                continue;
            }
            for params in [
                identity.params(1472, &policy, &SessionLimits::BUILD),
                identity.accepted_params(1472, &policy, &SessionLimits::BUILD),
            ] {
                assert_eq!(params.policy, policy);
                assert_eq!(params.policy.tx_expiry_keeps_session(), keeps);
                assert_eq!(params.tx_queue.expiry_keeps_session, keeps);
            }
            built += 1;
        }
        assert!(built >= 1, "the build's domain holds at least its default");
    }

    /// A session the node makes is opened with the limits the node's creator handed it, and not
    /// the build's: `MAX_REMOTE_DECLS` stated as two is what the dialled and the accepted
    /// parameters carry, so the peer tables of the slot the session is opened in are held to it.
    /// The CONTROL is the build's snapshot, which they carry when it is the one handed.
    #[test]
    fn the_sessions_the_node_makes_carry_the_limits_it_is_handed() {
        use wz_session_core::limit_binding::{LimitSpec, Quota};
        use wz_session_core::limits::MaxRemoteDecls;
        let identity = NodeIdentity::new(&[1, 2, 3, 4], [9u8; SIGNING_KEY_BYTES]).unwrap();
        let policy = SessionPolicy::defaults();
        let mut stated = SessionLimits::BUILD;
        if stated.select_max_remote_decls(Quota::at_most(2)).is_err() {
            // A build of one value refuses two: it has no other snapshot to hand the node.
            assert!(MaxRemoteDecls::DOMAIN.is_singleton());
            return;
        }
        assert_ne!(stated, SessionLimits::BUILD, "two is not the build's value");
        for params in [
            identity.params(1472, &policy, &stated),
            identity.accepted_params(1472, &policy, &stated),
        ] {
            assert_eq!(params.limits, stated);
        }
        for params in [
            identity.params(1472, &policy, &SessionLimits::BUILD),
            identity.accepted_params(1472, &policy, &SessionLimits::BUILD),
        ] {
            assert_eq!(params.limits, SessionLimits::BUILD);
        }
    }

    #[test]
    fn the_zid_hex_is_zenoh_s_form() {
        let identity = NodeIdentity::new(&[0x01, 0xab], [0u8; SIGNING_KEY_BYTES]).unwrap();
        let mut expected: FixedText<33> = FixedText::new();
        write_zenoh_hex(&[0x01, 0xab], &mut expected);
        assert_eq!(identity.zid_hex().prefix(), expected.prefix());
        assert!(!identity.zid_hex().prefix().is_empty());
    }

    fn app() -> &'static SlotApp<DocumentSinks> {
        Box::leak(Box::new(SlotApp::new()))
    }

    fn declared<const N: usize>() -> &'static Declared<N> {
        Box::leak(Box::new(Declared::new()))
    }

    #[test]
    fn each_document_is_registered_and_declared_in_order() {
        let declared = declared::<2>();
        let documents = [
            Document {
                key: "demo/a",
                body: "{}",
            },
            Document {
                key: "demo/b",
                body: "[]",
            },
        ];
        // A build that allows fewer queryables than documents cannot run this test.
        assert!(MAX_QUERYABLES >= documents.len());
        install_documents(app(), SessionLimits::BUILD, &documents, declared).unwrap();
        let all = declared.all();
        assert_eq!(all.len(), 2);
        assert_eq!(all[0].key, "demo/a");
        assert_eq!(all[1].key, "demo/b");
        assert!(all.iter().all(|d| d.kind == DeclarationKind::Queryable));
    }

    /// The verbs a node binds answer under the node's own key, which naming them made, after the
    /// documents; verbs that were never named are refused rather than registered under no key.
    #[cfg(feature = "client-verbs")]
    #[test]
    fn the_verbs_are_declared_under_the_node_s_own_key_and_only_once_named() {
        use crate::admin_fixed::InBandVerbs;
        use crate::connect_manager::{Commanders, StoreNode};
        const { assert!(MAX_QUERYABLES >= 2) };
        let store: &'static PeerStore = Box::leak(Box::new(PeerStore::new()));
        let documents = [Document {
            key: "demo/doc",
            body: "{}",
        }];

        let unnamed: &'static InBandVerbs = Box::leak(Box::new(InBandVerbs::new(StoreNode::new(
            store,
            Commanders::NONE,
        ))));
        let refused = install_entities(
            app(),
            SessionLimits::BUILD,
            &documents,
            &Entities {
                verbs: Some(unnamed),
                ..Entities::NONE
            },
            declared::<2>(),
        );
        assert_eq!(refused.err(), Some(InstallRefused::Verbs));

        let legs: &'static InBandVerbs = Box::leak(Box::new(InBandVerbs::new(StoreNode::new(
            store,
            Commanders::NONE,
        ))));
        let key = legs.name("1f", WhatAmI::Client.to_str()).unwrap();
        assert_eq!(key, "@/1f/client/session/**");
        assert!(
            legs.name("1f", "client").is_err(),
            "a node names its verbs once"
        );
        let declared = declared::<2>();
        install_entities(
            app(),
            SessionLimits::BUILD,
            &documents,
            &Entities {
                verbs: Some(legs),
                ..Entities::NONE
            },
            declared,
        )
        .unwrap();
        let all = declared.all();
        assert_eq!(
            all.iter()
                .map(|d| (d.kind, d.key))
                .collect::<std::vec::Vec<_>>(),
            [
                (DeclarationKind::Queryable, "demo/doc"),
                (DeclarationKind::Queryable, "@/1f/client/session/**"),
            ]
        );
    }

    fn cells<const K: usize, const N: usize>() -> &'static LatestCells<K, N> {
        Box::leak(Box::new(LatestCells::new()))
    }

    fn subscription(
        key: &'static str,
        slots: &'static dyn LatestSlots,
        index: usize,
    ) -> Subscription {
        Subscription {
            key,
            cell: LatestRef { slots, index },
            capacity: 4,
        }
    }

    #[test]
    fn documents_then_mirrors_then_subscriptions_then_tokens_are_declared_in_that_order() {
        // A build whose limits are below what this test declares cannot compile it.
        const { assert!(MAX_QUERYABLES >= 2 && MAX_SUBSCRIPTIONS >= 1) };
        let slots = cells::<1, 8>();
        let subscriptions = [subscription("demo/in", slots, 0)];
        let mirrors = [Mirror {
            key: "demo/in",
            cell: LatestRef { slots, index: 0 },
        }];
        let documents = [Document {
            key: "demo/doc",
            body: "{}",
        }];
        let declared = declared::<4>();
        install_entities(
            app(),
            SessionLimits::BUILD,
            &documents,
            &Entities {
                subscriptions: &subscriptions,
                mirrors: &mirrors,
                tokens: TOKENS,
                #[cfg(feature = "client-verbs")]
                verbs: None,
            },
            declared,
        )
        .unwrap();
        let all = declared.all();
        let seen: alloc::vec::Vec<_> = all.iter().map(|d| (d.kind, d.key)).collect();
        let mut want = alloc::vec![
            (DeclarationKind::Queryable, "demo/doc"),
            (DeclarationKind::Queryable, "demo/in"),
            (DeclarationKind::Subscriber, "demo/in"),
        ];
        if cfg!(feature = "declare-token") {
            want.push((DeclarationKind::Token, "demo/alive"));
        }
        assert_eq!(seen, want);
    }

    /// The tokens a test declares, when the build can send one.
    const TOKENS: &[&str] = if cfg!(feature = "declare-token") {
        &["demo/alive"]
    } else {
        &[]
    };

    #[test]
    fn a_token_is_declared_after_everything_else_and_refused_by_a_node_that_cannot_send_it() {
        let declared = declared::<1>();
        let result = install_entities(
            app(),
            SessionLimits::BUILD,
            &[],
            &Entities {
                tokens: &["demo/alive"],
                ..Entities::NONE
            },
            declared,
        );
        if cfg!(feature = "declare-token") {
            result.unwrap();
            assert_eq!(declared.all().len(), 1);
            assert_eq!(declared.all()[0].kind, DeclarationKind::Token);
            assert_eq!(declared.all()[0].key, "demo/alive");
        } else {
            assert_eq!(result.err(), Some(InstallRefused::Tokens));
            assert!(declared.all().is_empty(), "nothing was declared for it");
        }
    }

    #[test]
    fn more_tokens_than_declarations_stops_the_node() {
        if !cfg!(feature = "declare-token") {
            return;
        }
        assert_eq!(
            install_entities(
                app(),
                SessionLimits::BUILD,
                &[],
                &Entities {
                    tokens: &["demo/a", "demo/b"],
                    ..Entities::NONE
                },
                declared::<1>(),
            )
            .err(),
            Some(InstallRefused::TooManyDeclarations)
        );
    }

    #[test]
    fn a_sample_on_a_subscribed_key_reaches_its_cell_and_one_off_it_does_not() {
        const { assert!(MAX_SUBSCRIPTIONS >= 1) };
        let slots = cells::<1, 8>();
        let subscriptions = [subscription("demo/in", slots, 0)];
        let shared = app();
        let observer = install_entities(
            shared,
            SessionLimits::BUILD,
            &[],
            &Entities {
                subscriptions: &subscriptions,
                ..Entities::NONE
            },
            declared::<1>(),
        )
        .unwrap();
        let view = |key: &'static str, payload: &'static [u8]| {
            SampleRef::new(key, payload, SampleKind::Put, Reliability::Reliable)
        };
        let reached = observer
            .try_borrow_mut()
            .expect("an idle observer lends")
            .tables
            .subscribers
            .dispatch_borrowed(&view("demo/in", b"21.5!"), true);
        assert_eq!(reached, 1);
        let reached = observer
            .try_borrow_mut()
            .expect("an idle observer lends")
            .tables
            .subscribers
            .dispatch_borrowed(&view("demo/elsewhere", b"x"), true);
        assert_eq!(reached, 0);
        let mut kept = None;
        slots.with(0, &mut |latest| {
            kept = latest.map(|l| (l.payload.len(), l.received_len, l.sequence));
        });
        // Cut at the subscription's capacity (4), the length it arrived with kept, taken once.
        assert_eq!(kept, Some((4, 5, 1)));
    }

    #[test]
    fn more_subscriptions_than_the_table_holds_stops_the_node() {
        let slots = cells::<1, 8>();
        let subscriptions: alloc::vec::Vec<Subscription> = (0..=MAX_SUBSCRIPTIONS)
            .map(|_| subscription("demo/in", slots, 0))
            .collect();
        assert_eq!(
            install_entities(
                app(),
                SessionLimits::BUILD,
                &[],
                &Entities {
                    subscriptions: &subscriptions,
                    ..Entities::NONE
                },
                declared::<{ MAX_SUBSCRIPTIONS + 1 }>(),
            )
            .err(),
            Some(InstallRefused::Subscriptions)
        );
    }

    /// The node's observer is held to the limits its creator states before anything is registered
    /// on it: with `MAX_SUBSCRIPTIONS` stated as two, the third subscription is refused and stops
    /// the node, and the refusal leaves the two subscriptions registered and declared. The CONTROL
    /// is the same install under the build's limits, which takes the third.
    #[test]
    fn a_stated_quota_of_two_subscriptions_refuses_the_third_on_the_slot_observer() {
        use wz_session_core::limit_binding::{LimitSpec, Quota};
        use wz_session_core::limits::MaxSubscriptions;
        // A build whose limits are below what this test declares cannot compile it.
        const { assert!(MAX_SUBSCRIPTIONS >= 3) };
        let mut stated = SessionLimits::BUILD;
        if stated.select_max_subscriptions(Quota::at_most(2)).is_err() {
            // A build of one value refuses two: it has no other snapshot to hand the node.
            assert!(MaxSubscriptions::DOMAIN.is_singleton());
            return;
        }
        let slots = cells::<1, 8>();
        let subscriptions = [
            subscription("demo/a", slots, 0),
            subscription("demo/b", slots, 0),
            subscription("demo/c", slots, 0),
        ];
        let entities = Entities {
            subscriptions: &subscriptions,
            ..Entities::NONE
        };

        let held = app();
        let stated_declared = declared::<3>();
        assert_eq!(
            install_entities(held, stated, &[], &entities, stated_declared).err(),
            Some(InstallRefused::Subscriptions)
        );
        let observer = held
            .get()
            .expect("the observer was built before the refusal");
        assert_eq!(
            observer
                .try_borrow_mut()
                .expect("an idle observer lends")
                .tables
                .subscribers
                .len(),
            2
        );
        assert_eq!(
            stated_declared.all().len(),
            2,
            "the refused one is not declared"
        );

        // CONTROL: the build's limits take the subscription the stated ones refused.
        let control = app();
        let control_declared = declared::<3>();
        let observer = install_entities(
            control,
            SessionLimits::BUILD,
            &[],
            &entities,
            control_declared,
        )
        .expect("the build's limits take it");
        assert_eq!(
            observer
                .try_borrow_mut()
                .expect("an idle observer lends")
                .tables
                .subscribers
                .len(),
            3
        );
        assert_eq!(control_declared.all().len(), 3);
    }

    #[test]
    fn more_entities_than_declarations_stops_the_node() {
        const { assert!(MAX_SUBSCRIPTIONS >= 1) };
        let slots = cells::<1, 8>();
        let subscriptions = [subscription("demo/in", slots, 0)];
        assert_eq!(
            install_entities(
                app(),
                SessionLimits::BUILD,
                &[],
                &Entities {
                    subscriptions: &subscriptions,
                    ..Entities::NONE
                },
                declared::<0>(),
            )
            .err(),
            Some(InstallRefused::TooManyDeclarations)
        );
    }

    #[test]
    fn a_node_with_no_documents_declares_nothing() {
        let declared = declared::<2>();
        install_documents(app(), SessionLimits::BUILD, &[], declared).unwrap();
        assert!(declared.all().is_empty());
    }

    #[test]
    fn more_documents_than_the_image_declares_stops_the_node() {
        let documents = [
            Document {
                key: "demo/a",
                body: "{}",
            },
            Document {
                key: "demo/b",
                body: "{}",
            },
        ];
        // The registry takes both, so the refusal is the declarations' own.
        assert!(MAX_QUERYABLES >= documents.len());
        assert_eq!(
            install_documents(app(), SessionLimits::BUILD, &documents, declared::<1>()).err(),
            Some(InstallRefused::TooManyDeclarations)
        );
    }

    #[test]
    fn more_documents_than_the_registry_holds_stops_the_node() {
        let documents: alloc::vec::Vec<Document> = (0..=MAX_QUERYABLES)
            .map(|_| Document {
                key: "demo/k",
                body: "{}",
            })
            .collect();
        // The declarations would hold them all, so the refusal is the registry's.
        assert_eq!(
            install_documents(
                app(),
                SessionLimits::BUILD,
                &documents,
                declared::<{ MAX_QUERYABLES + 1 }>()
            )
            .err(),
            Some(InstallRefused::Registry)
        );
    }

    #[test]
    fn the_observer_is_not_built_twice() {
        let shared = app();
        install_documents(shared, SessionLimits::BUILD, &[], declared::<0>()).unwrap();
        assert_eq!(
            install_documents(shared, SessionLimits::BUILD, &[], declared::<0>()).err(),
            Some(InstallRefused::Twice)
        );
    }

    #[test]
    fn every_refusal_has_its_own_console_line() {
        let all = [
            InstallRefused::Registry,
            InstallRefused::Subscriptions,
            InstallRefused::Tokens,
            InstallRefused::TooManyDeclarations,
            InstallRefused::Twice,
        ];
        for (at, a) in all.iter().enumerate() {
            assert!(a.message().starts_with("wz: FAIL - "));
            for b in &all[at + 1..] {
                assert_ne!(a.message(), b.message());
            }
        }
    }

    fn pool<const MAX: usize>() -> &'static BodyPool<MAX> {
        Box::leak(Box::new(BodyPool::new()))
    }

    #[test]
    fn a_body_is_a_prefix_of_the_pool_and_the_pool_has_no_more_than_it_has() {
        let pool = pool::<8>();
        assert_eq!(pool.text(0), Some(""));
        assert_eq!(pool.text(3), Some("xxx"));
        assert_eq!(pool.text(8), Some("xxxxxxxx"));
        assert_eq!(pool.text(9), None);
    }

    #[test]
    fn a_body_can_be_taken_when_the_image_is_built() {
        // A pool that is a promoted constant, so the body is computed by the compiler and a body
        // longer than the pool is a build error where this is written in a `const`.
        const POOL: &BodyPool<16> = &BodyPool::new();
        const SHORT: Option<&str> = POOL.text(4);
        const TOO_LONG: Option<&str> = POOL.text(17);
        assert_eq!(SHORT, Some("xxxx"));
        assert_eq!(TOO_LONG, None);
    }

    #[test]
    fn the_documents_are_registered_in_the_order_they_were_chosen_with_their_lengths() {
        let pool = pool::<32>();
        let chosen = [Some(("demo/a", 5)), None, Some(("demo/b", 0))];
        let (documents, taken) = documents_of(pool, &chosen).unwrap();
        assert_eq!(taken, 2);
        assert_eq!(documents[0].key, "demo/a");
        assert_eq!(documents[0].body.len(), 5);
        assert_eq!(documents[1].key, "demo/b");
        assert_eq!(documents[1].body, "");
    }

    #[test]
    fn a_document_longer_than_the_pool_is_refused_with_a_console_line() {
        let pool = pool::<4>();
        let why = documents_of(pool, &[Some(("demo/a", 5))]).unwrap_err();
        assert!(why.starts_with("wz: FAIL - "));
    }

    /// A locator's text of as many bytes as asked.
    struct Text(usize);

    impl fmt::Display for Text {
        fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
            (0..self.0).try_for_each(|_| out.write_str("x"))
        }
    }

    #[test]
    fn a_single_endpoint_is_empty_until_it_is_set_and_then_one_row() {
        let endpoint = SingleEndpoint::new();
        assert_eq!(endpoint.endpoints().1.len(), 0);
        endpoint.set(&format_args!("tcp/10.0.0.1:7447")).unwrap();
        let (generation, list) = endpoint.endpoints();
        assert_eq!(generation, 0);
        assert_eq!(list.len(), 1);
    }

    fn peer(byte: u8, locator: &'static str) -> DeclaredPeer {
        DeclaredPeer {
            zid: [byte; wz_session_core::credential_identity::CREDENTIAL_ZID_BYTES],
            locator,
        }
    }

    #[test]
    fn launched_peers_are_none_until_set_and_then_the_ones_given_in_order() {
        let peers: &'static LaunchedPeers<3> = Box::leak(Box::new(LaunchedPeers::new()));
        assert!(peers.peers().is_empty());
        let given = [peer(1, "tls/10.0.0.1:7447"), peer(2, "tls/10.0.0.2:7447")];
        peers.set(&given).unwrap();
        assert_eq!(peers.peers(), &given[..]);
    }

    #[test]
    fn launched_peers_are_set_once_and_never_more_than_the_cell_holds() {
        let peers: &'static LaunchedPeers<1> = Box::leak(Box::new(LaunchedPeers::new()));
        let two = [peer(1, "a"), peer(2, "b")];
        assert_eq!(peers.set(&two), Err(LaunchedPeersRefused::TooMany));
        assert!(
            peers.peers().is_empty(),
            "a refused set leaves the cell as it was"
        );
        peers.set(&two[..1]).unwrap();
        assert_eq!(peers.set(&two[..1]), Err(LaunchedPeersRefused::Twice));
        assert_ne!(
            LaunchedPeersRefused::TooMany.message(),
            LaunchedPeersRefused::Twice.message()
        );
    }

    #[test]
    fn a_single_endpoint_is_set_once_and_holds_no_more_than_a_row() {
        let endpoint = SingleEndpoint::new();
        assert_eq!(
            endpoint.set(&Text(10_000)),
            Err(EndpointRefused::TooLong),
            "a locator longer than a row is refused, never cut short"
        );
        assert_eq!(endpoint.endpoints().1.len(), 0);
        endpoint.set(&Text(4)).unwrap();
        assert_eq!(endpoint.set(&Text(4)), Err(EndpointRefused::Twice));
        assert_ne!(
            EndpointRefused::TooLong.message(),
            EndpointRefused::Twice.message()
        );
    }
}
