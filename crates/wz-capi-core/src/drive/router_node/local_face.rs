// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The `Local` face of a router node, as a program uses it for liveliness.
//!
//! Upstream's node has a session of its own among its faces; the tokens the other faces declare
//! are told to it as to any client that asked, and the tokens it declares go out as a client's.
//! Here the forwarder tells its `Local` face what it would send to a client (a token that came
//! alive, one that went) through a sink, and this module is what stands behind the sink: a thread
//! that owns the state of the face, so that no lock is held when a callback runs and a callback
//! may call back into the node.
//!
//! Each subscriber is an interest of the face in the router's tables, as the session of a client
//! sends one for each liveliness subscriber it declares: the router answers the tokens alive when
//! the interest is made, if it asks for history, and pushes the ones that come alive after. Which
//! of the two a token is is decided by the router, under the lock its tables are written under,
//! and the face tells a subscriber what the router told it for its interest.
//!
//! The state is what the face has been told: the tokens of the other faces by the id the router
//! numbers them, the tokens the program declared (the router is not told of them for the face),
//! and for each subscriber the keys it counts alive and the tokens it counts on each. A subscriber
//! is told of a key when the first token it counts comes alive on it and of its going when the
//! last is gone, as a client of a router is told by the router's one declaration per key.

use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{mpsc, Mutex};
use std::thread::JoinHandle;

use wz_host_sync::ThreadRole;
use wz_runtime_tokio::declare::{LivelinessSample, LivelinessSampleKind};
use wz_runtime_tokio::keyexpr_match::keyexpr_intersects_text;
use wz_runtime_tokio::router_forward::{
    local_face_aliases, LocalFaceEvent, LocalFaceSink, MatchPlane, WeakRouterForwarder,
};
use wz_session_core::locality::Locality;
use wz_session_core::reply::ReplyRegistry;
use wz_session_core::reply_acceptance::{ReplyAcceptance, ReplyKeyExpr};
use wz_session_core::reply_hold::HoldRules;
use wz_session_core::reply_sink::{BoxedReplySink, ConsolidatingSink, ReplyRef};

use wz_platform::caller_span::CallerSpan;

/// What a liveliness subscriber of the face is called with, on the face's thread.
pub type LivelinessHandler = Box<dyn for<'a> FnMut(LivelinessSample<'a>) + Send + 'static>;

/// What a query of the face is handed each reply to, on the face's thread.
pub type ReplyHandler = Box<dyn FnMut(&ReplyRef<'_>) + Send + 'static>;

/// What a query of the face is told its end by, on the face's thread: once, after the last reply.
pub type FinalHandler = Box<dyn FnMut() + Send + 'static>;

/// What a tokens get of the face is handed each key alive by, on the face's thread.
pub type KeyHandler = Box<dyn FnMut(&str) + Send + 'static>;

/// A tokens get the face holds until a router's end of its answers: the keys it has told, so a key
/// answered twice (by the face's own tables and by the router) is told once.
struct TokensGet {
    told: HashSet<String>,
    on_key: KeyHandler,
    on_final: FinalHandler,
}

/// What is done to a reply as the router hands it to the face, before the face's thread reads it:
/// the arrival of a reply is recorded as it is handed over, as upstream's session records it when
/// the dispatcher gives it the reply, and not when the thread of the face gets to it.
pub type ReplyIngress =
    std::sync::Arc<dyn Fn(&mut wz_session_core::wire::ResponseOwned) + Send + Sync + 'static>;

/// The hooks of the queries the face holds, by request id.
type Ingresses = std::sync::Arc<Mutex<HashMap<wz_session_core::wire_id::RequestId, ReplyIngress>>>;

/// A query the face is asked to hold: what it asks, how its replies are accepted and when it runs
/// out of time, the hook its replies pass through as the router hands them over, and the
/// handlers it is told its replies and its end with.
pub(super) struct QueryHold {
    /// The request id the router is asked under.
    pub(super) rid: wz_session_core::wire_id::RequestId,
    pub(super) keyexpr: String,
    pub(super) accept: ReplyKeyExpr,
    pub(super) timeout_ms: u32,
    /// How the replies are consolidated before they are handed over, resolved as a session's get
    /// resolves it (`QueryOptions::resolved_consolidation`): `Latest` holds each key's newest
    /// reply until the query ends, as zenoh's session does.
    pub(super) consolidation: wz_session_core::query_mode::ConsolidationMode,
    /// How the query's caller is told that its deadline ended it.
    pub(super) told: wz_session_core::reply_sink::DeadlineTold,
    pub(super) ingress: Option<ReplyIngress>,
    pub(super) on_reply: ReplyHandler,
    pub(super) on_final: FinalHandler,
}

/// What a watch of the face is called with when its verdict moves, on the face's thread.
pub type MatchHandler = Box<dyn FnMut(bool) + Send + 'static>;

/// What the face's thread is asked to do, in the order it is asked.
enum Command {
    /// The router told the face something.
    Told(LocalFaceEvent),
    Subscribe {
        id: u64,
        pattern: String,
        history: bool,
        handler: LivelinessHandler,
    },
    Unsubscribe(u64),
    /// The program declared the token `id` on `keyexpr`.
    OwnUp {
        id: u64,
        keyexpr: String,
    },
    /// The program retracted its token `id`.
    OwnDown(u64),
    /// The keys of the tokens alive that `pattern` meets.
    Alive {
        pattern: String,
        answer: mpsc::Sender<Vec<String>>,
    },
    /// The program asked which tokens are alive on `pattern`, under `id`: the face tells it the
    /// keys it knows of now, and then those a router above the node answers under `id`, each
    /// once, until that router's end of them (or [`Command::TokensGetEnd`] when no router was
    /// asked).
    TokensGet {
        id: u64,
        pattern: String,
        on_key: KeyHandler,
        on_final: FinalHandler,
    },
    /// No router was asked for the get `id`: it ends with what the face knew.
    TokensGetEnd(u64),
    /// The program asked a query under the request id `rid`; the router is asked next, so the
    /// replies it tells the face find the query held.
    Get {
        rid: wz_session_core::wire_id::RequestId,
        /// The key the query asks, which the replies are held to unless `accept` lifts it.
        keyexpr: String,
        accept: ReplyKeyExpr,
        /// How long the query waits for its answer, in milliseconds; `0` is no deadline.
        timeout_ms: u32,
        /// When the query was asked, which its deadline counts from: the router counts its own
        /// from the routing that follows, so the face's comes first however late its thread
        /// reads this.
        asked_at: std::time::Instant,
        /// How the replies are consolidated ([`QueryHold::consolidation`]).
        consolidation: wz_session_core::query_mode::ConsolidationMode,
        /// How its deadline is told ([`QueryHold::told`]).
        told: wz_session_core::reply_sink::DeadlineTold,
        on_reply: ReplyHandler,
        on_final: FinalHandler,
    },
    /// The program cancelled the query it asked under `rid`: it ends there and then, without the
    /// replies that have not come, as a query of a session ends when its token is cancelled.
    CancelQuery(wz_session_core::wire_id::RequestId),
    /// The program watches whether anything of `plane` matches `key` among the declarations
    /// `origin` admits.
    Watch {
        id: u64,
        plane: MatchPlane,
        key: String,
        origin: Locality,
        handler: MatchHandler,
        /// Told once the verdict that holds at the start has been given to the handler.
        begun: mpsc::Sender<()>,
    },
    /// End the watch `id`, its handler let go of, then telling `gone` when one waits for that.
    Unwatch {
        id: u64,
        gone: Option<mpsc::Sender<()>>,
    },
    Stop,
}

/// A token the face knows of: one the router told it, by the id the router numbers it, or one the
/// program declared, by the id the router holds it under.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum Token {
    Remote(u64),
    Own(u64),
}

