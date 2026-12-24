// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! R311y450 — §5.18 time: the NODE-scoped Hybrid Logical Clock ([`NodeHlc`]) and
//! the per-role enablement map that decides whether a node has one at all
//! ([`TimestampingEnabled`]).
//!
//! ## Why this module exists (the R311xw carry, closed)
//!
//! [`crate::timestamp_source`] built a FRESH `uhlc::HLC` inside
//! `FallbackStamp::new`, and its own module note recorded the resulting hazard as
//! hypothetical — "two storages on the SAME node could stamp two simultaneous
//! un-timestamped samples with the same `(time, zid)`" — with the prescribed fix
//! deferred until "the second consumer lands". The second consumer LANDED in
//! R311y69 (`ext-pubsub-advanced-publisher` stamps every cached put through the
//! same seam), so from then on a build with `time-hlc,ext-pubsub-advanced-publisher`
//! held TWO independent HLCs deriving the SAME `uhlc::ID` from the same node zid
//! and keeping SEPARATE `last_time` — which breaks the very premise uhlc's
//! uniqueness guarantee rests on. This module is that deferred promotion: ONE
//! clock per node, borrowed by every consumer.
//!
//! ## The arithmetic is wz's, the rules are `uhlc`'s
//!
//! The clock is [`wz_session_core::hlc::Hlc`] over an `EpochSource`, not a `uhlc::HLC`. It is
//! `uhlc`'s stamp and absorb rules, held to `uhlc` by a differential test over random clock
//! traces, in one atomic word. Measured on the build machine (release, one stamp per call): a
//! single thread stamps in the same time as `uhlc` (15 ns, nearly all of it the clock read), four
//! threads stamp in 29 ns each where `uhlc`'s lock costs 52 ns, and a refused remote stamp costs
//! 13 ns where `uhlc` costs 78 ns because it formats a message that nobody here reads. Two
//! behaviours differ and are stated where they happen: a source that cannot say what time it is
//! stamps nothing (`uhlc`'s clock had no way to say so), and the bound reads `UHLC_MAX_DELTA_MS`
//! itself since the crate that read it is no longer in the path; a value there that `uhlc` panics
//! on leaves the node without a clock and says why ([`MaxDeltaRefused`]).
//!
//! ## The zenoh shape this mirrors
//!
//! zenoh builds the node clock once, in the Runtime, and hands `Arc` clones out:
//!
//! ```text
//! // zenoh/src/net/runtime/mod.rs:147-148
//! let hlc = (*unwrap_or_default!(config.timestamping().enabled().get(whatami)))
//!     .then(|| Arc::new(HLCBuilder::new().with_id(uhlc::ID::from(&zid)).build()));
//! let router = Arc::new(Router::new(zid, whatami, hlc.clone(), &config)?);
//! ```
//!
//! Two things follow from that `.then(..)`, and both are load-bearing here:
//!
//! 1. The clock is `Option`, gated on THIS node's role. With zenoh's shipped
//!    default (`enabled: { router: true, peer: false, client: false }` —
//!    `DEFAULT_CONFIG.json5:206`) a peer / client node has NO clock. Always
//!    constructing one would make wz stamp where zenoh does not, which is a
//!    foreign-observable divergence in the opposite direction from the one an
//!    unimplemented atom produces — so [`TimestampingEnabled::default`] carries
//!    zenoh's map verbatim and `None` is the default path off a router.
//! 2. The `None` case is NOT "no timestamp". zenoh's own auto-stamp consumer
//!    resolves it to a plain wall clock:
//!
//!    ```text
//!    // zenoh/src/api/session.rs:833-843 — Session::new_timestamp()
//!    match self.0.runtime.hlc() {
//!        Some(hlc) => hlc.new_timestamp(),
//!        None => Timestamp::new(SystemTime::now().., self.0.zid().into()),
//!    }
//!    ```
//!
//!    and that is what the storage plugin stamps an un-timestamped sample with
//!    (`plugins/zenoh-plugin-storage-manager/src/storages_mgt/service.rs:182`,
//!    `sample.timestamp().cloned().unwrap_or(self.session.new_timestamp())`).
//!    So wz's pre-existing `time-hlc`-off behaviour — [`crate::timestamp_source::wall_clock_ntp64`]
//!    paired with the node's own zid — already WAS zenoh's `None` branch; the
//!    role gate simply reaches it on a peer, exactly as upstream does. A
//!    peer-hosted storage getting wall-clock rather than HLC stamps is parity,
//!    not a regression.
//!
//! ## Cost when the feature is off
//!
//! [`NodeHlc`] is a ZERO-SIZED struct without `time-hlc` (the single field is
//! cfg'd away), so every holder — [`crate::timestamp_source::FallbackStamp`], the
//! two forwarders — carries it UNCONDITIONALLY and no constructor signature
//! changes across the toggle. That is deliberate: a cfg'd-away parameter would
//! push the feature split into six call sites, and this project has been bitten
//! before by a cfg that silently compiles a proof out.

use wz_codecs::whatami::WhatAmI;
use wz_session_core::limits::{ClockMaxForwardStepMsHeld, RuntimeLimits};
use wz_session_core::policy::SessionPolicy;
#[cfg(feature = "codec-push")]
use wz_session_core::routed_push::RoutedPush;

// Which entry of the per-role map a node's role reads is the SCE `algorithm` document
// `sources/algorithms/timestamping_enabled_for.scxml`, committed at `out/wz-node-time/` and
// `include!`-ed from there (regenerated by `scripts/regen-codegen.sh`).
mod generated {
    include!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../out/wz-node-time",
        "/timestamping_enabled_for.rs"
    ));
}

/// zenoh's `timestamping.enabled` per-role map: whether a node of a given role
/// timestamps data messages that do not already carry one.
///
/// The wire-visible policy knob for §5.18. zenoh accepts either a single boolean
/// or a per-role table for this field ("Accepts a single boolean value or
/// different values for router, peer and client" —
/// `DEFAULT_CONFIG.json5:204-206`); [`Self::all`] is the single-boolean form and
/// the struct literal is the table form, so both zenoh spellings are expressible
/// rather than only the one wz happens to default to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TimestampingEnabled {
    /// Router-role nodes timestamp. zenoh default: `true`.
    pub router: bool,
    /// Peer-role nodes timestamp. zenoh default: `false`.
    pub peer: bool,
    /// Client-role nodes timestamp. zenoh default: `false`.
    pub client: bool,
}

impl Default for TimestampingEnabled {
    /// zenoh's shipped default, verbatim: `{ router: true, peer: false,
    /// client: false }` (`DEFAULT_CONFIG.json5:206`). Only a router stamps.
    fn default() -> Self {
        Self {
            router: true,
            peer: false,
            client: false,
        }
    }
}

impl TimestampingEnabled {
    /// The single-boolean zenoh spelling — `enabled: true` / `enabled: false`
    /// applies to every role.
    pub const fn all(enabled: bool) -> Self {
        Self {
            router: enabled,
            peer: enabled,
            client: enabled,
        }
    }

    /// The map with ONE role's entry replaced — what a config document that
    /// states `timestamping/enabled` for this node's run-mode means.
    ///
    /// R2112 (open-debt items 102 + 210) — a stock zenoh document resolves this
    /// key against the reading node's own `whatami`
    /// (`config.timestamping().enabled().get(whatami)`), so what a host learns
    /// from its file is ONE role's boolean, not a whole map. Overriding just
    /// that entry keeps the other two at zenoh's shipped values instead of
    /// flattening all three to the one the file happened to answer for — which
    /// [`Self::all`] would do, and which would be a claim the document never
    /// made.
    ///
    /// The resolved role is the one the node PLAYS, so a router-hat host writes
    /// [`WhatAmI::Router`] and the entry it overrides is the entry
    /// [`Self::get`] will read back.
    pub const fn with_role(self, whatami: WhatAmI, enabled: bool) -> Self {
        match whatami {
            WhatAmI::Router => Self {
                router: enabled,
                ..self
            },
            WhatAmI::Peer => Self {
                peer: enabled,
                ..self
            },
            WhatAmI::Client => Self {
                client: enabled,
                ..self
            },
        }
    }

    /// Resolve the map against THIS node's role — zenoh's
    /// `config.timestamping().enabled().get(whatami)`.
    ///
    /// The rule is `sources/algorithms/timestamping_enabled_for.scxml`, over the role's API
    /// byte. Not a `const fn`, as the generated function is not: the map is resolved once, when
    /// a node is built, and no constant reads it.
    pub fn get(self, whatami: WhatAmI) -> bool {
        generated::timestamping_enabled_for(whatami.to_api(), self.router, self.peer, self.client)
    }
}

