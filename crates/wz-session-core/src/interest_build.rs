// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! Outbound INTEREST network-message builders.
//!
//! `build_interest_liveliness_subscriber` / `build_interest_liveliness_get`
//! construct the `InterestOwned` codec struct for the liveliness-token
//! subscribe (FUTURE) and one-shot GET (CURRENT) paths — both routed through
//! `build_interest_asked`, the one builder of what a session asks of its own —
//! and `build_interest_final` the matching terminator. Pure wz-codecs
//! constructors — no runtime / no FSM coupling; the transport-`Frame`
//! envelope is applied separately by `frame_encode::encode_frame_with_interest`.
//!
//! Hoisted from `wz-runtime-tokio::session_glue` so both runtime profiles
//! share one INTEREST-builder SSOT — the MCU `#![no_std]` profile cannot
//! depend on the tokio crate. `InterestOwned` output, so alloc-gated; the
//! builders carry no codec feature gate (mirroring the ungated
//! `frame_encode::encode_frame_with_interest`).

#[cfg(feature = "alloc")]
use sce_forge_runtime::codec::{CodecError, Maybe};
use wz_codecs::interest::InterestHeaderCOrF;
use wz_codecs::wire_const;

#[cfg(feature = "session-multicast")]
use crate::multicast_dispatch::GROUP_ASK;
#[cfg(feature = "alloc")]
use crate::policy::InterestForm;
use crate::policy::{LivelinessInterestKeyexprs, LivelinessInterestQos};

#[cfg(feature = "alloc")]
use crate::transport_profile::owned::InterestOwned;
#[cfg(feature = "alloc")]
use wz_codecs::interest_body::InterestBodyOwned;
#[cfg(feature = "alloc")]
use wz_codecs::wireexpr::{WireexprOwned, WireexprOwnedVariant};
#[cfg(feature = "alloc")]
use wz_codecs::wireexpr_local::WireexprLocalOwned;
#[cfg(feature = "alloc")]
use wz_codecs::wireexpr_nonlocal::WireexprNonlocalOwned;

/// R279 — build an `Interest` network-message that subscribes to the
/// peer's `DeclToken` / `UndeclToken` stream restricted to a specific
/// keyexpr. Mirrors zenoh-pico `_z_n_interest_encode` at
/// `vendor/zenoh-pico/src/protocol/codec/network.c:452-486` invoked
/// from `_z_register_liveliness_subscriber` with
/// `flags = KEYEXPRS | TOKENS | RESTRICTED | FUTURE [| CURRENT]`
/// (`vendor/zenoh-pico/src/net/liveliness.c:169-198` via
/// `vendor/zenoh-pico/src/session/interest.c:204-209`).
///
/// Wire shape (composed by `Interest::encode` from the
/// `sources/codecs/interest.scxml` envelope + `interest_body.scxml`
/// inner body):
///
/// ```text
///   [outer header = N_MID_INTEREST (0x19)
///                    | (history ? 0x20 : 0)   // C = CURRENT
///                    | 0x40                    // F = FUTURE
///                    | (Z extensions = 0 here)]
///   VLE(interest_id)
///   [InterestBody.header = 0x01 (KE) | 0x08 (TO) | 0x10 (R)
///                          | (suffix.is_some() ? 0x20 : 0) // N
///                          | 0x40                           // M (Local)
///                          ]
///   wireexpr.encode  (id VLE + optional suffix_len VLE + suffix bytes)
/// ```
///
/// N/M bit positions on `InterestBody.header` (bits 5 and 6) coincide
/// with the C/F bit positions on the outer `Interest.header` — that
/// is intentional and matches zenoh-pico's `_Z_INTEREST_FLAG_COPY_MASK
/// = 0x9F` reorder at `vendor/zenoh-pico/src/protocol/codec/interest.c:37`:
/// the encoder hoists C/F to the outer header, clears them from the
/// body, and stores N/M (wireexpr codec flags) at the freed positions.
/// The two `header` bytes are distinct wire bytes so the apparent
/// overload causes no collision; the body carrier owns its own bit
/// layout per `interest_body.scxml::header` flags carrier definition.
///
/// `history = true` instructs the peer to immediately replay the
/// current matching `DeclToken` set (zenoh-pico's
/// `_z_liveliness_subscription_trigger_history` fires after the
/// register call); `history = false` only registers for future
/// events. The `FUTURE` (F) bit is always set — a wz liveliness
/// subscriber that does not want future events would
/// `Self::send_interest_final` immediately after the declare and
/// the peer would remove the interest before any future event
/// arrives, which is the wrong shape (use a one-shot Query path for
/// "current matching set only").
///
/// `keyexpr_mapping_id == 0` with `keyexpr_suffix = Some(s)` targets
/// a literal keyexpr. Pure-alias (mapping_id != 0, suffix=None) and
/// composite (mapping_id != 0, suffix=Some) forms emit via the
/// `Local` wireexpr arm; the `Nonlocal` arm (M=0) for keyexprs
/// rooted in the peer's mapping table is reserved for a future
/// `_nonlocal` companion builder mirroring the DECLARE pattern.
#[cfg(feature = "alloc")]
pub fn build_interest_liveliness_subscriber(
    interest_id: u64,
    history: bool,
    keyexpr_mapping_id: crate::wire_id::ExprId,
    keyexpr_suffix: Option<&str>,
) -> Result<InterestOwned, CodecError> {
    build_interest_liveliness_subscriber_asking(
        interest_id,
        history,
        LivelinessInterestKeyexprs::Ask,
        keyexpr_mapping_id,
        keyexpr_suffix,
    )
}

/// [`build_interest_liveliness_subscriber`] asking for the kinds `keyexprs` names
/// ([`InterestAsk::wire_kinds`]), with the QoS extension zenoh's API writes
/// (`liveliness-interest-qos` = `carry`).
#[cfg(feature = "alloc")]
pub fn build_interest_liveliness_subscriber_asking(
    interest_id: u64,
    history: bool,
    keyexprs: LivelinessInterestKeyexprs,
    keyexpr_mapping_id: crate::wire_id::ExprId,
    keyexpr_suffix: Option<&str>,
) -> Result<InterestOwned, CodecError> {
    // A liveliness subscriber always asks for what is to come (the subscription
    // stays live for subsequent peer declarations); CURRENT mirrors the
    // `history` replay request.
    build_interest_asked(
        interest_id,
        InterestAsk::tokens(/*current=*/ history, /*future=*/ true),
        InterestForm {
            keyexprs,
            qos: LivelinessInterestQos::Carry,
        },
        keyexpr_mapping_id,
        keyexpr_suffix,
    )
}

/// Build a one-shot liveliness GET (snapshot) `Interest`: CURRENT set,
/// FUTURE clear, restricted to the attached keyexpr. The peer replies
/// with the currently-alive matching tokens (`interest_id`-tagged
/// `Declare(DeclToken)`) terminated by an `interest_id`-tagged
/// `Declare(DeclFinal)`, then — because FUTURE is clear — drops the
/// interest without streaming future events. Mirrors zenoh-pico's
/// `_z_liveliness_query` flags
/// (`KEYEXPRS | TOKENS | RESTRICTED | CURRENT`,
/// `vendor/zenoh-pico/src/net/liveliness.c:350-352`). Shares the
/// body-header flag composition with
/// [`build_interest_liveliness_subscriber`] via
/// [`build_interest_asked`] (one SSOT; the two differ in the outer C / F
/// bits and in the `ext_qos` the subscriber's alone carries).
#[cfg(feature = "alloc")]
pub fn build_interest_liveliness_get(
    interest_id: u64,
    keyexpr_mapping_id: crate::wire_id::ExprId,
    keyexpr_suffix: Option<&str>,
) -> Result<InterestOwned, CodecError> {
    build_interest_liveliness_get_asking(
        interest_id,
        LivelinessInterestKeyexprs::Ask,
        keyexpr_mapping_id,
        keyexpr_suffix,
    )
}

/// [`build_interest_liveliness_get`] asking for the kinds `keyexprs` names
/// ([`InterestAsk::wire_kinds`]): what a session sends under its `liveliness-interest-keyexprs`.
#[cfg(feature = "alloc")]
pub fn build_interest_liveliness_get_asking(
    interest_id: u64,
    keyexprs: LivelinessInterestKeyexprs,
    keyexpr_mapping_id: crate::wire_id::ExprId,
    keyexpr_suffix: Option<&str>,
) -> Result<InterestOwned, CodecError> {
    build_interest_asked(
        interest_id,
        InterestAsk::tokens(/*current=*/ true, /*future=*/ false),
        InterestForm {
            keyexprs,
            qos: LivelinessInterestQos::Carry,
        },
        keyexpr_mapping_id,
        keyexpr_suffix,
    )
}

/// R2316 — the ROUTER-plane copy of a downstream client's CURRENT token
/// interest: what this node re-emits UPSTREAM on that client's behalf, as
/// opposed to what it originates for an api caller of its own.
///
/// WHY A SEPARATE BUILDER, and not a reuse of the two above. The plane is what
/// decides `ext_qos`, and the two planes decide it differently, so no single
/// builder can be right for both. Upstream leaves it at `QoSType::DEFAULT` on
/// six of its seven api-level Interests and stamps it on the seventh, the
/// liveliness subscriber — `zenoh/src/api/session.rs`
/// @ `ext_qos: interest::ext::QoSType::INTEREST`, which occurs there exactly
/// once. A routing HAT stamps it on ALL SIX of its propagation sites with no
/// exception: the same needle occurs three times in
/// `zenoh/src/net/routing/hat/client/interests.rs`
/// @ `ext_qos: interest::ext::QoSType::INTEREST` and three more in
/// `zenoh/src/net/routing/hat/peer/interests.rs`
/// @ `ext_qos: interest::ext::QoSType::INTEREST`, the CURRENT-only mode the
/// api plane emits bare included. The propagation this serves used to reach
/// for [`build_interest_liveliness_subscriber`] for its `CurrentFuture` arm
/// and [`build_interest_liveliness_get`] for its `Current` arm, which made the
/// first arm right BY ACCIDENT (it inherited a stamp meant for the api plane)
/// and the second arm wrong: a propagated CURRENT copy left this tree with no
/// `ext_qos` at all where every upstream hat writes one.
///
/// `QOS_DECLARE` is the constant applied, and it is upstream's `INTEREST`
/// value: `QoSType::INTEREST` and `QoSType::DECLARE` are both
/// `Priority::Control` with `CongestionControl::Block`, because
/// `commons/zenoh-protocol/src/core/mod.rs`
/// @ `pub const DEFAULT_INTEREST: Self = Self::Block;` sits beside the same
/// declaration for `DEFAULT_DECLARE`. The names differ upstream and the byte
/// does not; wz holds one constant for the byte.
///
/// `current_future` is the caller's own mode, propagated rather than
/// re-decided: the hat forwards `zenoh/src/net/routing/hat/peer/interests.rs`
/// @ `mode: msg.mode` unchanged, so CURRENT is never narrowed away — C is
/// unconditionally set here and only F follows the flag.
///
/// `kinds` is the downstream interest's own kind set, propagated as the mode
/// is (R2903): the pin forwards `options: msg.options` unchanged
/// (`zenoh/src/net/routing/hat/peer/interests.rs` @ `options: msg.options,`).
/// So `K` is written only where `kinds` names it, as for
/// [`build_interest_exact`]: a downstream that asked for no key expression
/// declarations is not made to ask its gateway for them.
///
/// `keyexpr: None` propagates an UNRESTRICTED interest (R2614) — the copy of a
/// downstream interest that itself carried no keyexpr. The broker used to
/// decline that case outright, which was defensible only while the dump leg
/// declined it too; now that the dump answers it, refusing to propagate would
/// leave this node answering from what it happens to hold while never asking
/// the upstreams that hold the rest.
///
/// `aggregate` is the downstream interest's `A` bit, CARRIED rather than
/// decided (R2903). [`InterestKinds`] keeps it out of wz's own originations
/// because wz stages no aggregate reply, and that reason does not reach a
/// broker: here the UPSTREAM aggregates, and the downstream matches the answer
/// by it. zenoh-pico's write filter asks with `A` set and matches an aggregate
/// interest's replies by keyexpr EQUALITY with its own key
/// (`vendor/zenoh-pico/src/net/filtering.c` @
/// `flags |= _Z_INTEREST_FLAG_KEYEXPRS | _Z_INTEREST_FLAG_AGGREGATE | _Z_INTEREST_FLAG_FUTURE;`),
/// so a copy that dropped the bit drew a gateway answer under the gateway's own
/// wider key, which the filter never matched and never opened on.
#[cfg(feature = "alloc")]
pub fn build_interest_propagated(
    interest_id: u64,
    kinds: InterestKinds,
    aggregate: bool,
    current_future: bool,
    keyexpr: Option<(crate::wire_id::ExprId, Option<&str>)>,
) -> Result<InterestOwned, CodecError> {
    build_interest_propagated_as(
        interest_id,
        kinds,
        aggregate,
        /*current=*/ true,
        /*future=*/ current_future,
        keyexpr,
    )
}

