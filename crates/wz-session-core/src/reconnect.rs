// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A4 (session-reconnect) — re-dial + re-handshake support types.
//!
//! zenoh-pico `Z_FEATURE_AUTO_RECONNECT` parity. pico restores a session by
//! (a) keeping the `_z_session_t` alive while the transport is torn down and
//! re-opened (`_z_client_reopen_task_fn`, `src/net/session.c`), and (b)
//! replaying `_z_session_t._declaration_cache` — the list of declaration
//! network messages recorded at `_z_send_declare` time and pruned at
//! `_z_send_undeclare` time (`src/net/primitives.c:52-76`) — onto the fresh
//! transport so the peer's declaration tables are rebuilt.
//!
//! The wz mirror keeps the same two halves:
//!
//! - [`CachedDeclaration`] is the cache entry: the typed argument tuple of
//!   the `SessionLinkActions::send_declare_*` / `send_interest_*` emit that
//!   recorded it. pico caches the encoded `_z_network_message_t`; wz caches
//!   the *pre-encode* arguments and re-runs the same builder at replay time
//!   because the transport envelope (Frame SN) is minted per send by the
//!   `dispatch_network_message_at` chokepoint (R311jq) — replaying stored wire
//!   bytes would replay a stale SN.
//! - the link is replaced by a placement: the bundle's transmit half keeps a
//!   place (`crate::link::SessionRuntime::LinkPlace`) that every send resolves,
//!   so a supervisor that re-dials retires the dead link, places the new one
//!   and reports it (`SessionLinkActions::vacate_link`, `link_placed`), and the
//!   bundle and every `Session` / handle clone over it send by the new link —
//!   the wz mirror of pico replacing `_z_transport_t` under the session
//!   transport mutex while `_z_session_t` survives.

use alloc::string::String;

use crate::locator::{AnyLocator, ParsedLocator, Proto};
use crate::send_declare_error::SendDeclareError;
use crate::send_wire_error::SendWireError;

/// The subset of [`AnyLocator`] a reconnect supervisor can re-dial: the
/// IP-family, connection-oriented endpoints. zenoh-pico's
/// `Z_FEATURE_AUTO_RECONNECT` is a client re-open path for the
/// connection-oriented transports (`_z_client_reopen_task_fn` re-runs
/// `_z_open` against the retained config — tcp/udp/tls/ws); a `serial/...`
/// endpoint is a point-to-point tty with no reopen-task model, so it is NOT a
/// reconnect target (R311nv).
///
/// R311pw — encoding the reconnectable set as its own type makes "a serial
/// endpoint cannot be reconnect-supervised" unrepresentable by construction
/// rather than a runtime guard: the supervisor's retained-locator field IS
/// this type, so a `serial/...` endpoint can never reach the re-dial loop —
/// the [`TryFrom<AnyLocator>`] gate rejects it at the boundary
/// ([`NotReconnectable`]) where the dial input is first classified.
///
/// Both arms re-dial through the same [`AnyLocator`] seam
/// ([`From<ReconnectLocator>`] → `dial_locator`), so a re-dial re-resolves a
/// [`Named`](Self::Named) host EVERY attempt (DNS failover — the reason to
/// configure a name rather than a fixed IP) and re-connects a numeric
/// [`Ip`](Self::Ip) address. The [`Named`](Self::Named) arm is what closes the
/// R311ps dial/reconnect asymmetry: the dial seam classified a hostname into
/// [`AnyLocator::Named`] but the reconnect supervisor only held a numeric
/// [`ParsedLocator`], so a hostname `--connect` could be dialed once yet never
/// reconnect-supervised.
///
/// `dial_locator`: the runtime dial seam (`wz-runtime-tokio::session_open`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ReconnectLocator {
    /// A numeric IP endpoint (`tcp/1.2.3.4:7447`) — see [`AnyLocator::Ip`].
    /// Re-dialed to the same address every attempt.
    Ip(ParsedLocator),
    /// A DNS-named IP-family endpoint (`tcp/example.org:7447`) — see
    /// [`AnyLocator::Named`]. RE-RESOLVED on every re-dial, so a reconnect
    /// follows the host's current address (the dial seam wires the `tcp` name
    /// dial via the std resolver; other protos surface `Unsupported` there).
    Named {
        proto: Proto,
        host: String,
        port: u16,
        /// R2590 — the socket options (`iface`, `bind`, `dscp`), preserved across
        /// re-dials so a reconnect-supervised named dial keeps applying the same
        /// ones. Mirrors [`AnyLocator::Named::socket`]; R311y236 carried `iface`
        /// alone.
        socket: Option<alloc::boxed::Box<crate::locator::LinkSocketOptions>>,
        /// R2496 — the per-endpoint retry overrides, preserved across the
        /// narrowing for the reason the socket options are: a reconnect that dropped them
        /// would silently fall back to the global cadence on exactly the peers
        /// an operator tuned by hand. Boxed-when-present, exactly as
        /// [`AnyLocator`] carries it — this narrowing moves the field through
        /// unchanged, so it inherits the size reason with it.
        retry: Option<alloc::boxed::Box<crate::locator::LocatorRetry>>,
        /// R2599 — the TLS material, preserved across the narrowing for the
        /// reason the retry overrides are, and with a sharper failure: a
        /// reconnect that dropped it would re-dial a `quic/...` or `tls/...`
        /// endpoint with no certificate material at all, so the FIRST dial
        /// would succeed and every later one would be refused as cert-absent.
        tls: Option<alloc::boxed::Box<crate::locator::LinkTlsMaterial>>,
        /// R2944 — the endpoint's QoS metadata, preserved across the narrowing
        /// for the reason the TLS material is: a reconnect that dropped it
        /// would re-establish the link with a band and class nobody declared.
        qos: Option<alloc::boxed::Box<crate::locator::LocatorQosMetadata>>,
        /// The endpoint's QUIC stream keys, preserved across the narrowing so a
        /// re-dial offers the protocols the first dial did.
        quic_streams: crate::locator::QuicStreams,
    },
}