/// The node-scoped Hybrid Logical Clock: ONE clock per node, `Arc`-shared by
/// every auto-stamp consumer on it (the storage capture leg, the advanced
/// publisher, and the two forward seams), or absent when this node's role does
/// not timestamp. A holder whose lifetime bounds every use of the clock places it once instead
/// and lends it ([`PlacedNodeHlc`]); both lend it as a [`NodeHlcRef`].
///
/// wz's counterpart of zenoh's `Option<Arc<HLC>>` on the Runtime
/// (`zenoh/src/net/runtime/mod.rs:147`, reachable as `Runtime::hlc()` at `:336`).
/// Cheap to [`Clone`] — an `Arc` bump — because the sharing IS the point: two
/// clocks with the same `uhlc::ID` are worse than no clock, since uhlc's
/// "unique across the system" guarantee silently stops holding while every
/// individual stamp still looks well-formed.
///
/// Zero-sized without `time-hlc`; see the module note on why holders take it
/// unconditionally.
#[derive(Clone, Default)]
pub struct NodeHlc {
    /// `None` = this node does not timestamp (role gate), which consumers
    /// resolve to the plain wall clock — zenoh's `Session::new_timestamp()`
    /// `None` arm.
    #[cfg(feature = "time-hlc")]
    clock: Option<alloc::sync::Arc<NodeClock>>,
    /// R2626 — zenoh's `timestamping.drop_future_timestamp`: DROP a Put whose
    /// inbound timestamp uhlc rejects, instead of re-stamping it.
    ///
    /// ⚠ A PLAIN BOOL AND NOT PART OF [`TimestampingEnabled`], which is the one
    /// thing to get wrong here. Upstream's two keys in the same config section
    /// have different shapes: `enabled: Option<ModeDependentValue<bool>>` is
    /// resolved against the node's `whatami` (which is why wz mirrors it as a
    /// three-role map), while `drop_future_timestamp: Option<bool>` is a single
    /// node-scoped value read once
    /// (`zenoh/src/net/routing/dispatcher/tables.rs` @ `            unwrap_or_default!(config.timestamping().drop_future_timestamp());`).
    /// Folding it into the map would invent a per-role axis upstream does not
    /// have.
    ///
    /// `false` is upstream's shipped default
    /// (`commons/zenoh-config/src/defaults.rs` @ `    pub const drop_future_timestamp: bool = false;`),
    /// and it is what `Default` yields here.
    #[cfg(all(feature = "time-hlc", feature = "codec-push"))]
    drop_future_timestamp: bool,
    /// The `clock-quality-stamping` policy: `true` is `trusted-only`, which stamps nothing while
    /// the clock's standing ([`Self::report_sync_acquired`] and its siblings) is not a trusted
    /// one. A plain bool beside `drop_future_timestamp` for the same reason: it is node-scoped
    /// and is read once, when the node is built.
    #[cfg(feature = "time-hlc")]
    trusted_only: bool,
    /// The clock the interceptions of a timestamp stack are recorded with: this node's own when
    /// its role stamps, and otherwise a clock of its own over the same source and the same
    /// identity, which is upstream's lazy HLC seeded with the zid (`get_ts_stack_timestamp`).
    /// `None` for a node built with no identity ([`Self::disabled`]), for one whose identity no
    /// timestamp carries, and for one whose clock was refused (`clock_refused`).
    #[cfg(feature = "pubsub-ts-stack")]
    interception_clock: Option<alloc::sync::Arc<NodeClock>>,
    /// Why the node holds no clock although it was to have one, for its creator to read
    /// ([`Self::clock_refused`]): the bound `UHLC_MAX_DELTA_MS` states is one the node does not
    /// honour. `None` for every node whose clock was built, and for one that was to have none.
    #[cfg(feature = "time-hlc")]
    clock_refused: Option<MaxDeltaRefused>,
}

/// A node's clock where it lies, owned once and borrowed by every holder for the length of a use
/// ([`Self::view`]): what a holder whose lifetime bounds every use of the clock places (the
/// cooperative engine places it in its session's block), with no count to keep. The same clock
/// and policies [`NodeHlc`] counts; built by the same constructors.
#[derive(Default)]
pub struct PlacedNodeHlc {
    /// The node's one clock: its role's stamping clock when `stamps`, and with
    /// `pubsub-ts-stack` the clock its interceptions are recorded with whatever the role. `None`
    /// for a node that builds none (see [`NodeHlc`]'s fields).
    #[cfg(feature = "time-hlc")]
    own: Option<NodeClock>,
    /// Whether the node's role stamps (the role gate), which lends `own` as the stamping clock.
    #[cfg(feature = "time-hlc")]
    stamps: bool,
    /// As [`NodeHlc`]'s.
    #[cfg(all(feature = "time-hlc", feature = "codec-push"))]
    drop_future_timestamp: bool,
    /// As [`NodeHlc`]'s.
    #[cfg(feature = "time-hlc")]
    trusted_only: bool,
    /// As [`NodeHlc`]'s.
    #[cfg(feature = "time-hlc")]
    clock_refused: Option<MaxDeltaRefused>,
}

/// A node's clock lent for one use, by its placed holder ([`PlacedNodeHlc::view`]) or its counted
/// one ([`NodeHlc::view`]): every stamp, absorb and verdict of the clock is made through this.
/// It copies two references and two flags, and holds nothing of the clock past the lend.
#[derive(Clone, Copy)]
pub struct NodeHlcRef<'c> {
    /// The role's stamping clock, `None` for a node that does not stamp.
    #[cfg(feature = "time-hlc")]
    clock: Option<&'c NodeClock>,
    /// The clock interceptions are recorded with.
    #[cfg(feature = "pubsub-ts-stack")]
    interception_clock: Option<&'c NodeClock>,
    /// Read by the forward-path verdict alone.
    #[cfg(all(feature = "time-hlc", feature = "codec-push"))]
    drop_future_timestamp: bool,
    #[cfg(feature = "time-hlc")]
    trusted_only: bool,
    /// The lend, which a build without `time-hlc` carries no reference of.
    lent: core::marker::PhantomData<&'c ()>,
}

/// R2626 — what `NodeHlc::treat_timestamp` (with `codec-push`) tells its caller to do with the
/// message it was just handed.
///
/// wz needs this and zenoh does not, and the reason is structural rather than a
/// difference of opinion: upstream's `treat_timestamp!` is a MACRO expanded
/// INSIDE `route_data`, so its drop arm is a bare `return;` that leaves the
/// forwarding function directly. wz's is a function called by two forwarders, so
/// the same decision has to cross a call boundary — and a `()` return cannot
/// carry it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TimestampVerdict {
    /// Forward the message. It may have been stamped or re-stamped in place.
    Relay,
    /// Do not forward it AT ALL — zenoh's `drop_future_timestamp: true` arm,
    /// whose upstream spelling is a `return` out of `route_data` before any
    /// destination is reached. Not a per-destination skip.
    Drop,
}

/// What a node's clock gives data the node passes on as its own ([`NodeHlc::data_stamp`]), with
/// the reason when it gives none: a stamper that cannot go out without a time (an advanced
/// publisher, whose every sample carries one) answers the policy's refusal differently from a node
/// that holds no clock.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DataStamp {
    /// The clock's stamp.
    Stamped(wz_session_core::sample::TimestampHint),
    /// The `clock-quality-stamping` policy is `trusted-only` and the clock is not trusted: the
    /// node stamps no data with it.
    Withheld,
    /// The node holds no clock (its role does not stamp, the build has none, its identity is longer
    /// than a timestamp carries, or the clock was refused: [`NodeHlc::clock_refused`]), or its
    /// source cannot say what time it is. A caller falls back as it does for a node with no clock.
    NoClock,
}

/// One reading of a clock ([`NodeHlcRef::read_stamp`]): the time it was read at and the stamp made
/// of it, so what is judged against the reading after the stamp does not read the clock again.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ClockReading {
    /// The time the source said, as an NTP64 word.
    pub now: u64,
    /// The stamp made of it, as an NTP64 word: the reading itself for a clock that keeps no
    /// order, the node clock's next stamp for one that does.
    pub stamp: u64,
}

impl ClockReading {
    /// A reading of a clock that keeps no order of its own, which is its own stamp.
    pub const fn plain(now: u64) -> Self {
        Self { now, stamp: now }
    }
}

/// The clock plus the identity its stamps carry. Held behind one `Arc` so a
/// clone cannot separate the two: a stamp pairing one node's time word with
/// another's zid would be the same uniqueness break this module exists to remove.
#[cfg(feature = "time-hlc")]
struct NodeClock {
    hlc: wz_session_core::hlc::Hlc<NodeEpoch>,
    /// This node's zid, as `TimestampHint::zid` carries it on every stamp: held in the form a
    /// stamp carries, so every stamp the clock gives can be made.
    zid: wz_session_core::sample::TimestampZid,
    /// How far the clock is to be trusted, as the host last reported it.
    standing: StandingHome,
    /// Data this node passed on unstamped because of the `trusted-only` policy.
    unstamped: core::sync::atomic::AtomicU32,
}

/// Where a node's clock keeps its standing. A node over the system clock has a cell of its own. A
/// node over a registry shares the registry's, because the registered clocks are the process's and
/// so is what the host knows about them: one report moves every node that reads them.
#[cfg(feature = "time-hlc")]
enum StandingHome {
    /// A standing of the node's own: outside a `clock-source` build, and for a node over a
    /// source the application owns (`NodeClock::for_node_over_source_by`).
    Own(alloc::boxed::Box<crate::standing_cell::StandingCell>),
    #[cfg(feature = "clock-source")]
    Shared(&'static crate::standing_cell::StandingCell),
}

#[cfg(feature = "time-hlc")]
impl StandingHome {
    fn cell(&self) -> &crate::standing_cell::StandingCell {
        match self {
            Self::Own(cell) => cell,
            #[cfg(feature = "clock-source")]
            Self::Shared(cell) => cell,
        }
    }
}

/// The time source a node's clock reads. The system clock, or the process's registry in a build
/// that reads one, lies in the clock itself, so the clock a session opens takes no memory of its
/// own; a source the application owns (its own clock, or a frozen one in a test) lies behind a
/// pointer, so the type of the clock does not change with it.
#[cfg(feature = "time-hlc")]
enum NodeEpoch {
    /// The system clock (`SystemEpoch`).
    #[cfg(not(feature = "clock-source"))]
    System,
    /// The registered sources, or the system clock when there are none.
    #[cfg(feature = "clock-source")]
    Registered(crate::clock_registry::RegisteredOrSystem),
    /// A source the application owns.
    Own(alloc::boxed::Box<dyn wz_session_core::epoch::EpochSource + Send + Sync>),
}

#[cfg(feature = "time-hlc")]
impl NodeEpoch {
    /// The application's `source`.
    fn own(source: impl wz_session_core::epoch::EpochSource + Send + Sync + 'static) -> Self {
        Self::Own(alloc::boxed::Box::new(source))
    }
}

#[cfg(feature = "time-hlc")]
impl wz_session_core::epoch::EpochSource for NodeEpoch {
    fn try_since_epoch(
        &self,
    ) -> Result<wz_session_core::epoch::SinceEpoch, wz_session_core::epoch::EpochUnavailable> {
        match self {
            #[cfg(not(feature = "clock-source"))]
            Self::System => crate::timestamp_source::SystemEpoch.try_since_epoch(),
            #[cfg(feature = "clock-source")]
            Self::Registered(registry) => registry.try_since_epoch(),
            Self::Own(source) => source.try_since_epoch(),
        }
    }
}

/// The environment variable that states the bound, as `uhlc` names it, as the host's environment
/// is asked for it.
const MAX_DELTA_NAME: &core::ffi::CStr = c"UHLC_MAX_DELTA_MS";

/// [`MAX_DELTA_NAME`] as text, as `std`'s environment and the refusals name it.
const MAX_DELTA_VARIABLE: &str = match core::str::from_utf8(MAX_DELTA_NAME.to_bytes()) {
    Ok(name) => name,
    Err(_) => panic!("the variable's name is text"),
};

/// Why a node holds no clock although it was to have one: `UHLC_MAX_DELTA_MS` states a bound the
/// node does not honour ([`NodeHlc::clock_refused`]).
///
/// `uhlc` panics on such a value when its first clock is built
/// (`uhlc-0.8.2/src/lib.rs` @ `Ok(s) => s.parse().unwrap_or_else(|e| panic!(`, and for a value
/// that is not Unicode @ `Err(e) => panic!(`), so a zenoh node does not start with it. A library
/// does not end its program over a setting, so the node is built without the clock, and this
/// says why.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MaxDeltaRefused {
    /// The variable is set to bytes that are not Unicode.
    NotUnicode,
    /// The variable is set to a text that is not a whole number of milliseconds, read as `uhlc`
    /// reads it: no sign but an optional `+`, and no space around the digits.
    NotMilliseconds {
        /// The text, as the environment holds it.
        stated: alloc::string::String,
    },
    /// A whole number of milliseconds the build does not allow for `CLOCK_MAX_FORWARD_STEP_MS`:
    /// outside the limit's domain, or another value than the build's where the build keeps its own
    /// alone.
    OutsideDomain(wz_session_core::limit_binding::OutsideLimitDomain),
    /// A whole number of milliseconds larger than this target's word, which no domain holds.
    TooLarge {
        /// The number stated.
        stated_ms: u64,
    },
    /// The bound the node's creator's configuration states
    /// ([`PlacedNodeHlc::for_node_configured_by`]) is one the build does not allow for
    /// `CLOCK_MAX_FORWARD_STEP_MS`.
    Configured(wz_session_core::limit_binding::OutsideLimitDomain),
}