/// [`build_interest_propagated`] in the mode the downstream interest was sent in, `Future`
/// (`current` clear) included: the pin's peer hat routes a client's `Future` and `CurrentFuture`
/// interests to its gateways in their own mode (`zenoh/src/net/routing/hat/peer/interests.rs` @
/// `mode: msg.mode,`), stamped as every propagated interest is.
#[cfg(feature = "alloc")]
pub fn build_interest_propagated_as(
    interest_id: u64,
    kinds: InterestKinds,
    aggregate: bool,
    current: bool,
    future: bool,
    keyexpr: Option<(crate::wire_id::ExprId, Option<&str>)>,
) -> Result<InterestOwned, CodecError> {
    let mut interest = build_interest_of_kinds(interest_id, kinds, current, future, keyexpr)?;
    if aggregate {
        ask_aggregated(&mut interest);
    }
    crate::declare_ext_qos::set_interest_qos(&mut interest, crate::declare_ext_qos::QOS_DECLARE)?;
    Ok(interest)
}

/// The `A` (AGGREGATE) bit of the `InterestBody` header: the mask the generated
/// `InterestBodyOwned::ag` reads (`out/wz-codecs/interest_body.rs`) and
/// zenoh-pico's `_Z_INTEREST_FLAG_AGGREGATE` (`1 << 7`). Private and written
/// only by [`ask_aggregated`]; the generated owned body has no setter
/// for it. wz's own originations leave it clear unless a caller asks, through
/// [`build_interest_kinds_with_aggregate`], to be answered the way a zenoh-pico
/// client is (see [`InterestKinds`]).
const INTEREST_BODY_AGGREGATE: u8 = 0x80;

/// WHICH DECLARATION KINDS an `Interest` asks the peer for — the `K`, `S`, `Q`
/// and `T` bits of the `InterestBody` header, and nothing else.
///
/// The kind bits are the ONLY part of that header a caller chooses. `R`
/// (bit 4) follows from whether the builder attaches a keyexpr, and
/// `N` / `M` are derived from the wireexpr the builder composes — deriving
/// them rather than accepting them is what zenoh does too, in
/// `Interest::options` (`zenoh-protocol/src/network/interest.rs:198-209`,
/// which adds `RESTRICTED` / `NAMED` / `MAPPING` from `wire_expr` after the
/// caller has supplied only the kinds). A caller that could set them
/// independently could emit `R=0, N=1`, which the protocol comment at
/// `interest.rs:131-136` forbids ("If R==0 then N should be set to 0").
///
/// Bit values are the wire's, shared by all three implementations:
/// `K=0x01`, `S=0x02`, `Q=0x04`, `T=0x08` — zenoh's `InterestOptions::KEYEXPRS`
/// / `SUBSCRIBERS` / `QUERYABLES` / `TOKENS` (`interest.rs:248-251`), zenoh-pico's
/// `_Z_INTEREST_FLAG_*` and wz's own generated
/// `InterestBodyOwned::su` / `qu` / `to` accessors
/// (`out/wz-codecs/interest_body.rs`).
///
/// AGGREGATE (`A`, bit 7) is deliberately ABSENT from this type rather than
/// merely unused: it is not a kind (it asks for the matching kinds to be
/// answered as ONE reply, not for a fourth kind of declaration), and wz has
/// no aggregate reply staging — see the `liveliness-token` inventory atom,
/// whose aggregate residual records why the obvious implementation regresses
/// a paid-for MCU footprint fix. A `const AGGREGATE` here would read as
/// "supported".
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct InterestKinds(u8);

impl InterestKinds {
    /// Peer KEYEXPR declarations (`K`). Open-debt item 913 — zenoh-pico's multicast session asks
    /// its group for the members' keyexpr declarations when it opens, with this kind alone and no
    /// key (`vendor/zenoh-pico/src/session/interest.c` @
    /// `uint8_t flags = _Z_INTEREST_FLAG_KEYEXPRS | _Z_INTEREST_FLAG_CURRENT;`).
    pub const KEYEXPRS: Self = Self(0x01);

    /// Peer SUBSCRIBER declarations (`S`). zenoh emits this from
    /// `declare_publisher_inner` (`zenoh/src/api/session.rs:1373-1374`); a
    /// zenoh ROUTER propagates a subscriber declaration to a face ONLY if
    /// that face registered an interest carrying this bit
    /// (`hat/router/pubsub.rs:120-125`), which is why a wz face that never
    /// emits it sees an empty remote-subscriber set against zenohd.
    pub const SUBSCRIBERS: Self = Self(0x02);

    /// Peer QUERYABLE declarations (`Q`). zenoh emits this from
    /// `declare_querier_inner` (`api/session.rs:1431-1432`) and its router
    /// gates queryable propagation on it the same way
    /// (`hat/router/queries.rs:255-259`).
    pub const QUERYABLES: Self = Self(0x04);

    /// Peer liveliness TOKEN declarations (`T`) — the kind wz has always
    /// emitted, via `build_interest_liveliness_subscriber` /
    /// `build_interest_liveliness_get`.
    pub const TOKENS: Self = Self(0x08);

    /// The raw `K|S|Q|T` bits, for composition into the body header.
    ///
    /// Deliberately no constructor from a raw `u8`: the only values this
    /// type may hold are unions of the four constants, and a `from_bits`
    /// would let a caller smuggle `R` / `N` / `M` / `A` into the kind
    /// position where they would silently overwrite the derived bits.
    pub const fn bits(self) -> u8 {
        self.0
    }

    /// Whether every kind of `kinds` is one of these.
    pub const fn contains(self, kinds: Self) -> bool {
        self.0 & kinds.0 == kinds.0
    }
}

// THE EMPTY SET IS UNREPRESENTABLE, and that is the whole guard: this type
// has no `empty()`, no `Default`, and no `from_bits`, so the only values a
// caller can build are unions of the four constants above and every one of
// them has at least one kind bit. An Interest naming NO kind would be a leak
// with no observable effect — the peer registers an interest that can never
// match a declaration and only a Final clears it — and zenoh cannot express
// it either (each of its emit sites names a kind literally). Making it
// unconstructible is preferred over a runtime reject because there is no
// honest `CodecError` variant for it: the encoder would happily write the
// byte, so the refusal is a protocol judgement, not an encoding failure.

impl core::ops::BitOr for InterestKinds {
    type Output = Self;

    /// Union — `SUBSCRIBERS | QUERYABLES` is one Interest asking for both,
    /// exactly as zenoh's `InterestOptions` adds its flags together.
    fn bitor(self, rhs: Self) -> Self {
        Self(self.0 | rhs.0)
    }
}

/// What an interest asks of its peer (`SessionLinkActions::send_interest`): which kinds
/// of declaration, whether those that stand now (`current`) and those to come (`future`), and
/// whether as one aggregated reply (R2962). With neither `current` nor `future` it asks nothing
/// and is the end of one ([`Self::FINAL`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct InterestAsk {
    /// The kinds of declaration asked for, the key expressions left out: whether they are asked
    /// for too is [`Self::wire_kinds`]'s.
    pub kinds: InterestKinds,
    /// The declarations that stand now.
    pub current: bool,
    /// The declarations to come.
    pub future: bool,
    /// Answered as one aggregated reply.
    pub aggregate: bool,
}

impl InterestAsk {
    /// The end of an interest, the Final sent under its id. It has no body, so the kinds it names
    /// are written nowhere.
    pub const FINAL: Self = Self {
        kinds: InterestKinds::KEYEXPRS,
        current: false,
        future: false,
        aggregate: false,
    };

    /// What a liveliness subscriber asks (`future`, and `current` where it wants the history) and
    /// what a liveliness get does (`current` alone): the tokens.
    pub const fn tokens(current: bool, future: bool) -> Self {
        Self {
            kinds: InterestKinds::TOKENS,
            current,
            future,
            aggregate: false,
        }
    }

    /// Whether it ends an interest and asks for nothing.
    pub const fn ends(self) -> bool {
        !self.current && !self.future
    }

    /// Whether tokens are among what it asks for.
    pub const fn asks_tokens(self) -> bool {
        !self.ends() && self.kinds.bits() & InterestKinds::TOKENS.bits() != 0
    }

    /// What it sends, as its receiver's rules read it ([`crate::extbound::carries_interest`]): the
    /// Final where it ends one, else what it asks for, subscribers and queryables being the
    /// entities.
    pub const fn sent(self) -> crate::extbound::InterestSent {
        if self.ends() {
            return crate::extbound::InterestSent::Final;
        }
        let entities = InterestKinds::SUBSCRIBERS.bits() | InterestKinds::QUERYABLES.bits();
        crate::extbound::InterestSent::Ask {
            current: self.current,
            future: self.future,
            entities: self.kinds.bits() & entities != 0,
            tokens: self.kinds.bits() & InterestKinds::TOKENS.bits() != 0,
        }
    }

    /// Whether it is a liveliness get's, the tokens that stand now and no more: the one interest
    /// whose sender waits for the peer's answer, and so is told of one not sent.
    pub const fn is_snapshot(self) -> bool {
        self.asks_tokens() && self.current && !self.future
    }