/// Why an [`AnyLocator`] is not a reconnect target — the rejection of
/// [`ReconnectLocator::try_from`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NotReconnectable {
    /// A `serial/...` endpoint: a point-to-point tty with no reopen-task
    /// model (pico parity — `Z_FEATURE_AUTO_RECONNECT` is IP-family only).
    Serial,
    /// A `unixsock-stream/...` endpoint (R311xi): a unix-domain socket is
    /// connection-oriented (re-dialable in principle), but it is NOT in the
    /// IP-family reconnect set this supervisor models — pico's
    /// `Z_FEATURE_AUTO_RECONNECT` reopen-task covers tcp/udp/tls/ws (pico has
    /// no unixsock transport at all), and a local-IPC reconnect needs a
    /// path-bearing [`ReconnectLocator`] arm + supervisor re-dial wiring that
    /// no caller needs yet. Rejected here at the boundary like serial, so the
    /// supervisor's retained-locator type stays IP-family by construction; the
    /// path arm is a clean extension point if local-IPC reconnect is wanted.
    Unixsock,
    /// A `vsock/...` endpoint (R311xj): an AF_VSOCK `(cid, port)` link is
    /// connection-oriented but non-IP, so — like unixsock — it is outside the
    /// IP-family reconnect set this supervisor models (pico's
    /// `Z_FEATURE_AUTO_RECONNECT` is tcp/udp/tls/ws; pico has no vsock). A
    /// cid-bearing [`ReconnectLocator`] arm is a clean extension point if
    /// VM-host reconnect is ever wanted.
    Vsock,
    /// A `unixpipe/...` endpoint (R311y10): a same-host named-FIFO-pair link is
    /// non-IP, so — like unixsock/vsock — it is outside the IP-family reconnect
    /// set this supervisor models (pico's `Z_FEATURE_AUTO_RECONNECT` is
    /// tcp/udp/tls/ws; pico has no unixpipe). A path-bearing [`ReconnectLocator`]
    /// arm is a clean extension point if local-IPC reconnect is ever wanted.
    Unixpipe,
}

impl From<ReconnectLocator> for AnyLocator {
    /// Widen back to the dial seam's input — infallible: every
    /// [`ReconnectLocator`] arm is an [`AnyLocator`] arm.
    fn from(locator: ReconnectLocator) -> Self {
        match locator {
            ReconnectLocator::Ip(ip) => AnyLocator::Ip(ip),
            ReconnectLocator::Named {
                proto,
                host,
                port,
                socket,
                retry,
                tls,
                qos,
                quic_streams,
            } => AnyLocator::Named {
                proto,
                host,
                port,
                socket,
                retry,
                tls,
                qos,
                quic_streams,
            },
        }
    }
}

impl TryFrom<AnyLocator> for ReconnectLocator {
    type Error = NotReconnectable;

    /// Narrow a parsed locator to the reconnectable subset — the boundary
    /// where a non-reconnectable transport (serial) is rejected, so the
    /// supervisor never has to.
    fn try_from(locator: AnyLocator) -> Result<Self, Self::Error> {
        match locator {
            AnyLocator::Ip(ip) => Ok(ReconnectLocator::Ip(ip)),
            AnyLocator::Named {
                proto,
                host,
                port,
                socket,
                retry,
                tls,
                qos,
                quic_streams,
            } => Ok(ReconnectLocator::Named {
                proto,
                host,
                port,
                socket,
                retry,
                tls,
                qos,
                quic_streams,
            }),
            AnyLocator::Serial(_) => Err(NotReconnectable::Serial),
            // R311xi — unix-domain socket: non-IP, not in the reconnect set
            // (see [`NotReconnectable::Unixsock`]). Rejected at the boundary
            // like serial.
            AnyLocator::Unixsock(_) => Err(NotReconnectable::Unixsock),
            // R311xj — vsock: non-IP (cid:port), not in the reconnect set
            // (see [`NotReconnectable::Vsock`]). Rejected like unixsock/serial.
            AnyLocator::Vsock(_) => Err(NotReconnectable::Vsock),
            // R311y10 — unixpipe: non-IP same-host FIFO pair, not in the
            // reconnect set (see [`NotReconnectable::Unixpipe`]). Rejected like
            // unixsock/vsock.
            AnyLocator::Unixpipe(_) => Err(NotReconnectable::Unixpipe),
        }
    }
}