impl core::fmt::Display for MaxDeltaRefused {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::NotUnicode => write!(
                f,
                "`{MAX_DELTA_VARIABLE}` is set to bytes that are not Unicode, so it states no bound"
            ),
            Self::NotMilliseconds { stated } => write!(
                f,
                "`{MAX_DELTA_VARIABLE}` is `{stated}`, which is not a whole number of milliseconds"
            ),
            Self::OutsideDomain(outside) => write!(
                f,
                "`{MAX_DELTA_VARIABLE}` states a bound this build does not allow: {outside}"
            ),
            Self::TooLarge { stated_ms } => write!(
                f,
                "`{MAX_DELTA_VARIABLE}` is {stated_ms} ms, more than this target can hold"
            ),
            Self::Configured(outside) => write!(
                f,
                "the configured bound of the clock is one this build does not allow: {outside}"
            ),
        }
    }
}

impl core::error::Error for MaxDeltaRefused {}

/// The runtime limits a node's clock reads, taken from the snapshot its creator resolved
/// ([`Self::of`]): what a creator that keeps the clock's inputs beside its config holds in place of
/// the whole snapshot, each in no byte where the build allows one value. A limit the clock comes to
/// read is a field here.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NodeClockLimits {
    /// `CLOCK_MAX_FORWARD_STEP_MS`: the clock's bound unless `UHLC_MAX_DELTA_MS` states another.
    max_forward_step: ClockMaxForwardStepMsHeld,
}

impl NodeClockLimits {
    /// What the clock reads of `limits`.
    pub const fn of(limits: &RuntimeLimits) -> Self {
        Self {
            max_forward_step: limits.clock_max_forward_step_ms_held(),
        }
    }

    /// What the clock reads of the build's runtime limits ([`RuntimeLimits::BUILD`]).
    pub const BUILD: Self = Self::of(&RuntimeLimits::BUILD);

    /// `CLOCK_MAX_FORWARD_STEP_MS` as these hold it, in milliseconds.
    pub const fn max_forward_step_ms(&self) -> usize {
        self.max_forward_step.get()
    }
}

/// The bound the clock runs with: the `CLOCK_MAX_FORWARD_STEP_MS` of `limits`, the runtime limits
/// the node's creator handed it, unless the environment states another for `UHLC_MAX_DELTA_MS`
/// (`stated`, `std::env::var`'s answer). `uhlc` reads that variable on its `std` profile and a
/// zenoh node therefore honours it; the same variable moves this node's bound over what its
/// creator resolved, so an operator's setting means the same on both. Stated, it is read as `uhlc`
/// reads it (`s.parse()` into a `u64`) and selected over `limits`, so a value the build does not
/// allow is refused as any selection of that limit is.
#[cfg(all(feature = "time-hlc", feature = "std"))]
fn max_delta_from(
    stated: Result<alloc::string::String, std::env::VarError>,
    limits: NodeClockLimits,
) -> Result<wz_session_core::ntp64::Ntp64, MaxDeltaRefused> {
    max_delta_of(
        match stated {
            Err(std::env::VarError::NotPresent) => Stated::Absent,
            Err(std::env::VarError::NotUnicode(_)) => Stated::NotUnicode,
            Ok(text) => Stated::Text(text),
        },
        limits,
    )
}

/// What a node's setting states for the bound: nothing, bytes that are not Unicode, or a text.
#[cfg(feature = "time-hlc")]
enum Stated {
    Absent,
    NotUnicode,
    Text(alloc::string::String),
}

/// What the host's environment states for the bound ([`wz_host_sync::env_var`]'s answer), read as
/// `std::env::var` reads it: bytes that are not UTF-8 are not Unicode.
#[cfg(all(feature = "time-hlc", any(not(feature = "std"), test)))]
fn stated_of(value: Option<&[u8]>) -> Stated {
    match value {
        None => Stated::Absent,
        Some(bytes) => match core::str::from_utf8(bytes) {
            Ok(text) => Stated::Text(alloc::string::String::from(text)),
            Err(_) => Stated::NotUnicode,
        },
    }
}

/// The bound a node opens with under `limits`, which the environment's `UHLC_MAX_DELTA_MS` may move,
/// as above: read through `std`, or in a library without it from the host's own environment
/// (`host-sync`), so a host library honours, and refuses, what a zenoh node does.
#[cfg(feature = "time-hlc")]
fn max_delta_at_open(
    limits: NodeClockLimits,
) -> Result<wz_session_core::ntp64::Ntp64, MaxDeltaRefused> {
    #[cfg(feature = "std")]
    {
        max_delta_from(std::env::var(MAX_DELTA_VARIABLE), limits)
    }
    #[cfg(not(feature = "std"))]
    {
        wz_host_sync::env_var(MAX_DELTA_NAME, |value| {
            max_delta_of(stated_of(value), limits)
        })
    }
}

/// The rule `max_delta_from` states, over what was stated wherever it was read.
#[cfg(feature = "time-hlc")]
fn max_delta_of(
    stated: Stated,
    mut limits: NodeClockLimits,
) -> Result<wz_session_core::ntp64::Ntp64, MaxDeltaRefused> {
    match stated {
        Stated::Absent => {}
        Stated::NotUnicode => return Err(MaxDeltaRefused::NotUnicode),
        Stated::Text(text) => {
            let ms = match text.parse::<u64>() {
                Ok(ms) => ms,
                Err(_) => return Err(MaxDeltaRefused::NotMilliseconds { stated: text }),
            };
            let Ok(value) = usize::try_from(ms) else {
                return Err(MaxDeltaRefused::TooLarge { stated_ms: ms });
            };
            limits.max_forward_step =
                ClockMaxForwardStepMsHeld::select(value).map_err(MaxDeltaRefused::OutsideDomain)?;
        }
    }
    Ok(bound_of(limits))
}

/// The bound a node's creator's configuration states, `max_delta_ms`, held to the build's domain
/// of `CLOCK_MAX_FORWARD_STEP_MS` as the environment's is, which the environment then does not move: `uhlc`'s builder takes a bound
/// in place of the one its environment gives (`uhlc-0.8.2/src/lib.rs` @
/// `pub fn with_max_delta(mut self, delta: Duration) -> HLCBuilder {`).
#[cfg(feature = "time-hlc")]
fn configured_max_delta(
    max_delta_ms: usize,
) -> Result<wz_session_core::ntp64::Ntp64, MaxDeltaRefused> {
    let max_forward_step =
        ClockMaxForwardStepMsHeld::select(max_delta_ms).map_err(MaxDeltaRefused::Configured)?;
    Ok(bound_of(NodeClockLimits { max_forward_step }))
}

/// The bound of a node's clock its creator resolved before building it
/// ([`PlacedNodeHlc::bound_configured_by`]), which [`PlacedNodeHlc::for_node_bounded`] builds
/// the clock with: the bound, or why it is refused where the node builds no clock over it.
pub struct NodeClockBound {
    #[cfg(feature = "time-hlc")]
    max_delta: Result<wz_session_core::ntp64::Ntp64, MaxDeltaRefused>,
}

/// The bound a node's configuration states, `max_delta_ms`, or where it states none the one
/// `limits` hold as the environment moves it: the one resolution every constructor reads.
#[cfg(feature = "time-hlc")]
fn resolved_max_delta(
    limits: NodeClockLimits,
    max_delta_ms: Option<usize>,
) -> Result<wz_session_core::ntp64::Ntp64, MaxDeltaRefused> {
    match max_delta_ms {
        Some(ms) => configured_max_delta(ms),
        None => max_delta_at_open(limits),
    }
}

/// The bound `limits` hold, `CLOCK_MAX_FORWARD_STEP_MS`, as the clock's word.
#[cfg(feature = "time-hlc")]
fn bound_of(limits: NodeClockLimits) -> wz_session_core::ntp64::Ntp64 {
    wz_session_core::ntp64::Ntp64::from_duration(core::time::Duration::from_millis(
        limits.max_forward_step_ms() as u64,
    ))
}