impl Token {
    fn id(self) -> u64 {
        match self {
            Self::Remote(id) | Self::Own(id) => id,
        }
    }
}

/// A key a subscriber counts alive.
struct Alive {
    /// The id of the token that brought the key alive to the subscriber: what it was told the key
    /// under, and what its retraction carries.
    told: u64,
    /// The tokens the subscriber counts on the key. The key goes when the last of them does.
    tokens: HashSet<Token>,
}

struct Subscriber {
    id: u64,
    pattern: String,
    /// Whether the subscriber asked to be told the tokens that were alive when it asked.
    history: bool,
    handler: LivelinessHandler,
    /// The keys the subscriber counts alive, each with the tokens it counts on it. The tokens
    /// that were alive when it asked are counted whether or not it asked to be told them: a key
    /// that was alive then is not one that comes alive when another token is declared on it.
    alive: HashMap<String, Alive>,
}

impl Subscriber {
    /// `token` is alive on `key`, which the subscriber meets: it counts it, and is told of the key
    /// when this is the first token it counts on it and `tell` is set (the tokens alive when it
    /// asked are told only to a subscriber that asked for them).
    fn learn(&mut self, token: Token, key: &str, tell: bool) {
        let held = self.alive.entry(key.to_owned()).or_insert_with(|| Alive {
            told: token.id(),
            tokens: HashSet::new(),
        });
        let first = held.tokens.is_empty();
        if held.tokens.insert(token) && first && tell {
            let told = held.told;
            (self.handler)(LivelinessSample {
                kind: LivelinessSampleKind::Put,
                keyexpr: key,
                token_id: told,
            });
        }
    }

    /// `gone` are no longer alive on `key`, which the subscriber meets: it is told the key is gone
    /// when it counts no token on it any more, under the id it was told the key under. A
    /// subscriber that was never told of the key is told it is gone all the same, under
    /// `fallback`: it asked for no history, so the token went that it never heard of, which is
    /// what a session is told by upstream's retraction of a token it was never declared.
    fn forget(&mut self, gone: &[Token], key: &str, fallback: u64) {
        let (kind, told) = match self.alive.get_mut(key) {
            Some(held) => {
                for token in gone {
                    held.tokens.remove(token);
                }
                if !held.tokens.is_empty() {
                    return;
                }
                let told = held.told;
                self.alive.remove(key);
                (LivelinessSampleKind::Delete, told)
            }
            None => (LivelinessSampleKind::Delete, fallback),
        };
        (self.handler)(LivelinessSample {
            kind,
            keyexpr: key,
            token_id: told,
        });
    }
}

struct State {
    /// When the face started: the clock the deadlines of its queries are on.
    started: std::time::Instant,
    /// The tokens of the other faces the router has told, by the id it numbers them: the key a
    /// retraction by id is about.
    remote: HashMap<u64, String>,
    /// The tokens the program declared, by the id the router holds them under.
    own: HashMap<u64, String>,
    subscribers: Vec<Subscriber>,
    /// The tokens gets a router above the node has not ended, by the interest id they asked under.
    gets: HashMap<u64, TokensGet>,
    /// The queries the program asked that have not ended, by the request id it gave them: a
    /// reply the router tells the face is handed to the query it answers, and the end of the
    /// replies ends it. The face has no alias table, so a key it is told is literal.
    queries: ReplyRegistry<ConsolidatingSink<BoxedReplySink>>,
    /// What a query of the face that asked for the latest reply of each key hands of what it
    /// held when its deadline ends it, and which reply of a key a tie keeps: the node's
    /// `held-replies-at-deadline` and `consolidation-tie` policies.
    held: HoldRules,
    /// What the face watches in the router's tables, each with the verdict it last gave. The
    /// face asks the router outside every lock whenever the tables were written, and its
    /// handler is called when the verdict moves.
    watches: Vec<Watch>,
    /// The router the watches are asked of; gone when the node is.
    router: WeakRouterForwarder,
}

/// A thing the face watches in the router's tables: whether anything of `plane` matches `key`
/// among the declarations `origin` admits.
struct Watch {
    id: u64,
    plane: MatchPlane,
    key: String,
    origin: Locality,
    last: bool,
    handler: MatchHandler,
}

impl State {
    /// Milliseconds since the face started.
    fn now_ms(&self) -> u64 {
        u64::try_from(self.started.elapsed().as_millis()).unwrap_or(u64::MAX)
    }

    /// `at` on the face's clock, in milliseconds since the face started.
    fn ms_at(&self, at: std::time::Instant) -> u64 {
        u64::try_from(at.saturating_duration_since(self.started).as_millis()).unwrap_or(u64::MAX)
    }

    fn new(router: WeakRouterForwarder, held: HoldRules) -> Self {
        Self {
            started: std::time::Instant::now(),
            remote: HashMap::new(),
            own: HashMap::new(),
            subscribers: Vec::new(),
            gets: HashMap::new(),
            queries: ReplyRegistry::new(),
            held,
            watches: Vec::new(),
            router,
        }
    }

    /// Ask the router what each watch counts, and call the handler of each whose verdict moved.
    fn look(&mut self) {
        let Some(router) = self.router.upgrade() else {
            return;
        };
        // Before the questions, so that a write that comes in while they are asked is told again.
        router.tables_looked_at();
        for watch in &mut self.watches {
            let now = router.matching(watch.plane, &watch.key, watch.origin);
            if now != watch.last {
                watch.last = now;
                (watch.handler)(now);
            }
        }
    }