/// One recorded declaration emit, replayable onto a fresh transport.
///
/// pico `_z_session_t._declaration_cache` entry mirror. Variants cover
/// exactly the emit paths pico routes through its caching `_z_send_declare`
/// helper: the four `Declare(Decl*)` kinds, plus the two liveliness
/// `Interest` forms (`net/liveliness.c:209` subscriber, `:355` get — both
/// cached; the get entry is never pruned in pico either, its post-reconnect
/// replay is a harmless re-snapshot whose replies find no pending query).
///
/// Interest-response declarations (`Declare(DeclToken)` answers to a peer
/// interest, routed through `send_declare(DeclareOwned)`) are NOT cached —
/// pico's responder side rebuilds them from its live token registry per
/// inbound interest, and so does wz.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CachedDeclaration {
    /// `send_declare_keyexpr(mapping_id, suffix)` — pruned by
    /// `send_undeclare_kexpr(mapping_id)`.
    Keyexpr {
        mapping_id: crate::wire_id::ExprId,
        suffix: String,
    },
    /// `send_declare_subscriber(..)` — pruned by
    /// `send_undeclare_subscriber(subscriber_id)`.
    Subscriber {
        subscriber_id: u64,
        mapping_id: crate::wire_id::ExprId,
        suffix: Option<String>,
    },
    /// `send_declare_queryable(..)` — pruned by
    /// `send_undeclare_queryable(queryable_id)`. `complete` preserves the
    /// BestMatching producer signal across a reconnect-replay (R311up), so a
    /// complete queryable does not silently re-declare as incomplete.
    Queryable {
        queryable_id: u64,
        mapping_id: crate::wire_id::ExprId,
        suffix: Option<String>,
        complete: bool,
    },
    /// `send_declare_token(..)` — pruned by
    /// `send_undeclare_token(token_id)`.
    Token {
        token_id: u64,
        mapping_id: crate::wire_id::ExprId,
        suffix: Option<String>,
    },
    /// `send_interest_liveliness_subscriber(..)` — pruned by
    /// `send_interest_final(interest_id)` (pico's interest prune filter
    /// matches any `_Z_N_INTEREST` cache entry by id).
    LivelinessSubscriberInterest {
        interest_id: u64,
        history: bool,
        mapping_id: crate::wire_id::ExprId,
        suffix: Option<String>,
    },
    /// `send_interest_liveliness_get(..)` — one-shot CURRENT snapshot
    /// interest. Cached for pico parity (`net/liveliness.c:355` routes it
    /// through the caching `_z_send_declare`); prunable by
    /// `send_interest_final(interest_id)` like the subscriber form.
    LivelinessGetInterest {
        interest_id: u64,
        mapping_id: crate::wire_id::ExprId,
        suffix: Option<String>,
    },
    /// R311y771 — `send_interest_subscribers` / `send_interest_queryables`:
    /// an Interest asking the peer for its SUBSCRIBER and/or QUERYABLE
    /// declarations. Pruned by `send_interest_final(interest_id)` like the
    /// two liveliness forms.
    ///
    /// Replayed for the same reason the liveliness subscriber Interest is,
    /// and it is not optional here: a zenoh router keeps its
    /// `remote_interests` per FACE (`hat/router/pubsub.rs:120-125` reads
    /// `face_hat!(dst_face).remote_interests`), so a reconnect gives us a
    /// NEW face with an empty interest set. Without the replay, every
    /// matching listener that survived the reconnect would keep firing off a
    /// registry the peer has silently stopped feeding.
    ///
    /// `kinds` is the TYPED
    /// [`InterestKinds`](crate::interest_build::InterestKinds), not a raw
    /// `u8`: a `u8` field
    /// here could hold `0` (an Interest asking for nothing) or a stray
    /// `R`/`N`/`M`/`A` bit, neither of which the builder can produce, and the
    /// replay would then emit a message no live declare path could. That is
    /// the second-id-space shape — the cache is a REPLAY of what was sent,
    /// so it must not be able to say more than the send could. `reconnect`
    /// is gated on `alloc` + `session-unicast` and `interest_build` only on
    /// `alloc`, so the type is always in scope here.
    MatchingInterest {
        interest_id: u64,
        kinds: crate::interest_build::InterestKinds,
        current: bool,
        future: bool,
        /// R2962 — whether the send asked the peer to answer aggregated. In
        /// the cache because the replay must put the SAME byte on the wire:
        /// a replay that dropped it would re-ask as a different client.
        aggregate: bool,
        mapping_id: crate::wire_id::ExprId,
        suffix: Option<String>,
    },
}

impl CachedDeclaration {
    /// The interest id of an `Interest`-plane entry, `None` for the
    /// `Declare`-plane kinds. The `send_interest_final` prune filter —
    /// pico matches any cached `_Z_N_INTEREST` by `_id` regardless of
    /// which emit recorded it.
    pub fn interest_id(&self) -> Option<u64> {
        match self {
            Self::LivelinessSubscriberInterest { interest_id, .. }
            | Self::LivelinessGetInterest { interest_id, .. }
            | Self::MatchingInterest { interest_id, .. } => Some(*interest_id),
            _ => None,
        }
    }
}

/// Typed reject from
/// [`SessionLinkActions::replay_declarations`](crate::session_actions::SessionLinkActions::replay_declarations).
///
/// A replay re-runs builders whose arguments already passed the outbound
/// gates at original declare time, so the wrapped variants are
/// invariant-breach signals (a builder that accepted the arguments once
/// rejecting them on identical re-input), surfaced typed instead of
/// panicking per the fail-fast contract.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ReplayDeclarationsError {
    /// A `Declare`-plane builder (`build_declare_*`) rejected a cached
    /// entry's arguments at replay time.
    Declare(SendDeclareError),
    /// An `Interest`-plane builder (`build_interest_*`) rejected a cached
    /// entry's arguments at replay time.
    Interest(SendWireError),
    /// R311g1 signature-stability — the `session-reconnect` Cargo feature
    /// is OFF in this build, so no declaration cache exists to replay.
    FeatureDisabled,
}

impl ReplayDeclarationsError {
    /// Whether the replay was refused because the transport did not take the declaration now
    /// (`TransportUnavailable`, or an Interest its link did not take within its deadline,
    /// `Expired`): what a paced replay may try again
    /// ([`crate::replay_pacing::ReplayPacing::after_refusal`]). A builder's rejection would be the
    /// same on every try, and is not.
    pub const fn is_transport_refusal(&self) -> bool {
        matches!(
            self,
            Self::Declare(SendDeclareError::TransportUnavailable)
                | Self::Interest(SendWireError::TransportUnavailable | SendWireError::Expired)
        )
    }
}