impl PlacedNodeHlc {
    /// Build this node's clock: `Some` when [`TimestampingEnabled`] says a node
    /// of role `whatami` timestamps, `None` otherwise. Its stamps carry `zid`
    /// and its time is the system clock through
    /// [`SystemEpoch`](crate::timestamp_source::SystemEpoch), the same source
    /// as the [`wall_clock_ntp64`](crate::timestamp_source::wall_clock_ntp64) SSOT.
    ///
    /// Mirrors zenoh's `(*..enabled().get(whatami)).then(|| Arc::new(..))` — the
    /// gate is evaluated ONCE at node construction, not per stamp, so a build
    /// that does not stamp pays nothing per message.
    ///
    /// Call this ONCE per node, place the result where the node's holders reach it, and lend it
    /// to each consumer ([`Self::view`]). Building it twice re-introduces the duplicate-`ID`
    /// defect the module note describes; that is why the parameter list is the node's identity
    /// and role rather than anything a per-consumer call site would have handy.
    ///
    /// `policy` is the snapshot the node's creator resolved: the node's `clock-quality-stamping`
    /// policy is the one it holds, read once, here.
    ///
    /// `limits` is the snapshot of the runtime limits the node's creator resolved: the clock's
    /// bound is its `CLOCK_MAX_FORWARD_STEP_MS` unless `UHLC_MAX_DELTA_MS` states another. A
    /// creator that holds no runtime limits of its own hands
    /// [`RuntimeLimits::BUILD`](wz_session_core::limits::RuntimeLimits::BUILD). A stated bound the
    /// node does not honour is refused: the node is built without the clock, and
    /// [`Self::clock_refused`] says why, so its creator can refuse to go on with it.
    ///
    /// A `zid` longer than the sixteen bytes a timestamp carries builds no clock either, whatever
    /// the role: every stamp of the clock would carry it, and none can. No zenoh id is that long,
    /// so a node's creator that holds a session's zid never meets this.
    pub fn for_node_by(
        zid: &[u8],
        whatami: WhatAmI,
        enabled: TimestampingEnabled,
        policy: &SessionPolicy,
        limits: &RuntimeLimits,
    ) -> Self {
        Self::for_node_configured_by(
            zid,
            whatami,
            enabled,
            policy,
            NodeClockLimits::of(limits),
            None,
        )
    }

    /// [`for_node_by`](Self::for_node_by) with the bound the node's creator's configuration
    /// states, `max_delta_ms` in milliseconds, as `uhlc`'s builder takes one in place of the one
    /// its environment gives (`uhlc-0.8.2/src/lib.rs` @
    /// `pub fn with_max_delta(mut self, delta: Duration) -> HLCBuilder {`). `None` states none:
    /// the bound is then `limits`' `CLOCK_MAX_FORWARD_STEP_MS`, whose build default is upstream's
    /// (`uhlc-0.8.2/src/lib.rs` @ `const DEFAULT_DELTA_MS: u64 = 500;`), unless
    /// `UHLC_MAX_DELTA_MS` states another. A stated bound is selected over `limits` and the
    /// environment does not move it; one the build does not allow is refused
    /// ([`MaxDeltaRefused::Configured`]), as [`for_node_by`](Self::for_node_by) refuses one the
    /// environment states. `limits` is what the clock reads of the runtime limits the creator
    /// resolved ([`NodeClockLimits::of`]), for a creator that holds it beside its configuration.
    #[cfg_attr(not(feature = "time-hlc"), allow(unused_variables))]
    pub fn for_node_configured_by(
        zid: &[u8],
        whatami: WhatAmI,
        enabled: TimestampingEnabled,
        policy: &SessionPolicy,
        limits: NodeClockLimits,
        max_delta_ms: Option<usize>,
    ) -> Self {
        let bound = NodeClockBound {
            #[cfg(feature = "time-hlc")]
            max_delta: resolved_max_delta(limits, max_delta_ms),
        };
        Self::for_node_bounded(zid, whatami, enabled, policy, bound)
    }

    /// The bound [`Self::for_node_configured_by`] would build the clock of the same node with,
    /// resolved once, before the clock is built ([`Self::for_node_bounded`]): for a creator that
    /// refuses a bound the node does not honour before it takes anything, and builds the clock
    /// where it keeps it after. Refused only where a clock would be built over it, as that
    /// constructor records the refusal ([`Self::clock_refused`]): a node that builds none is not
    /// refused for a bound it would never use.
    #[cfg_attr(not(feature = "time-hlc"), allow(unused_variables))]
    pub fn bound_configured_by(
        zid: &[u8],
        whatami: WhatAmI,
        enabled: TimestampingEnabled,
        limits: NodeClockLimits,
        max_delta_ms: Option<usize>,
    ) -> Result<NodeClockBound, MaxDeltaRefused> {
        #[cfg(feature = "time-hlc")]
        {
            let builds = wz_session_core::sample::TimestampZid::new(zid).is_some()
                && (enabled.get(whatami) || cfg!(feature = "pubsub-ts-stack"));
            match resolved_max_delta(limits, max_delta_ms) {
                Err(refused) if builds => Err(refused),
                max_delta => Ok(NodeClockBound { max_delta }),
            }
        }
        #[cfg(not(feature = "time-hlc"))]
        {
            Ok(NodeClockBound {})
        }
    }

    /// [`Self::for_node_configured_by`] over the bound its creator resolved
    /// ([`Self::bound_configured_by`]), for the same node: the bound is read once.
    #[cfg_attr(not(feature = "time-hlc"), allow(unused_variables))]
    pub fn for_node_bounded(
        zid: &[u8],
        whatami: WhatAmI,
        enabled: TimestampingEnabled,
        policy: &SessionPolicy,
        bound: NodeClockBound,
    ) -> Self {
        #[cfg(feature = "time-hlc")]
        {
            let max_delta = bound.max_delta;
            let stamping = policy.clock_quality_stamping();
            #[cfg(feature = "clock-source")]
            {
                let registry = crate::instruments::clocks();
                Self::over_source_bounded(
                    zid,
                    whatami,
                    enabled,
                    NodeEpoch::Registered(crate::clock_registry::RegisteredOrSystem::over(
                        registry,
                    )),
                    StandingHome::Shared(registry.standing()),
                    stamping,
                    max_delta,
                )
            }
            #[cfg(not(feature = "clock-source"))]
            {
                Self::over_source_bounded(
                    zid,
                    whatami,
                    enabled,
                    NodeEpoch::System,
                    StandingHome::Own(alloc::boxed::Box::default()),
                    stamping,
                    max_delta,
                )
            }
        }
        #[cfg(not(feature = "time-hlc"))]
        {
            Self {}
        }
    }

    /// [`for_node_by`](Self::for_node_by) reading the time from `registry` instead of the
    /// process's own: the registered sources when there are any, the system clock when there are
    /// none. For a host that keeps its registry elsewhere, and for a test that must not share one.
    #[cfg(feature = "clock-source")]
    pub fn for_node_with_registry_by<S: wz_session_core::epoch::EpochSource + Send + Sync>(
        zid: &[u8],
        whatami: WhatAmI,
        enabled: TimestampingEnabled,
        registry: &'static crate::clock_registry::ClockRegistry<'static, S>,
        policy: &SessionPolicy,
        limits: &RuntimeLimits,
    ) -> Self {
        Self::over_source(
            zid,
            whatami,
            enabled,
            NodeEpoch::Registered(crate::clock_registry::RegisteredOrSystem::over(registry)),
            StandingHome::Shared(registry.standing()),
            policy.clock_quality_stamping(),
            limits,
        )
    }

    /// [`for_node_by`](Self::for_node_by) over `source`, a clock the application owns, in place of
    /// the system clock: what `uhlc`'s `HLCBuilder::with_clock` gives upstream's node. Its standing
    /// is its own, as a node over the system clock keeps.
    #[cfg(feature = "time-hlc")]
    pub fn for_node_over_source_by(
        zid: &[u8],
        whatami: WhatAmI,
        enabled: TimestampingEnabled,
        source: impl wz_session_core::epoch::EpochSource + Send + Sync + 'static,
        policy: &SessionPolicy,
        limits: &RuntimeLimits,
    ) -> Self {
        Self::over_source(
            zid,
            whatami,
            enabled,
            NodeEpoch::own(source),
            StandingHome::Own(alloc::boxed::Box::default()),
            policy.clock_quality_stamping(),
            limits,
        )
    }

    /// The node over `source`, for the role gate `enabled` says, keeping its standing in
    /// `standing`, stamping data as `stamping` says and bounded as `limits` and the environment
    /// say.
    #[cfg(feature = "time-hlc")]
    fn over_source(
        zid: &[u8],
        whatami: WhatAmI,
        enabled: TimestampingEnabled,
        source: NodeEpoch,
        standing: StandingHome,
        stamping: wz_session_core::policy::ClockQualityStamping,
        limits: &RuntimeLimits,
    ) -> Self {
        Self::over_source_bounded(
            zid,
            whatami,
            enabled,
            source,
            standing,
            stamping,
            max_delta_at_open(NodeClockLimits::of(limits)),
        )
    }

    /// [`Self::over_source`] with the bound already resolved: the clock's bound, or why the stated
    /// one is refused.
    ///
    /// The bound matters only to a node that builds a clock: one whose role stamps, or, with
    /// `pubsub-ts-stack`, any node, which records interceptions with a clock of its own. Upstream
    /// likewise meets the variable only when it builds an HLC. A node that builds none is not
    /// refused for a bound it would never use.
    #[cfg(feature = "time-hlc")]
    fn over_source_bounded(
        zid: &[u8],
        whatami: WhatAmI,
        enabled: TimestampingEnabled,
        source: NodeEpoch,
        standing: StandingHome,
        stamping: wz_session_core::policy::ClockQualityStamping,
        max_delta: Result<wz_session_core::ntp64::Ntp64, MaxDeltaRefused>,
    ) -> Self {
        let stamps = enabled.get(whatami);
        // The identity is checked once, here, and not on each stamp: a clock whose every stamp
        // would be refused is no clock, and a node that holds one would say it stamps
        // (`is_stamping`) and lend an identity no peer can be sent. Upstream cannot be handed
        // such an id: its HLC takes the zid as a `uhlc::ID`
        // (`zenoh/src/net/runtime/mod.rs` @ `HLCBuilder::new().with_id(uhlc::ID::from(&zid)).build()`),
        // which holds sixteen bytes at most (`uhlc-0.8.2/src/id.rs` @ `if size > Self::MAX_SIZE {`).
        let id = wz_session_core::sample::TimestampZid::new(zid);
        let (own, clock_refused) = match id {
            Some(id) if stamps || cfg!(feature = "pubsub-ts-stack") => match max_delta {
                Ok(max_delta) => (Some(build_clock(id, source, standing, max_delta)), None),
                Err(refused) => (None, Some(refused)),
            },
            _ => (None, None),
        };
        // Upstream's shipped default; `with_drop_future_timestamp` is how a
        // host that read the key states otherwise.
        Self {
            own,
            stamps,
            #[cfg(all(feature = "time-hlc", feature = "codec-push"))]
            drop_future_timestamp: false,
            trusted_only: matches!(
                wz_session_core::policy_binding::in_build(stamping),
                wz_session_core::policy::ClockQualityStamping::TrustedOnly
            ),
            clock_refused,
        }
    }