    /// Whether it is written with the declare `ext_qos` under `qos`: a liveliness subscriber's
    /// where the session's `liveliness-interest-qos` is `carry`, the one interest of zenoh's API
    /// that carries one (`zenoh/src/api/session.rs` @
    /// `ext_qos: interest::ext::QoSType::INTEREST`). zenoh-pico's writes none
    /// (`vendor/zenoh-pico/src/protocol/codec/network.c` @
    /// `return _z_interest_encode(wbf, &interest->_interest, is_final);`).
    pub const fn carries_qos(self, qos: LivelinessInterestQos) -> bool {
        matches!(qos, LivelinessInterestQos::Carry) && self.asks_tokens() && self.future
    }

    /// The kinds written for it: the key expressions with every kind, as both originals ask, but
    /// for an interest in tokens under `liveliness-interest-keyexprs` = `omit`: the peer is then
    /// not asked to declare an id for a key before it names a token by it, which a session whose
    /// links all name keys by the shared dictionary has no use for.
    pub fn wire_kinds(self, keyexprs: LivelinessInterestKeyexprs) -> InterestKinds {
        match keyexprs {
            LivelinessInterestKeyexprs::Omit if self.asks_tokens() => self.kinds,
            _ => InterestKinds::KEYEXPRS | self.kinds,
        }
    }
}

/// The interest `ask` is on `(keyexpr_mapping_id, keyexpr_suffix)`, in the session's `form`
/// (`liveliness-interest-keyexprs`, `liveliness-interest-qos`): what a session sends of its own
/// (`SessionLinkActions::send_interest`), its liveliness subscribers and gets among them. A Final
/// names no key.
#[cfg(feature = "alloc")]
pub fn build_interest_asked(
    interest_id: u64,
    ask: InterestAsk,
    form: InterestForm,
    keyexpr_mapping_id: crate::wire_id::ExprId,
    keyexpr_suffix: Option<&str>,
) -> Result<InterestOwned, CodecError> {
    if ask.ends() {
        return Ok(build_interest_final(interest_id));
    }
    let mut interest = build_interest_of_kinds(
        interest_id,
        ask.wire_kinds(form.keyexprs),
        ask.current,
        ask.future,
        Some((keyexpr_mapping_id, keyexpr_suffix)),
    )?;
    if ask.aggregate {
        ask_aggregated(&mut interest);
    }
    if ask.carries_qos(form.qos) {
        crate::declare_ext_qos::set_interest_qos(
            &mut interest,
            crate::declare_ext_qos::QOS_DECLARE,
        )?;
    }
    Ok(interest)
}

/// SSOT for the RESTRICTED `Interest` body-header flag composition
/// (`KE | <kinds> | R | N | M`) shared by every builder in this module. The
/// callers differ only in the kind bits and in the outer `Interest.header`
/// C (CURRENT) / F (FUTURE) bits, surfaced here as `kinds` / `current` /
/// `future`. Keeping one constructor is what stops the body-header bitset
/// drifting between the token, subscriber and queryable paths — the three
/// share every bit except the kind.
///
/// N/M bit positions on `InterestBody.header` (bits 5 and 6) coincide
/// with the C/F positions on the outer `Interest.header`; that is
/// intentional and matches zenoh-pico's `_Z_INTEREST_FLAG_COPY_MASK`
/// reorder (the two `header` bytes are distinct wire bytes, so no
/// collision). The inner body always sets KE (asks for keyexpr
/// declarations), as every zenoh emit site names `KEYEXPRS`; zenoh-pico's
/// forms that leave it out go through [`build_interest_exact`], and a downstream's
/// goes on as it asked ([`build_interest_propagated_as`]). AG stays
/// clear (wz stages no aggregate reply — see [`InterestKinds`]).
///
/// `keyexpr_suffix.is_some()` is the ONLY source of N and the `Local`
/// wireexpr arm the only source of M, both derived here rather than passed:
/// see [`InterestKinds`] for why the protocol forbids the combinations a
/// caller-supplied form would allow.
///
/// R IS DERIVED FROM `keyexpr`, NOT HARDCODED (R2614). It used to be a
/// constant `0x10`, which made the RESTRICTED form the only one this module
/// could express and left `routing-interest-pending-gc` unable to broker an
/// unrestricted interest even after its dump leg learned to answer one.
/// Deriving it is upstream's own rule rather than a wz convention: zenoh sets
/// the flag from the field's presence and clears it otherwise
/// (`commons/zenoh-protocol/src/network/interest.rs` @ `interest -= InterestOptions::RESTRICTED`),
/// so `keyexpr: None` here is exactly its `wire_expr: None`. N and M follow the
/// keyexpr too — an absent wireexpr has neither a suffix nor a mapping arm.
#[cfg(feature = "alloc")]
fn build_restricted_interest(
    interest_id: u64,
    kinds: InterestKinds,
    current: bool,
    future: bool,
    keyexpr: Option<(crate::wire_id::ExprId, Option<&str>)>,
) -> Result<InterestOwned, CodecError> {
    build_interest_of_kinds(
        interest_id,
        InterestKinds::KEYEXPRS | kinds,
        current,
        future,
        keyexpr,
    )
}

/// [`build_restricted_interest`] asking for `kinds` exactly, `K` only when they name it.
#[cfg(feature = "alloc")]
fn build_interest_of_kinds(
    interest_id: u64,
    kinds: InterestKinds,
    current: bool,
    future: bool,
    keyexpr: Option<(crate::wire_id::ExprId, Option<&str>)>,
) -> Result<InterestOwned, CodecError> {
    let wireexpr = match keyexpr {
        Some((mapping_id, suffix)) => {
            let suffix_len = suffix.map(|s| s.len() as u64);
            let suffix_string = suffix.map(crate::codec_owned::owned_string).transpose()?;
            Some(WireexprOwned {
                body: WireexprOwnedVariant::WireexprLocal(WireexprLocalOwned {
                    id: mapping_id,
                    suffix_len: suffix_len.into(),
                    suffix: suffix_string.into(),
                }),
            })
        }
        None => None,
    };

    let body = InterestBodyOwned {
        header: interest_body_header(
            kinds,
            keyexpr.map(|(_, suffix)| suffix.is_some()),
            /*aggregate=*/ false,
        ),
        keyexpr: wireexpr.into(),
    };
    // Neither flag is a Final, which holds no body: a body asked of one is refused,
    // as the encode refused it before the flags were derived from the arm.
    let Some(arm) = interest_body_arm(current, future, body) else {
        return Err(CodecError::PresentIfMismatch);
    };
    Ok(InterestOwned {
        header: interest_header(current, future),
        interest_id,
        header_c_or_f: Some(arm),
        extensions: Maybe::none(),
    })
}

/// `body` in the arm of an Interest's `header_c_or_f` group that `current` and `future` name:
/// the encode derives the header's `C` and `F` from the arm, so an Interest is built with the arm
/// and the `header` of the same two flags. `None` for neither, a Final, which holds no body.
pub fn interest_body_arm<B>(current: bool, future: bool, body: B) -> Option<InterestHeaderCOrF<B>> {
    match (current, future) {
        (true, false) => Some(InterestHeaderCOrF::C { body }),
        (false, true) => Some(InterestHeaderCOrF::F { body }),
        (true, true) => Some(InterestHeaderCOrF::CF { body }),
        (false, false) => None,
    }
}

/// The body an Interest's `header_c_or_f` group holds, whichever arm it is. `None` for a Final.
pub fn interest_body<B>(group: &Option<InterestHeaderCOrF<B>>) -> Option<&B> {
    group.as_ref().map(|arm| match arm {
        InterestHeaderCOrF::C { body }
        | InterestHeaderCOrF::F { body }
        | InterestHeaderCOrF::CF { body } => body,
    })
}

/// [`interest_body`], to change the body in place: the arm, and so the wire's `C` and `F`, stay.
pub fn interest_body_mut<B>(group: &mut Option<InterestHeaderCOrF<B>>) -> Option<&mut B> {
    group.as_mut().map(|arm| match arm {
        InterestHeaderCOrF::C { body }
        | InterestHeaderCOrF::F { body }
        | InterestHeaderCOrF::CF { body } => body,
    })
}

/// The OUTER `Interest.header` of every builder in this module and of the lent
/// writers ([`crate::lent_control`]): MID `0x19` with the `C` (CURRENT, `0x20`)
/// and `F` (FUTURE, `0x40`) bits. `Z` stays clear here; an extension chain sets
/// it where one is attached. One definition, so the owned and the lent
/// form of an Interest cannot disagree about which bit is which.
pub(crate) const fn interest_header(current: bool, future: bool) -> u8 {
    let c_flag = if current { 0x20u8 } else { 0x00u8 };
    let f_flag = if future { 0x40u8 } else { 0x00u8 };
    wire_const::N_MID_INTEREST | c_flag | f_flag
}

/// The `InterestBody` header of every builder in this module and of the lent
/// writers: `<kinds> | R | N | M | A`, `KE` among the kinds. `keyexpr` is `None` for an
/// unrestricted interest (no wireexpr: `R`, `N` and `M` all clear) and
/// `Some(has_suffix)` for a restricted one, whose `N` follows the suffix and whose
/// `M` is the `Local` arm every builder here writes.
pub(crate) const fn interest_body_header(
    kinds: InterestKinds,
    keyexpr: Option<bool>,
    aggregate: bool,
) -> u8 {
    let (r_flag, n_flag, m_flag) = match keyexpr {
        Some(has_suffix) => (
            0x10u8,
            if has_suffix { 0x20u8 } else { 0x00u8 },
            0x40u8, // Local arm (M=1)
        ),
        None => (0x00u8, 0x00u8, 0x00u8),
    };
    let ag_flag = if aggregate {
        INTEREST_BODY_AGGREGATE
    } else {
        0x00u8
    };
    kinds.bits() | r_flag | n_flag | m_flag | ag_flag
}

/// [`build_restricted_interest`] with the AGGREGATE bit: what
/// [`build_interest_kinds_with_aggregate`] writes.
///
/// R2962 — the second caller. The bit is still not a kind and still not a claim
/// that wz stages an aggregate reply (see [`InterestKinds`]): on an origination
/// it is a request to the PEER. zenoh-pico sets it on every write filter it
/// creates as a client
/// (`vendor/zenoh-pico/src/net/filtering.c` @
/// `flags |= _Z_INTEREST_FLAG_KEYEXPRS | _Z_INTEREST_FLAG_AGGREGATE | _Z_INTEREST_FLAG_FUTURE;`),
/// so a drop-in for it has to put the same byte on the wire. What wz does with
/// an aggregated ANSWER is the receiving side's business and unchanged: an
/// aggregate is an ordinary declaration on a wild keyexpr, matched by
/// intersection like any other.
#[cfg(feature = "alloc")]
pub(crate) fn build_interest_composed(
    interest_id: u64,
    kinds: InterestKinds,
    current: bool,
    future: bool,
    aggregate: bool,
    keyexpr: Option<(crate::wire_id::ExprId, Option<&str>)>,
) -> Result<InterestOwned, CodecError> {
    let mut interest = build_restricted_interest(interest_id, kinds, current, future, keyexpr)?;
    if aggregate {
        ask_aggregated(&mut interest);
    }
    Ok(interest)
}