impl core::fmt::Display for ReplayDeclarationsError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::Declare(e) => write!(f, "replay_declarations: declare builder reject: {e}"),
            Self::Interest(e) => write!(f, "replay_declarations: interest builder reject: {e}"),
            Self::FeatureDisabled => f.write_str(
                "replay_declarations: session-reconnect Cargo feature is OFF \
                 in this build; no declaration cache exists (signature-stability \
                 contract — caller observes build-time choice as runtime reject)",
            ),
        }
    }
}

impl core::error::Error for ReplayDeclarationsError {}

/// What the caller of a live retraction does about the peer, as
/// [`DeclarationCache::retract_owing`] decides it.
#[derive(Debug, Clone, PartialEq, Eq)]
#[must_use = "the caller sends the retraction when this says so, and not otherwise"]
pub enum Retraction {
    /// A running replay had not told the peer of the entry: nothing is sent.
    Silent,
    /// No entry is cached for it: the caller sends the retraction it was asked to send, and
    /// nothing of it is kept.
    Unrecorded,
    /// The retraction of this entry is owed, and its send is the caller's now; the caller says
    /// what the send came to ([`DeclarationCache::retraction_sent`]).
    Send(CachedDeclaration),
    /// The retraction is owed behind one owed before it, or was owed already: it is sent in its
    /// turn ([`DeclarationCache::next_owed`]).
    Behind,
}

/// A retraction the peer is owed: the entry it retracts, whether it names the entry's key, and
/// whether a send of it is on its way.
#[derive(Debug, Clone, PartialEq, Eq)]
struct OwedRetraction {
    entry: CachedDeclaration,
    names_key: bool,
    sending: bool,
}

/// What one turn of a paced replay did ([`SessionLinkActions::replay_turn`]).
///
/// [`SessionLinkActions::replay_turn`]: crate::session_actions::SessionLinkActions::replay_turn
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ReplayTurn {
    /// How many declarations this turn told the peer.
    pub emitted: usize,
    /// Whether the peer now holds everything the cache held: no more turns are owed.
    pub finished: bool,
}

/// The declaration cache of a session and the replay that is walking it, if one is.
///
/// This is the heap runtime's host of [`crate::replay_cursor::ReplayCursor`]
/// (`declaration-sync-pacing`): the cache is the ordered sequence the cursor is a place in, and
/// every change to it that a live caller makes goes through [`Self::record`] or [`Self::retract`],
/// which ask the cursor what to do about the peer. They are kept together in one value so that the
/// entry and the cursor change under one lock and a declaration made between two turns of a replay
/// cannot be missed.
///
/// With no replay running (`replay` is `None`, which is always so when pacing is off) it is the
/// plain ordered list it was: [`Self::record`] answers
/// [`crate::replay_cursor::Insertion::EmitNow`] and [`Self::retract`] answers
/// [`crate::replay_cursor::Removal::Retract`], so the caller does what it did before the cursor
/// existed.
#[derive(Debug, Default)]
pub struct DeclarationCache {
    entries: alloc::vec::Vec<CachedDeclaration>,
    replay: Option<crate::replay_cursor::ReplayCursor>,
    /// The retractions the peer is owed, in the order their entries went: each entry the peer was
    /// told is kept here from its retraction until a send of the retraction was taken by the link,
    /// so a retraction its link had no room for is sent once it has room and is never lost.
    retractions: alloc::vec::Vec<OwedRetraction>,
    /// Counts every change to the set of declarations (a record, or a retraction that removed an
    /// entry), so a wait for the declarations to be stable can tell that one was made while it
    /// waited.
    generation: u64,
}

impl DeclarationCache {
    /// An empty cache with no replay running.
    pub const fn new() -> Self {
        Self {
            entries: alloc::vec::Vec::new(),
            replay: None,
            retractions: alloc::vec::Vec::new(),
            generation: 0,
        }
    }

    /// How many times the set of declarations has changed: it moves on every record and on every
    /// retraction that removes an entry, and never on a replay turn, which changes what the peer
    /// has been told and not what the node holds.
    pub fn generation(&self) -> u64 {
        self.generation
    }

    /// The recorded declarations in replay order.
    pub fn entries(&self) -> &[CachedDeclaration] {
        &self.entries
    }

    /// Whether a paced replay is walking the cache now.
    pub fn replaying(&self) -> bool {
        self.replay.is_some()
    }

    /// How many entries the running replay still owes the peer; zero when none runs.
    pub fn owed(&self) -> usize {
        self.replay.map_or(0, |cursor| cursor.owed())
    }

    /// Record a live declaration at the end of the cache and say what its caller does about the
    /// peer: [`crate::replay_cursor::Insertion::Owed`] while a replay is running (the replay
    /// reaches the entry, in order, after everything it depends on) and
    /// [`crate::replay_cursor::Insertion::EmitNow`] otherwise.
    pub fn record(&mut self, entry: CachedDeclaration) -> crate::replay_cursor::Insertion {
        let place = self.entries.len();
        self.entries.push(entry);
        // Read for change only, so a wrap after 2^64 changes would still read as one.
        self.generation = self.generation.wrapping_add(1);
        match &mut self.replay {
            Some(cursor) => {
                let insertion = cursor.inserted(place);
                self.settle();
                insertion
            }
            None => crate::replay_cursor::Insertion::EmitNow,
        }
    }