    /// Why the node holds no clock although it was to have one: the bound `UHLC_MAX_DELTA_MS`
    /// states is one it does not honour. `None` for a node whose clock was built, for one that was
    /// to have none, and on every build without `time-hlc`, which reads no bound.
    ///
    /// A creator that can fail (an open that returns an error) refuses with this; one that cannot
    /// still runs a node that stamps nothing with an HLC, as a node whose role does not stamp,
    /// rather than one whose bound silently differs from what was stated.
    pub fn clock_refused(&self) -> Option<&MaxDeltaRefused> {
        #[cfg(feature = "time-hlc")]
        {
            self.clock_refused.as_ref()
        }
        #[cfg(not(feature = "time-hlc"))]
        {
            None
        }
    }

    /// Set the `clock-quality-stamping` policy (builder): `true` is `trusted-only`. The
    /// constructors read the snapshot's value; this is for a host that states it another way, and
    /// for a test that names the value it is about.
    #[cfg_attr(not(feature = "time-hlc"), allow(unused_mut, unused_variables))]
    pub fn with_trusted_only_stamping(mut self, trusted_only: bool) -> Self {
        #[cfg(feature = "time-hlc")]
        {
            self.trusted_only = trusted_only;
        }
        self
    }

    /// A node that does not timestamp. Distinct from [`Self::for_node_by`] with a
    /// disabling map only in that it names the intent at the call site (a test
    /// fixture, or a construction path with no role to consult yet).
    pub fn disabled() -> Self {
        Self::default()
    }

    /// R2626 — set zenoh's `timestamping.drop_future_timestamp` (builder).
    ///
    /// A BUILDER rather than another argument to [`Self::for_node_by`], because
    /// this knob is orthogonal to the role gate and every one of that
    /// constructor's callers means the upstream default. Making it positional
    /// would have edited a dozen sites to write `false`.
    ///
    /// ⚠ It has no effect on a node that does not stamp: with no clock there is
    /// no `update_with_timestamp` to reject anything, so nothing can reach the
    /// drop arm. That mirrors upstream, where the whole macro body sits inside
    /// `if let Some(hlc)`.
    #[cfg_attr(
        not(all(feature = "time-hlc", feature = "codec-push")),
        allow(unused_mut, unused_variables)
    )]
    pub fn with_drop_future_timestamp(mut self, drop_future: bool) -> Self {
        #[cfg(all(feature = "time-hlc", feature = "codec-push"))]
        {
            self.drop_future_timestamp = drop_future;
        }
        self
    }

    /// The clock as its holders borrow it, for the length of one use: the role's stamping clock,
    /// the clock interceptions are recorded with, and the node's policies.
    pub fn view(&self) -> NodeHlcRef<'_> {
        NodeHlcRef {
            #[cfg(feature = "time-hlc")]
            clock: self.own.as_ref().filter(|_| self.stamps),
            #[cfg(feature = "pubsub-ts-stack")]
            interception_clock: self.own.as_ref(),
            #[cfg(all(feature = "time-hlc", feature = "codec-push"))]
            drop_future_timestamp: self.drop_future_timestamp,
            #[cfg(feature = "time-hlc")]
            trusted_only: self.trusted_only,
            lent: core::marker::PhantomData,
        }
    }
}

impl NodeHlc {
    /// [`PlacedNodeHlc::for_node_by`], counted: the clock in an allocation of its own, which every
    /// clone of this shares.
    pub fn for_node_by(
        zid: &[u8],
        whatami: WhatAmI,
        enabled: TimestampingEnabled,
        policy: &SessionPolicy,
        limits: &RuntimeLimits,
    ) -> Self {
        PlacedNodeHlc::for_node_by(zid, whatami, enabled, policy, limits).into()
    }

    /// [`PlacedNodeHlc::for_node_with_registry_by`], counted.
    #[cfg(feature = "clock-source")]
    pub fn for_node_with_registry_by<S: wz_session_core::epoch::EpochSource + Send + Sync>(
        zid: &[u8],
        whatami: WhatAmI,
        enabled: TimestampingEnabled,
        registry: &'static crate::clock_registry::ClockRegistry<'static, S>,
        policy: &SessionPolicy,
        limits: &RuntimeLimits,
    ) -> Self {
        PlacedNodeHlc::for_node_with_registry_by(zid, whatami, enabled, registry, policy, limits)
            .into()
    }

    /// [`PlacedNodeHlc::for_node_over_source_by`], counted.
    #[cfg(feature = "time-hlc")]
    pub fn for_node_over_source_by(
        zid: &[u8],
        whatami: WhatAmI,
        enabled: TimestampingEnabled,
        source: impl wz_session_core::epoch::EpochSource + Send + Sync + 'static,
        policy: &SessionPolicy,
        limits: &RuntimeLimits,
    ) -> Self {
        PlacedNodeHlc::for_node_over_source_by(zid, whatami, enabled, source, policy, limits).into()
    }

    /// [`PlacedNodeHlc::over_source_bounded`], counted.
    #[cfg(all(test, feature = "time-hlc"))]
    fn over_source_bounded(
        zid: &[u8],
        whatami: WhatAmI,
        enabled: TimestampingEnabled,
        source: impl wz_session_core::epoch::EpochSource + Send + Sync + 'static,
        standing: StandingHome,
        stamping: wz_session_core::policy::ClockQualityStamping,
        max_delta: Result<wz_session_core::ntp64::Ntp64, MaxDeltaRefused>,
    ) -> Self {
        PlacedNodeHlc::over_source_bounded(
            zid,
            whatami,
            enabled,
            NodeEpoch::own(source),
            standing,
            stamping,
            max_delta,
        )
        .into()
    }

    /// Why the node holds no clock although it was to have one: the bound `UHLC_MAX_DELTA_MS`
    /// states is one it does not honour. `None` for a node whose clock was built, for one that was
    /// to have none, and on every build without `time-hlc`, which reads no bound.
    ///
    /// A creator that can fail (an open that returns an error) refuses with this; one that cannot
    /// still runs a node that stamps nothing with an HLC, as a node whose role does not stamp,
    /// rather than one whose bound silently differs from what was stated.
    pub fn clock_refused(&self) -> Option<&MaxDeltaRefused> {
        #[cfg(feature = "time-hlc")]
        {
            self.clock_refused.as_ref()
        }
        #[cfg(not(feature = "time-hlc"))]
        {
            None
        }
    }

    /// Set the `clock-quality-stamping` policy (builder): `true` is `trusted-only`. The
    /// constructors read the snapshot's value; this is for a host that states it another way, and
    /// for a test that names the value it is about.
    #[cfg_attr(not(feature = "time-hlc"), allow(unused_mut, unused_variables))]
    pub fn with_trusted_only_stamping(mut self, trusted_only: bool) -> Self {
        #[cfg(feature = "time-hlc")]
        {
            self.trusted_only = trusted_only;
        }
        self
    }

    /// A node that does not timestamp. Distinct from [`Self::for_node_by`] with a
    /// disabling map only in that it names the intent at the call site (a test
    /// fixture, or a construction path with no role to consult yet).
    pub fn disabled() -> Self {
        Self::default()
    }

    /// R2626 — set zenoh's `timestamping.drop_future_timestamp` (builder).
    ///
    /// A BUILDER rather than another argument to [`Self::for_node_by`], because
    /// this knob is orthogonal to the role gate and every one of that
    /// constructor's callers means the upstream default. Making it positional
    /// would have edited a dozen sites to write `false`.
    ///
    /// ⚠ It has no effect on a node that does not stamp: with no clock there is
    /// no `update_with_timestamp` to reject anything, so nothing can reach the
    /// drop arm. That mirrors upstream, where the whole macro body sits inside
    /// `if let Some(hlc)`.
    #[cfg_attr(
        not(all(feature = "time-hlc", feature = "codec-push")),
        allow(unused_mut, unused_variables)
    )]
    pub fn with_drop_future_timestamp(mut self, drop_future: bool) -> Self {
        #[cfg(all(feature = "time-hlc", feature = "codec-push"))]
        {
            self.drop_future_timestamp = drop_future;
        }
        self
    }

    /// The clock as its holders borrow it, for the length of one use ([`PlacedNodeHlc::view`]).
    pub fn view(&self) -> NodeHlcRef<'_> {
        NodeHlcRef {
            #[cfg(feature = "time-hlc")]
            clock: self.clock.as_deref(),
            #[cfg(feature = "pubsub-ts-stack")]
            interception_clock: self.interception_clock.as_deref(),
            #[cfg(all(feature = "time-hlc", feature = "codec-push"))]
            drop_future_timestamp: self.drop_future_timestamp,
            #[cfg(feature = "time-hlc")]
            trusted_only: self.trusted_only,
            lent: core::marker::PhantomData,
        }
    }

    /// [`NodeHlcRef::report_sync_acquired`] of this node's clock.
    pub fn report_sync_acquired(&self) -> bool {
        self.view().report_sync_acquired()
    }

    /// [`NodeHlcRef::report_sync_lost`] of this node's clock.
    pub fn report_sync_lost(&self) -> bool {
        self.view().report_sync_lost()
    }

    #[cfg(feature = "clock-source")]
    /// [`NodeHlcRef::report_holdover_expired`] of this node's clock.
    pub fn report_holdover_expired(&self) -> bool {
        self.view().report_holdover_expired()
    }

    #[cfg(feature = "time-hlc")]
    /// [`NodeHlcRef::clock_standing`] of this node's clock.
    pub fn clock_standing(&self) -> Option<wz_session_core::clock_quality::ClockQualityState> {
        self.view().clock_standing()
    }

    /// [`NodeHlcRef::unstamped`] of this node's clock.
    pub fn unstamped(&self) -> u32 {
        self.view().unstamped()
    }

    /// [`NodeHlcRef::is_stamping`] of this node's clock.
    pub fn is_stamping(&self) -> bool {
        self.view().is_stamping()
    }

    /// [`NodeHlcRef::stamp`] of this node's clock.
    pub fn stamp(&self) -> Option<wz_session_core::sample::TimestampHint> {
        self.view().stamp()
    }

    /// [`NodeHlcRef::data_stamp`] of this node's clock.
    pub fn data_stamp(&self) -> DataStamp {
        self.view().data_stamp()
    }

    /// [`NodeHlcRef::clock_stamp`] of this node's clock.
    pub fn clock_stamp(&self) -> Option<wz_session_core::sample::TimestampHint> {
        self.view().clock_stamp()
    }

    /// [`NodeHlcRef::next_word`] of this node's clock.
    pub fn next_word(&self) -> Option<u64> {
        self.view().next_word()
    }

    /// [`NodeHlcRef::absorb_word`] of this node's clock.
    pub fn absorb_word(&self, remote: u64) -> Option<bool> {
        self.view().absorb_word(remote)
    }

    /// [`NodeHlcRef::max_delta_word`] of this node's clock.
    pub fn max_delta_word(&self) -> Option<u64> {
        self.view().max_delta_word()
    }

    /// [`NodeHlcRef::stamp_zid`] of this node's clock.
    pub fn stamp_zid(&self) -> Option<&[u8]> {
        self.view().stamp_zid()
    }

    #[cfg(feature = "pubsub-ts-stack")]
    /// [`NodeHlcRef::interception_timestamp`] of this node's clock.
    pub fn interception_timestamp(&self) -> Option<alloc::vec::Vec<u8>> {
        self.view().interception_timestamp()
    }

    #[cfg(feature = "codec-push")]
    /// [`NodeHlcRef::treat_timestamp`] of this node's clock.
    pub fn treat_timestamp(&self, push: &mut wz_session_core::wire::PushOwned) -> TimestampVerdict {
        self.view().treat_timestamp(push)
    }

    #[cfg(feature = "codec-push")]
    /// [`NodeHlcRef::treat_own_timestamp`] of this node's clock.
    pub fn treat_own_timestamp(
        &self,
        push: &mut wz_session_core::wire::PushOwned,
    ) -> TimestampVerdict {
        self.view().treat_own_timestamp(push)
    }

    #[cfg(feature = "codec-push")]
    /// [`NodeHlcRef::stamp_own_publication`] of this node's clock.
    pub fn stamp_own_publication<'a>(
        &self,
        push: &'a wz_session_core::wire::PushOwned,
    ) -> Option<alloc::borrow::Cow<'a, wz_session_core::wire::PushOwned>> {
        self.view().stamp_own_publication(push)
    }
}