/// Set the AGGREGATE bit of `interest`, which holds a body.
#[cfg(feature = "alloc")]
fn ask_aggregated(interest: &mut InterestOwned) {
    if let Some(body) = interest_body_mut(&mut interest.header_c_or_f) {
        body.header |= INTEREST_BODY_AGGREGATE;
    }
}

/// Build an `Interest` asking the peer for its SUBSCRIBER declarations
/// matching `(keyexpr_mapping_id, keyexpr_suffix)` — the emit wz was missing
/// entirely until R311y771, and the reason a wz face peered with zenohd saw
/// an EMPTY remote-subscriber set no matter how many subscribers the far side
/// declared.
///
/// The gate is on the ROUTER, not on wz: `hat/router/pubsub.rs:120-125`
/// propagates a subscriber declaration to a destination face only if that
/// face's own `remote_interests` holds one with `options.subscribers()`
/// matching the resource. No interest, no declarations — silently, with no
/// error anywhere. The data plane is unaffected either way (a `Put` carries
/// its keyexpr inline), so what this restores is the DECLARATION plane:
/// `RemoteSubscriberRegistry`, and with it `get_matching_status` and the
/// matching listeners built on top of it.
///
/// zenoh emits the same message from `declare_publisher_inner` with
/// `options: KEYEXPRS + SUBSCRIBERS` and `mode: CurrentFuture`
/// (`zenoh/src/api/session.rs:1370-1377`); `RESTRICTED` / `NAMED` /
/// `MAPPING` are added by `Interest::options` from the attached
/// `wire_expr`, which is exactly what the shared header SSOT derives (the
/// private `build_restricted_interest`, named rather than linked: a public
/// doc linking a private item is a Layer C1bz finding).
///
/// `current` requests the peer's CURRENT matching set (replayed as
/// `interest_id`-tagged declarations terminated by a `DeclFinal`) and
/// `future` keeps the interest live for subsequent declare / undeclare
/// events; the pair spans the three non-Final modes of `InterestMode`
/// (`Current`, `Future`, `CurrentFuture`). Do NOT pass both clear to reach
/// a Final: the outer header would read as `Mode::Final` while a body is
/// still attached, and upstream neither writes it (`zenoh-codec/src/network/
/// interest.rs:69`) nor reads it (`:130`) in that mode, so the body bytes
/// would be parsed as the NEXT message. [`build_interest_final`] is the
/// Final, and it emits no body at all.
#[cfg(feature = "alloc")]
pub fn build_interest_subscribers(
    interest_id: u64,
    current: bool,
    future: bool,
    keyexpr_mapping_id: crate::wire_id::ExprId,
    keyexpr_suffix: Option<&str>,
) -> Result<InterestOwned, CodecError> {
    build_restricted_interest(
        interest_id,
        InterestKinds::SUBSCRIBERS,
        current,
        future,
        Some((keyexpr_mapping_id, keyexpr_suffix)),
    )
}

/// Build an `Interest` asking the peer for its QUERYABLE declarations
/// matching `(keyexpr_mapping_id, keyexpr_suffix)` — the queryable-plane
/// twin of [`build_interest_subscribers`], gated by the router the same way
/// (`hat/router/queries.rs:255-259` requires `options.queryables()` on a
/// matching face interest before it propagates a queryable declaration).
///
/// zenoh emits it from `declare_querier_inner` with `options: KEYEXPRS +
/// QUERYABLES`, `mode: CurrentFuture` (`api/session.rs:1428-1435`).
///
/// What it feeds on the wz side is `RemoteQueryableRegistry` — the backing
/// of `Querier::get_matching_status` and the querier-scoped matching
/// listener.
#[cfg(feature = "alloc")]
pub fn build_interest_queryables(
    interest_id: u64,
    current: bool,
    future: bool,
    keyexpr_mapping_id: crate::wire_id::ExprId,
    keyexpr_suffix: Option<&str>,
) -> Result<InterestOwned, CodecError> {
    build_restricted_interest(
        interest_id,
        InterestKinds::QUERYABLES,
        current,
        future,
        Some((keyexpr_mapping_id, keyexpr_suffix)),
    )
}

/// Build an `Interest` for an arbitrary UNION of declaration kinds — the
/// general form the three fixed-kind builders above specialise.
///
/// Public because the union is genuinely expressible upstream (zenoh's
/// `InterestOptions` is additive and its `ALL` constant is
/// `KEYEXPRS|SUBSCRIBERS|QUERYABLES|TOKENS`,
/// `zenoh-protocol/src/network/interest.rs:253-259`) and a caller that wants
/// both planes should send ONE Interest rather than two — two interests mean
/// two ids, two Finals, and two independent `DeclFinal` terminations to
/// correlate.
#[cfg(feature = "alloc")]
pub fn build_interest_kinds(
    interest_id: u64,
    kinds: InterestKinds,
    current: bool,
    future: bool,
    keyexpr_mapping_id: crate::wire_id::ExprId,
    keyexpr_suffix: Option<&str>,
) -> Result<InterestOwned, CodecError> {
    build_interest_kinds_with_aggregate(
        interest_id,
        kinds,
        current,
        future,
        /*aggregate=*/ false,
        keyexpr_mapping_id,
        keyexpr_suffix,
    )
}

/// An `Interest` asking for `kinds` exactly, on `keyexpr` (`(mapping_id, suffix)`) or, with
/// `None`, on every key — zenoh-pico's own composition, where `K` is a kind its caller names or
/// leaves out rather than a bit every Interest carries. Open-debt item 913 — a pico session at
/// `Z_FEATURE_MULTICAST_DECLARATIONS=1` sends two such on its group: the open-time pull of the
/// members' keyexprs, `K` alone and no key
/// (`vendor/zenoh-pico/src/session/interest.c` @
/// `uint8_t flags = _Z_INTEREST_FLAG_KEYEXPRS | _Z_INTEREST_FLAG_CURRENT;`), and a peer's write
/// filter, `S` or `Q` on the entity's key and no `K`
/// (`vendor/zenoh-pico/src/net/filtering.c` @
/// `uint8_t flags = interest_flag | _Z_INTEREST_FLAG_RESTRICTED | _Z_INTEREST_FLAG_CURRENT;`).
#[cfg(feature = "alloc")]
pub fn build_interest_exact(
    interest_id: u64,
    kinds: InterestKinds,
    current: bool,
    future: bool,
    keyexpr: Option<(crate::wire_id::ExprId, Option<&str>)>,
) -> Result<InterestOwned, CodecError> {
    build_interest_of_kinds(interest_id, kinds, current, future, keyexpr)
}

/// The `InterestBody` header of an ask for the key of one number its receiver declared: `K` and `R`
/// alone, the number in the receiver's own space (`M` clear) with no text beside it.
const KEY_ASK_BODY: u8 = InterestKinds::KEYEXPRS.bits() | 0x10;

/// An `Interest` asking its receiver for the key it declared under `number`, once: what a session
/// asks of the peer whose declaration of the key its link lost, answered by a node of this library
/// alone (`crate::reask`). zenoh drops an Interest in the current declarations of anything but tokens
/// (`zenoh/src/net/routing/dispatcher/interests.rs` @
/// `"Current interests may only refer to tokens (illegal)"`), and zenoh-pico reads none on a unicast
/// link (`vendor/zenoh-pico/src/session/interest.c` @ `// Nothing to do on unicast`).
#[cfg(feature = "alloc")]
pub fn build_interest_in_key(
    interest_id: u64,
    number: crate::wire_id::ExprId,
) -> Result<InterestOwned, CodecError> {
    let body = InterestBodyOwned {
        header: KEY_ASK_BODY,
        keyexpr: Some(WireexprOwned {
            body: WireexprOwnedVariant::WireexprNonlocal(WireexprNonlocalOwned {
                id: number,
                suffix_len: Maybe::none(),
                suffix: Maybe::none(),
            }),
        })
        .into(),
    };
    let Some(arm) = interest_body_arm(true, false, body) else {
        return Err(CodecError::PresentIfMismatch);
    };
    Ok(InterestOwned {
        header: interest_header(true, false),
        interest_id,
        header_c_or_f: Some(arm),
        extensions: Maybe::none(),
    })
}

/// The header of [`build_interest_in_key`]'s body, for the writer in place.
pub(crate) const fn key_ask_body() -> u8 {
    KEY_ASK_BODY
}

/// The number whose key `interest` asks its receiver for (`build_interest_in_key`), `None` for any
/// other Interest.
pub fn key_asked(
    interest: &wz_codecs::interest::InterestView<'_>,
) -> Option<crate::wire_id::ExprId> {
    if !interest.c() || interest.f() {
        return None;
    }
    let body = interest_body(&interest.header_c_or_f)?;
    if body.header != KEY_ASK_BODY {
        return None;
    }
    let key = body.keyexpr.as_option()?;
    let parts = crate::wireexpr_resolve::ViewedParts::of(&key.body);
    (parts.id != 0).then_some(parts.id)
}

/// Whether `id` is of an ask a session made its group: of an ask's width, and its top bit set.
#[cfg(feature = "session-multicast")]
const fn of_group_ask(id: u64) -> bool {
    id >> GROUP_ASK.trailing_zeros() == 1
}

/// How a group is asked for the tokens its members hold where one of them may have said something of
/// its tokens this session did not hear: for those to come alone, under an id that says it is such an
/// ask ([`GROUP_ASK`]). A member that reads it so says each of its tokens again, and then the end of
/// its answer. One of zenoh-pico's rules answers a member's Interest for what stands alone
/// (`vendor/zenoh-pico/src/session/interest.c` @
/// `if (_Z_HAS_FLAG(flags, _Z_INTEREST_FLAG_CURRENT)) {`), and so takes nothing of this one: an answer of
/// two such members to one that asked for what stands has the tokens of both under the ids each counts
/// from one, at which a third opens its transport anew.
///
/// This, [`asks_tokens_again`] and [`says_tokens_unnamed`] are all that says how the ask and its
/// answer are written and read.
#[cfg(feature = "session-multicast")]
pub const TOKENS_AGAIN: InterestAsk = InterestAsk::tokens(false, true);

/// Whether `interest` asks its group as [`TOKENS_AGAIN`] says.
#[cfg(feature = "session-multicast")]
pub fn asks_tokens_again(interest: &wz_codecs::interest::InterestView<'_>) -> bool {
    let ask = TOKENS_AGAIN;
    interest.c() == ask.current
        && interest.f() == ask.future
        && of_group_ask(interest.interest_id)
        && interest_body(&interest.header_c_or_f)
            .is_some_and(|body| body.header & EVERY_KIND == ask.kinds.bits())
}

/// Whether the tokens said in answer to the ask `id` for `kinds`, the bits of [`InterestKinds`], name
/// no ask, as those said unasked do: each is one its hearers may hold already, under the id and on the
/// key it was said by before. The end of the answer names the ask.
#[cfg(feature = "session-multicast")]
pub const fn says_tokens_unnamed(id: u64, kinds: u8) -> bool {
    of_group_ask(id) && kinds == TOKENS_AGAIN.kinds.bits()
}