    fn handle(&mut self, command: Command) -> bool {
        match command {
            Command::Told(LocalFaceEvent::Changed) => self.look(),
            Command::Watch {
                id,
                plane,
                key,
                origin,
                mut handler,
                begun,
            } => {
                // The watch was counted by the router before the face first looks, so a write
                // after this question is told. A verdict that holds when the watch begins is
                // given at once: the listener is told what is, and then what changes.
                let now = self
                    .router
                    .upgrade()
                    .is_some_and(|router| router.matching(plane, &key, origin));
                if now {
                    handler(true);
                }
                self.watches.push(Watch {
                    id,
                    plane,
                    key,
                    origin,
                    last: now,
                    handler,
                });
                let _ = begun.send(());
            }
            Command::Unwatch { id, gone } => {
                self.watches.retain(|watch| watch.id != id);
                if let Some(gone) = gone {
                    let _ = gone.send(());
                }
            }
            Command::Told(LocalFaceEvent::Reply(response)) => {
                self.queries
                    .dispatch_response(&response, &local_face_aliases());
            }
            // The node read the value of this reply out of shared memory as it routed it; the
            // registry delivers what was read and not the chunk the reply names.
            Command::Told(LocalFaceEvent::ReplyRead { response, payload }) => {
                self.queries
                    .dispatch_response_read(&response, &local_face_aliases(), payload);
            }
            Command::Told(LocalFaceEvent::ReplyFinal { request_id }) => {
                self.queries.deliver_local_final(request_id);
            }
            // The one final the query waits for: the query ends, and the handlers it was
            // held with are let go.
            Command::CancelQuery(rid) => self.queries.deliver_local_final(rid),
            Command::Get {
                rid,
                keyexpr,
                accept,
                timeout_ms,
                asked_at,
                consolidation,
                told,
                mut on_reply,
                on_final,
            } => {
                // A query that is not answered by its deadline ends with the reply that says
                // so, then its end, as a query of a session does.
                let deadline =
                    (timeout_ms != 0).then(|| self.ms_at(asked_at) + u64::from(timeout_ms));
                // The end is held where both the registry and a refusal reach it: the getter
                // returned before this thread read the command, so a query the registry refuses
                // is told its end here, and the handlers it was held with are let go.
                let on_final = std::sync::Arc::new(std::sync::Mutex::new(on_final));
                let ended = std::sync::Arc::clone(&on_final);
                // The replies go through the query's consolidation, as a session's get's do.
                let held = self.queries.register_sink(
                    rid,
                    1,
                    deadline,
                    ReplyAcceptance::for_query(&keyexpr, accept),
                    ConsolidatingSink::new(
                        consolidation,
                        BoxedReplySink::new(
                            move |reply: &ReplyRef<'_>| on_reply(reply),
                            move |_| (ended.lock().unwrap_or_else(|p| p.into_inner()))(),
                        )
                        .with_deadline_told(told),
                        self.held,
                    ),
                );
                if let Err(refusal) = held {
                    if std::env::var_os("WZ_CAPI_LOG").is_some() {
                        eprintln!(
                            "wz-capi: the local face refused the query on `{keyexpr}`: {refusal}"
                        );
                    }
                    (on_final.lock().unwrap_or_else(|p| p.into_inner()))();
                }
            }
            // A router's answer to a tokens get of the face is the get's alone: it is told to the
            // get, once per key, and not counted as a token of the face, whose id is the router
            // above's and not this node's.
            Command::Told(LocalFaceEvent::TokenUp {
                keyexpr,
                interest: Some(interest),
                ..
            }) if self.gets.contains_key(&interest) => {
                if let Some(get) = self.gets.get_mut(&interest) {
                    if get.told.insert(keyexpr.clone()) {
                        (get.on_key)(&keyexpr);
                    }
                }
            }
            Command::Told(LocalFaceEvent::TokenUp {
                id,
                keyexpr,
                interest,
            }) => {
                // The first announcement of an id wins, as a session's table of remote tokens
                // does: a repeat neither rebinds the id to another key nor is counted twice (a
                // subscriber counts a token once).
                let bound = self.remote.entry(id).or_insert_with(|| keyexpr.clone());
                if *bound == keyexpr {
                    self.learn(Token::Remote(id), &keyexpr, interest);
                }
            }
            Command::Told(LocalFaceEvent::TokenDown { id, keyexpr }) => {
                if let Some(held) = self.remote.remove(&id) {
                    self.forget(&[Token::Remote(id)], &held, id);
                } else if let Some(keyexpr) = keyexpr {
                    // The router says nothing of the other faces backs the key any more, to a
                    // face it never numbered the token for: every token of theirs on it is gone.
                    let gone: Vec<u64> = self
                        .remote
                        .iter()
                        .filter(|(_, held)| **held == keyexpr)
                        .map(|(id, _)| *id)
                        .collect();
                    for id in &gone {
                        self.remote.remove(id);
                    }
                    let gone: Vec<Token> = gone.into_iter().map(Token::Remote).collect();
                    self.forget(&gone, &keyexpr, id);
                }
            }
            Command::OwnUp { id, keyexpr } => {
                self.own.insert(id, keyexpr.clone());
                self.learn(Token::Own(id), &keyexpr, None);
            }
            Command::OwnDown(id) => {
                if let Some(keyexpr) = self.own.remove(&id) {
                    self.forget(&[Token::Own(id)], &keyexpr, id);
                }
            }
            Command::Subscribe {
                id,
                pattern,
                history,
                handler,
            } => {
                let mut sub = Subscriber {
                    id,
                    pattern,
                    history,
                    handler,
                    alive: HashMap::new(),
                };
                // The tokens of the program are the face's own to tell: the router answers the
                // history of the others'. The subscriber counts them, and is told them if it
                // asked for history.
                let mut own: Vec<(&u64, &String)> = self.own.iter().collect();
                own.sort();
                for (token, key) in own {
                    if keyexpr_intersects_text(&sub.pattern, key) {
                        sub.learn(Token::Own(*token), key, history);
                    }
                }
                self.subscribers.push(sub);
            }
            Command::Unsubscribe(id) => {
                self.subscribers.retain(|sub| sub.id != id);
                // The bindings stay: the router keeps what it told the face past the face's last
                // interest and retracts each token by the id it told it under, as upstream's
                // broker does (`zenoh/src/net/routing/hat/broker/token.rs` @
                // `fn maybe_unpropagate_token(`), so an id is not given to another key while
                // the face holds it.
            }
            Command::Alive { pattern, answer } => {
                let mut keys = self
                    .router
                    .upgrade()
                    .map(|router| router.local_tokens_alive(&pattern))
                    .unwrap_or_default();
                keys.extend(
                    self.own
                        .values()
                        .filter(|key| keyexpr_intersects_text(&pattern, key))
                        .cloned(),
                );
                keys.sort();
                keys.dedup();
                let _ = answer.send(keys);
            }
            Command::TokensGet {
                id,
                pattern,
                mut on_key,
                on_final,
            } => {
                // What the face knows now is told first: the tokens the router's tables hold and
                // the program's own, as `Alive` reads them. A router above the node answers the
                // rest under `id`, behind this command on the face's queue.
                let mut keys = self
                    .router
                    .upgrade()
                    .map(|router| router.local_tokens_alive(&pattern))
                    .unwrap_or_default();
                keys.extend(
                    self.own
                        .values()
                        .filter(|key| keyexpr_intersects_text(&pattern, key))
                        .cloned(),
                );
                keys.sort();
                keys.dedup();
                for key in &keys {
                    on_key(key);
                }
                self.gets.insert(
                    id,
                    TokensGet {
                        told: keys.into_iter().collect(),
                        on_key,
                        on_final,
                    },
                );
            }
            Command::TokensGetEnd(id)
            | Command::Told(LocalFaceEvent::InterestFinal { interest: id }) => {
                if let Some(mut get) = self.gets.remove(&id) {
                    (get.on_final)();
                }
            }
            Command::Stop => return false,
        }
        true
    }