    /// Remove the FIRST entry `pred` matches, as pico's prune does (one undeclare retracts one
    /// declare, so a re-declared id keeps its later entries), and say what the caller does about the
    /// peer: [`crate::replay_cursor::Removal::Retract`] when the peer holds the entry,
    /// [`crate::replay_cursor::Removal::Silent`] when a running replay had not reached it. No entry
    /// matching is [`crate::replay_cursor::Removal::Retract`], as it always was: the
    /// caller sends the retraction it was asked to send.
    pub fn retract(
        &mut self,
        pred: impl Fn(&CachedDeclaration) -> bool,
    ) -> crate::replay_cursor::Removal {
        self.take(pred)
            .map_or(crate::replay_cursor::Removal::Retract, |(_, removal)| {
                removal
            })
    }

    /// [`Self::retract`] for a caller that sends the retraction: the entry the peer was told is
    /// kept as owed until the send of its retraction is taken
    /// ([`Self::retraction_sent`]), so a send its link has no room for leaves it owed. What the
    /// caller does is the answer: [`Retraction::Send`] when no retraction is owed before it, and
    /// [`Retraction::Behind`] when one is, or when `pred` names a retraction owed already, so the
    /// retractions reach the peer in the order their entries went. `names_key` is whether the
    /// retraction names the entry's key as well as its id, which a send of it later does too.
    pub fn retract_owing(
        &mut self,
        pred: impl Fn(&CachedDeclaration) -> bool,
        names_key: bool,
    ) -> Retraction {
        match self.take(&pred) {
            Some((_, crate::replay_cursor::Removal::Silent)) => Retraction::Silent,
            Some((entry, crate::replay_cursor::Removal::Retract)) => {
                let behind = !self.retractions.is_empty();
                self.retractions.push(OwedRetraction {
                    entry: entry.clone(),
                    names_key,
                    sending: !behind,
                });
                if behind {
                    Retraction::Behind
                } else {
                    Retraction::Send(entry)
                }
            }
            None if self.retractions.iter().any(|owed| pred(&owed.entry)) => Retraction::Behind,
            None => Retraction::Unrecorded,
        }
    }

    /// Whether a retraction is owed to the peer.
    pub fn owes_retractions(&self) -> bool {
        !self.retractions.is_empty()
    }

    /// The first retraction owed, with whether it names its key, now the caller's to send: `None`
    /// when none is owed, or when the first is being sent already, since a later one does not go
    /// ahead of it.
    pub fn next_owed(&mut self) -> Option<(CachedDeclaration, bool)> {
        let first = self.retractions.first_mut()?;
        if first.sending {
            return None;
        }
        first.sending = true;
        Some((first.entry.clone(), first.names_key))
    }

    /// The send of the retraction of `entry` ended: refused for want of room, it stays owed to the
    /// next send; otherwise, taken or refused for good, it is owed no more. A retraction the cache
    /// does not owe (one a new peer was given no account of) changes nothing.
    pub fn retraction_sent(&mut self, entry: &CachedDeclaration, refused_for_room: bool) {
        let sent = |owed: &OwedRetraction| owed.sending && owed.entry == *entry;
        if refused_for_room {
            if let Some(owed) = self.retractions.iter_mut().find(|owed| sent(owed)) {
                owed.sending = false;
            }
        } else if let Some(place) = self.retractions.iter().position(sent) {
            self.retractions.remove(place);
        }
    }

    /// Remove the first entry `pred` matches and say what it was and what the peer was told of it.
    fn take(
        &mut self,
        pred: impl Fn(&CachedDeclaration) -> bool,
    ) -> Option<(CachedDeclaration, crate::replay_cursor::Removal)> {
        let place = self.entries.iter().position(pred)?;
        let entry = self.entries.remove(place);
        self.generation = self.generation.wrapping_add(1);
        let removal = match &mut self.replay {
            Some(cursor) => {
                let removal = cursor.removed(place);
                self.settle();
                removal
            }
            None => crate::replay_cursor::Removal::Retract,
        };
        Some((entry, removal))
    }

    /// Start a paced replay from the beginning, discarding any replay already running (a session
    /// that closed or reconnected mid-replay has a peer that holds nothing, so it is owed no
    /// retraction either). An empty cache has nothing to replay and no replay is left running.
    pub fn begin_replay(&mut self) {
        self.retractions.clear();
        self.replay = Some(crate::replay_cursor::ReplayCursor::begin(
            self.entries.len(),
        ));
        self.settle();
    }

    /// Stop any replay: the session ended, and the next one begins its own, owing its peer no
    /// retraction.
    pub fn abandon_replay(&mut self) {
        self.retractions.clear();
        self.replay = None;
    }

    /// The places the next turn emits, at most `burst` of them, taken from the running replay; the
    /// cursor moves past them. Empty when no replay runs.
    pub fn turn(&mut self, burst: usize) -> core::ops::Range<usize> {
        match &mut self.replay {
            Some(cursor) => cursor.turn(burst),
            None => 0..0,
        }
    }

    /// The send of the entry at `place` was refused: the next turn starts there.
    pub fn refused(&mut self, place: usize) {
        if let Some(cursor) = &mut self.replay {
            cursor.refused(place);
        }
    }

    /// Drop the replay when it has told the peer everything, so a declaration made after that is
    /// emitted by its caller as before.
    pub fn settle(&mut self) {
        if self.replay.is_some_and(|cursor| cursor.finished()) {
            self.replay = None;
        }
    }
}

#[cfg(test)]
mod reconnect_locator_tests {
    use super::*;
    use crate::locator::{SerialEndpoint, SerialTarget, UnixsockEndpoint, VsockEndpoint};
    use core::net::SocketAddr;