/// Whether `interest` asks its receiver to say what it declared and holds: where it asks for what
/// stands, and where it is a group's for its tokens ([`TOKENS_AGAIN`]).
pub fn asks_what_stands(interest: &wz_codecs::interest::InterestView<'_>) -> bool {
    #[cfg(feature = "session-multicast")]
    if asks_tokens_again(interest) {
        return true;
    }
    interest.c()
}

/// The kinds whose declarations that stand `interest` asks its receiver for
/// ([`asks_what_stands`]), the bits of [`InterestKinds`], and whether on every key: `None` for one
/// of declarations to come alone, and for a Final.
#[cfg(feature = "interest-answer")]
pub fn asked_that_stand(interest: &wz_codecs::interest::InterestView<'_>) -> Option<(u8, bool)> {
    let body = interest_body(&interest.header_c_or_f).filter(|_| asks_what_stands(interest))?;
    Some((body.header & EVERY_KIND, body.keyexpr.as_option().is_none()))
}

/// The id of `interest` where it is an ask a session makes its group, under an id that says whose it
/// is, for the tokens of every member, and whether for those that stand, the one such ask that names a
/// key (`crate::group_ask::KeyedAsk`), and not for each to say its own again ([`TOKENS_AGAIN`]).
#[cfg(all(feature = "interest-answer", feature = "session-multicast"))]
pub fn group_tokens_asked(
    interest: &wz_codecs::interest::InterestView<'_>,
) -> Option<(crate::wire_id::InterestId, bool)> {
    let (kinds, every) = asked_that_stand(interest)?;
    let again = every && asks_tokens_again(interest);
    // It may ask for the keys there too.
    let tokens = kinds & !InterestKinds::KEYEXPRS.bits() == InterestKinds::TOKENS.bits();
    let stand = !every && tokens && of_group_ask(interest.interest_id);
    let id = crate::wire_id::InterestId::try_from(interest.interest_id).ok()?;
    (again || stand).then_some((id, stand))
}

/// The id of `interest` where it is the ask a session makes its group for every subscriber and queryable
/// its members hold, the last of those it makes at once, and whether for the tokens in the same one. It
/// names the key `**` by a number (`crate::group_ask::KeyedAsk`), or, of a session of an earlier release,
/// none: an ask on a key of the session's own has no such id.
#[cfg(all(feature = "interest-answer", feature = "session-multicast"))]
pub fn group_entities_asked(
    interest: &wz_codecs::interest::InterestView<'_>,
) -> Option<(crate::wire_id::InterestId, bool)> {
    let (kinds, _) = asked_that_stand(interest).filter(|_| interest.c())?;
    let entities = (InterestKinds::SUBSCRIBERS | InterestKinds::QUERYABLES).bits();
    let id = crate::wire_id::InterestId::try_from(interest.interest_id).ok()?;
    (kinds & entities == entities && of_group_ask(interest.interest_id))
        .then_some((id, kinds & InterestKinds::TOKENS.bits() != 0))
}

/// The bits of every kind an Interest's body names.
#[cfg(any(feature = "interest-answer", feature = "session-multicast"))]
const EVERY_KIND: u8 = InterestKinds::KEYEXPRS.0
    | InterestKinds::SUBSCRIBERS.0
    | InterestKinds::QUERYABLES.0
    | InterestKinds::TOKENS.0;

/// [`build_interest_kinds`] with the AGGREGATE bit under the caller's control.
///
/// R2962 — the write filter zenoh-pico creates for a client asks for aggregated
/// answers, and nothing else in this tree needed to say so. The bit is a
/// request to the peer, not a capability of ours; see [`InterestKinds`] for why
/// wz stages no aggregate reply of its own.
#[cfg(feature = "alloc")]
pub fn build_interest_kinds_with_aggregate(
    interest_id: u64,
    kinds: InterestKinds,
    current: bool,
    future: bool,
    aggregate: bool,
    keyexpr_mapping_id: crate::wire_id::ExprId,
    keyexpr_suffix: Option<&str>,
) -> Result<InterestOwned, CodecError> {
    build_interest_composed(
        interest_id,
        kinds,
        current,
        future,
        aggregate,
        Some((keyexpr_mapping_id, keyexpr_suffix)),
    )
}

/// R279 — build an `Interest(Final)` network-message (C=0, F=0) that
/// terminates a previously emitted Interest. Mirrors zenoh-pico's
/// `_z_make_interest_final` at
/// `vendor/zenoh-pico/src/protocol/definitions/interest.c:27` and the
/// encoder-side path through `_z_n_interest_encode(.., is_final=true)`
/// at `vendor/zenoh-pico/src/protocol/codec/network.c:452-486` (the
/// `is_final` branch skips the inner body emit per interest.c:43-46).
///
/// Wire shape: `[N_MID_INTEREST (0x19), VLE(interest_id)]` — exactly
/// two bytes for `interest_id <= 0xFF`. No inner body (the
/// `_Z_INTEREST_NOT_FINAL_MASK` gate at interest.h:35 — C||F — is
/// clear), no extensions.
#[cfg(feature = "alloc")]
pub fn build_interest_final(interest_id: u64) -> InterestOwned {
    InterestOwned {
        header: wire_const::N_MID_INTEREST,
        interest_id,
        header_c_or_f: None,
        extensions: Maybe::none(),
    }
}

/// R2906 — the ROUTER plane's `Interest(Final)`: the end of an interest this
/// node PROPAGATED, sent on under the id the upstream was given. The twin of
/// [`build_interest_propagated`] for the Final, and it stamps the same
/// constant for the same reason: the pin's hat writes
/// `ext_qos: interest::ext::QoSType::INTEREST` on the Final it propagates
/// (`zenoh/src/net/routing/hat/peer/interests.rs` @
/// `mode: InterestMode::Final,`), where [`build_interest_final`] -- the api
/// plane's, which zenoh-pico's own `_z_make_interest_final` matches -- carries
/// no extension at all. R2903's broker sent the bare one upstream.
#[cfg(feature = "alloc")]
pub fn build_interest_final_propagated(interest_id: u64) -> InterestOwned {
    let mut interest = build_interest_final(interest_id);
    // An edit of an empty chain leaves one entry, which every bound holds.
    let _ = crate::declare_ext_qos::set_interest_qos(
        &mut interest,
        crate::declare_ext_qos::QOS_DECLARE,
    );
    interest
}

// The interest coverage tests assert against zenoh-pico DECLARE-context
// wire bytes, so they gate on `codec-declare` even though the builders
// themselves are codec-feature-agnostic.
#[cfg(all(test, feature = "alloc", feature = "codec-declare"))]
mod tests {
    use super::*;
    use alloc::vec;
    use wz_codecs_test_support::TestWire;

    /// R311y801 — the two bytes a liveliness-subscriber Interest now ends with:
    /// the `ext_qos` entry header (`id 0x01 | ENC_Z64`, terminal) and
    /// `QoSType::DECLARE` (Control | nodrop). Named once so the four vectors
    /// below say WHAT they gained rather than repeating a pair of magic bytes,
    /// and so a change to either value has to move this line.
    const QOS_EXT_TAIL: [u8; 2] = [
        crate::declare_ext_qos::QOS_EXT_HEADER,
        crate::declare_ext_qos::QOS_DECLARE.raw,
    ];

    /// A union holds each kind it was made of and no other, and a wider set is in none of its parts.
    #[test]
    fn a_union_of_kinds_contains_its_own_alone() {
        let both = InterestKinds::SUBSCRIBERS | InterestKinds::TOKENS;
        assert!(both.contains(InterestKinds::SUBSCRIBERS));
        assert!(both.contains(InterestKinds::TOKENS));
        assert!(both.contains(both));
        assert!(!both.contains(InterestKinds::QUERYABLES));
        assert!(!InterestKinds::TOKENS.contains(both));
    }

    /// R279 — `build_interest_liveliness_subscriber` produces an
    /// `Interest` envelope with the inner `InterestBody` carrier
    /// emitting `flags = KEYEXPRS | TOKENS | RESTRICTED | FUTURE
    /// [| CURRENT]` per zenoh-pico's
    /// `_z_register_liveliness_subscriber`
    /// (`vendor/zenoh-pico/src/net/liveliness.c:169-198` via
    /// `vendor/zenoh-pico/src/session/interest.c:204-209`). Four
    /// vectors lock the four semantic cases (literal-future,
    /// literal-current, alias, composite) so a future codegen
    /// regression on either the outer C/F gate, the body N/M
    /// derivation, or the wireexpr arm choice fires immediately.
    #[cfg(feature = "codec-declare")]
    #[test]
    fn build_interest_liveliness_subscriber_emits_zenoh_pico_compatible_wire_bytes() {
        // Case 1 — literal keyexpr, history=false (FUTURE only).
        //   outer header = MID(0x19) | F(0x40) = 0x59
        //   VLE(interest_id=7) = 0x07
        //   body header = KE(0x01) | TO(0x08) | R(0x10) | N(0x20) | M(0x40) = 0x79
        //   wireexpr.id VLE(0) = 0x00
        //   suffix_len VLE(14) = 0x0E
        //   suffix bytes = "liveliness/dev"
        let future_only = build_interest_liveliness_subscriber(
            7,
            /*history=*/ false,
            /*mapping_id=*/ 0,
            Some("liveliness/dev"),
        )
        .unwrap();
        // R311y801 — all four vectors gained the outer `Z` bit and a TRAILING
        // two-byte `ext_qos` entry. Trailing, not leading: the Interest codec
        // writes its extensions AFTER the id / options / wire_expr
        // (`zenoh-codec/src/network/interest.rs:65-88`), the mirror image of
        // the Declare, where they precede the body.
        let future_only_wire = future_only.wire();
        let mut future_only_expected = vec![
            0xD9u8, // outer: MID | F | Z
            0x07,   // VLE(interest_id=7)
            0x79,   // body: KE | TO | R | N | M
            0x00,   // wireexpr.id VLE(0) literal sentinel
            0x0E,   // suffix_len VLE(14)
        ];
        future_only_expected.extend_from_slice(b"liveliness/dev");
        future_only_expected.extend_from_slice(&QOS_EXT_TAIL);
        assert_eq!(
            future_only_wire, future_only_expected,
            "future-only literal Interest wire bytes must match zenoh-pico reference",
        );

        // Case 2 — literal keyexpr, history=true (CURRENT + FUTURE).
        //   outer header = MID | C(0x20) | F(0x40) = 0x79
        //   VLE(3) = 0x03
        //   body header = KE | TO | R | N | M = 0x79
        //   wireexpr.id VLE(0) | suffix_len VLE(1) | "a"
        let current_future = build_interest_liveliness_subscriber(
            3,
            /*history=*/ true,
            /*mapping_id=*/ 0,
            Some("a"),
        )
        .unwrap();
        let current_future_wire = current_future.wire();
        let mut current_future_expected = vec![
            0xF9u8, // outer: MID | C | F | Z
            0x03,   // VLE(interest_id=3)
            0x79,   // body: KE | TO | R | N | M
            0x00,   // wireexpr.id VLE(0)
            0x01,   // suffix_len VLE(1)
        ];
        current_future_expected.extend_from_slice(b"a");
        current_future_expected.extend_from_slice(&QOS_EXT_TAIL);
        assert_eq!(
            current_future_wire, current_future_expected,
            "current+future literal Interest wire bytes must match zenoh-pico reference",
        );

        // Case 3 — pure alias (no suffix).
        //   outer header = MID | F = 0x59
        //   VLE(5) = 0x05
        //   body header = KE | TO | R | M (no N) = 0x59
        //   wireexpr.id VLE(11) = 0x0B  (no suffix bytes)
        let alias = build_interest_liveliness_subscriber(
            5, /*history=*/ false, /*mapping_id=*/ 11, None,
        )
        .unwrap();
        let alias_wire = alias.wire();
        assert_eq!(
            alias_wire,
            vec![0xD9u8, 0x05, 0x59, 0x0B, QOS_EXT_TAIL[0], QOS_EXT_TAIL[1]],
            "alias Interest wire bytes must match zenoh-pico reference",
        );

        // Case 4 — composite (alias + tail).
        //   body header = KE | TO | R | N | M = 0x79
        //   wireexpr.id VLE(11) | suffix_len VLE(5) | "/tail"
        let composite = build_interest_liveliness_subscriber(
            5,
            /*history=*/ false,
            /*mapping_id=*/ 11,
            Some("/tail"),
        )
        .unwrap();
        let composite_wire = composite.wire();
        let mut composite_expected = vec![0xD9u8, 0x05, 0x79, 0x0B, 0x05];
        composite_expected.extend_from_slice(b"/tail");
        composite_expected.extend_from_slice(&QOS_EXT_TAIL);
        assert_eq!(
            composite_wire, composite_expected,
            "composite alias Interest wire bytes must match zenoh-pico reference",
        );

        // Structural assertions on Case 1 — verify the InterestBody
        // is present and carries the expected wireexpr arm.
        match interest_body(&future_only.header_c_or_f) {
            Some(body) => {
                assert_eq!(
                    body.header, 0x79,
                    "InterestBody.header must carry KE | TO | R | N | M",
                );
                match body.keyexpr.as_option() {
                    Some(WireexprOwned {
                        body: WireexprOwnedVariant::WireexprLocal(w),
                    }) => {
                        assert_eq!(w.id, 0, "literal-keyexpr → wireexpr.id=0 sentinel");
                        assert_eq!(
                            w.suffix.as_option().map(|s| s.as_text().into_inner().as_str()),
                            Some("liveliness/dev"),
                            "literal suffix must round-trip",
                        );
                    }
                    _ => panic!(
                        "build_interest_liveliness_subscriber must wrap the keyexpr in WireexprLocal",
                    ),
                }
            }
            None => panic!(
                "future-only/current+future Interest must carry an InterestBody (C||F is set)",
            ),
        }
    }