    /// `token` is alive on `key`. A token the router pushes, or the program declares, is counted
    /// and told by every subscriber that meets the key. One the router answers the current
    /// tokens of an interest with (`interest`) is the answer of that subscriber alone, which
    /// counts it and is told it only if it asked for history: it was alive before the
    /// subscriber, whoever asks.
    fn learn(&mut self, token: Token, key: &str, interest: Option<u64>) {
        for sub in &mut self.subscribers {
            if !keyexpr_intersects_text(&sub.pattern, key) {
                continue;
            }
            match interest {
                None => sub.learn(token, key, true),
                Some(asked) if asked == sub.id => sub.learn(token, key, sub.history),
                Some(_) => {}
            }
        }
    }

    /// `gone` are no longer alive on `key`: each subscriber that meets the key stops counting them.
    /// A key is retracted under the id it was told under, which is not that of the token that was
    /// the last to go: a subscriber counts the key alive by that id, and a retraction under
    /// another would leave it alive.
    fn forget(&mut self, gone: &[Token], key: &str, fallback: u64) {
        for sub in &mut self.subscribers {
            if keyexpr_intersects_text(&sub.pattern, key) {
                sub.forget(gone, key, fallback);
            }
        }
    }
}

/// The face of a router node for liveliness: the program's side of it.
pub struct LocalLiveliness {
    commands: mpsc::Sender<Command>,
    /// What is done to the reply of a held query as the router hands it over.
    ingresses: Ingresses,
    /// The router the subscribers ask for the tokens they are told: each subscriber is an
    /// interest of the face in the router's tables, as the session of a client sends one for each
    /// liveliness subscriber it declares. Gone when the node is.
    router: WeakRouterForwarder,
    next_subscriber: AtomicU64,
    thread: Mutex<Option<JoinHandle<()>>>,
}