    fn numeric() -> ParsedLocator {
        ParsedLocator {
            proto: Proto::Tcp,
            addr: "1.2.3.4:7447".parse::<SocketAddr>().unwrap(),
            socket: None,
            retry: None,
            tls: None,
            qos: None,
            quic_streams: crate::locator::QuicStreams::DEFAULT,
        }
    }

    /// Stream keys a round trip must carry: neither of them the default.
    fn declared_streams() -> crate::locator::QuicStreams {
        crate::locator::QuicStreams {
            multistream: crate::locator::QuicStreamChoice::Disabled,
            mixed_rel: crate::locator::QuicStreamChoice::Auto,
        }
    }

    /// R2944 — metadata a round trip must carry: a band and a class, as
    /// written.
    fn declared_qos() -> Option<alloc::boxed::Box<crate::locator::LocatorQosMetadata>> {
        Some(alloc::boxed::Box::new(crate::locator::LocatorQosMetadata {
            priorities: Some("1-4".into()),
            reliability: Some("1".into()),
        }))
    }

    #[test]
    fn ip_narrows_and_widens_round_trip() {
        // A numeric IP endpoint is reconnectable and survives the
        // AnyLocator -> ReconnectLocator -> AnyLocator round trip unchanged.
        let any = AnyLocator::Ip(numeric());
        let reconnectable = ReconnectLocator::try_from(any.clone()).expect("ip is reconnectable");
        assert_eq!(reconnectable, ReconnectLocator::Ip(numeric()));
        assert_eq!(AnyLocator::from(reconnectable), any);
    }

    #[test]
    fn named_narrows_and_widens_round_trip() {
        // R311pw — a DNS-named endpoint is reconnectable (the debt-B fix): it
        // narrows to ReconnectLocator::Named and widens back verbatim, so the
        // supervisor can re-dial (and re-resolve) it.
        // R2944 — with QoS metadata on it, so a narrowing that dropped the
        // endpoint's band and class would not round-trip.
        let any = AnyLocator::Named {
            proto: Proto::Tcp,
            host: "example.org".into(),
            port: 7447,
            socket: None,
            retry: None,
            tls: None,
            qos: declared_qos(),
            quic_streams: declared_streams(),
        };
        let reconnectable =
            ReconnectLocator::try_from(any.clone()).expect("named is reconnectable");
        assert_eq!(
            reconnectable,
            ReconnectLocator::Named {
                proto: Proto::Tcp,
                host: "example.org".into(),
                port: 7447,
                socket: None,
                retry: None,
                tls: None,
                qos: declared_qos(),
                quic_streams: declared_streams(),
            }
        );
        assert_eq!(AnyLocator::from(reconnectable), any);
    }

    #[test]
    fn serial_is_not_reconnectable() {
        // pico parity: serial is a point-to-point tty with no reopen-task
        // model, so it is rejected at the narrowing boundary — the supervisor
        // can never hold a serial endpoint (unrepresentable by construction).
        let any = AnyLocator::Serial(SerialEndpoint {
            target: SerialTarget::Device("/dev/ttyUSB0".into()),
            baudrate: 115200,
            options: Default::default(),
            qos: None,
        });
        assert_eq!(
            ReconnectLocator::try_from(any),
            Err(NotReconnectable::Serial)
        );
    }

    #[test]
    fn unixsock_is_not_reconnectable() {
        // R311xi — a unix-domain socket is non-IP, outside the IP-family
        // reconnect set, so it is rejected at the same narrowing boundary as
        // serial (the supervisor's retained-locator type stays IP-family by
        // construction; a path arm is a clean extension point).
        let any = AnyLocator::Unixsock(UnixsockEndpoint {
            path: "/tmp/zenoh.sock".into(),
            qos: None,
        });
        assert_eq!(
            ReconnectLocator::try_from(any),
            Err(NotReconnectable::Unixsock)
        );
    }

    #[test]
    fn vsock_is_not_reconnectable() {
        // R311xj — an AF_VSOCK link is non-IP, outside the IP-family reconnect
        // set, so it is rejected at the same narrowing boundary as
        // unixsock/serial.
        let any = AnyLocator::Vsock(VsockEndpoint {
            cid: 1,
            port: 17000,
            qos: None,
        });
        assert_eq!(
            ReconnectLocator::try_from(any),
            Err(NotReconnectable::Vsock)
        );
    }
}

#[cfg(test)]
mod declaration_cache_tests {
    use super::*;
    use crate::replay_cursor::{Insertion, Removal};
    use alloc::string::ToString;
    use alloc::vec::Vec;

    fn keyexpr(id: crate::wire_id::ExprId) -> CachedDeclaration {
        CachedDeclaration::Keyexpr {
            mapping_id: id,
            suffix: "k".to_string(),
        }
    }

    fn is_keyexpr(id: crate::wire_id::ExprId) -> impl Fn(&CachedDeclaration) -> bool {
        move |entry| matches!(entry, CachedDeclaration::Keyexpr { mapping_id, .. } if *mapping_id == id)
    }

    fn id_of(entry: &CachedDeclaration) -> crate::wire_id::ExprId {
        match entry {
            CachedDeclaration::Keyexpr { mapping_id, .. } => *mapping_id,
            other => unreachable!("only key expressions are cached here: {other:?}"),
        }
    }

    fn filled(count: crate::wire_id::ExprId) -> DeclarationCache {
        let mut cache = DeclarationCache::new();
        for id in 1..=count {
            assert_eq!(cache.record(keyexpr(id)), Insertion::EmitNow);
        }
        cache
    }