    /// liveliness-get — `build_interest_liveliness_get` produces a
    /// one-shot CURRENT snapshot `Interest`: outer C set, F CLEAR
    /// (`MID | C = 0x39`), distinguishing it from the subscriber's
    /// always-FUTURE Interest. The inner body carries the same
    /// `KE | TO | R | N | M` flags (shared SSOT via
    /// `build_interest_asked`). Mirrors zenoh-pico's
    /// `_z_liveliness_query` flags
    /// (`KEYEXPRS | TOKENS | RESTRICTED | CURRENT`,
    /// `vendor/zenoh-pico/src/net/liveliness.c:350-352`).
    #[cfg(feature = "codec-declare")]
    #[test]
    fn build_interest_liveliness_get_emits_current_only_wire_bytes() {
        // Literal keyexpr snapshot get.
        //   outer header = MID(0x19) | C(0x20) = 0x39   (NO FUTURE)
        //   VLE(interest_id=7) = 0x07
        //   body header = KE | TO | R | N | M = 0x79
        //   wireexpr.id VLE(0) | suffix_len VLE(14) | "liveliness/dev"
        let get =
            build_interest_liveliness_get(7, /*mapping_id=*/ 0, Some("liveliness/dev")).unwrap();
        let get_wire = get.wire();
        let mut expected = vec![
            0x39u8, // outer: MID | C  (F clear — one-shot snapshot)
            0x07,   // VLE(interest_id=7)
            0x79,   // body: KE | TO | R | N | M
            0x00,   // wireexpr.id VLE(0) literal sentinel
            0x0E,   // suffix_len VLE(14)
        ];
        expected.extend_from_slice(b"liveliness/dev");
        assert_eq!(
            get_wire, expected,
            "liveliness-get Interest must set CURRENT and clear FUTURE",
        );
        assert_eq!(
            get.header & 0x40,
            0,
            "FUTURE (F) bit MUST be clear — a get is one-shot, not an ongoing subscription",
        );
        assert_eq!(get.header & 0x20, 0x20, "CURRENT (C) bit must be set");
    }

    /// `liveliness-interest-keyexprs`: `ask` writes the bytes the two originals write, and
    /// `omit` the same bytes but for `K` in the body header, on the get and on the subscriber.
    #[cfg(feature = "codec-declare")]
    #[test]
    fn a_liveliness_interest_under_omit_asks_for_the_tokens_alone() {
        assert_eq!(
            InterestAsk::tokens(true, false)
                .wire_kinds(LivelinessInterestKeyexprs::Ask)
                .bits(),
            0x09
        );
        assert_eq!(
            InterestAsk::tokens(true, false)
                .wire_kinds(LivelinessInterestKeyexprs::Omit)
                .bits(),
            0x08
        );
        let key = Some("liveliness/dev");
        let get_ask =
            build_interest_liveliness_get_asking(7, LivelinessInterestKeyexprs::Ask, 0, key)
                .unwrap()
                .wire();
        assert_eq!(
            get_ask,
            build_interest_liveliness_get(7, 0, key).unwrap().wire()
        );
        let get_omit =
            build_interest_liveliness_get_asking(7, LivelinessInterestKeyexprs::Omit, 0, key)
                .unwrap()
                .wire();
        // outer `MID | C`, id 7, then the body header: `TO | R | N | M` with `K` clear.
        assert_eq!(get_omit.get(..3), Some(&[0x39u8, 0x07, 0x78][..]));
        assert_eq!(get_omit.get(3..), get_ask.get(3..));
        assert_eq!(get_omit.len(), get_ask.len());
        for history in [false, true] {
            let ask = build_interest_liveliness_subscriber_asking(
                9,
                history,
                LivelinessInterestKeyexprs::Ask,
                0,
                key,
            )
            .unwrap()
            .wire();
            assert_eq!(
                ask,
                build_interest_liveliness_subscriber(9, history, 0, key)
                    .unwrap()
                    .wire()
            );
            let omit = build_interest_liveliness_subscriber_asking(
                9,
                history,
                LivelinessInterestKeyexprs::Omit,
                0,
                key,
            )
            .unwrap()
            .wire();
            // The body header is the third byte: the outer header and the id 9 come first.
            assert_eq!(ask.get(2), Some(&0x79));
            assert_eq!(omit.get(2), Some(&0x78));
            assert_eq!(omit.get(..2), ask.get(..2));
            assert_eq!(omit.get(3..), ask.get(3..));
            assert!(omit.ends_with(&QOS_EXT_TAIL), "{omit:02x?}");
        }
    }

    /// R2316 — the ROUTER-plane builder stamps `ext_qos` in BOTH propagated
    /// modes, and the api-plane pair it replaced does so in only one.
    ///
    /// The two mode vectors are the point, not one of them: upstream's six hat
    /// propagation sites all write the same stamp — three occurrences in
    /// `zenoh/src/net/routing/hat/client/interests.rs`
    /// @ `ext_qos: interest::ext::QoSType::INTEREST` and three in
    /// `zenoh/src/net/routing/hat/peer/interests.rs`
    /// @ `ext_qos: interest::ext::QoSType::INTEREST` — with no
    /// Current/CurrentFuture split, while the api plane splits: the same needle
    /// occurs exactly once across upstream's seven api-level `send_interest`
    /// sites, on the liveliness SUBSCRIBER, and its liveliness GET is one of
    /// the six left at `QoSType::DEFAULT` (the builder doc above carries the
    /// anchored citation). Asserting only the CurrentFuture arm would have
    /// passed against the defect this closes, because that arm was already
    /// right by borrowing the subscriber builder's stamp.
    ///
    /// The C/F bits are asserted alongside so a future edit cannot buy the
    /// `ext_qos` by collapsing the two modes into one.
    #[cfg(feature = "codec-declare")]
    #[test]
    fn a_propagated_interest_carries_ext_qos_in_both_modes() {
        use crate::declare_ext_qos::{read_interest_qos, QOS_DECLARE};

        // Current-only — the arm that used to go out bare.
        //   outer header = MID(0x19) | C(0x20) | Z(0x80) = 0xB9
        let current = build_interest_propagated(
            7,
            InterestKinds::KEYEXPRS | InterestKinds::TOKENS,
            /*aggregate=*/ false,
            /*current_future=*/ false,
            Some((/*mapping_id=*/ 0, Some("demo/**"))),
        )
        .unwrap();
        let mut expected = vec![
            0xB9u8, // outer: MID | C | Z   (F clear — a propagated CURRENT copy)
            0x07,   // VLE(interest_id=7)
            0x79,   // body: KE | TO | R | N | M
            0x00,   // wireexpr.id VLE(0) literal sentinel
            0x07,   // suffix_len VLE(7)
        ];
        expected.extend_from_slice(b"demo/**");
        expected.extend_from_slice(&QOS_EXT_TAIL);
        assert_eq!(
            current.wire(),
            expected,
            "a propagated CURRENT interest must carry the ext_qos every upstream \
             routing hat writes",
        );
        assert_eq!(
            current.header & 0x40,
            0,
            "F stays clear in the Current mode"
        );

        // CurrentFuture — the arm that was already right, now by decision.
        //   outer header = MID | C | F(0x40) | Z = 0xF9
        let current_future = build_interest_propagated(
            7,
            InterestKinds::KEYEXPRS | InterestKinds::TOKENS,
            /*aggregate=*/ false,
            /*current_future=*/ true,
            Some((/*mapping_id=*/ 0, Some("demo/**"))),
        )
        .unwrap();
        let mut expected_cf = vec![0xF9u8, 0x07, 0x79, 0x00, 0x07];
        expected_cf.extend_from_slice(b"demo/**");
        expected_cf.extend_from_slice(&QOS_EXT_TAIL);
        assert_eq!(
            current_future.wire(),
            expected_cf,
            "a propagated CurrentFuture interest must carry the same ext_qos",
        );
        assert_eq!(
            current_future.header & 0x40,
            0x40,
            "F is set in the CurrentFuture mode",
        );

        // A downstream that asks for no key expression declarations is propagated asking for
        // none: K is one of the kinds, and is not written beside them.
        for (current, future) in [(true, false), (true, true), (false, true)] {
            let bare = build_interest_propagated_as(
                7,
                InterestKinds::TOKENS,
                /*aggregate=*/ true,
                current,
                future,
                Some((/*mapping_id=*/ 0, Some("demo/**"))),
            )
            .unwrap();
            assert_eq!(bare.wire()[2], 0xF8, "body: TO | R | N | M | AG");
        }

        // Read back through the chain reader rather than only off the bytes:
        // the wire vectors pin the ENCODING, this pins the VALUE.
        assert_eq!(read_interest_qos(&current), QOS_DECLARE);
        assert_eq!(read_interest_qos(&current_future), QOS_DECLARE);

        // The api plane is the control: its get arm must stay bare, or the fix
        // has been applied one layer too low and made wz uniform where upstream
        // is not.
        let api_get = build_interest_liveliness_get(7, 0, Some("demo/**")).unwrap();
        assert_eq!(
            read_interest_qos(&api_get),
            crate::sample::QosLevel::DEFAULT,
            "the api-plane liveliness GET mirrors upstream's own, which is one \
             of the six `send_interest` sites left at QoSType::DEFAULT",
        );
    }