/// The counted holder of a placed node clock: the clock moves into an allocation every clone of
/// the holder shares.
impl From<PlacedNodeHlc> for NodeHlc {
    fn from(placed: PlacedNodeHlc) -> Self {
        #[cfg(feature = "time-hlc")]
        {
            let own = placed.own.map(alloc::sync::Arc::new);
            #[cfg(feature = "pubsub-ts-stack")]
            let clock = own.clone().filter(|_| placed.stamps);
            #[cfg(not(feature = "pubsub-ts-stack"))]
            let clock = own.filter(|_| placed.stamps);
            Self {
                clock,
                #[cfg(feature = "pubsub-ts-stack")]
                interception_clock: own,
                #[cfg(all(feature = "time-hlc", feature = "codec-push"))]
                drop_future_timestamp: placed.drop_future_timestamp,
                trusted_only: placed.trusted_only,
                clock_refused: placed.clock_refused,
            }
        }
        #[cfg(not(feature = "time-hlc"))]
        {
            let _ = placed;
            Self {}
        }
    }
}

impl<'c> NodeHlcRef<'c> {
    /// The host reports that the clock follows a reference, for the first time or again after a
    /// loss. Whether it changed the clock's standing; `false` also on a node with no clock.
    pub fn report_sync_acquired(self) -> bool {
        #[cfg(feature = "time-hlc")]
        {
            self.clock
                .is_some_and(|clock| clock.standing.cell().report_sync_acquired())
        }
        #[cfg(not(feature = "time-hlc"))]
        {
            false
        }
    }

    /// The host reports that the reference is gone. With `clock-source` the clock is held over;
    /// without it, it is unsynchronised again.
    pub fn report_sync_lost(self) -> bool {
        #[cfg(feature = "time-hlc")]
        {
            self.clock
                .is_some_and(|clock| clock.standing.cell().report_sync_lost())
        }
        #[cfg(not(feature = "time-hlc"))]
        {
            false
        }
    }

    /// The host reports that its bound on running without a reference has passed.
    #[cfg(feature = "clock-source")]
    pub fn report_holdover_expired(self) -> bool {
        self.clock
            .is_some_and(|clock| clock.standing.cell().report_holdover_expired())
    }

    /// How far the clock is to be trusted now, or `None` on a node with no clock.
    #[cfg(feature = "time-hlc")]
    pub fn clock_standing(self) -> Option<wz_session_core::clock_quality::ClockQualityState> {
        self.clock.map(|clock| clock.standing.cell().state())
    }

    /// How many data messages this node passed on unstamped because the `trusted-only` policy
    /// found its clock untrusted. Zero on a node with no clock.
    pub fn unstamped(self) -> u32 {
        #[cfg(feature = "time-hlc")]
        {
            self.clock.map_or(0, |clock| {
                clock.unstamped.load(core::sync::atomic::Ordering::Relaxed)
            })
        }
        #[cfg(not(feature = "time-hlc"))]
        {
            0
        }
    }

    /// Whether the `trusted-only` policy forbids stamping now.
    #[cfg(feature = "time-hlc")]
    fn quality_forbids_stamping(self, clock: &NodeClock) -> bool {
        self.trusted_only && !clock.standing.cell().is_trusted()
    }

    /// Whether this node holds a clock — zenoh's `runtime.hlc().is_some()`.
    /// The `active <=> cfg-toggle` observable: `false` on every build without
    /// `time-hlc`, and on a `time-hlc` build whose role disables stamping.
    pub fn is_stamping(self) -> bool {
        #[cfg(feature = "time-hlc")]
        {
            self.clock.is_some()
        }
        #[cfg(not(feature = "time-hlc"))]
        {
            false
        }
    }

    /// The stamp for data this node passes on as its own (a publication of its session, a reply,
    /// a cached sample, a put it forwards), or `None` when the node does not stamp such data: its
    /// role does not, or the `clock-quality-stamping` policy is `trusted-only` and the clock is
    /// not trusted. The stamp pairs the HLC's NTP64 time word with the NODE's zid, which is what
    /// zenoh's `hlc.new_timestamp()` carries (the HLC's `uhlc::ID` IS the node zid).
    ///
    /// The policy is here and not in the clock because upstream decides at the place that stamps:
    /// its clock always gives a time (`uhlc`'s `HLC::new_timestamp`), and each stamper decides
    /// whether to take one (`treat_timestamp!` in the dispatcher, `resolve_put` for a publication
    /// of the session). A caller that reads the clock for itself (`Session::new_timestamp`, the
    /// clock a session lends) takes [`Self::clock_stamp`].
    ///
    /// Successive calls strictly increase even within one physical instant —
    /// that is the logical counter in the low `uhlc::CSIZE` bits of the NTP64
    /// fraction, and it is the whole reason a node prefers this over the bare
    /// wall clock.
    pub fn stamp(self) -> Option<wz_session_core::sample::TimestampHint> {
        match self.data_stamp() {
            DataStamp::Stamped(stamp) => Some(stamp),
            DataStamp::Withheld | DataStamp::NoClock => None,
        }
    }

    /// [`Self::stamp`] with the reason when there is none: whether the `trusted-only` policy
    /// withheld it, or the node holds no clock that can say the time. The policy is read once, so
    /// a standing reported in between cannot make the answer and its reason disagree.
    pub fn data_stamp(self) -> DataStamp {
        #[cfg(feature = "time-hlc")]
        {
            let Some(clock) = self.clock else {
                return DataStamp::NoClock;
            };
            if self.quality_forbids_stamping(clock) {
                return DataStamp::Withheld;
            }
        }
        match self.clock_stamp() {
            Some(stamp) => DataStamp::Stamped(stamp),
            None => DataStamp::NoClock,
        }
    }

    /// The next timestamp of this node's clock, for a caller that reads the clock for itself
    /// (upstream's `runtime.hlc()` followed by `new_timestamp`), or `None` when the node holds no
    /// clock. No stamping policy is applied: the policy is the stamper's ([`Self::stamp`]).
    ///
    /// A source that cannot say what time it is stamps nothing: a node that does not know the date
    /// does not invent one, and its caller falls back as it does for a node with no clock.
    pub fn clock_stamp(self) -> Option<wz_session_core::sample::TimestampHint> {
        #[cfg(feature = "time-hlc")]
        {
            let clock = self.clock?;
            let time = clock.hlc.new_timestamp().ok()?.as_word();
            Some(wz_session_core::sample::TimestampHint {
                time,
                zid: clock.zid.clone(),
            })
        }
        #[cfg(not(feature = "time-hlc"))]
        {
            None
        }
    }

    /// [`Self::clock_stamp`] with the reading it was made of and without the identity, for a caller
    /// that puts its own identity on the stamp and has more to judge at the same instant
    /// ([`Self::absorb_word_at`]). The source is read once.
    pub fn read_stamp(self) -> Option<ClockReading> {
        #[cfg(feature = "time-hlc")]
        {
            let clock = self.clock?;
            let now = clock.hlc.read().ok()?;
            Some(ClockReading {
                now: now.as_word(),
                stamp: clock.hlc.core().new_timestamp(now).as_word(),
            })
        }
        #[cfg(not(feature = "time-hlc"))]
        {
            None
        }
    }

    /// Whether every stamp this clock gives from now on is above `word`: its last stamp is at
    /// `word` or past it. `false` for a node that holds no clock. The source is not read.
    pub fn is_past(self, word: u64) -> bool {
        #[cfg(feature = "time-hlc")]
        {
            self.clock
                .and_then(|clock| clock.hlc.core().last())
                .is_some_and(|last| last.as_word() >= word)
        }
        #[cfg(not(feature = "time-hlc"))]
        {
            let _ = word;
            false
        }
    }