    #[test]
    fn with_no_replay_running_it_is_the_plain_list_it_was() {
        let mut cache = filled(3);
        assert!(!cache.replaying());
        assert_eq!(cache.entries().len(), 3);
        assert_eq!(cache.retract(is_keyexpr(2)), Removal::Retract);
        assert_eq!(cache.entries(), [keyexpr(1), keyexpr(3)]);
        assert_eq!(
            cache.retract(is_keyexpr(9)),
            Removal::Retract,
            "an entry that is not cached is still retracted, as before"
        );
    }

    /// A retraction the peer was told the entry of is kept, owed, until its send is taken: one
    /// refused for want of room stays owed and is handed out again, and none is handed out twice
    /// while a send of it is out. Turned red by a retraction dropped as it is made, one dropped by a
    /// refusal for room, or one handed to a second sender while the first has it.
    #[test]
    fn a_retraction_is_owed_until_a_send_of_it_is_taken() {
        let mut cache = filled(2);
        assert_eq!(
            cache.retract_owing(is_keyexpr(1), true),
            Retraction::Send(keyexpr(1))
        );
        assert_eq!(
            cache.entries(),
            [keyexpr(2)],
            "the entry left the declarations"
        );
        assert!(cache.owes_retractions(), "and is owed");
        assert_eq!(cache.next_owed(), None, "its send is out with its caller");
        cache.retraction_sent(&keyexpr(1), true);
        assert!(cache.owes_retractions(), "refused for room, it stays owed");
        assert_eq!(cache.next_owed(), Some((keyexpr(1), true)));
        assert_eq!(cache.next_owed(), None, "not handed out twice");
        cache.retraction_sent(&keyexpr(1), false);
        assert!(!cache.owes_retractions(), "taken, it is owed no more");
        assert_eq!(cache.next_owed(), None);
    }

    /// Retractions go in the order their entries went: one made while another is owed goes behind
    /// it, and one asked again while owed is behind and not owed twice. A key never cached is
    /// retracted by its caller and kept by none. CONTROL: the first retraction is the caller's to
    /// send. Turned red by a later retraction sent ahead of an earlier one, or one owed twice.
    #[test]
    fn a_retraction_made_while_one_is_owed_goes_behind_it() {
        let mut cache = filled(3);
        assert_eq!(
            cache.retract_owing(is_keyexpr(1), false),
            Retraction::Send(keyexpr(1)),
            "CONTROL: nothing owed before it"
        );
        cache.retraction_sent(&keyexpr(1), true);
        assert_eq!(cache.retract_owing(is_keyexpr(2), true), Retraction::Behind);
        assert_eq!(
            cache.retract_owing(is_keyexpr(1), false),
            Retraction::Behind
        );
        assert_eq!(
            cache.retract_owing(is_keyexpr(9), false),
            Retraction::Unrecorded
        );
        assert_eq!(cache.entries(), [keyexpr(3)]);
        assert_eq!(cache.next_owed(), Some((keyexpr(1), false)));
        cache.retraction_sent(&keyexpr(1), false);
        assert_eq!(cache.next_owed(), Some((keyexpr(2), true)));
        cache.retraction_sent(&keyexpr(2), false);
        assert!(!cache.owes_retractions(), "each was owed once");
    }

    /// A peer that holds nothing is owed no retraction: a replay begun, or a session closed, drops
    /// every retraction owed, and a send of one that ends after it changes nothing. A retraction of
    /// an entry a running replay had not told is silent and owed to none. Turned red by a new peer
    /// sent the retraction of an id it never held.
    #[test]
    fn a_peer_that_holds_nothing_is_owed_no_retraction() {
        let mut cache = filled(3);
        assert_eq!(
            cache.retract_owing(is_keyexpr(1), false),
            Retraction::Send(keyexpr(1))
        );
        cache.begin_replay();
        assert!(!cache.owes_retractions(), "a replay owes its peer none");
        cache.retraction_sent(&keyexpr(1), true);
        assert!(
            !cache.owes_retractions(),
            "and a send that ends after it owes none"
        );
        assert_eq!(cache.turn(1), 0..1);
        assert_eq!(
            cache.retract_owing(is_keyexpr(3), false),
            Retraction::Silent,
            "an entry the replay had not told"
        );
        assert!(!cache.owes_retractions());
        assert_eq!(
            cache.retract_owing(is_keyexpr(2), false),
            Retraction::Send(keyexpr(2))
        );
        cache.retraction_sent(&keyexpr(2), true);
        cache.abandon_replay();
        assert!(!cache.owes_retractions(), "a closed session owes none");
    }

    #[test]
    fn a_retraction_removes_only_the_first_match() {
        let mut cache = filled(1);
        assert_eq!(cache.record(keyexpr(1)), Insertion::EmitNow);
        assert_eq!(cache.retract(is_keyexpr(1)), Removal::Retract);
        assert_eq!(cache.entries(), [keyexpr(1)]);
    }

    #[test]
    fn a_declaration_made_during_a_replay_is_owed_and_comes_in_a_later_turn() {
        let mut cache = filled(3);
        cache.begin_replay();
        assert!(cache.replaying());
        assert_eq!(cache.turn(2), 0..2);
        assert_eq!(cache.record(keyexpr(4)), Insertion::Owed);
        assert_eq!(cache.owed(), 2);
        assert_eq!(
            cache.turn(5),
            2..4,
            "the new entry is replayed after what it depends on"
        );
        cache.settle();
        assert!(
            !cache.replaying(),
            "the replay is dropped once it has told everything"
        );
        assert_eq!(cache.record(keyexpr(5)), Insertion::EmitNow);
    }