    /// R279 — `build_interest_final` produces an `Interest` envelope
    /// in the C=0 F=0 Z=0 form. Mirror of zenoh-pico's
    /// `_z_make_interest_final` at
    /// `vendor/zenoh-pico/src/protocol/definitions/interest.c:27`. The
    /// wire reduces to `[N_MID_INTEREST, VLE(interest_id)]` — no inner
    /// body (the `_Z_INTEREST_NOT_FINAL_MASK` gate at interest.h:35 is
    /// clear so the body embed is suppressed) and no extensions.
    #[cfg(feature = "codec-declare")]
    #[test]
    fn build_interest_final_emits_two_byte_marker() {
        let small = build_interest_final(7);
        let small_wire = small.wire();
        assert_eq!(
            small_wire,
            vec![wire_const::N_MID_INTEREST, 0x07],
            "InterestFinal small-id wire bytes must equal [N_MID_INTEREST, VLE(id)]",
        );
        assert!(
            small.header_c_or_f.is_none(),
            "InterestFinal must carry no inner body — C||F is clear",
        );
        assert!(
            small.extensions.is_none(),
            "InterestFinal must carry no extensions — Z stays clear in the wz emit path",
        );

        let large = build_interest_final(200);
        assert_eq!(
            large.wire(),
            vec![wire_const::N_MID_INTEREST, 0xC8, 0x01],
            "InterestFinal multi-byte VLE id wire bytes must match zenoh-pico reference",
        );
    }

    /// R311y771 THE DISCRIMINATOR for the subscriber plane. The one byte that
    /// decides whether a zenoh router will ever send this face a subscriber
    /// declaration is the body header's `S` bit, and it must be `S` — not
    /// `T`, which is what every wz Interest carried before this round.
    ///
    /// Expected body header = KE(0x01) | SU(0x02) | R(0x10) | N(0x20) |
    /// M(0x40) = `0x73`. Held against the TOKEN form's `0x79` in the same
    /// test so the two are a DIFFERENCE and not merely two constants: if the
    /// kind bit were dropped from the SSOT both would read `0x71` and each
    /// assertion alone would still look meaningful.
    #[cfg(feature = "codec-declare")]
    #[test]
    fn a_subscribers_interest_sets_the_subscriber_bit_where_the_token_form_sets_the_token_bit() {
        let subs = build_interest_subscribers(
            7,
            /*current=*/ true,
            /*future=*/ true,
            /*mapping_id=*/ 0,
            Some("demo/**"),
        )
        .unwrap();
        let mut expected = vec![
            0x79u8, // outer: MID(0x19) | C(0x20) | F(0x40) -- CurrentFuture
            0x07,   // VLE(interest_id=7)
            0x73,   // body: KE | SU | R | N | M   <- SU(0x02), NOT TO(0x08)
            0x00,   // wireexpr.id VLE(0) literal sentinel
            0x07,   // suffix_len VLE(7)
        ];
        expected.extend_from_slice(b"demo/**");
        assert_eq!(
            subs.wire(),
            expected,
            "a SUBSCRIBERS Interest must carry S=1 in the body header",
        );

        // The same call shape on the token path differs in EXACTLY that byte.
        let tokens = build_interest_liveliness_subscriber(
            7,
            /*history=*/ true,
            /*mapping_id=*/ 0,
            Some("demo/**"),
        )
        .unwrap();
        let (subs_body, tok_body) = (
            interest_body(&subs.header_c_or_f)
                .expect("C||F set -> body present")
                .header,
            interest_body(&tokens.header_c_or_f)
                .expect("C||F set -> body present")
                .header,
        );
        assert_eq!(
            subs_body ^ tok_body,
            InterestKinds::SUBSCRIBERS.bits() | InterestKinds::TOKENS.bits(),
            "the two forms must differ in the KIND bits and nothing else -- a \
             difference anywhere else means the shared header SSOT drifted",
        );
        // R311y801 — compared MODULO the ext-chain `Z` bit, which the outer
        // header now also carries: the liveliness-token form stamps `ext_qos`
        // (upstream `api/session.rs:1812`) and the subscribers form does not
        // (`:1376`), so the raw bytes legitimately differ there. The claim this
        // line makes is about the MODE bits, and it is narrowed to say so
        // rather than widened to accept the difference.
        assert_eq!(
            subs.header & !crate::ext_nodeid::MESSAGE_FLAG_Z,
            tokens.header & !crate::ext_nodeid::MESSAGE_FLAG_Z,
            "the outer C/F header is a mode, not a kind, and must be identical",
        );
        assert_eq!(
            (subs.header ^ tokens.header) & crate::ext_nodeid::MESSAGE_FLAG_Z,
            crate::ext_nodeid::MESSAGE_FLAG_Z,
            "and the Z bit is exactly where they DO differ -- the token form \
             carries ext_qos, the subscribers form does not",
        );
    }

    /// The queryable plane, and the ANTI-VACUITY pair for the test above: `Q`
    /// is a THIRD distinct bit, so a builder that ignored its `kinds`
    /// argument and hardcoded one value cannot satisfy both tests.
    ///
    /// Expected body header = KE | QU(0x04) | R | N | M = `0x75`.
    #[cfg(feature = "codec-declare")]
    #[test]
    fn a_queryables_interest_sets_only_the_queryable_bit() {
        let qabl = build_interest_queryables(
            9,
            /*current=*/ true,
            /*future=*/ true,
            /*mapping_id=*/ 0,
            Some("demo/**"),
        )
        .unwrap();
        let body = interest_body(&qabl.header_c_or_f)
            .expect("C||F set -> body present")
            .header;
        assert_eq!(body, 0x75, "body must be KE | QU | R | N | M");
        assert_eq!(
            body & InterestKinds::SUBSCRIBERS.bits(),
            0,
            "S must be CLEAR -- a queryable interest that also asked for \
             subscribers would silently widen what the router forwards",
        );
        assert_eq!(body & InterestKinds::TOKENS.bits(), 0, "T must be CLEAR",);
    }

    /// The three kind constants are the THREE WIRE BITS the two upstreams
    /// agree on, pinned as a SET rather than one at a time: zenoh's
    /// `InterestOptions::SUBSCRIBERS` / `QUERYABLES` / `TOKENS`
    /// (`zenoh-protocol/src/network/interest.rs:249-251` = `1<<1`, `1<<2`,
    /// `1<<3`) and wz's own generated `InterestBodyOwned::su` / `qu` / `to`
    /// accessors, which is where a codegen change would land.
    ///
    /// Pinned through the GENERATED `su()` / `qu()` / `to()` READERS, not
    /// through the literals: a test that only compared `0x02 == 0x02` would
    /// pass even if the codec moved the bit, because both sides of that
    /// comparison are this file's. Here the classification comes from the
    /// codec and the bytes come from the builder, so a disagreement between
    /// them fails.
    ///
    /// All THREE readers are asserted on all THREE builders — the full
    /// 3x3 — because a one-sided check ("the subscriber form reads `su`")
    /// is satisfied by a builder that sets every bit.
    #[cfg(feature = "codec-declare")]
    fn kind_readers(msg: &InterestOwned) -> (bool, bool, bool) {
        let body = interest_body(&msg.header_c_or_f).expect("C||F set -> body present");
        (body.su(), body.qu(), body.to())
    }

    #[cfg(feature = "codec-declare")]
    #[test]
    fn the_kind_constants_are_the_bits_the_generated_codec_reads() {
        assert_eq!(
            kind_readers(&build_interest_subscribers(1, true, true, 0, Some("a")).unwrap()),
            (true, false, false),
            "the SUBSCRIBERS builder must read as su-only through the codec",
        );
        assert_eq!(
            kind_readers(&build_interest_queryables(1, true, true, 0, Some("a")).unwrap()),
            (false, true, false),
            "the QUERYABLES builder must read as qu-only through the codec",
        );
        assert_eq!(
            kind_readers(&build_interest_liveliness_get(1, 0, Some("a")).unwrap()),
            (false, false, true),
            "the token builder must still read as to-only -- this round must \
             not have moved the kind it already had",
        );
        assert_eq!(
            kind_readers(
                &build_interest_kinds(
                    1,
                    InterestKinds::SUBSCRIBERS | InterestKinds::QUERYABLES,
                    true,
                    true,
                    0,
                    Some("a"),
                )
                .unwrap()
            ),
            (true, true, false),
            "a union must read as BOTH through the codec, not as one of them",
        );
    }

    /// A UNION is one Interest with two kind bits, not two Interests. Pinned
    /// because the union is the shape a caller wanting both planes should
    /// reach for (one id, one Final) and because `BitOr` is the only way to
    /// reach a multi-kind value at all.
    ///
    /// Expected body header = KE | SU | QU | R | N | M = `0x77`.
    #[cfg(feature = "codec-declare")]
    #[test]
    fn a_union_of_kinds_rides_one_interest() {
        let both = build_interest_kinds(
            4,
            InterestKinds::SUBSCRIBERS | InterestKinds::QUERYABLES,
            /*current=*/ true,
            /*future=*/ true,
            /*mapping_id=*/ 0,
            Some("demo/**"),
        )
        .unwrap();
        let body = interest_body(&both.header_c_or_f)
            .expect("C||F set -> body present")
            .header;
        assert_eq!(body, 0x77, "body must be KE | SU | QU | R | N | M");
        assert_eq!(
            body & InterestKinds::TOKENS.bits(),
            0,
            "a union that was never asked for tokens must not carry T",
        );
    }

    /// What a session asks of its own is written by what its [`InterestAsk`] says: an end as the
    /// bare Final, whatever the key; a subscriber's tokens with the declare `ext_qos` where the
    /// form carries it and a get's without; the subscribers with the key expressions also under
    /// `omit`, which is of the tokens alone. The get alone is a snapshot. Turned red by an `ends`,
    /// `carries_qos`, `is_snapshot` or `wire_kinds` that reads another of the four fields.
    #[cfg(feature = "codec-declare")]
    #[test]
    fn an_interest_asked_is_written_by_what_it_asks() {
        use LivelinessInterestKeyexprs::{Ask, Omit};
        let wire = |ask, keyexprs| {
            let form = InterestForm {
                keyexprs,
                qos: LivelinessInterestQos::Carry,
            };
            build_interest_asked(5, ask, form, 11, Some("/tail"))
                .unwrap()
                .wire()
        };
        let subscribers = InterestAsk {
            kinds: InterestKinds::SUBSCRIBERS,
            current: true,
            future: true,
            aggregate: true,
        };
        assert_eq!(
            wire(InterestAsk::FINAL, Ask),
            build_interest_final(5).wire()
        );
        assert_eq!(wire(subscribers, Ask)[..3], [0x79, 0x05, 0xF3]);
        assert_eq!(wire(subscribers, Omit), wire(subscribers, Ask));
        let history = InterestAsk::tokens(true, true);
        assert_eq!(wire(history, Ask)[..3], [0xF9, 0x05, 0x79], "Z is set");
        let get = InterestAsk::tokens(true, false);
        assert_eq!(wire(get, Omit)[..3], [0x39, 0x05, 0x78]);
        assert!(get.is_snapshot());
        for ask in [subscribers, history, InterestAsk::FINAL] {
            assert!(!ask.is_snapshot(), "{ask:?}");
        }
    }