    /// The next stamp of this node's clock, as its time word, for a caller that holds the clock
    /// itself as upstream's crates hold `uhlc`'s (`HLC::new_timestamp`), or `None` for a node that
    /// holds no clock.
    ///
    /// It is the clock and not the policy over it, as `uhlc`'s `HLC::new_timestamp` always gives a
    /// time: the `trusted-only` policy belongs to the places that stamp data the node passes on
    /// ([`Self::stamp`]). A source that cannot say what time it is reads as a time behind every
    /// stamp, so the stamp is the last one plus one: what `uhlc` gives for a physical clock that
    /// reads behind.
    pub fn next_word(self) -> Option<u64> {
        #[cfg(feature = "time-hlc")]
        {
            let clock = self.clock?;
            let stamp = match clock.hlc.new_timestamp() {
                Ok(stamp) => stamp,
                Err(_) => clock
                    .hlc
                    .core()
                    .new_timestamp(wz_session_core::ntp64::Ntp64::from_word(0)),
            };
            Some(stamp.as_word())
        }
        #[cfg(not(feature = "time-hlc"))]
        {
            None
        }
    }

    /// Absorb a remote time word into this node's clock, as upstream's crates do with
    /// `HLC::update_with_timestamp`: `Some(true)` when it is taken, `Some(false)` when it is more
    /// than [`Self::max_delta_word`] ahead of the clock's reading and is refused (the clock is then
    /// unchanged), `None` for a node that holds no clock. A source that cannot be read reads as a
    /// time behind every stamp, as in [`Self::next_word`], so a remote time beyond the bound of
    /// that is refused.
    pub fn absorb_word(self, remote: u64) -> Option<bool> {
        #[cfg(feature = "time-hlc")]
        {
            let now = self
                .clock?
                .hlc
                .read()
                .unwrap_or(wz_session_core::ntp64::Ntp64::from_word(0));
            self.absorb_word_at(remote, now.as_word())
        }
        #[cfg(not(feature = "time-hlc"))]
        {
            let _ = remote;
            None
        }
    }

    /// [`Self::absorb_word`] at the instant `now`, which the caller has read already: the bound is
    /// judged against that reading and the source is not read.
    pub fn absorb_word_at(self, remote: u64, now: u64) -> Option<bool> {
        #[cfg(feature = "time-hlc")]
        {
            use wz_session_core::ntp64::Ntp64;
            let hlc = &self.clock?.hlc;
            let verdict = hlc.core().update_with_timestamp(
                Ntp64::from_word(now),
                Ntp64::from_word(remote),
                hlc.max_delta(),
            );
            Some(verdict.is_ok())
        }
        #[cfg(not(feature = "time-hlc"))]
        {
            let _ = (remote, now);
            None
        }
    }

    /// How far ahead of the clock's reading a remote time word may be before
    /// [`Self::absorb_word`] refuses it, as a word: `uhlc`'s `HLC::get_delta`. `None` for a node
    /// that holds no clock.
    pub fn max_delta_word(self) -> Option<u64> {
        #[cfg(feature = "time-hlc")]
        {
            Some(self.clock?.hlc.max_delta().as_word())
        }
        #[cfg(not(feature = "time-hlc"))]
        {
            None
        }
    }

    /// The identity this node's stamps carry, the zid it was built with: the `uhlc::ID` of
    /// upstream's clock. `None` for a node that holds no clock.
    pub fn stamp_zid(self) -> Option<&'c [u8]> {
        #[cfg(feature = "time-hlc")]
        {
            Some(self.clock?.zid.as_slice())
        }
        #[cfg(not(feature = "time-hlc"))]
        {
            None
        }
    }

    /// A timestamp for an interception of a timestamp stack, in the form the stack holds it: the
    /// next stamp of the clock of the node, with the zid of the node, or `None` for a node built
    /// with no identity or with one no timestamp carries, and for a time source that cannot say what
    /// time it is.
    ///
    /// Unlike [`Self::stamp`] this is not gated by the role: upstream records an interception of
    /// a peer or a client with the HLC it falls back to (a lazy one seeded with the zid) when the
    /// node has none, so a node that does not stamp its data still stamps its stack. Nor does the
    /// `trusted-only` policy refuse it; the policy is about the data a node passes on as its own.
    #[cfg(feature = "pubsub-ts-stack")]
    pub fn interception_timestamp(self) -> Option<alloc::vec::Vec<u8>> {
        let clock = self.interception_clock?;
        let time = clock.hlc.new_timestamp().ok()?.as_word();
        Some(wz_session_core::ts_stack::timestamp_bytes(time, &clock.zid))
    }

    /// R311y450 — the forward-path stamp: zenoh's `treat_timestamp!` macro
    /// (`zenoh/src/net/routing/dispatcher/pubsub.rs:176-210`), applied to a Push
    /// this node is about to forward.
    ///
    /// Three branches, and the split matters:
    ///
    /// - No clock (role gate off, or `time-hlc` absent) → the Push passes
    ///   through UNTOUCHED, byte-identical to a build without this seam. This is
    ///   the default on a peer / client.
    /// - Put with NO timestamp → mint one ("Timestamp not present; add one",
    ///   `pubsub.rs:203-205`). This is the branch a foreign subscriber can
    ///   witness: a Put that entered the node bare leaves it stamped.
    /// - Put WITH a timestamp → ABSORB it into the clock
    ///   (`hlc.update_with_timestamp`, `pubsub.rs:184`), so this node's future
    ///   stamps sort after a timestamp it has relayed. On the error return
    ///   (the peer's timestamp is further ahead than uhlc's drift bound) zenoh
    ///   branches on `drop_future_timestamp`. wz implements BOTH arms: `false`
    ///   REPLACES the timestamp, which is zenoh's shipped default
    ///   (`DEFAULT_CONFIG.json5:207-209`, "If set to false (default), messages
    ///   with timestamps in the future are retimestamped"), and `true` DROPS the
    ///   message — reported to the caller as [`TimestampVerdict::Drop`].
    ///
    ///   ⛔ R2626 CORRECTED THE REASON THIS ARM WAS MISSING, and the correction
    ///   is worth keeping because the argument was load-bearing for rounds. This
    ///   comment used to say the `true` arm was "NOT implemented and NOT exposed
    ///   as a knob: nothing in the oracle inventory can drive a future timestamp
    ///   past the drift bound, so a config field for it would be inert by
    ///   construction". That is a hand-written list of oracle BINARIES standing
    ///   in for a population — the population is what upstream's API can be made
    ///   to do, and its publisher builder takes an arbitrary `uhlc::Timestamp`.
    ///   R2624 built the counterexample (`oracles/future-stamp`), so the knob is
    ///   witnessable rather than inert, and R2626 built it.
    ///
    /// A `Del` body is left alone, faithfully — zenoh guards the whole macro on
    /// `if let PushBody::Put(data)` (`pubsub.rs:181`).
    ///
    /// Call ONCE per Push, and only once its route has a destination: every
    /// egress leg must carry the SAME timestamp, and a Put routed nowhere is not
    /// looked at. zenoh treats the timestamp inside `if !route.is_empty()` and
    /// fans the one stamped `msg` out to all of `route`. A forwarder takes it
    /// through [`ForwardStamp`], which holds both rules.
    #[cfg(feature = "codec-push")]
    pub fn treat_timestamp(self, push: &mut wz_session_core::wire::PushOwned) -> TimestampVerdict {
        self.treat_timestamp_of(push, false)
    }

    /// [`treat_timestamp`](Self::treat_timestamp) for the publication of this node's own
    /// session: a delete is stamped as a put is, because the session that publishes it gives it a
    /// time from its clock, whichever kind it is, where a router stamps only the puts it relays.
    #[cfg(feature = "codec-push")]
    pub fn treat_own_timestamp(
        self,
        push: &mut wz_session_core::wire::PushOwned,
    ) -> TimestampVerdict {
        self.treat_timestamp_of(push, true)
    }

    /// The verdict on `push`, a delete included only when `stamps_deletes`, written into it.
    #[cfg(feature = "codec-push")]
    fn treat_timestamp_of(
        self,
        push: &mut wz_session_core::wire::PushOwned,
        stamps_deletes: bool,
    ) -> TimestampVerdict {
        let applies = stamps_deletes || wz_session_core::push_build::push_is_put(push);
        // The publication of the node's own session carries its time on a delete as on a put.
        let carried = if stamps_deletes {
            wz_session_core::push_build::read_publication_timestamp(push)
        } else {
            wz_session_core::push_build::read_push_timestamp(push)
        };
        let Some(stamp) = self.verdict_on(applies, carried) else {
            return TimestampVerdict::Drop;
        };
        if let Some(stamp) = stamp {
            let _ = if stamps_deletes {
                wz_session_core::push_build::set_publication_timestamp(push, &stamp)
            } else {
                wz_session_core::push_build::set_push_timestamp(push, &stamp)
            };
        }
        TimestampVerdict::Relay
    }

    /// The verdict on a message that carries `carried`, one this node stamps only when `applies`:
    /// `None` to drop it, else the timestamp to write into it, `None` inside to send it as it came.
    /// An absorb moves the clock, so it is asked once per message.
    #[cfg(feature = "codec-push")]
    fn verdict_on(
        self,
        applies: bool,
        carried: Option<wz_session_core::sample::TimestampHint>,
    ) -> Option<Option<wz_session_core::sample::TimestampHint>> {
        #[cfg(feature = "time-hlc")]
        {
            let Some(clock) = self.clock else {
                return Some(None);
            };
            if !applies {
                return Some(None);
            }
            // `trusted-only`: a clock that is not to be trusted neither stamps nor judges. The Put
            // goes on exactly as it came, with whatever timestamp it carries, and is counted.
            if self.quality_forbids_stamping(clock) {
                clock
                    .unstamped
                    .fetch_add(1, core::sync::atomic::Ordering::Relaxed);
                return Some(None);
            }
            if let Some(inbound) = carried {
                match clock
                    .hlc
                    .update_with_timestamp(wz_session_core::ntp64::Ntp64::from_word(inbound.time))
                {
                    Ok(Ok(())) => return Some(None),
                    // A clock that cannot say what time it is cannot judge the timestamp either:
                    // the message goes on as it came, neither dropped for a reading this node
                    // could not take nor re-stamped from a date it does not know.
                    Err(_) => return Some(None),
                    Ok(Err(_)) => {}
                }
                // Absorb rejected the inbound timestamp (beyond the drift
                // bound). This is the ONLY arm either branch of
                // `drop_future_timestamp` can reach: a bare Put is always
                // stamped below, and an accepted timestamp already returned.
                if self.drop_future_timestamp {
                    return None;
                }
                // zenoh's default `false` arm replaces rather than dropping.
            }
            Some(self.stamp())
        }
        #[cfg(not(feature = "time-hlc"))]
        {
            let _ = (applies, carried);
            Some(None)
        }
    }

    /// [`verdict_on`](Self::verdict_on) of a Push this node relays, stamped only when it is a Put
    /// ([`treat_timestamp`](Self::treat_timestamp)): as it came when this node does not stamp. Reached
    /// only through [`ForwardStamp`], so the single stamp point is one function and is taken when a
    /// route has a destination, not before.
    #[cfg(feature = "codec-push")]
    fn relay_verdict(
        self,
        received: RoutedPush<'_, '_>,
    ) -> Option<Option<wz_session_core::sample::TimestampHint>> {
        self.treat_received(received.is_put(), received.timestamp())
    }

    /// The verdict on a message this node received, a Put when `is_put`, which carries `carried`:
    /// `treat_timestamp`'s rule over the message's parts, for a receiver
    /// that hands the message on as it lies and writes no Push. `None` to drop it, else the
    /// timestamp it is handed with, `None` inside to hand it as it came: always so where this node
    /// does not stamp, and for a delete.
    #[cfg(feature = "codec-push")]
    pub fn treat_received(
        self,
        is_put: bool,
        carried: Option<wz_session_core::sample::TimestampHint>,
    ) -> Option<Option<wz_session_core::sample::TimestampHint>> {
        if !self.is_stamping() {
            return Some(None);
        }
        self.verdict_on(is_put, carried)
    }

    /// The forward-path stamp over a borrowed Push for the publication of this node's own
    /// session: a delete is stamped too ([`treat_own_timestamp`](Self::treat_own_timestamp)), and
    /// it is stamped when it is published, whatever it is then routed to, as upstream's session
    /// gives a publication its time before handing it to the router
    /// (`zenoh/src/api/session.rs` @ `let timestamp = timestamp.or_else(|| self.0.runtime.new_timestamp());`).
    /// What it returns is routed as a [`ForwardStamp::settled`] Push.
    #[cfg(feature = "codec-push")]
    pub fn stamp_own_publication<'a>(
        self,
        push: &'a wz_session_core::wire::PushOwned,
    ) -> Option<alloc::borrow::Cow<'a, wz_session_core::wire::PushOwned>> {
        if !self.is_stamping() {
            return Some(alloc::borrow::Cow::Borrowed(push));
        }
        let mut carrier = push.clone();
        match self.treat_own_timestamp(&mut carrier) {
            TimestampVerdict::Drop => None,
            TimestampVerdict::Relay => Some(alloc::borrow::Cow::Owned(carrier)),
        }
    }
}