    #[test]
    fn a_retraction_of_an_entry_not_yet_replayed_is_silent_and_the_entry_is_gone() {
        let mut cache = filled(4);
        cache.begin_replay();
        assert_eq!(cache.turn(2), 0..2);
        assert_eq!(cache.retract(is_keyexpr(4)), Removal::Silent);
        assert_eq!(cache.entries().len(), 3);
        assert_eq!(cache.turn(5), 2..3, "the removed entry is not replayed");
    }

    #[test]
    fn a_retraction_of_an_entry_already_replayed_is_sent() {
        let mut cache = filled(4);
        cache.begin_replay();
        assert_eq!(cache.turn(3), 0..3);
        assert_eq!(cache.retract(is_keyexpr(2)), Removal::Retract);
        assert_eq!(
            cache.turn(5),
            2..3,
            "only the entry never told remains, once"
        );
    }

    #[test]
    fn a_replay_of_an_empty_cache_is_not_left_running() {
        let mut cache = DeclarationCache::new();
        cache.begin_replay();
        assert!(!cache.replaying());
        assert_eq!(cache.turn(4), 0..0);
    }

    #[test]
    fn retracting_the_last_owed_entry_ends_the_replay() {
        let mut cache = filled(2);
        cache.begin_replay();
        assert_eq!(cache.turn(1), 0..1);
        assert_eq!(cache.retract(is_keyexpr(2)), Removal::Silent);
        assert!(!cache.replaying());
    }

    #[test]
    fn a_refused_send_resumes_at_its_entry_and_a_new_replay_starts_over() {
        let mut cache = filled(5);
        cache.begin_replay();
        assert_eq!(cache.turn(4), 0..4);
        cache.refused(2);
        assert_eq!(cache.turn(4), 2..5, "resumed where it failed, not at zero");
        cache.begin_replay();
        assert_eq!(cache.turn(9), 0..5, "a reconnect starts over");
        cache.begin_replay();
        cache.abandon_replay();
        assert!(
            !cache.replaying(),
            "a closed session leaves no replay behind"
        );
    }

    /// The generation moves when the set of declarations changes and only then: a record and a
    /// retraction that removed an entry move it, a retraction that found nothing and a replay turn
    /// do not.
    #[test]
    fn the_generation_moves_with_the_set_of_declarations_and_not_with_a_replay_turn() {
        let mut cache = DeclarationCache::new();
        assert_eq!(cache.generation(), 0);
        assert_eq!(cache.record(keyexpr(1)), Insertion::EmitNow);
        assert_eq!(cache.record(keyexpr(2)), Insertion::EmitNow);
        assert_eq!(cache.generation(), 2);
        assert_eq!(cache.retract(is_keyexpr(9)), Removal::Retract);
        assert_eq!(cache.generation(), 2, "nothing was removed");
        cache.begin_replay();
        assert_eq!(cache.turn(1), 0..1);
        cache.refused(0);
        assert_eq!(
            cache.generation(),
            2,
            "a replay changes what was told, not what is held"
        );
        // The refused send left the cursor at entry 0, so the replay has told the peer of neither:
        // the retraction is silent, and the set of declarations changed all the same.
        assert_eq!(cache.retract(is_keyexpr(1)), Removal::Silent);
        assert_eq!(cache.generation(), 3);
    }

    /// Whatever the order of turns, live declarations and live retractions, the peer ends holding
    /// exactly what the cache holds, each entry told once while it is declared: the cursor's model
    /// test, through the cache that hosts it.
    #[test]
    fn whatever_the_interleaving_the_peer_ends_holding_what_the_cache_holds() {
        for seed in 1u32..=200 {
            let mut state = seed.wrapping_mul(2_246_822_519).max(1);
            let mut rng = move || {
                state ^= state << 13;
                state ^= state >> 17;
                state ^= state << 5;
                state
            };
            let mut cache = DeclarationCache::new();
            let mut next_id: crate::wire_id::ExprId = 1;
            for _ in 0..(rng() % 8) {
                assert_eq!(cache.record(keyexpr(next_id)), Insertion::EmitNow);
                next_id += 1;
            }
            // How many times the peer was told each id, net of retractions.
            let mut peer: Vec<i32> = alloc::vec![0; 512];
            cache.begin_replay();
            let burst = 1 + (rng() % 3) as usize;
            for _ in 0..150 {
                match rng() % 4 {
                    0 | 1 => {
                        for place in cache.turn(burst) {
                            peer[id_of(&cache.entries()[place]) as usize] += 1;
                        }
                        cache.settle();
                    }
                    2 => {
                        let id = next_id;
                        next_id += 1;
                        if cache.record(keyexpr(id)) == Insertion::EmitNow {
                            peer[id as usize] += 1;
                        }
                    }
                    _ if !cache.entries().is_empty() => {
                        let pick = (rng() as usize) % cache.entries().len();
                        let id = id_of(&cache.entries()[pick]);
                        if cache.retract(is_keyexpr(id)) == Removal::Retract {
                            peer[id as usize] -= 1;
                        }
                    }
                    _ => {}
                }
            }
            loop {
                let range = cache.turn(burst);
                if range.is_empty() {
                    break;
                }
                for place in range {
                    peer[id_of(&cache.entries()[place]) as usize] += 1;
                }
            }
            for id in 1..next_id {
                let held = cache.entries().iter().any(is_keyexpr(id));
                assert_eq!(
                    peer[id as usize],
                    i32::from(held),
                    "seed {seed}: id {id} held={held}"
                );
            }
        }
    }
}