    /// A liveliness subscriber's Interest carries the QoS extension where the session's
    /// `liveliness-interest-qos` is `carry`, zenoh's, and none where it is `omit`, zenoh-pico's:
    /// the header's `Z` clear and the message ending at the key. The CONTROL is a get's and a
    /// subscribers' interest, written alike in both forms. Turned red by a pico form that writes the
    /// extension, a zenoh one that drops it, or an extension on an interest of another kind.
    #[cfg(feature = "codec-declare")]
    #[test]
    fn a_liveliness_subscribers_interest_carries_its_qos_where_the_form_does() {
        let wire = |ask, qos| {
            let form = InterestForm {
                keyexprs: LivelinessInterestKeyexprs::Ask,
                qos,
            };
            build_interest_asked(5, ask, form, 0, Some("demo/**"))
                .unwrap()
                .wire()
        };
        for history in [false, true] {
            let ask = InterestAsk::tokens(history, true);
            assert!(ask.carries_qos(LivelinessInterestQos::Carry));
            assert!(!ask.carries_qos(LivelinessInterestQos::Omit));
            let carried = wire(ask, LivelinessInterestQos::Carry);
            let omitted = wire(ask, LivelinessInterestQos::Omit);
            assert!(carried.ends_with(&QOS_EXT_TAIL), "{carried:02x?}");
            assert_eq!(carried.first().map(|h| h & 0x80), Some(0x80), "Z is set");
            assert_eq!(omitted.first().map(|h| h & 0x80), Some(0), "Z is clear");
            assert_eq!(omitted.len() + QOS_EXT_TAIL.len(), carried.len());
            assert_eq!(omitted.get(1..), carried.get(1..omitted.len()));
            assert!(omitted.ends_with(b"demo/**"), "{omitted:02x?}");
        }
        let subscribers = InterestAsk {
            kinds: InterestKinds::SUBSCRIBERS,
            current: true,
            future: true,
            aggregate: false,
        };
        for control in [InterestAsk::tokens(true, false), subscribers] {
            assert_eq!(
                wire(control, LivelinessInterestQos::Carry),
                wire(control, LivelinessInterestQos::Omit),
                "CONTROL: {control:?}"
            );
        }
    }

    /// The ask for the tokens a group's members hold is told from every other by its form and its id: it
    /// asks for no declaration that stands by its flags, and yet for what its reader holds, whose tokens
    /// name no ask in answer to it. The CONTROLs are the same form under an id of a session's own count,
    /// or on the ask for what stands, of another kind or of tokens among others, and the end of one:
    /// those that ask for what stands are read so by their flag alone. Turned red by an id not looked at
    /// (`of_group_ask`), or by the kinds read in part (`asks_tokens_again`).
    #[cfg(all(feature = "session-multicast", feature = "codec-declare"))]
    #[test]
    fn the_ask_for_a_groups_tokens_is_told_from_every_other() {
        let read = |id, ask: InterestAsk| {
            let asked = if ask.ends() {
                build_interest_final(id)
            } else {
                build_interest_exact(id, ask.kinds, ask.current, ask.future, None)
                    .expect("an Interest")
            };
            let wire = asked.wire();
            let mut cursor = sce_forge_runtime::codec::SceCursor::new(&wire);
            let view = wz_codecs::interest::InterestView::decode(&mut cursor).expect("one read");
            let unnamed = says_tokens_unnamed(id, ask.kinds.bits());
            (asks_tokens_again(&view), asks_what_stands(&view), unnamed)
        };
        let id = u64::from(GROUP_ASK) | 6;
        assert_eq!(read(id, TOKENS_AGAIN), (true, true, true));
        for id in [6, u64::from(GROUP_ASK) << 1, u64::from(GROUP_ASK) << 1 | id] {
            assert_eq!(read(id, TOKENS_AGAIN), (false, false, false), "{id:#x}");
        }
        let (again, asks, _) = read(id, InterestAsk::FINAL);
        assert!(!again && !asks, "the end of one");
        for current in [false, true] {
            for kinds in [
                InterestKinds::SUBSCRIBERS,
                InterestKinds::TOKENS | InterestKinds::QUERYABLES,
            ] {
                let ask = InterestAsk {
                    kinds,
                    current,
                    ..TOKENS_AGAIN
                };
                assert_eq!(read(id, ask), (false, current, false), "{ask:?}");
            }
        }
        let stands = InterestAsk::tokens(true, false);
        assert_eq!(read(6, stands), (false, true, false));
        let (again, asks, _) = read(id, stands);
        assert!(!again && asks);
    }

    /// An ask a session makes its group for the tokens of every member is told by its id, as one for
    /// those that stand where it names a key and as one for each to say its own again where it names
    /// none. The CONTROLs are the two forms under an id of a session's own count, the ask for what
    /// stands that names no key, and one for the subscribers. Turned red by a get's ask read as the
    /// group's, or by the two read as one (`group_tokens_asked`).
    #[cfg(all(
        feature = "session-multicast",
        feature = "codec-declare",
        feature = "interest-answer"
    ))]
    #[test]
    fn an_ask_of_a_group_for_its_tokens_says_which_of_the_two_it_is() {
        let read = |id, ask: InterestAsk, key| {
            let asked = build_interest_exact(id, ask.kinds, ask.current, ask.future, key);
            let wire = asked.expect("an Interest").wire();
            let mut cursor = sce_forge_runtime::codec::SceCursor::new(&wire);
            let view = wz_codecs::interest::InterestView::decode(&mut cursor).expect("one read");
            group_tokens_asked(&view)
        };
        let id = GROUP_ASK | 6;
        let on = Some((crate::wire_id::ExprId::MAX, None));
        let stands = InterestAsk::tokens(true, false);
        assert_eq!(read(id.into(), stands, on), Some((id, true)));
        let with_keys = InterestAsk {
            kinds: InterestKinds::TOKENS | InterestKinds::KEYEXPRS,
            ..stands
        };
        assert_eq!(read(id.into(), with_keys, on), Some((id, true)));
        assert_eq!(read(id.into(), with_keys, None), None);
        assert_eq!(read(id.into(), TOKENS_AGAIN, None), Some((id, false)));
        assert_eq!(read(id.into(), stands, None), None);
        for (ask, key) in [(stands, on), (TOKENS_AGAIN, None)] {
            assert_eq!(read(6, ask, key), None, "{ask:?}");
        }
        let subscribers = InterestAsk {
            kinds: InterestKinds::SUBSCRIBERS,
            ..stands
        };
        assert_eq!(read(id.into(), subscribers, on), None);
    }

    /// The ask a session makes its group for every subscriber and queryable is told by its id, on the key
    /// it names by a number and on none, and with the tokens in the same one. The CONTROLs are the same
    /// under an id of a session's own count, the ask for one of the two kinds, and one for what is to
    /// come. Turned red by another ask of the group's taken for its last (`group_entities_asked`).
    #[cfg(all(
        feature = "session-multicast",
        feature = "codec-declare",
        feature = "interest-answer"
    ))]
    #[test]
    fn an_ask_of_a_group_for_its_entities_is_told_on_a_key_and_on_none() {
        let read = |id, kinds, (current, future), key| {
            let asked = build_interest_exact(id, kinds, current, future, key);
            let wire = asked.expect("an Interest").wire();
            let mut cursor = sce_forge_runtime::codec::SceCursor::new(&wire);
            let view = wz_codecs::interest::InterestView::decode(&mut cursor).expect("one read");
            group_entities_asked(&view)
        };
        let id = GROUP_ASK | 7;
        let both = InterestKinds::SUBSCRIBERS | InterestKinds::QUERYABLES;
        let stands = (true, false);
        for key in [Some((crate::wire_id::ExprId::MAX, None)), None] {
            assert_eq!(read(id.into(), both, stands, key), Some((id, false)));
            let all = both | InterestKinds::TOKENS;
            assert_eq!(read(id.into(), all, stands, key), Some((id, true)));
            assert_eq!(read(7, both, stands, key), None);
            for kinds in [InterestKinds::SUBSCRIBERS, InterestKinds::TOKENS] {
                assert_eq!(read(id.into(), kinds, stands, key), None);
            }
            assert_eq!(read(id.into(), both, (false, true), key), None);
        }
    }

    /// The MODE axis is independent of the kind axis, and all three non-Final
    /// modes are reachable on the new builders. Without this the C/F pair
    /// would be pinned only at the value both liveliness callers happen to
    /// use, and a builder that hardcoded `CurrentFuture` would pass every
    /// other test in this module.
    ///
    /// The body header is asserted CONSTANT across the three so the mode
    /// cannot be leaking into the kind byte.
    #[cfg(feature = "codec-declare")]
    #[test]
    fn every_non_final_mode_is_reachable_without_touching_the_kind_byte() {
        let cases = [
            (true, true, 0x79u8),  // CurrentFuture: MID | C | F
            (true, false, 0x39u8), // Current:       MID | C
            (false, true, 0x59u8), // Future:        MID | F
        ];
        for (current, future, outer) in cases {
            let msg = build_interest_subscribers(1, current, future, 0, Some("a")).unwrap();
            assert_eq!(
                msg.header, outer,
                "outer header for (current={current}, future={future})",
            );
            assert_eq!(
                interest_body(&msg.header_c_or_f)
                    .expect("C||F set -> body present")
                    .header,
                0x73,
                "the kind byte must not move with the mode",
            );
        }
    }

    /// N and M are DERIVED, never supplied — the alias / composite / literal
    /// axis behaves on the new builders exactly as it does on the token ones.
    /// This is the regression guard that the generalisation did not lose the
    /// wireexpr derivation while moving the kind bits out.
    #[cfg(feature = "codec-declare")]
    #[test]
    fn the_wireexpr_derivation_survives_the_kind_generalisation() {
        // Pure alias: no suffix -> N clear. body = KE | SU | R | M = 0x53.
        let alias = build_interest_subscribers(5, false, true, /*mapping_id=*/ 11, None).unwrap();
        assert_eq!(
            alias.wire(),
            vec![0x59u8, 0x05, 0x53, 0x0B],
            "alias form must clear N and carry the mapping id verbatim",
        );

        // Composite: alias + tail -> N set. body = KE | SU | R | N | M = 0x73.
        let composite =
            build_interest_subscribers(5, false, true, /*mapping_id=*/ 11, Some("/tail")).unwrap();
        let mut expected = vec![0x59u8, 0x05, 0x73, 0x0B, 0x05];
        expected.extend_from_slice(b"/tail");
        assert_eq!(composite.wire(), expected);
    }
}