impl LocalLiveliness {
    /// Start the face's thread, and answer the sink the router is to tell the face through.
    ///
    /// `router` is the node's router, which the face asks what it watches in the tables
    /// ([`Self::watch`]); a face started over none watches nothing. `held` is what the node's
    /// policies say of the replies each query of the face holds.
    pub(super) fn start(
        router: WeakRouterForwarder,
        held: HoldRules,
    ) -> std::io::Result<(Self, LocalFaceSink)> {
        let (commands, received) = mpsc::channel::<Command>();
        let asked = router.clone();
        // Taken on the opener's thread, as the node's own thread takes it.
        let opener = CallerSpan::current();
        static LOCAL: ThreadRole = ThreadRole::new("zext-local");
        let thread = LOCAL.builder().spawn(move || {
            opener.in_scope(|| {
                // The thread of a face, as the thread of any other: it runs inside a
                // single-threaded runtime, which is how a program that is handed an item here
                // knows it must not wait on this thread for anything and queues the item for a
                // worker of its own (see the callback context of the top crate).
                let runtime = tokio::runtime::Builder::new_current_thread().build().ok();
                let _inside = runtime.as_ref().map(tokio::runtime::Runtime::enter);
                let mut state = State::new(router, held);
                loop {
                    // The next command, or the moment the first query that waits for an answer
                    // runs out of time, whichever comes first.
                    let command = match state.queries.next_deadline_ms() {
                        // A query past its deadline is ended before the queue is read: what
                        // waits there for it (the router's own timeout of it, a reply too
                        // late) came after the deadline the query is told.
                        Some(deadline) if deadline <= state.now_ms() => None,
                        Some(deadline) => {
                            let wait = deadline.saturating_sub(state.now_ms());
                            match received.recv_timeout(std::time::Duration::from_millis(wait)) {
                                Ok(command) => Some(command),
                                Err(mpsc::RecvTimeoutError::Timeout) => None,
                                Err(mpsc::RecvTimeoutError::Disconnected) => break,
                            }
                        }
                        None => match received.recv() {
                            Ok(command) => Some(command),
                            Err(_) => break,
                        },
                    };
                    match command {
                        Some(command) => {
                            // A deadline that passed while the thread waited ends its query
                            // before the command is read: the command (the router's own
                            // timeout of the query, which woke the wait) came after it.
                            let now = state.now_ms();
                            if state.queries.next_deadline_ms().is_some_and(|d| d <= now) {
                                state.queries.sweep_timed_out(now);
                            }
                            if !state.handle(command) {
                                break;
                            }
                        }
                        None => {
                            let now = state.now_ms();
                            state.queries.sweep_timed_out(now);
                        }
                    }
                }
            })
        })?;
        let told = commands.clone();
        let ingresses = Ingresses::default();
        let ingressing = std::sync::Arc::clone(&ingresses);
        let sink: LocalFaceSink = std::sync::Arc::new(move |event| {
            // A reply of a query that asked for it is completed here, on the thread that hands it
            // over, before it waits in the queue of the face.
            let complete = |response: &mut wz_session_core::wire::ResponseOwned| {
                let hook = ingressing
                    .lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner())
                    .get(&response.request_id)
                    .cloned();
                if let Some(hook) = hook {
                    hook(response);
                }
            };
            let event = match event {
                LocalFaceEvent::Reply(mut response) => {
                    complete(&mut response);
                    LocalFaceEvent::Reply(response)
                }
                LocalFaceEvent::ReplyRead {
                    mut response,
                    payload,
                } => {
                    complete(&mut response);
                    LocalFaceEvent::ReplyRead { response, payload }
                }
                other => other,
            };
            let _ = told.send(Command::Told(event));
        });
        Ok((
            Self {
                commands,
                ingresses,
                router: asked,
                next_subscriber: AtomicU64::new(1),
                thread: Mutex::new(Some(thread)),
            },
            sink,
        ))
    }

    /// Be told of the tokens that meet `pattern`: first those already alive when `history` asks,
    /// then each key as its first token comes alive and as its last goes. The handler runs on the
    /// face's thread. The id answered ends the subscription ([`Self::unsubscribe`]).
    ///
    /// The subscriber is held by the face first, and the router is asked for its tokens after:
    /// what the router then tells arrives behind the subscriber on the face's queue, and which of
    /// the tokens are history and which come after is decided by the router's tables, where the
    /// interest is stored and answered under one lock, and not by the order two queues are read.
    /// A token declared before the call that returns is history: the subscriber counts it, and is
    /// told it only when `history` asks. One declared after is told. The router is asked for the
    /// current tokens whatever `history` says, so that the subscriber knows which keys were alive
    /// when it asked: a token declared on one of them by another node later is not a key that
    /// comes alive.
    pub fn subscribe(&self, pattern: &str, history: bool, handler: LivelinessHandler) -> u64 {
        let id = self.next_subscriber.fetch_add(1, Ordering::Relaxed);
        let _ = self.commands.send(Command::Subscribe {
            id,
            pattern: pattern.to_owned(),
            history,
            handler,
        });
        if let Some(router) = self.router.upgrade() {
            router.ask_local_tokens(id, pattern, true, history);
        }
        id
    }

    /// Which liveliness tokens are alive on `pattern`, as a liveliness get of the node's own
    /// session: `on_key` is told each key once, first those the node knows of (its tables and the
    /// program's own tokens), then those a router above the node answers, and `on_final` the end,
    /// which is that router's end of its answers or the node's deadline for them
    /// ([`RouterForwarder::ask_routers_current_tokens`](wz_runtime_tokio::router_forward::RouterForwarder::ask_routers_current_tokens)), or at once on a node that asks no
    /// router. `id` is one [`Self::tokens_get_id`] gave, which [`Self::end_tokens_get`] takes.
    pub fn get_tokens(&self, id: u64, pattern: &str, on_key: KeyHandler, on_final: FinalHandler) {
        // The get is held before the router is asked, so no answer finds the face without it.
        let _ = self.commands.send(Command::TokensGet {
            id,
            pattern: pattern.to_owned(),
            on_key,
            on_final,
        });
        let asked = self
            .router
            .upgrade()
            .map_or(0, |router| router.ask_routers_current_tokens(id, pattern));
        if asked == 0 {
            let _ = self.commands.send(Command::TokensGetEnd(id));
        }
    }

    /// An id for a tokens get, from the face's interest ids: known before the get is asked, so a
    /// cancel recorded first can name it.
    pub fn tokens_get_id(&self) -> u64 {
        self.next_subscriber.fetch_add(1, Ordering::Relaxed)
    }

    /// End the tokens get `id` now, with what it was told: its token was cancelled. An end the
    /// router tells later finds no get and does nothing.
    pub fn end_tokens_get(&self, id: u64) {
        let _ = self.commands.send(Command::TokensGetEnd(id));
    }

    /// End the subscription `id`. The handler is not called again once this has returned to a
    /// caller that waits on the face (a later [`Self::alive`] does).
    ///
    /// The router is told first: it tells the face nothing for the interest from then on, so what
    /// it told before is ahead of the subscriber's end on the face's queue.
    pub fn unsubscribe(&self, id: u64) {
        if let Some(router) = self.router.upgrade() {
            router.forget_local_tokens(id);
        }
        let _ = self.commands.send(Command::Unsubscribe(id));
    }

    /// The program declared its token `id` on `keyexpr`.
    pub(super) fn own_up(&self, id: u64, keyexpr: &str) {
        let _ = self.commands.send(Command::OwnUp {
            id,
            keyexpr: keyexpr.to_owned(),
        });
    }

    /// The program retracted its token `id`.
    pub(super) fn own_down(&self, id: u64) {
        let _ = self.commands.send(Command::OwnDown(id));
    }

    /// The keys of the tokens alive that `pattern` meets, those of the program among them. It
    /// waits for the face's thread, so it reads what the face has been told up to now.
    pub fn alive(&self, pattern: &str) -> Vec<String> {
        let (answer, answered) = mpsc::channel();
        let asked = self.commands.send(Command::Alive {
            pattern: pattern.to_owned(),
            answer,
        });
        if asked.is_err() {
            return Vec::new();
        }
        answered.recv().unwrap_or_default()
    }

    /// Watch whether anything of `plane` matches `key` among the declarations `origin` admits:
    /// `handler` is called with `true` at once if it does, and with the new verdict each time it
    /// moves, on the face's thread. The router must have been told to tell the face of its
    /// writes ([`RouterForwarder::watch_matching`](wz_runtime_tokio::router_forward::RouterForwarder::watch_matching)) before this is called. The id answered ends
    /// the watch ([`Self::unwatch`]).
    pub(super) fn watch(
        &self,
        plane: MatchPlane,
        key: &str,
        origin: Locality,
        handler: MatchHandler,
    ) -> u64 {
        let id = self.next_subscriber.fetch_add(1, Ordering::Relaxed);
        let (begun, started) = mpsc::channel();
        let _ = self.commands.send(Command::Watch {
            id,
            plane,
            key: key.to_owned(),
            origin,
            handler,
            begun,
        });
        // A watch that begins on what already matches has told its handler so by the time it
        // is answered, as the declaration of a listener does for a session.
        let _ = started.recv();
        id
    }

    /// End the watch `id`: with `wait`, return once the face's thread has let its handler go,
    /// which it does after any call of it running there has returned. A face gone has let every
    /// handler go, and answers nothing.
    pub(super) fn unwatch(&self, id: u64, wait: bool) {
        if !wait {
            let _ = self.commands.send(Command::Unwatch { id, gone: None });
            return;
        }
        let (gone, let_go) = mpsc::channel();
        if self
            .commands
            .send(Command::Unwatch {
                id,
                gone: Some(gone),
            })
            .is_ok()
        {
            let _ = let_go.recv();
        }
    }

    /// Hold a query under the request id `rid`, to be handed the replies the router tells the
    /// face for it and told their end. Called before the router is asked, so that no reply finds
    /// the query missing: the face's thread reads its commands in the order they were sent.
    pub(super) fn hold_query(&self, hold: QueryHold) {
        let QueryHold {
            rid,
            keyexpr,
            accept,
            timeout_ms,
            consolidation,
            told,
            ingress,
            on_reply,
            mut on_final,
        } = hold;
        // The hook is held from here to the end of the query, and is in place before the router
        // is asked, so that no reply is handed over without it.
        let on_final: FinalHandler = match ingress {
            Some(ingress) => {
                self.ingresses
                    .lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner())
                    .insert(rid, ingress);
                let ingresses = std::sync::Arc::clone(&self.ingresses);
                Box::new(move || {
                    ingresses
                        .lock()
                        .unwrap_or_else(|poisoned| poisoned.into_inner())
                        .remove(&rid);
                    on_final();
                })
            }
            None => on_final,
        };
        let _ = self.commands.send(Command::Get {
            rid,
            keyexpr,
            accept,
            timeout_ms,
            asked_at: std::time::Instant::now(),
            consolidation,
            told,
            on_reply,
            on_final,
        });
    }

    /// End the query held under the request id `rid` now. A query that has already ended is not
    /// found, and nothing happens.
    pub(super) fn cancel_query(&self, rid: wz_session_core::wire_id::RequestId) {
        let _ = self.commands.send(Command::CancelQuery(rid));
    }

    /// Stop the face's thread and wait for it.
    pub(super) fn stop(&self) {
        let _ = self.commands.send(Command::Stop);
        let handle = self
            .thread
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .take();
        if let Some(handle) = handle {
            let _ = handle.join();
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex as StdMutex};

    use super::*;
    use wz_session_core::policy::HeldRepliesAtDeadline;

    /// What a face of a test holds its queries' replies by: `at_deadline`, and the build's own tie.
    fn rules(at_deadline: HeldRepliesAtDeadline) -> HoldRules {
        HoldRules {
            at_deadline,
            tie: <wz_session_core::policy::ConsolidationTie as wz_session_core::policy_binding::PolicyValue>::DEFAULT,
        }
    }

    fn recorder() -> (LivelinessHandler, Arc<StdMutex<Vec<String>>>) {
        let seen = Arc::new(StdMutex::new(Vec::new()));
        let written = seen.clone();
        (
            Box::new(move |sample: LivelinessSample<'_>| {
                written
                    .lock()
                    .unwrap()
                    .push(format!("{:?} {}", sample.kind, sample.keyexpr));
            }),
            seen,
        )
    }

    #[test]
    fn a_key_is_retracted_under_the_id_it_was_told_under_whichever_token_goes_last() {
        let (face, sink) = LocalLiveliness::start(
            WeakRouterForwarder::default(),
            rules(HeldRepliesAtDeadline::Deliver),
        )
        .expect("a thread");
        let told = Arc::new(StdMutex::new(Vec::new()));
        let written = told.clone();
        let handler: LivelinessHandler = Box::new(move |sample: LivelinessSample<'_>| {
            written.lock().unwrap().push(format!(
                "{:?} {} {}",
                sample.kind, sample.keyexpr, sample.token_id
            ));
        });
        face.subscribe("k", false, handler);
        up(&face, &sink, 5, "k");
        up(&face, &sink, 6, "k");
        // The key was told under the id it came alive under, and so is its retraction, though
        // the token that goes last is the other one.
        sink(down(5));
        sink(down(6));
        settle(&face);
        assert_eq!(*told.lock().unwrap(), ["Put k 5", "Delete k 5"]);
        face.stop();
    }

    /// The hook of a query runs on the thread that hands the reply over, ahead of the face's
    /// thread reading it, and goes with the query's end: a reply the router tells afterwards is
    /// not passed through it.
    #[test]
    fn a_reply_is_completed_on_the_thread_that_hands_it_over_until_the_query_ends() {
        let (face, sink) = LocalLiveliness::start(
            WeakRouterForwarder::default(),
            rules(HeldRepliesAtDeadline::Deliver),
        )
        .expect("a thread");
        let log = Arc::new(StdMutex::new(Vec::<String>::new()));
        let caller = std::thread::current().id();
        let hooked = log.clone();
        let ingress: ReplyIngress = Arc::new(move |_response| {
            hooked.lock().unwrap().push(format!(
                "hook on the caller: {}",
                std::thread::current().id() == caller
            ));
        });
        let replied = log.clone();
        let finished = log.clone();
        face.hold_query(QueryHold {
            rid: 7,
            keyexpr: "demo/q".to_owned(),
            accept: ReplyKeyExpr::MatchingQuery,
            timeout_ms: 0,
            // Each reply handed over as it comes, so the hook's order is read reply by reply.
            consolidation: wz_session_core::query_mode::ConsolidationMode::None,
            told: wz_session_core::reply_sink::DeadlineTold::Reply,
            ingress: Some(ingress),
            on_reply: Box::new(move |_view| replied.lock().unwrap().push("reply".to_owned())),
            on_final: Box::new(move || finished.lock().unwrap().push("final".to_owned())),
        });
        let response = wz_session_core::response_build::build_response_reply(
            7,
            wz_session_core::wire_key::WireKey::literal("demo/q").expect("a literal key"),
            b"hi",
        )
        .expect("build a response");
        sink(LocalFaceEvent::Reply(Box::new(response.clone())));
        sink(LocalFaceEvent::ReplyFinal { request_id: 7 });
        settle(&face);
        sink(LocalFaceEvent::Reply(Box::new(response)));
        settle(&face);
        assert_eq!(
            *log.lock().unwrap(),
            ["hook on the caller: true", "reply", "final"]
        );
        face.stop();
    }

    /// A query whose deadline passes while the face's thread is held up is told its own timeout,
    /// counted from when it was asked, ahead of what the router queued behind it: the router's
    /// timeout of the query (an Err with no encoding of its own) and its end. Turned red by a
    /// deadline counted from when the thread read the query, or by a queue read before the
    /// deadline is swept.
    #[test]
    fn a_query_past_its_deadline_is_told_its_own_timeout_before_what_the_router_queued() {
        let (face, sink) = LocalLiveliness::start(
            WeakRouterForwarder::default(),
            rules(HeldRepliesAtDeadline::Deliver),
        )
        .expect("a thread");
        let (release, waiting) = std::sync::mpsc::channel::<()>();
        let waiting = StdMutex::new(waiting);
        let held: LivelinessHandler = Box::new(move |_sample: LivelinessSample<'_>| {
            let _ = waiting.lock().unwrap().recv();
        });
        face.subscribe("busy", false, held);
        // The face's thread now waits in the subscriber until it is released.
        up(&face, &sink, 1, "busy");
        let log = Arc::new(StdMutex::new(Vec::<String>::new()));
        let (replied, finished) = (log.clone(), log.clone());
        face.hold_query(QueryHold {
            rid: 9,
            keyexpr: "demo/q".to_owned(),
            accept: ReplyKeyExpr::MatchingQuery,
            timeout_ms: 10,
            consolidation: wz_session_core::query_mode::ConsolidationMode::None,
            told: wz_session_core::reply_sink::DeadlineTold::Reply,
            ingress: None,
            on_reply: Box::new(move |view| {
                replied.lock().unwrap().push(format!(
                    "{:?} {:?}",
                    view.kind,
                    view.encoding.map(|(id, _)| id)
                ));
            }),
            on_final: Box::new(move || finished.lock().unwrap().push("final".to_owned())),
        });
        std::thread::sleep(std::time::Duration::from_millis(50));
        let reaped = wz_session_core::response_build::build_response_err_empty(9, b"Timeout")
            .expect("build an Err");
        sink(LocalFaceEvent::Reply(Box::new(reaped)));
        sink(LocalFaceEvent::ReplyFinal { request_id: 9 });
        release.send(()).expect("the subscriber waits");
        settle(&face);
        assert_eq!(*log.lock().unwrap(), ["Err Some(2)", "final"]);
        face.stop();
    }

    /// What a query that asked for the latest reply of each key is told when its deadline passes
    /// with a reply held, on a face started with `at_deadline`.
    fn told_at_the_deadline_of_a_latest_query(at_deadline: HeldRepliesAtDeadline) -> Vec<String> {
        let (face, sink) =
            LocalLiveliness::start(WeakRouterForwarder::default(), rules(at_deadline))
                .expect("a thread");
        let log = Arc::new(StdMutex::new(Vec::<String>::new()));
        let (replied, finished) = (log.clone(), log.clone());
        face.hold_query(QueryHold {
            rid: 11,
            keyexpr: "demo/q".to_owned(),
            accept: ReplyKeyExpr::MatchingQuery,
            timeout_ms: 200,
            consolidation: wz_session_core::query_mode::ConsolidationMode::Latest,
            told: wz_session_core::reply_sink::DeadlineTold::Reply,
            ingress: None,
            on_reply: Box::new(move |view| {
                replied.lock().unwrap().push(format!("{:?}", view.kind))
            }),
            on_final: Box::new(move || finished.lock().unwrap().push("final".to_owned())),
        });
        let response = wz_session_core::response_build::build_response_reply(
            11,
            wz_session_core::wire_key::WireKey::literal("demo/q").expect("a literal key"),
            b"held",
        )
        .expect("build a response");
        sink(LocalFaceEvent::Reply(Box::new(response)));
        std::thread::sleep(std::time::Duration::from_millis(600));
        settle(&face);
        let told = log.lock().unwrap().clone();
        face.stop();
        told
    }

    /// The face's queries end by the node's `held-replies-at-deadline` policy, the value it was
    /// started with, as the build can hold it: `deliver` hands the held reply ahead of the
    /// timeout, `discard` lets it go unread. The default build holds `discard` alone; the leg
    /// that allows `deliver` runs both. Red on a face that builds its queries' sinks over the
    /// build's value.
    #[test]
    fn a_latest_query_hands_what_it_held_at_its_deadline_as_the_nodes_policy_says() {
        for at_deadline in [
            HeldRepliesAtDeadline::Deliver,
            HeldRepliesAtDeadline::Discard,
        ] {
            let told: &[&str] = match wz_session_core::policy_binding::in_build(at_deadline) {
                HeldRepliesAtDeadline::Deliver => &["Put", "Err", "final"],
                HeldRepliesAtDeadline::Discard => &["Err", "final"],
            };
            assert_eq!(
                told_at_the_deadline_of_a_latest_query(at_deadline),
                told,
                "{at_deadline:?}"
            );
        }
    }

    /// Wait for the face's thread to have read what it was sent so far.
    fn settle(face: &LocalLiveliness) {
        let _ = face.alive("**");
    }

    /// The router tells the face that the token it numbered `id` is gone.
    fn down(id: u64) -> LocalFaceEvent {
        LocalFaceEvent::TokenDown { id, keyexpr: None }
    }

    #[test]
    fn a_retraction_that_names_only_the_key_ends_every_token_of_the_others_on_it() {
        let (face, sink) = LocalLiveliness::start(
            WeakRouterForwarder::default(),
            rules(HeldRepliesAtDeadline::Deliver),
        )
        .expect("a thread");
        let (handler, seen) = recorder();
        face.subscribe("**", false, handler);
        up(&face, &sink, 1, "k");
        face.own_up(100, "k");
        // The router's one-shot form: id 0 and the key. The program's own token still holds it.
        sink(LocalFaceEvent::TokenDown {
            id: 0,
            keyexpr: Some("k".to_owned()),
        });
        assert_eq!(face.alive("**"), vec!["k".to_owned()]);
        face.own_down(100);
        assert!(face.alive("**").is_empty());
        assert_eq!(*seen.lock().unwrap(), ["Put k", "Delete k"]);
        face.stop();
    }

    /// The router tells the face that a token came alive. The face is passed to name whose sink
    /// it is.
    fn up(_face: &LocalLiveliness, sink: &LocalFaceSink, id: u64, keyexpr: &str) {
        sink(LocalFaceEvent::TokenUp {
            id,
            keyexpr: keyexpr.to_owned(),
            interest: None,
        });
    }

    /// The router answers the history of the interest `interest` with a token.
    fn answer(sink: &LocalFaceSink, interest: u64, id: u64, keyexpr: &str) {
        sink(LocalFaceEvent::TokenUp {
            id,
            keyexpr: keyexpr.to_owned(),
            interest: Some(interest),
        });
    }

    /// A recorder of a tokens get: the keys it is told, and whether it has ended.
    fn get_recorder() -> (
        KeyHandler,
        FinalHandler,
        Arc<StdMutex<Vec<String>>>,
        Arc<std::sync::atomic::AtomicBool>,
    ) {
        let keys = Arc::new(StdMutex::new(Vec::new()));
        let ended = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let (written, done) = (keys.clone(), ended.clone());
        (
            Box::new(move |key: &str| written.lock().unwrap().push(key.to_owned())),
            Box::new(move || done.store(true, std::sync::atomic::Ordering::SeqCst)),
            keys,
            ended,
        )
    }

    /// A tokens get is told the keys the face knows first, then a router's answers under its id,
    /// each key once, and ends at that router's end of them; an answer is the get's alone and not
    /// a token of the face. Turned red by a get that read the face's own tables only, which is
    /// how a peer node under a router missed every token beyond it (Z8 `three_node_combination`).
    #[test]
    fn a_tokens_get_is_told_what_the_face_knows_then_a_routers_answers_until_its_end() {
        let (face, sink) = LocalLiveliness::start(
            WeakRouterForwarder::default(),
            rules(HeldRepliesAtDeadline::Deliver),
        )
        .expect("a thread");
        face.own_up(7, "a/own");
        let (on_key, on_final, keys, ended) = get_recorder();
        let id = face.tokens_get_id();
        let _ = face.commands.send(Command::TokensGet {
            id,
            pattern: "a/**".to_owned(),
            on_key,
            on_final,
        });
        answer(&sink, id, 9, "a/far");
        answer(&sink, id, 10, "a/own");
        settle(&face);
        assert!(
            !ended.load(std::sync::atomic::Ordering::SeqCst),
            "not before the router's end"
        );
        sink(LocalFaceEvent::InterestFinal { interest: id });
        settle(&face);
        assert_eq!(*keys.lock().unwrap(), ["a/own", "a/far"], "each key once");
        assert!(ended.load(std::sync::atomic::Ordering::SeqCst));
        assert_eq!(
            face.alive("a/**"),
            ["a/own"],
            "an answer is not a token of the face"
        );
        face.stop();
    }

    /// A node that asks no router ends a tokens get at once, with what the face knows.
    #[test]
    fn a_tokens_get_of_a_node_that_asks_no_router_ends_with_what_the_face_knows() {
        let (face, _sink) = LocalLiveliness::start(
            WeakRouterForwarder::default(),
            rules(HeldRepliesAtDeadline::Deliver),
        )
        .expect("a thread");
        face.own_up(7, "a/own");
        let (on_key, on_final, keys, ended) = get_recorder();
        face.get_tokens(face.tokens_get_id(), "a/**", on_key, on_final);
        settle(&face);
        assert_eq!(*keys.lock().unwrap(), ["a/own"]);
        assert!(ended.load(std::sync::atomic::Ordering::SeqCst));
        face.stop();
    }

    #[test]
    fn a_key_is_told_when_its_first_token_comes_alive_and_its_last_goes() {
        let (face, sink) = LocalLiveliness::start(
            WeakRouterForwarder::default(),
            rules(HeldRepliesAtDeadline::Deliver),
        )
        .expect("a thread");
        let (handler, seen) = recorder();
        face.subscribe("a/**", false, handler);
        up(&face, &sink, 1, "a/b");
        up(&face, &sink, 2, "a/b");
        sink(down(1));
        // Not told: another token holds the key.
        settle(&face);
        assert_eq!(*seen.lock().unwrap(), ["Put a/b"]);
        sink(down(2));
        settle(&face);
        assert_eq!(*seen.lock().unwrap(), ["Put a/b", "Delete a/b"]);
        face.stop();
    }

    #[test]
    fn the_tokens_of_the_program_count_with_the_others_and_history_lists_them() {
        let (face, sink) = LocalLiveliness::start(
            WeakRouterForwarder::default(),
            rules(HeldRepliesAtDeadline::Deliver),
        )
        .expect("a thread");
        face.own_up(100, "k/own");
        let (handler, seen) = recorder();
        let asked = face.subscribe("k/*", true, handler);
        // The router answers the history of the others' tokens, to the subscriber that asked.
        answer(&sink, asked, 7, "k/remote");
        assert_eq!(face.alive("k/*"), vec!["k/own".to_owned()]);
        let mut told = seen.lock().unwrap().clone();
        told.sort();
        assert_eq!(told, ["Put k/own", "Put k/remote"]);
        face.own_down(100);
        settle(&face);
        assert_eq!(seen.lock().unwrap().last().unwrap(), "Delete k/own");
        face.stop();
    }

    #[test]
    fn a_key_the_program_and_the_router_both_hold_is_told_once() {
        let (face, sink) = LocalLiveliness::start(
            WeakRouterForwarder::default(),
            rules(HeldRepliesAtDeadline::Deliver),
        )
        .expect("a thread");
        face.own_up(100, "k");
        let (handler, seen) = recorder();
        let asked = face.subscribe("k", true, handler);
        answer(&sink, asked, 7, "k");
        face.own_down(100);
        settle(&face);
        // The router's token still holds the key.
        assert_eq!(*seen.lock().unwrap(), ["Put k"]);
        sink(down(7));
        settle(&face);
        assert_eq!(*seen.lock().unwrap(), ["Put k", "Delete k"]);
        face.stop();
    }

    #[test]
    fn the_answer_to_an_interest_is_history_told_only_to_a_subscriber_that_asked_for_it() {
        let (face, sink) = LocalLiveliness::start(
            WeakRouterForwarder::default(),
            rules(HeldRepliesAtDeadline::Deliver),
        )
        .expect("a thread");
        let (without, seen_without) = recorder();
        let (with, seen_with) = recorder();
        let plain = face.subscribe("**", false, without);
        let asked = face.subscribe("**", true, with);
        // Each subscriber is its own interest, and the router answers each of them with what was
        // alive when it asked.
        answer(&sink, plain, 1, "x");
        answer(&sink, asked, 1, "x");
        up(&face, &sink, 2, "y");
        // Another token on a key that was alive when the subscribers asked does not bring it alive.
        up(&face, &sink, 3, "x");
        settle(&face);
        assert_eq!(*seen_without.lock().unwrap(), ["Put y"]);
        assert_eq!(*seen_with.lock().unwrap(), ["Put x", "Put y"]);
        face.stop();
    }

    #[test]
    fn an_answer_to_one_interest_is_not_the_answer_of_another() {
        let (face, sink) = LocalLiveliness::start(
            WeakRouterForwarder::default(),
            rules(HeldRepliesAtDeadline::Deliver),
        )
        .expect("a thread");
        let (first, seen_first) = recorder();
        let (second, seen_second) = recorder();
        let one = face.subscribe("**", true, first);
        face.subscribe("**", true, second);
        answer(&sink, one, 1, "x");
        settle(&face);
        assert_eq!(*seen_first.lock().unwrap(), ["Put x"]);
        assert!(seen_second.lock().unwrap().is_empty());
        face.stop();
    }

    #[test]
    fn a_key_alive_when_a_subscriber_asked_is_told_gone_to_it_whatever_its_history() {
        let (face, sink) = LocalLiveliness::start(
            WeakRouterForwarder::default(),
            rules(HeldRepliesAtDeadline::Deliver),
        )
        .expect("a thread");
        let (without, seen_without) = recorder();
        let (with, seen_with) = recorder();
        let plain = face.subscribe("**", false, without);
        let asked = face.subscribe("**", true, with);
        answer(&sink, plain, 1, "x");
        answer(&sink, asked, 1, "x");
        sink(down(1));
        settle(&face);
        assert_eq!(*seen_without.lock().unwrap(), ["Delete x"]);
        assert_eq!(*seen_with.lock().unwrap(), ["Put x", "Delete x"]);
        face.stop();
    }

    #[test]
    fn a_retraction_by_key_reaches_a_subscriber_that_never_counted_the_token() {
        let (face, sink) = LocalLiveliness::start(
            WeakRouterForwarder::default(),
            rules(HeldRepliesAtDeadline::Deliver),
        )
        .expect("a thread");
        let (handler, seen) = recorder();
        face.subscribe("**", false, handler);
        // Upstream tells a session that a token it was never declared is gone.
        sink(LocalFaceEvent::TokenDown {
            id: 0,
            keyexpr: Some("x".to_owned()),
        });
        settle(&face);
        assert_eq!(*seen.lock().unwrap(), ["Delete x"]);
        face.stop();
    }

    #[test]
    fn a_repeated_announcement_of_an_id_counts_once_and_a_retraction_of_a_stranger_does_nothing() {
        let (face, sink) = LocalLiveliness::start(
            WeakRouterForwarder::default(),
            rules(HeldRepliesAtDeadline::Deliver),
        )
        .expect("a thread");
        let (handler, seen) = recorder();
        face.subscribe("**", false, handler);
        up(&face, &sink, 1, "x");
        up(&face, &sink, 1, "x");
        sink(down(99));
        sink(down(1));
        settle(&face);
        assert_eq!(*seen.lock().unwrap(), ["Put x", "Delete x"]);
        face.stop();
    }

    #[test]
    fn an_unsubscribed_handler_is_not_called_again() {
        let (face, sink) = LocalLiveliness::start(
            WeakRouterForwarder::default(),
            rules(HeldRepliesAtDeadline::Deliver),
        )
        .expect("a thread");
        let (handler, seen) = recorder();
        let id = face.subscribe("**", false, handler);
        up(&face, &sink, 1, "x");
        face.unsubscribe(id);
        up(&face, &sink, 2, "y");
        settle(&face);
        assert_eq!(*seen.lock().unwrap(), ["Put x"]);
        face.stop();
    }

    #[test]
    fn a_retraction_told_to_a_face_with_no_subscriber_frees_the_id() {
        let (face, sink) = LocalLiveliness::start(
            WeakRouterForwarder::default(),
            rules(HeldRepliesAtDeadline::Deliver),
        )
        .expect("a thread");
        let (first, _seen_first) = recorder();
        let id = face.subscribe("**", false, first);
        up(&face, &sink, 1, "old");
        face.unsubscribe(id);
        // The binding outlives the subscriber, as the router's record of what it told the face
        // does, and the router's retraction by id is what ends it: only then may the id be a
        // later key's. Without the `remove` in the `TokenDown` arm the first binding would win
        // and the later key would never be told.
        sink(down(1));
        let (second, seen_second) = recorder();
        face.subscribe("**", false, second);
        up(&face, &sink, 1, "new");
        settle(&face);
        assert_eq!(*seen_second.lock().unwrap(), ["Put new"]);
        face.stop();
    }
}