/// The forward-path stamp of one Push a node routes, taken at most once, by the first route
/// that has a destination for it ([`for_relay`](Self::for_relay)).
///
/// Upstream treats the timestamp of a routed Put only once its route is known not to be empty
/// (`zenoh/src/net/routing/dispatcher/pubsub.rs` @ `if !route.is_empty() {`), so a Put routed
/// nowhere is neither stamped nor absorbed, and an absorb is what moves the node's clock: taken
/// for such a Put, the stamps the node gives afterwards would sort after a time that reached no
/// one. A forwarder that computes its route in several blocks, one after another, cannot know at
/// its head whether any will have a destination; each block asks for the stamp once its own route
/// has one, and the first to ask takes it. Every later block is given the same Push, so one Put
/// still carries one timestamp to every destination, and the drop verdict is given to every
/// block the same way, so a dropped Put reaches no destination, as upstream's `return` reaches
/// none.
///
/// The Push is held as the receive read it ([`RoutedPush`]): a route reads its facts off that, and
/// the stamp is a verdict on those facts. Every destination is sent the Push relayed from the bytes
/// it came as, with the stamp written in ([`for_relay`](Self::for_relay)).
#[cfg(feature = "codec-push")]
pub struct ForwardStamp<'a, 'f: 'a> {
    /// The clock that stamps, `None` for a Push whose stamp is settled already.
    node: Option<NodeHlcRef<'a>>,
    received: RoutedPush<'a, 'f>,
    /// The verdict, taken once: `None` for a dropped Push, else the timestamp written into it,
    /// `None` inside for a Push sent as it came.
    verdict: core::cell::OnceCell<Option<Option<wz_session_core::sample::TimestampHint>>>,
}

#[cfg(feature = "codec-push")]
impl<'a, 'f: 'a> ForwardStamp<'a, 'f> {
    /// The stamp `node` owes `received`, a Push it relays, not taken yet.
    pub fn relayed(node: &'a NodeHlc, received: RoutedPush<'a, 'f>) -> Self {
        Self {
            node: Some(node.view()),
            received,
            verdict: core::cell::OnceCell::new(),
        }
    }

    /// `push`, whose stamp is settled already: the publication of the node's own session, which
    /// is stamped when it is published ([`NodeHlc::stamp_own_publication`]) and is routed as it
    /// is.
    pub fn settled(push: &'a wz_session_core::wire::PushOwned) -> Self {
        Self {
            node: None,
            received: RoutedPush::Held(push),
            verdict: core::cell::OnceCell::from(Some(None)),
        }
    }

    /// The Push as it arrived, which a route is computed on: the stamp changes its timestamp and
    /// nothing a route reads.
    pub fn received(&self) -> RoutedPush<'a, 'f> {
        self.received
    }

    /// The timestamp of the Push as it is routed so far, which a line of the routing log names it
    /// by: the stamp once a route took it and it stamped the Push, as it arrived otherwise.
    pub fn routed_timestamp(&self) -> Option<wz_session_core::sample::TimestampHint> {
        match self.verdict.get() {
            Some(Some(Some(stamp))) => Some(stamp.clone()),
            _ => self.received.timestamp(),
        }
    }

    /// The verdict, taken on the first call and the same on every later one.
    fn verdict(&self) -> &Option<Option<wz_session_core::sample::TimestampHint>> {
        self.verdict.get_or_init(|| match self.node {
            Some(node) => node.relay_verdict(self.received),
            None => Some(None),
        })
    }

    /// The Push as it is relayed under `keyexpr`, rewritten by `rewrite` and stamped, made from the
    /// bytes it arrived as
    /// ([`RelayPush::of`](wz_session_core::encoded_push::RelayPush::of)), or `None` when the node
    /// drops it or no literal carries `keyexpr`. The first call takes the stamp, and every later one is
    /// given the same.
    pub fn for_relay(
        &self,
        keyexpr: &'a str,
        rewrite: wz_session_core::encoded_push::Rewrite,
    ) -> Option<wz_session_core::encoded_push::RelayPush<'a>> {
        let stamp = self.verdict().clone()?;
        wz_session_core::encoded_push::RelayPush::of(self.received, keyexpr, stamp, rewrite).ok()
    }

    /// Take the stamp for a route that has destinations it then sends nothing to, as upstream's
    /// stamp is taken for a route before its filters turn faces away. Whether the Push is relayed.
    pub fn take(&self) -> bool {
        self.verdict().is_some()
    }

    /// Whether a route has taken the stamp, or it was settled when this was made.
    pub fn is_taken(&self) -> bool {
        self.verdict.get().is_some()
    }
}

/// The node's clock is what stamps a reply its handler gave no timestamp (the
/// `reply-auto-timestamp` policy): the same [`NodeHlc::stamp`] a publisher's auto-stamp takes, so
/// a node with no clock, or whose clock does not know the date or is not trusted to stamp, stamps
/// nothing, and a node's replies and its puts are ordered by one clock.
impl wz_session_core::reply_stage::ReplyClock for NodeHlc {
    fn next_stamp(&self) -> Option<wz_session_core::reply_stage::ReplyStamp> {
        let hint = self.stamp()?;
        // The hint's id is at most the sixteen bytes a reply stamp holds, so this is never `None`
        // for a stamp the clock gave.
        wz_session_core::reply_stage::ReplyStamp::new(hint.time, &hint.zid)
    }
}

impl core::fmt::Debug for NodeHlc {
    /// Prints the OBSERVABLE state (does this node stamp) rather than the
    /// clock's interior, which is a word that live stamping is advancing.
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("NodeHlc")
            .field("stamping", &self.is_stamping())
            .field("clock_refused", &self.clock_refused())
            .finish()
    }
}

impl core::fmt::Debug for PlacedNodeHlc {
    /// As [`NodeHlc`]'s.
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("PlacedNodeHlc")
            .field("stamping", &self.view().is_stamping())
            .field("clock_refused", &self.clock_refused())
            .finish()
    }
}

impl core::fmt::Debug for NodeHlcRef<'_> {
    /// As [`NodeHlc`]'s.
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("NodeHlcRef")
            .field("stamping", &self.is_stamping())
            .finish()
    }
}

/// Assemble one node clock over an injectable time `source`.
///
/// The source is a parameter for one reason, and it is a testing reason
/// worth stating: with the REAL wall clock, two independently built HLCs still
/// produce a strictly increasing interleaved sequence, because the physical
/// clock advances between reads and masks the fork. Only a FROZEN clock isolates
/// the shared logical counter, so only a frozen clock can tell "one shared
/// clock" apart from "two clocks with one identity" — the precise defect R311y450
/// removes. A test that cannot make that distinction would pass on the broken
/// code, which is worse than no test.
///
/// The arithmetic is [`wz_session_core::hlc::HlcCore`], `uhlc`'s rules in one atomic word, held to
/// `uhlc` by the differential test in `tests/hlc_core_agrees_with_uhlc.rs`. Its stamp carries no
/// identity: the node's zid rides beside the time word, as it did with `uhlc`, whose own id was
/// never read here.
#[cfg(feature = "time-hlc")]
fn build_clock(
    zid: wz_session_core::sample::TimestampZid,
    source: NodeEpoch,
    standing: StandingHome,
    max_delta: wz_session_core::ntp64::Ntp64,
) -> NodeClock {
    NodeClock {
        hlc: wz_session_core::hlc::Hlc::new(source, max_delta),
        zid,
        standing,
        unstamped: core::sync::atomic::AtomicU32::new(0),
    }
}

#[cfg(test)]
mod tests;
