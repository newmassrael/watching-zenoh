// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! Deploy-declared capacity constants — the SSOT for the bounded
//! backing sizes (`N`) the application-layer registries and the
//! owned-output value modules pin onto [`crate::bounded::BoundedVec`]
//! / [`crate::bounded::BoundedString`].
//!
//! # Why a const module rather than a type parameter
//!
//! ARCHITECTURE.md §2.4 mandates `static-first, dynamic-opt-in`. The
//! capacities here are **deploy facts**: how many subscriptions a
//! firmware holds, how long a keyexpr it admits. In the current scope
//! (one SCXML machine per sidecar — §2.1) there is exactly one
//! instance of each registry per build, so no two instances of the
//! same registry kind ever carry *different* capacities. Encoding a
//! per-instance capacity distinction the domain does not have (a
//! `const N` type parameter, or a `DeployCaps` trait) would be
//! speculative generality — the textbook YAGNI position is to make
//! capacity a build-wide constant and let a registry field bind it
//! directly:
//!
//! ```ignore
//! subscribers: BoundedVec<Subscriber<C>, { caps::MAX_SUBSCRIPTIONS }>,
//! ```
//!
//! A `const`-path is a valid const-generic argument on stable Rust
//! (it is a concrete value, not a generic parameter), so this needs
//! no `generic_const_exprs`. If a future round introduces multiple
//! machines per firmware, the instance divergence is resolved at
//! *deploy-codegen* time (the generator emits one capacity profile per
//! machine), not by adding a type parameter here.
//!
//! # Backing-profile interaction
//!
//! Per [`crate::bounded`], `N` is the hard limit only on the FIXED
//! backing (`alloc` off, or `bounded-heapless` on: the MCU profiles); on
//! the growable backing (the AP profile) it is advisory and `push` never
//! fails. So these values bound the MCU footprint and serve as
//! documentation on AP. Before `bounded-heapless`, every MCU deploy linked
//! an allocator and therefore compiled the growable backing, which made
//! every limit here advisory on the MCU too; that feature is what turns
//! them into refusals ([`crate::bounded::ENFORCES_CAPACITY`] says which a
//! build has).
//!
//! # Provenance
//!
//! These are **documented defaults**, and each is also a number an image
//! can state for itself. Every limit is declared in `deploy/wz-config.toml`
//! (its name, default and help) and its value is read in the generated
//! `caps_generated.rs` as `limit(option_env!("WZ_LIMIT_<NAME>"), <default>)`:
//! the default when the build does not say, the number the build's
//! environment states when it does; each constant below binds a name the
//! code uses to that value. A firmware that only answers two short queries
//! has no use for 16 subscription rows of 256 bytes of key and pays for them
//! in RAM; it states `WZ_LIMIT_MAX_SUBSCRIPTIONS=1` and every table sized by
//! the constant is sized by that. The numbers stay build-wide constants (one
//! value per name per image), because that is the shape of the fact; what is
//! configurable is where the value comes from: for a Zephyr image from
//! Kconfig (`deploy/Kconfig.limits`, generated from the declaration by
//! `scripts/lib/wz_config.py`, which `--check`s that it, the generated module
//! and the bindings below are current), for another front end from whatever
//! sets the environment of the cargo build (the deploy file's `limits` keys
//! are the next such front end). A value that is not a decimal number is a
//! compile error, not a default. A limit only one capability's machines read
//! (its `read_by`) has no Kconfig symbol to set in a configuration without
//! that capability, and in a build without its feature a value off the
//! default is a compile error as well.
//!
//! Distinct from protocol constants fixed by the zenoh wire spec (e.g. the
//! 16-byte ZID ceiling) — those are not tunable and land in a sibling
//! `limits` module when their first consumer (the registry's `own_zid`
//! field) migrates.

#[path = "caps_generated.rs"]
mod generated;

// Where each limit is bound, as the declaration states it: one `LimitBinding`
// per limit, named as the limit is here. Generated; it states where a value
// may be decided and moves no value itself. Documented from inside.
#[path = "caps_binding_generated.rs"]
pub mod binding;

/// A limit: `stated` is the text of the build's `WZ_LIMIT_<NAME>`, if it set one.
const fn limit(stated: Option<&str>, default: usize) -> usize {
    let Some(text) = stated else {
        return default;
    };
    let digits = text.as_bytes();
    assert!(!digits.is_empty(), "a WZ_LIMIT_* value is empty");
    let mut value = 0usize;
    let mut rest = digits;
    while let [digit, tail @ ..] = rest {
        assert!(
            digit.is_ascii_digit(),
            "a WZ_LIMIT_* value is not a decimal number"
        );
        let next = match value.checked_mul(10) {
            Some(tens) => tens.checked_add(digit.saturating_sub(b'0') as usize),
            None => None,
        };
        assert!(
            next.is_some(),
            "a WZ_LIMIT_* value is past the address space"
        );
        value = match next {
            Some(next) => next,
            None => 0,
        };
        rest = tail;
    }
    value
}

/// Maximum byte length of a canonicalized keyexpr stored by a registry
/// (subscription pattern, resolved peer mapping). Bounds
/// [`crate::keyexpr_canon::canonize_keyexpr`]'s output buffer on the
/// no-alloc backing; a pattern whose canonical form exceeds this is
/// rejected with [`crate::keyexpr_canon::KeyexprCanonError::ExceedsCapacity`]
/// rather than silently truncated.
pub const MAX_KEYEXPR_BYTES: usize = generated::MAX_KEYEXPR_BYTES;

/// The longest key, in bytes, a session reads of a peer that names it by an id: the key the peer
/// declared under the id, and that key with what a message says after the id. Four times
/// [`MAX_KEYEXPR_BYTES`] in a host's build, which keeps the first in its key arena at its own length
/// and composes the second in a frame no shorter key enters; [`MAX_KEYEXPR_BYTES`] itself in an
/// image with no operating system and on the fixed backing, whose rows are that long.
pub const PEER_KEYEXPR_BYTES: usize = if cfg!(any(target_os = "none", feature = "bounded-heapless"))
{
    MAX_KEYEXPR_BYTES
} else {
    MAX_KEYEXPR_BYTES.saturating_mul(4)
};

/// Whether this build reads a peer's key longer than its own keys are: false where one row holds
/// either, which then asks nothing of the longer bound.
pub const PEER_KEYS_RUN_LONGER: bool = PEER_KEYEXPR_BYTES > MAX_KEYEXPR_BYTES;

/// The integer a row that keeps a key's length beside it keeps it in: the narrowest that holds
/// [`MAX_KEYEXPR_BYTES`], chosen when the build is made, so a build of the default bound keeps a
/// declaration's row head as small as its fields allow and one whose bound was raised past
/// `u16` keeps every length it admits.
pub type KeyLen = <KeyLenOf<{ MAX_KEYEXPR_BYTES <= u16::MAX as usize }> as Narrowest>::Int;

/// The choice behind [`KeyLen`]: whether the bound on a key's length fits a `u16`.
pub struct KeyLenOf<const FITS_U16: bool>;

/// The integer a choice of [`KeyLenOf`] makes.
pub trait Narrowest {
    /// The integer.
    type Int;
}

impl Narrowest for KeyLenOf<true> {
    type Int = u16;
}

impl Narrowest for KeyLenOf<false> {
    type Int = u32;
}

const _: () = assert!(
    (MAX_KEYEXPR_BYTES as u64) < (1u64 << (8 * core::mem::size_of::<KeyLen>() as u64)),
    "KeyLen must hold MAX_KEYEXPR_BYTES"
);

/// The bytes of key text the keyed rows of a session's tables of the lent policy hold at once, in
/// the one key arena they share ([`crate::key_arena`]): each key a block of its header and its
/// bytes. A key of the session's own that finds no room is refused as one that finds its table
/// full is; one a peer sends is dropped and counted. Must be at least `1` and within what a key
/// arena addresses.
pub const KEY_ARENA_BYTES: usize = generated::KEY_ARENA_BYTES;

const _: () = assert!(
    KEY_ARENA_BYTES >= 1 && KEY_ARENA_BYTES <= crate::key_arena::MAX_KEY_ARENA_BYTES,
    "KEY_ARENA_BYTES must be at least 1 and within what a key arena addresses"
);

/// The rows of each table of a session whose memory is committed at its open, in a build that commits
/// a reservation in two steps (`commit-rows`, `wz_heap::late_commit`): the rest of each table is
/// committed a chunk at a time as its rows are first used. The default is every row. It sizes no
/// table, and is read only by a build with that feature: a build without it that states a count does
/// not compile.
#[cfg(feature = "commit-rows")]
pub const OPEN_COMMITTED_ROWS: usize = generated::OPEN_COMMITTED_ROWS;

/// Maximum number of concurrently-registered local subscriptions in a
/// [`crate::pubsub::SubscriberRegistry`]. Bounds the registry's
/// subscriber table on the no-alloc backing; a `register` past this is
/// rejected (`RegisterError::TableFull`) rather than growing the table.
pub const MAX_SUBSCRIPTIONS: usize = generated::MAX_SUBSCRIPTIONS;

/// How many distinct keys the receive match cache ([`crate::pubsub::SubscriberRegistry`]'s memory
/// of which subscriptions a key matched) holds at once. A direct-mapped table: a key that maps to
/// a used slot replaces what was there. `0` leaves the cache out: every message is matched against
/// the subscriptions, which reaches the same subscribers in the same order. A count of keys and
/// not a table of sessions: it sizes the cache only.
pub const MATCH_MEMO_SLOTS: usize = generated::MATCH_MEMO_SLOTS;

/// [`MATCH_MEMO_SLOTS`] for a table of the fixed storage policy, which holds its cache in RAM
/// whether or not a slot is used and so states the count apart from the heap's. `0` (the default)
/// leaves the cache out of such a build.
pub const MATCH_MEMO_FIXED_SLOTS: usize = generated::MATCH_MEMO_FIXED_SLOTS;

/// The longest key, in bytes, a fixed-policy match cache slot holds. A longer key is matched on
/// every arrival and not remembered. Read only where [`MATCH_MEMO_FIXED_SLOTS`] is above `0`.
pub const MATCH_MEMO_KEY_BYTES: usize = generated::MATCH_MEMO_KEY_BYTES;

/// How many samples one delivery lane ([`crate::delivery_lane::DeliveryLane`]) holds at once, the
/// `EVENTS` of the lane a host builds. A sample past it is refused and counted. Must be at least
/// `1`: a lane nothing can enter is not a smaller lane.
pub const DELIVERY_LANE_EVENTS: usize = generated::DELIVERY_LANE_EVENTS;

/// How many bytes of copied samples one delivery lane holds at once, the end of the byte area a
/// sample skipped to stay in one piece included. Must be at least `1`.
pub const DELIVERY_LANE_BYTES: usize = generated::DELIVERY_LANE_BYTES;

/// How many callback invocations one delivery lane owes at once. A host that admits a sample once
/// for each subscription it reaches owes one per sample, so this binds there only past
/// [`DELIVERY_LANE_EVENTS`] and is left larger than it. Must be at least `1`.
pub const DELIVERY_LANE_CALLBACKS: usize = generated::DELIVERY_LANE_CALLBACKS;

const _: () = assert!(
    DELIVERY_LANE_EVENTS >= 1 && DELIVERY_LANE_BYTES >= 1 && DELIVERY_LANE_CALLBACKS >= 1,
    "the delivery lane limits must each be at least 1"
);

/// Maximum number of concurrently-registered local queryables in a
/// [`crate::query::QueryableRegistry`]. Bounds the registry's queryable
/// table on the no-alloc backing; a `register` past this is rejected
/// (`RegisterError::TableFull`) rather than growing the table.
pub const MAX_QUERYABLES: usize = generated::MAX_QUERYABLES;

/// The batches a stream link's transmit ring holds where each link lends its session one ring
/// (`crate::tx_ring::RING_RECORDS`): past one, the batches a window filled are written together.
/// `build.rs` reads the same name to count the ring's records.
pub const LINK_TX_BATCHES: usize = generated::LINK_TX_BATCHES;

/// The batches a link's receive buffer holds, each link's own or each of the pool its links share:
/// past one, a read into a buffer that holds nothing takes as many of the peer's batches as have
/// arrived, and the link hands them over one after another without reading again.
pub const LINK_RX_BATCHES: usize = generated::LINK_RX_BATCHES;

/// The rows of a session's queryables kept for the queryables of history caches beside
/// [`MAX_QUERYABLES`]: a cache's queryable takes one while the session's share of them has one
/// free, and an application's never does. `0` reserves none.
pub const MAX_HISTORY_QUERYABLES: usize = generated::MAX_HISTORY_QUERYABLES;

/// How many fragments a datagram link's writer writes in a row when the
/// `datagram-fragment-pacing` policy is on ([`crate::fragment_pacing::FragmentPacer`]). `0`
/// states none, which is wz's own: an open under the policy that leaves it so is refused
/// ([`crate::fragment_pacing::admit`]).
pub const DATAGRAM_FRAGMENT_BURST: usize = generated::DATAGRAM_FRAGMENT_BURST;

/// The microseconds that pass after the last fragment before the next one past the burst, when
/// the `datagram-fragment-pacing` policy is on. `0` states none, as for
/// [`DATAGRAM_FRAGMENT_BURST`].
pub const DATAGRAM_FRAGMENT_GAP_US: usize = generated::DATAGRAM_FRAGMENT_GAP_US;

/// The most bytes of selector parameters a query from a peer may carry for the node to run it;
/// 0 sets no bound. A longer query reaches no queryable and is counted
/// ([`crate::query::QueryPeer::oversize_refusals`]).
pub const QUERY_PARAMETERS_MAX_BYTES: usize = generated::QUERY_PARAMETERS_MAX_BYTES;

/// The most bytes of attachment a query from a peer may carry for the node to run it; 0 sets no
/// bound. Applied as [`QUERY_PARAMETERS_MAX_BYTES`] is.
pub const QUERY_ATTACHMENT_MAX_BYTES: usize = generated::QUERY_ATTACHMENT_MAX_BYTES;

/// Maximum number of concurrently-outstanding pending z_get queries in a
/// [`crate::reply::ReplyRegistry`]. Bounds the registry's pending table
/// on the no-alloc backing; a `register` past this is rejected
/// (`RegisterError::TableFull`) rather than growing the table.
pub const MAX_PENDING_QUERIES: usize = generated::MAX_PENDING_QUERIES;

/// How many queries a peer sent over one link the link remembers the key form of at once
/// (`crate::shared_key_ids::LinkKeys`), so that a reply names its key as the query did. The
/// queries are the peer's, not this node's, so the count is not [`MAX_PENDING_QUERIES`]: a query
/// never ended gives way to the newest, and one past it is still answered, in the link's own form.
pub const LINK_NOTED_REQUESTS: usize = generated::LINK_NOTED_REQUESTS;

/// Maximum number of installed declaration observers per list
/// (`on_decl` / `on_undecl`) in each of the remote-declaration
/// registries ([`crate::declare::subscriber::RemoteSubscriberRegistry`],
/// [`crate::declare::queryable::RemoteQueryableRegistry`],
/// [`crate::declare::liveliness::LivelinessRegistry`]). Bounds each
/// observer list on the no-alloc backing; an `on_*_declared_sink` past
/// this is rejected (`RegisterError::TableFull`) rather than
/// growing the list. Observers are installed once at startup, so the
/// default is small.
pub const MAX_DECL_OBSERVERS: usize = generated::MAX_DECL_OBSERVERS;

/// Maximum number of concurrently-registered liveliness-subscriber
/// interest slots in a
/// [`crate::declare::liveliness_subscriber::LivelinessSubscriberRegistry`].
/// Bounds the registry's slot table on the no-alloc backing; a `register`
/// past this is rejected rather than growing the table.
pub const MAX_LIVELINESS_SUBSCRIPTIONS: usize = generated::MAX_LIVELINESS_SUBSCRIPTIONS;

/// Maximum number of liveliness tokens wz itself can declare and hold
/// concurrently in a `crate::declare::local_token::LocalTokenRegistry`
/// (the declarer-side mirror of [`MAX_LIVELINESS_SUBSCRIPTIONS`]). Bounds
/// the registry's token table on the no-alloc backing; a `register` past
/// this is rejected (`RegisterError::TableFull`) rather than growing the
/// table. R311hn (Track 2, Decision 2 no-heap emit) — was an unbounded
/// `HashMap` on the prior alloc-only backing.
pub const MAX_LOCAL_TOKENS: usize = generated::MAX_LOCAL_TOKENS;

/// The publishers a session holds at once, each with the write filter that asks whether anything
/// subscribes to its key. A declaration past it is refused, having sent nothing.
pub const MAX_PUBLISHERS: usize = generated::MAX_PUBLISHERS;

/// The queriers a session holds at once, each with the write filter that asks whether anything
/// answers on its key. A declaration past it is refused, having sent nothing.
pub const MAX_QUERIERS: usize = generated::MAX_QUERIERS;

/// The matching listeners a session holds at once, over all its publishers and queriers. A
/// declaration past it is refused, having sent nothing.
pub const MAX_MATCHING_LISTENERS: usize = generated::MAX_MATCHING_LISTENERS;

/// The declaration watches a session holds at once, over every kind of entity watched. A watch
/// past it is refused, having installed nothing.
pub const MAX_DECL_WATCHES: usize = generated::MAX_DECL_WATCHES;

/// The operations of a session of the cooperative engine that write to its faces at once, each
/// from a slot of its own reserved at the open: the rows of that table. One that finds every slot
/// taken waits for one when it blocks, and is refused when it may be dropped.
pub const PLAN_SLOTS: usize = generated::PLAN_SLOTS;

/// The transport events listeners a session holds at once. A listener past it is refused, having
/// been told nothing.
pub const MAX_TRANSPORT_EVENTS_LISTENERS: usize = generated::MAX_TRANSPORT_EVENTS_LISTENERS;

/// The link events listeners a session holds at once, apart from the transport events
/// listeners' bound. A listener past it is refused, having been told nothing.
pub const MAX_LINK_EVENTS_LISTENERS: usize = generated::MAX_LINK_EVENTS_LISTENERS;

/// The distinct key expressions a session declares to its peers at once (each held by every
/// entity that names it). A declaration of one more distinct key is refused, having sent nothing.
pub const MAX_DECLARED_KEYEXPRS: usize = generated::MAX_DECLARED_KEYEXPRS;

/// The sessions a program holds through the C ABI open at once: the slots of the process's pool of
/// sessions, reserved at the library's first object when the program reserved none.
pub const HELD_SESSIONS: usize = generated::HELD_SESSIONS;

/// How many threads may be inside the program's callbacks at once in a C ABI library without
/// `std` and with threads: the entries of the table that marks each one, which has no
/// thread-local storage to do it. A callback a thread past it would run is not run, and counted.
pub const CALLBACK_THREADS: usize = generated::CALLBACK_THREADS;

/// The sessions open at once in a process on the fixed storage policy: the rows of the one table a
/// reach of a session's engine names it by (the cooperative engine's `reach`), which lie in static
/// memory; the open of one more is refused. On the heap policy it bounds nothing: an open takes a
/// row of the heap when none is vacant, and the table keeps it for the next open.
pub const ENGINE_ROWS: usize = generated::ENGINE_ROWS;

/// The slots of each pool of the objects a program holds through the C ABI whose memory is committed
/// as the pools are reserved, in a build that commits a reservation in two steps (`commit-rows`, and
/// every build for Windows): the rest of each is committed a chunk at a time as its slots are first
/// taken. The default leaves the count to the library; any other build commits every slot whatever
/// this states.
pub const HELD_COMMITTED_SLOTS: usize = generated::HELD_COMMITTED_SLOTS;

/// The owned samples a program holds through the C ABI at once: the slots of the process's pool of
/// samples, reserved as [`HELD_SESSIONS`]'s is.
pub const HELD_SAMPLES: usize = generated::HELD_SAMPLES;

/// The owned replies and reply errors a program holds through the C ABI at once: the slots of the
/// process's pool of replies, reserved as [`HELD_SESSIONS`]'s is.
pub const HELD_REPLIES: usize = generated::HELD_REPLIES;

/// The owned queries a program holds through the C ABI at once: the slots of the process's pool of
/// queries, reserved as [`HELD_SESSIONS`]'s is.
pub const HELD_QUERIES: usize = generated::HELD_QUERIES;

/// The configs a program holds through the C ABI at once: the slots of the process's pool of
/// configs, each the size of one config of the build, reserved as [`HELD_SESSIONS`]'s is.
pub const HELD_CONFIGS: usize = generated::HELD_CONFIGS;

/// The hellos a program keeps through the C ABI at once: the slots of the process's pool of kept
/// hellos, each holding [`SCOUT_HELLO_LOCATORS`] locators, reserved as [`HELD_SESSIONS`]'s is.
pub const HELD_HELLOS: usize = generated::HELD_HELLOS;

/// The bytes of the one arena the owned payloads, strings and slices a program holds through the
/// C ABI lie in, and the keys and parameters of the queries it keeps, its allocator's control
/// among them: each takes a block of its own bytes and head, refused only when no free block holds
/// it. Reserved as [`HELD_SESSIONS`]'s pool is.
pub const HELD_PAYLOAD_BYTES: usize = generated::HELD_PAYLOAD_BYTES;

/// The encodings a program holds through the C ABI at once: the slots of the process's pool of
/// encodings, each with room for a schema of [`MAX_ENCODING_SCHEMA_BYTES`], reserved as
/// [`HELD_SESSIONS`]'s pool is.
pub const HELD_ENCODINGS: usize = generated::HELD_ENCODINGS;

/// The longest schema an encoding a program builds may carry, and the room every place that keeps
/// an encoding to send it later holds for one. A longer one is refused where it is made, never cut
/// short; one a peer sends is read where it lies.
pub const MAX_ENCODING_SCHEMA_BYTES: usize = generated::MAX_ENCODING_SCHEMA_BYTES;

/// The bytes of the arena a session's advanced publishers keep their caches' samples in together,
/// each in a block as long as it is. A sample that finds no block free lets the oldest of its own
/// cache go, and one no block holds is sent and not kept
/// ([`crate::cache_arena::CacheTable::count_lost`]).
pub const ADVANCED_CACHE_BYTES: usize = generated::ADVANCED_CACHE_BYTES;

/// The advanced publishers a session holds at once, each in a place of the session's own. A
/// declaration past it is refused, having declared nothing.
pub const MAX_ADVANCED_PUBLISHERS: usize = generated::MAX_ADVANCED_PUBLISHERS;

/// The advanced subscribers a session holds at once, owned and background, each in a place of the
/// session's own. A declaration past it is refused, having declared nothing.
pub const MAX_ADVANCED_SUBSCRIBERS: usize = generated::MAX_ADVANCED_SUBSCRIBERS;

/// The sample-miss listeners one advanced subscriber of the zenoh-pico interface holds at once,
/// owned and background, each in a room of the subscriber's place. A declaration past them is
/// refused, its closure let go of.
pub const MAX_SAMPLE_MISS_LISTENERS: usize = generated::MAX_SAMPLE_MISS_LISTENERS;

/// The sources one advanced subscriber orders at once, of each of its two kinds (sequenced and
/// timestamped): the rows of the table kept with the subscriber, the ones past the first in the
/// memory it holds samples back in. A source met while every row is taken is not ordered, and the
/// others keep their rows.
pub const MAX_ADVANCED_SOURCES: usize = generated::MAX_ADVANCED_SOURCES;

/// The bytes one advanced subscriber holds samples back in, kept with the subscriber: one ring of
/// records, each a sample as long as it is, until what comes before it is in. A sample that finds
/// no room is not held: what its source holds goes on first, in order, and then it.
pub const ADVANCED_SUBSCRIBER_PENDING_BYTES: usize = generated::ADVANCED_SUBSCRIBER_PENDING_BYTES;

/// The numbered keys one config of the pico C ABI holds at once: the rows of its table, fixed in
/// the config object. A new key past them is refused at its insert.
pub const CONFIG_ENTRIES: usize = generated::CONFIG_ENTRIES;

/// The bytes of value text one config of the pico C ABI holds, each value with its terminator, in
/// one text fixed in the config object. A value that finds no room is refused at its insert.
pub const CONFIG_TEXT_BYTES: usize = generated::CONFIG_TEXT_BYTES;

/// The locators of the node a lookup finds that the open dials, each at most [`MAX_LOCATOR_LEN`]
/// bytes, and with them the size of the one Hello the lookup keeps; and the locators of that
/// length a hello a program keeps has room for. A program's scout hands over every locator of a
/// Hello, whatever this states.
pub const SCOUT_HELLO_LOCATORS: usize = generated::SCOUT_HELLO_LOCATORS;

/// The bytes a scout of the pico C ABI reads each datagram into, the one after it over the last:
/// with room for the views it lends a Hello's locators by, the storage `z_scout` takes on its
/// caller's stack. A longer Hello is told to nobody, and said in the log.
pub const SCOUT_RECORD_BYTES: usize = generated::SCOUT_RECORD_BYTES;

/// How deep the JSON5 document a config of the pico C ABI is handed may nest, the outermost object
/// being 1. A deeper document is refused at its door.
pub const CONFIG_DOCUMENT_DEPTH: usize = generated::CONFIG_DOCUMENT_DEPTH;

const _: () = assert!(
    CONFIG_DOCUMENT_DEPTH >= 3,
    "a document's zext member reaches its policies and limits at a depth of 3"
);

const _: () = assert!(
    CONFIG_ENTRIES >= 1 && CONFIG_ENTRIES <= 255 && CONFIG_TEXT_BYTES >= 1,
    "a config holds at least one key, at most one row for each key but one, and some text"
);

/// Maximum number of inbound SUBSCRIBER `Interest`s one
/// [`crate::pubsub::SubscriberRegistry`] remembers — zenoh's per-face
/// `remote-interests` table, session-local half.
///
/// One entry per live remote publisher that armed a write filter over this
/// session (`net/filtering.c` `_z_write_filter_create` emits exactly one
/// Interest per declared publisher), retired on that publisher's
/// `Interest(Final)`. A peer with more concurrently-declared publishers than
/// this does not get the surplus ones registered: a link's is told on their keys that a subscriber
/// stands, so their filters stay open. The table
/// is a linear scan on every inbound Interest and every local declare.
pub const MAX_INBOUND_SUB_INTERESTS: usize = generated::MAX_INBOUND_SUB_INTERESTS;

/// The interests of a table that lays its rows out in itself, on a policy with no pool and no
/// allocator behind it: [`MAX_INBOUND_SUB_INTERESTS`], but 16 where a host's build bounds a peer by
/// more than 1,024, and no more than [`SESSION_MAX_INBOUND_SUB_INTERESTS`], as
/// [`INLINE_REMOTE_DECLS`] is held.
pub const INLINE_SUB_INTERESTS: usize = inline_rows(
    MAX_INBOUND_SUB_INTERESTS,
    16,
    SESSION_MAX_INBOUND_SUB_INTERESTS,
);

/// Maximum number of a peer's Interests in key expressions one link keeps under the
/// `south-on-interest` value of `key-declaration-demand`
/// (`crate::shared_key_ids::LinkKeys`): one per publisher, querier and liveliness subscriber
/// of the peer, which a zenoh session asks key expressions with. One past them is not kept, and
/// the keys it would have let the link be told go whole.
#[cfg(feature = "keyexpr-declare-on-interest")]
pub const MAX_INBOUND_KEY_INTERESTS: usize = generated::MAX_INBOUND_KEY_INTERESTS;

/// Maximum number of keyexpr aliases ONE peer may have declared to this session
/// at a time (`DeclKexpr.id -> keyexpr`, the deploy `limits` key
/// `peer_keyexpr_aliases`). Bounds [`crate::id_map::PeerAliases`] on the fixed
/// backing: a `DeclKexpr` for a NEW id with the table full is refused and
/// counted, the alias is not recorded, and a later reference to it resolves to
/// nothing (the message naming it is dropped, as one naming an undeclared id
/// always was) rather than growing a table the peer controls.
///
/// A fixed backing allocates this many rows of [`MAX_KEYEXPR_BYTES`] text per
/// SESSION, which is why it is a number the deploy file states and not a hidden
/// constant: `deploy/mcu_client_and_group.yaml` carries the 16 of a
/// microcontroller's image, and
/// `tests/system/files/session_slot_pool_deploy.rs` holds the two equal.
pub const MAX_PEER_KEYEXPR_ALIASES: usize = generated::MAX_PEER_KEYEXPR_ALIASES;

/// The aliases of a table that lays its rows out in itself, on a policy with no pool and no
/// allocator behind it: [`MAX_PEER_KEYEXPR_ALIASES`], but the 16 of a microcontroller's image where
/// a host's build bounds a peer by more than 1,024, whose rows are addresses in a pool and would be
/// memory of every face here; and no more than a session holds of all its peers
/// ([`SESSION_MAX_PEER_KEYEXPR_ALIASES`]), which no pool counts there.
pub const INLINE_KEY_ALIASES: usize = inline_rows(
    MAX_PEER_KEYEXPR_ALIASES,
    16,
    SESSION_MAX_PEER_KEYEXPR_ALIASES,
);

/// The rows a table that lays them out in itself has for one peer: `peer`, a peer's bound, but
/// `few` where a host's build bounds a peer by more than 1,024; and never more than `session`, the
/// bound of all the session's peers together, as no pool counts them for such a table.
const fn inline_rows(peer: usize, few: usize, session: usize) -> usize {
    let rows = if peer > 1024 && !cfg!(any(target_os = "none", feature = "bounded-heapless")) {
        few
    } else {
        peer
    };
    if rows < session {
        rows
    } else {
        session
    }
}

/// Maximum number of entries of the key-id dictionary every node of a deployment shares
/// (`shared-key-ids`, the `shared_key_ids` module): a dictionary of more is refused when it is
/// given, before any session holds it. The dictionary is one block every link of the session
/// shares, so this bounds what an open may be handed; it sizes the place a program that lays its
/// places out ahead keeps for one (`shared_key_ids::PLACE_BYTES`).
pub const MAX_SHARED_KEY_IDS: usize = generated::MAX_SHARED_KEY_IDS;

/// The per-key payload series ONE `stats/filters` key of a session holds in each direction
/// (`transport-stats`): the label sets its payloads are counted under. The rows of every key
/// are reserved when the filter list is set; a payload of a label set past its key's rows is
/// counted under no key and counted as refused
/// (`stats_registry::TransportMetrics::per_key_refused`).
pub const STATS_KEY_SERIES: usize = generated::STATS_KEY_SERIES;

/// Maximum number of declarations of ONE kind (subscribers, queryables, liveliness
/// tokens) a peer may hold open to this session at a time (the deploy `limits`
/// key `remote_decls`). Bounds each kind's [`crate::id_map::PeerDeclarations`] on the
/// fixed backing: a `Decl*` for a NEW id with its table full is refused and counted and
/// is not announced to the application, as one whose keyexpr does not resolve never was.
/// The peer's table then misses a declaration, and until the link is lost it is read as
/// reaching every key, so a write or a query is sent rather than lost.
pub const MAX_REMOTE_DECLS: usize = generated::MAX_REMOTE_DECLS;

/// The declarations of one kind of a table that lays its rows out in itself, on a policy with no pool
/// and no allocator behind it: [`MAX_REMOTE_DECLS`], but 256 where a host's build bounds a peer by
/// more than 1,024, and no more than [`SESSION_MAX_REMOTE_DECLS`], as [`INLINE_KEY_ALIASES`] is held.
pub const INLINE_REMOTE_DECLS: usize = inline_rows(MAX_REMOTE_DECLS, 256, SESSION_MAX_REMOTE_DECLS);

/// Maximum number of replies ONE session's consolidating gets hold back, the latest
/// of each key until the get's `Final` (the deploy `limits` key `pending_replies`):
/// the rows of the session's one table of held replies
/// (`crate::reply_hold::HeldReplies`) and, past those, of its key arena. A reply of a key past them is handed to the
/// get's callback at once, unconsolidated, and counted. A queryable writes each reply
/// as it makes it (`crate::reply_pass::ReplyPass`), so this count bounds none of its
/// replies.
pub const MAX_PENDING_REPLIES: usize = generated::MAX_PENDING_REPLIES;

/// Maximum number of `ResponseFinal`s ONE session may owe between two drains (the
/// deploy `limits` key `pending_finals`). A Request that would need a Final the
/// table cannot hold is refused BEFORE its queryables run, and counted: a query
/// that cannot be terminated is not answered, because a reply with no `Final`
/// after it leaves the peer's `get` open until its own timeout.
pub const MAX_PENDING_FINALS: usize = generated::MAX_PENDING_FINALS;

/// Maximum byte length of the payload of ONE reply, and the bytes of an
/// attachment it carries beside it (the deploy `limits` key
/// `reply_payload_bytes`). A reply that does not fit is refused with
/// [`crate::query_sink::ReplyError::PayloadTooLarge`], never truncated.
pub const MAX_REPLY_PAYLOAD_BYTES: usize = generated::MAX_REPLY_PAYLOAD_BYTES;

/// Maximum byte length of ONE admin reply body (the deploy
/// `session_pool.process.admin_reply_bytes` key): the buffer every admin leg is
/// written into before it is handed to the session's writer of replies
/// (the wz-admin crate's `admin_reply::AdminReplyArena`). A body that does not
/// fit is refused, counted, and answered to the querier as a typed error; it is
/// never cut short.
///
/// An admin reply is WRITTEN as an ordinary reply, so it is also bound by
/// [`MAX_REPLY_PAYLOAD_BYTES`]: a number above that one would be a buffer that
/// builds replies the writer then refuses. The deploy validator holds the two in
/// that order, and this crate asserts it at compile time.
pub const MAX_ADMIN_REPLY_BYTES: usize = generated::MAX_ADMIN_REPLY_BYTES;

const _: () = assert!(
    MAX_ADMIN_REPLY_BYTES <= MAX_REPLY_PAYLOAD_BYTES,
    "an admin reply is written as a reply, so its bound cannot exceed the reply payload bound"
);

/// Maximum number of listening locators a node with no allocator reports in its
/// admin `local_data` (the deploy `session_pool.process.admin_locators` key). The
/// node's identity holds that many locator rows of [`MAX_LOCATOR_LEN`] bytes; one
/// more is refused when the identity is built, never dropped.
pub const MAX_ADMIN_LOCATORS: usize = generated::MAX_ADMIN_LOCATORS;

/// The local addresses a session listens on, counted over every listener entry of its config
/// (the pico ABI's `listen-set`): a config naming more is refused at its door, and an open whose
/// listen addresses are more is refused before anything is bound. With `listen-set` it is
/// [`MAX_ADMIN_LOCATORS`], as every address is a locator the admin space reports; without it,
/// one, as zenoh-pico's open refuses a second listen locator. Derived rather than declared, so a
/// build without `listen-set` holds no row of it in the tables of declared limits.
pub const MAX_LISTENS: usize = if cfg!(feature = "listen-set") {
    MAX_ADMIN_LOCATORS
} else {
    1
};

/// Maximum number of links one admin `sessions[]` row lists (the deploy
/// `session_pool.process.admin_session_links` key). A unicast transport has one;
/// the number covers a session that holds a second. A row with more links than this
/// is refused and counted, not listed in part.
pub const MAX_ADMIN_SESSION_LINKS: usize = generated::MAX_ADMIN_SESSION_LINKS;

/// Maximum number of replies a multicast pump holds between the observer that stages one
/// and the loop that frames and sends it (the deploy `session_pool.process.multicast_replies`
/// key): the size of the fixed queue of a node with no allocator, and the bound of the
/// growable one of a node with one. A reply past it is dropped and counted by the queue
/// (`wz_session_mcu::group_drive::MulticastReplyQueue`), never queued without bound:
/// multicast to a group is best effort, and a querier whose reply was dropped asks again.
pub const MAX_MULTICAST_REPLIES: usize = generated::MAX_MULTICAST_REPLIES;

/// The most tasks a fixed-memory machine's runtime may hold (the deploy
/// `session_pool.process.max_tasks` key): a CEILING on the task table an image
/// declares for itself (`RuntimeCell`'s `TASKS`), not the size of that table. An
/// image's table is the pump per session it holds and room beside them, so it is
/// smaller than this; the images assert `TASKS <= MAX_TASKS` at compile time, and
/// a host test holds this number equal to the deploy file's, so a deploy file that
/// raises the ceiling and an image that outgrows it are each a red build. It is also the
/// ceiling on the task cells a session of the C ABI's cooperative engine reserves when it
/// opens, one for each link and group its configuration admits.
pub const MAX_TASKS: usize = generated::MAX_TASKS;

/// The most timers a fixed-memory machine's runtime may hold (the deploy
/// `session_pool.process.max_timers` key): the ceiling on an image's `RuntimeCell`
/// `TIMERS`, held the same way as [`MAX_TASKS`]; and the entries of the timer table a session
/// of the C ABI's cooperative engine reserves when it opens in a build with a feature whose task
/// sleeps on the session's runtime, which none of that engine's features is, so its sessions
/// reserve none.
pub const MAX_TIMERS: usize = generated::MAX_TIMERS;

/// The most threads that own the faces of a process's sessions where the C ABI's cooperative
/// engine reads as a team of owners: the places of its process-wide owner pool, each held in
/// static memory whether a thread runs in it or not, so a build states the width its program
/// runs at. A width named past it is held to it.
pub const MOST_RECEIVE_OWNERS: usize = generated::MOST_RECEIVE_OWNERS;

/// The periodic jobs a session of the C ABI's cooperative engine runs at once (the deploy
/// `MAX_TICKERS` limit): the rows of the table the session reserves when it opens. One more is
/// refused.
pub const MAX_TICKERS: usize = generated::MAX_TICKERS;

/// The publishers of a session of the C ABI's cooperative engine gated on each link by their
/// history at once (the deploy `MAX_GATED_PUBLISHERS` limit, `link-history-gate`): the rows of the
/// table the session keeps beside its write filters'. One more is refused as the table full.
pub const MAX_GATED_PUBLISHERS: usize = generated::MAX_GATED_PUBLISHERS;

/// The links each gated publisher of a session of the C ABI's cooperative engine holds closed at
/// once (the deploy `MAX_GATED_LINKS` limit, `link-history-gate`): each row's table is the fewer
/// of this and the face sets the session holds. A link that comes up past them is not gated.
pub const MAX_GATED_LINKS: usize = generated::MAX_GATED_LINKS;

/// How many datagrams of a multicast group in a row a read of the C ABI's cooperative engine
/// takes before it moves the session's links, timers and sweeps again (the deploy
/// `GROUP_READS_PER_MOVE` limit): what they are late by while a group's burst is read.
pub const GROUP_READS_PER_MOVE: usize = generated::GROUP_READS_PER_MOVE;

/// How many datagrams of a multicast group the host's receive half takes off the group's joined
/// socket in one call where the host's sockets take several at once, and the slots of the group's
/// batch each group's receive buffer holds for them (the deploy `GROUP_RECEIVE_BURST` limit).
pub const GROUP_RECEIVE_BURST: usize = generated::GROUP_RECEIVE_BURST;

/// Maximum byte length of the keyexpr one admin reply is stamped with:
/// `@/<zid>/<whatami>/<leg>` and, for a per-entity leg, the entity's own
/// keyexpr of up to [`MAX_KEYEXPR_BYTES`], so two of them cover the prefix and
/// any declared keyexpr. A key past it is refused as a typed error, not shortened.
pub const MAX_ADMIN_KEY_BYTES: usize = 2 * MAX_KEYEXPR_BYTES;

/// The longest locator, in bytes, a node stores (one it is told to connect to, one it listens
/// on) and the longest named end of a link it reports: the text of each locator row, and the
/// bound a program's locator is refused past where it states it, never cut short. Its default
/// holds a host named by the longest name RFC 1035 allows.
pub const MAX_LOCATOR_LEN: usize = generated::MAX_LOCATOR_LEN;

/// The longest endpoint, socket keys included, a session joins a multicast group by: the text a
/// connectivity row holds a group member's link by. A group whose endpoint is longer is refused
/// when it is joined. Apart from [`MAX_LOCATOR_LEN`], so the keys do not lengthen every locator
/// row.
pub const MAX_GROUP_ENDPOINT_LEN: usize = generated::MAX_GROUP_ENDPOINT_LEN;

/// The longest raweth group endpoint, its mapping table and whitelist included, a session joins
/// by. The rows a raweth endpoint is read into (its mapping entries, a mapping key, its
/// whitelist and its interface name) are sized from it, so a table that fits the endpoint fits
/// them; a longer endpoint is refused when it is joined. Read only by the raweth transport.
pub const MAX_RAWETH_ENDPOINT_LEN: usize = generated::MAX_RAWETH_ENDPOINT_LEN;

/// The members a session holds of each multicast group it joined: the rows a connectivity reader
/// reads a member's transport from, with nothing allocated, and the group session's member table.
/// A JOIN from one more is not admitted while every row is held.
pub const MAX_GROUP_MEMBERS: usize = generated::MAX_GROUP_MEMBERS;

/// The members of a group whose table is memory from the session's open on (a static block, a heap's):
/// [`MAX_GROUP_MEMBERS`], but 32 where a host's build bounds a group by more than 256, as
/// [`INLINE_KEY_ALIASES`] is held.
pub const INLINE_GROUP_MEMBERS: usize =
    if MAX_GROUP_MEMBERS > 256 && !cfg!(any(target_os = "none", feature = "bounded-heapless")) {
        32
    } else {
        MAX_GROUP_MEMBERS
    };

/// The multicast groups a session joins at once, the one its listen key names among them; an
/// open of more is refused. A session joins at most one a group slot of a set of links names.
pub const MAX_SESSION_GROUPS: usize = generated::MAX_SESSION_GROUPS;

/// The keyexpr ids one member of a multicast group may hold declared to a session whose group
/// lends its records. A declaration of one more new id is refused and counted as one past the alias
/// table's room is, and a key the member names by it is dropped, as one naming an undeclared id is.
pub const MAX_MEMBER_KEYEXPRS: usize = generated::MAX_MEMBER_KEYEXPRS;

/// The rows a group's face is held to for each of its members, together and at least:
/// [`MAX_MEMBER_KEYEXPRS`], but 16 where a host's build lets a member declare more than 1,024, as
/// [`INLINE_KEY_ALIASES`] is held.
pub const KEPT_MEMBER_KEYEXPRS: usize =
    if MAX_MEMBER_KEYEXPRS > 1024 && !cfg!(any(target_os = "none", feature = "bounded-heapless")) {
        16
    } else {
        MAX_MEMBER_KEYEXPRS
    };

/// The nodes a session's gossip holds beside its own: the rows of the nodes a face reached or a
/// list told of. A node told of when every row is held is not kept, not dialled and counted, and
/// is told of again by the next list that names it.
pub const MAX_GOSSIP_NODES: usize = generated::MAX_GOSSIP_NODES;

/// The locators a session's gossip keeps of one node, in the order the node advertised them. A
/// locator past them, or longer than a locator's row, is skipped whole and counted.
pub const MAX_GOSSIP_LOCATORS: usize = generated::MAX_GOSSIP_LOCATORS;

/// The interfaces a scouting window asks on: the rows its ask sockets are held in, beside the
/// group's socket. An interface past them is left out and counted, as zenoh-pico's scout leaves
/// out one past `Z_MAX_NUM_SCOUT_INTERFACES`.
pub const MAX_SCOUT_INTERFACES: usize = generated::MAX_SCOUT_INTERFACES;

/// Maximum number of static-scouting peer locators
/// (`crate::scout_static::synth_static_locators` output capacity =
/// `deploy.connect[]` length). Bounds the no-alloc synthesis on the MCU
/// backing; a `connect[]` longer than this stops at the cap (a future
/// `deploy.yaml` -> caps codegen step enforces the bound at build time, the
/// same hard-error model as docs/scouting-fsm.md §2.6 hello_max_peers).
/// Mirrors the MCU `hello_max_peers` discovery capacity (deploy
/// `mcu_target.yaml:263 = 8`): a static deploy is a small fixed peer set
/// (e.g. one AP for a fixed AP<->MCU pair), so few configured locators.
pub const MAX_STATIC_CONNECT: usize = generated::MAX_STATIC_CONNECT;

/// The network interfaces one link's subject names (`link::InterfaceNames`): the rows of a
/// fixed image's table of them in each link. A link whose stack names more reports interfaces it
/// could not tell.
pub const LINK_INTERFACES: usize = generated::LINK_INTERFACES;

/// The longest interface name, in bytes, a link's subject keeps: the text of each row of
/// [`LINK_INTERFACES`]. A longer name leaves the link's interfaces untold, never cut short.
pub const LINK_INTERFACE_NAME_BYTES: usize = generated::LINK_INTERFACE_NAME_BYTES;

/// The longest common name, in bytes, a link keeps of its peer's leaf certificate
/// (`credential_identity::CommonName`). A certificate whose common name is longer is refused
/// with its link, never kept cut short.
pub const LINK_COMMON_NAME_BYTES: usize = generated::LINK_COMMON_NAME_BYTES;

/// The links one face holds to its peer at most in a build with multilink: the most
/// `transport/unicast/max_links` may state, past which an open is refused, and the links a
/// face's snapshot holds in place (`face::FACE_LINKS`).
pub const MAX_FACE_LINKS: usize = generated::MAX_FACE_LINKS;

/// Maximum number of nodes a fixed-memory image holds a session with BY THEIR ZID, beside the
/// [`MAX_STATIC_CONNECT`] locators it is told to connect to: the peers a lifecycle `open` names
/// (decision D6 of `docs/session-lifecycle-intent.md`), whose locators the node holds as hints
/// in a directory (decision D3). It sizes the rows of the connect manager's peer tables past
/// the endpoints, and of the directory (two hints for each node). Each node is a connection
/// machine of about 930 bytes, so the default is 0: an image that is never asked to open a peer
/// by its zid declares none of it, and refuses the open.
pub const MAX_PEER_NODES: usize = generated::MAX_PEER_NODES;

/// Maximum number of faces a session that listens holds besides the one it dials (zenoh's
/// `transport/unicast/max_sessions`): the links it accepts, those still in their handshake
/// among them, and those it attaches. An engine that lends each face its tables from the
/// session's arena lends this many sets and the dial role's, so the build's value is the ceiling
/// a session's own value is held under, and a link past the session's value is closed unread.
pub const MAX_FACES: usize = generated::MAX_FACES;

/// Maximum number of inbound links a session that listens holds in their handshake at once
/// (zenoh's `transport/unicast/accept_pending`), each one of [`MAX_FACES`]. An engine that lends
/// each link its buffers from the session's arena lends this many beyond the faces' own, so that
/// a link past either bound is taken off its port and closed rather than left waiting there.
pub const MAX_ACCEPT_PENDING: usize = generated::MAX_ACCEPT_PENDING;

/// Maximum number of subscribers a node that routes holds for all its faces at once, those its
/// clients declared and those its mesh neighbours sourced. The heap profile holds no bound unless
/// a session's limits state one, as zenoh's router holds none; the fixed profile holds this many.
/// A declaration that would add one more is refused and counted, and is not passed on.
pub const ROUTER_MAX_SUBSCRIBERS: usize = generated::ROUTER_MAX_SUBSCRIBERS;

/// Maximum number of queryables a node that routes holds for all its faces at once, held as
/// [`ROUTER_MAX_SUBSCRIBERS`] is.
pub const ROUTER_MAX_QUERYABLES: usize = generated::ROUTER_MAX_QUERYABLES;

/// Maximum number of liveliness tokens a node that routes holds for all its faces at once, held
/// as [`ROUTER_MAX_SUBSCRIBERS`] is.
pub const ROUTER_MAX_TOKENS: usize = generated::ROUTER_MAX_TOKENS;

/// Maximum number of future interests a node that routes holds for all its faces at once, one row
/// per kind of declaration an interest asks for, held as [`ROUTER_MAX_SUBSCRIBERS`] is. Past it an
/// interest is answered with what the node holds now and is not kept.
pub const ROUTER_MAX_INTERESTS: usize = generated::ROUTER_MAX_INTERESTS;

/// How many receive buffers the links of a session whose engine lends them from its arena share
/// at most: a link holds one only while it holds part of a batch or something it was asked to
/// keep, and reads into a free one otherwise, as zenoh-pico reads every peer into its transport's
/// one buffer and keeps a peer's partial stream batch apart. At least `1`.
pub const RX_POOL_BUFFERS: usize = generated::RX_POOL_BUFFERS;

const _: () = assert!(
    RX_POOL_BUFFERS >= 1,
    "a pool of no receive buffer reads nothing"
);

/// The bytes a session whose engine holds every face under one lock keeps of the droppable
/// publishes it owes its other faces while one send holds it, in places of the batch it advertises,
/// one publish to a place; a publish it has no place for is dropped on every face. Reserved only
/// under the `held-faces` value of the `held-publish-drop` policy. At least `1`.
pub const HANDED_LEG_BYTES: usize = generated::HANDED_LEG_BYTES;

/// How many datagrams the udp ports a session listens on hold at once, read off their sockets and
/// waiting for the links of their peers, in slots of the batch it advertises that its engine lends
/// from its arena; with every slot held a port reads no further, and the next datagram waits in
/// its socket's receive buffer. At least `1`.
pub const UDP_PORT_SLOTS: usize = generated::UDP_PORT_SLOTS;

/// How many buffers, each of [`PICO_FRAG_MAX_BYTES`], the links of a session whose engine lends
/// them from its arena share at most to rejoin fragmented messages in: a chain holds one from its
/// first fragment to its end, and the message it rejoined until that message's records are handed
/// out. A session's config states how many its open reserves, up to this; a first fragment that
/// finds none free is refused and counted, as zenoh-pico drops a chain whose defragmentation
/// buffer it cannot allocate. `0` rejoins no fragmented message.
pub const REASSEMBLY_CHAINS: usize = generated::REASSEMBLY_CHAINS;

/// Maximum number of key expressions all the peers of a session hold declared to it at once,
/// each peer also held to [`MAX_PEER_KEYEXPR_ALIASES`]. An engine that keeps what its faces'
/// peers declare in one pool the faces share lends the fewer of this and what its faces could
/// hold, so the build's value is the ceiling a session's own value is held under.
pub const SESSION_MAX_PEER_KEYEXPR_ALIASES: usize = generated::SESSION_MAX_PEER_KEYEXPR_ALIASES;

/// Maximum number of declarations of one kind (subscribers, queryables, tokens) all the peers of
/// a session hold open to it at once, each peer also held to [`MAX_REMOTE_DECLS`]. Lent as
/// [`SESSION_MAX_PEER_KEYEXPR_ALIASES`] is, one pool of each kind.
pub const SESSION_MAX_REMOTE_DECLS: usize = generated::SESSION_MAX_REMOTE_DECLS;

/// Maximum number of interests in the session's subscribers all its peers have it remember at
/// once, each peer also held to [`MAX_INBOUND_SUB_INTERESTS`]. Lent as
/// [`SESSION_MAX_PEER_KEYEXPR_ALIASES`] is.
pub const SESSION_MAX_INBOUND_SUB_INTERESTS: usize = generated::SESSION_MAX_INBOUND_SUB_INTERESTS;

/// Maximum number of queries ONE declared querier has in flight at once, as a
/// [`crate::quota::Quota`] states it: a query past it is refused, and a place comes back
/// when the pending query ends (its final arrives, its deadline passes, or it is
/// unregistered). The bound is per querier and not per session, so one busy querier
/// cannot starve another. **`0` is no bound**, which is upstream's behaviour and the
/// default; this is the one limit here that is a quota and not a table capacity, so `0`
/// is not a table of no rows. It sizes no memory: a pending query is a row of the reply
/// registry whatever this says.
pub const QUERIER_MAX_PENDING_QUERIES: usize = generated::QUERIER_MAX_PENDING_QUERIES;

/// How long, in microseconds, a blocking message may wait with no fragment of it going out,
/// when the `tx-no-progress-deadline` policy is on. It is read only then
/// (`crate::session_init_params::TxQueueConf`), and must be at least `1` and at most the
/// total wait, `wait_before_close`, which bounds the message as before. A time and not a
/// table size: it sizes no memory.
pub const TX_NO_PROGRESS_WINDOW_US: usize = generated::TX_NO_PROGRESS_WINDOW_US;

/// How many blocking messages in a row may find no room within their deadline before the
/// session is closed as unresponsive, when the `tx-expiry-keeps-session` policy is on
/// (`crate::tx_deadline::ExpiryRun`). `0`, the default, never closes it: the policy as it was
/// before this limit. It is read only when that policy is on, and only by a build with
/// `tx-expiry-run`: a build without it that states a count does not compile. A count of messages
/// and not a table size: it sizes no memory.
#[cfg(feature = "tx-expiry-run")]
pub const TX_EXPIRY_CLOSE_AFTER: usize = generated::TX_EXPIRY_CLOSE_AFTER;

/// How long, in milliseconds, a stream link may owe its peer bytes of which it takes none before
/// the session ends it as one whose lease ran out (`crate::transport_timers`). `0`, the default,
/// never ends one for it. Only a build with `reader-never-waits` has it. A time and not a table
/// size: it sizes no memory.
#[cfg(feature = "reader-never-waits")]
pub const LINK_TX_NO_PROGRESS_MS: usize = generated::LINK_TX_NO_PROGRESS_MS;

/// How long, in microseconds, a stream link's close waits for its peer once its own sending half
/// has ended behind the last byte, for the peer's stack to have every byte or, over a stack that
/// cannot tell, for the peer to end its own stream; never less than the keep-alive interval, which
/// `0` keeps alone. A link the session ends by itself waits
/// for no end of its peer (`crate::link::BoxedLinkDriver::close`). A time and not a table
/// size: it sizes no memory, and only the build decides it, as upstream's TCP link lingers a
/// constant of its build
/// (`io/zenoh-links/zenoh-link-tcp/src/lib.rs` @ `static ref TCP_LINGER_TIMEOUT: i32 = 10;`).
pub const LINK_CLOSE_LINGER_US: usize = generated::LINK_CLOSE_LINGER_US;

/// How long, in microseconds, a message that may be dropped waits in all for room on the links of its
/// peers where its session's document states no wait
/// (`crate::session_init_params::WAIT_BEFORE_DROP_US`); `0` waits for nothing. A time and not a
/// table size: it sizes no memory, and only the build decides it.
pub const WAIT_BEFORE_DROP_US: usize = generated::WAIT_BEFORE_DROP_US;

/// How long, in microseconds, a message that may not be dropped waits for a peer that takes nothing
/// where its session's document states no wait
/// (`crate::session_init_params::WAIT_BEFORE_CLOSE_US`); `0` waits for nothing. A time and not a
/// table size: it sizes no memory, and only the build decides it.
pub const WAIT_BEFORE_CLOSE_US: usize = generated::WAIT_BEFORE_CLOSE_US;

/// How many bytes of a peer's cookie a session keeps on the `session-slot` profile
/// (`crate::session_init_params::COOKIE_MAX`): each buffer that holds one is this long. The default
/// is 128. At most the generated INIT cookie field's 65535 and, for a node that accepts and mints
/// its cookies (`accept-cookie`), at least `crate::accept_cookie::ACCEPT_COOKIE_MAX_BYTES`;
/// `session_init_params` refuses a value outside that at compile time. The growable profile does
/// not read it.
pub const HANDSHAKE_COOKIE_BYTES: usize = generated::HANDSHAKE_COOKIE_BYTES;

/// How many batches each priority's outbound queue holds for the pico C ABI
/// (`crate::session_init_params::TxQueueConf::pico_of_snapshot`), in upstream's `1..=16` for a
/// queue size (a value outside it counts as the nearest end). zenoh-pico has no bounded queue, a
/// put writes on the calling thread; the queue of the tokio runtime is written by a second
/// thread, and a lane of two batches holds four frames of 1 KiB, so sender and writer wait for
/// each other after every four. A bound on the bytes queued and not a table size: a frame takes
/// heap only while it is queued.
pub const PICO_TX_QUEUE_SIZE: usize = generated::PICO_TX_QUEUE_SIZE;

/// How often, in milliseconds, the resource sampler takes a snapshot
/// ([`crate::resource_snapshot::Sampler`]). At least `1` and at most `2147483`: the period is kept
/// in microseconds on a counter that wraps at 2^32, and a span longer than half of it cannot be
/// told from one that went round. A time and not a table size: it sizes no memory.
pub const SNAPSHOT_PERIOD_MS: usize = generated::SNAPSHOT_PERIOD_MS;

/// How many buckets the snapshot's message-interval histogram has
/// ([`crate::resource_snapshot::IntervalHistogram`]), from `1` to `32`. It sizes the snapshot: 64
/// bytes and 8 for each bucket.
pub const SNAPSHOT_HISTOGRAM_BUCKETS: usize = generated::SNAPSHOT_HISTOGRAM_BUCKETS;

/// How many checkpoints the node's supervisor watches (`supervisor::Supervisor`). At least `1` and
/// at most `64`: a check names the checkpoints that expired in one 64-bit word.
pub const SUPERVISION_CHECKPOINTS: usize = generated::SUPERVISION_CHECKPOINTS;

/// How many streams one reception supervisor holds (`stream_supervisor::StreamSupervisor`). Its
/// table is the caller's storage, so this bounds the rows used of it and sizes nothing. At least
/// `1`.
pub const E2E_SUPERVISED_STREAMS: usize = generated::E2E_SUPERVISED_STREAMS;

/// The most bytes one link of a transport the program supplies queues in either direction
/// (`app_link_table::AppLinkTable`): what the program handed in that the session has not read, and
/// what a writer that cannot wait handed over that the program has not taken. A quota: past it the
/// program's bytes are refused and nothing is sized by it.
pub const APP_LINK_QUEUE_BYTES: usize = generated::APP_LINK_QUEUE_BYTES;

/// The most bytes the storage of one serializer takes under the process's quota
/// (`serde_format::Quota::held_to`), the build's value where nothing states one. A quota: a
/// value a serializer writes past it is refused whole, and nothing is sized by it. `0` states
/// none, every preset's.
#[cfg(feature = "serialize-quota")]
pub const SERIALIZE_QUOTA_BYTES: usize = generated::SERIALIZE_QUOTA_BYTES;

/// How many event records the node's event ring holds (`event_ring::EventRing`). A count of
/// records of a fixed size, so it sizes the ring's memory. At least `1`.
#[cfg(feature = "event-ring")]
pub const EVENT_RING_SLOTS: usize = generated::EVENT_RING_SLOTS;

/// How many integer arguments one event record carries (`event_ring::Record`). At most `255`:
/// the count is one byte of a record's meta word.
pub const EVENT_RECORD_ARGS: usize = generated::EVENT_RECORD_ARGS;

/// How many records of the library's log the process holds until they are handed to the program's
/// sink (`log-sink`). Each is a place of [`LOG_MESSAGE_BYTES`], so it sizes the ring's memory.
/// At least `1`.
pub const LOG_RECORDS_HELD: usize = generated::LOG_RECORDS_HELD;

/// The most bytes of one message of the library's log (`log-sink`), before its NUL: a longer one
/// is cut and marked. At least `16`.
pub const LOG_MESSAGE_BYTES: usize = generated::LOG_MESSAGE_BYTES;

/// How many clock sources an application can register with the node at once, when `clock-source` is
/// on (`wz_node_time::clock_registry`). `0` registers none and leaves the system clock the only
/// source. A count of entries in a table whose rows are allocated when they are registered.
#[cfg(feature = "clock-source")]
pub const CLOCK_SOURCES: usize = generated::CLOCK_SOURCES;

/// How many senders one receiving judge of end-to-end protected frames keeps a counter for, when
/// `e2e-sender-demux` is on (the application frame plane's receiver reads it). The program sizes each judge's slots
/// when it makes it, at most this many. At least `1`.
pub const E2E_SENDER_SLOTS: usize = generated::E2E_SENDER_SLOTS;

/// The deepest replay one message, or one instance of it, keeps: how many of the frames it last
/// sent a publisher holds for a subscriber that arrives later. Each message states its own depth,
/// from `1` to this, and the replay cache made on a session refuses one above that session's
/// value. At least `1`.
pub const REPLAY_DEPTH_MAX: usize = generated::REPLAY_DEPTH_MAX;

const _: () = assert!(
    REPLAY_DEPTH_MAX >= 1,
    "a message that keeps a replay keeps at least one frame"
);

/// How many messages one message catalog declares, when the
/// `message-catalog` capability is on: a catalog with more is refused when it is read, and the
/// generator of a fixed-memory image refuses to write its tables. At least `1`.
pub const MESSAGE_CATALOG_ENTRIES: usize = generated::MESSAGE_CATALOG_ENTRIES;

const _: () = assert!(
    MESSAGE_CATALOG_ENTRIES >= 1,
    "a message catalog holds at least one message"
);

/// The deepest replay one message of a message catalog states, when the `message-catalog`
/// capability is on: a catalog whose message states a deeper one is refused when it is read, and
/// the replay cache made on a session judges the depth again against [`REPLAY_DEPTH_MAX`] as
/// that session holds it. At least `1`.
pub const CATALOG_REPLAY_DEPTH_MAX: usize = generated::CATALOG_REPLAY_DEPTH_MAX;

const _: () = assert!(
    CATALOG_REPLAY_DEPTH_MAX >= 1,
    "a message of a catalog that keeps a replay keeps at least one frame"
);

/// How many payload fields one message's instance key names, when `instance-key` is on. A keyer
/// whose description names more is refused, and so is a message catalog that states one.
/// At least `1`.
pub const INSTANCE_KEY_FIELDS: usize = generated::INSTANCE_KEY_FIELDS;

/// How many instances one message's instance key tells apart, the product of its value lists'
/// lengths, when `instance-key` is on. It bounds the streams and
/// the last values kept for the message; a keyer whose lists make more is refused, and so is a
/// message catalog that states one. At least `1`.
pub const INSTANCES_PER_MESSAGE: usize = generated::INSTANCES_PER_MESSAGE;

/// How far ahead of the node's clock, in milliseconds, a timestamp from another node may be before
/// the hybrid logical clock (`hlc::HlcCore`) refuses it: zenoh's `UHLC_MAX_DELTA_MS`, which
/// is 500 unless the host states otherwise. A time and not a table size: it sizes no memory.
pub const CLOCK_MAX_FORWARD_STEP_MS: usize = generated::CLOCK_MAX_FORWARD_STEP_MS;

/// How many declarations one turn of a paced declaration replay sends, when the
/// `declaration-sync-pacing` policy is on. It is read only then, by every host that replays
/// paced ([`crate::replay_pacing::ReplayPacing`]), and must be at least `1`: a turn that sends
/// nothing never finishes. A count of messages and not a table size: it sizes no memory.
pub const DECLARATION_SYNC_BURST_MESSAGES: usize = generated::DECLARATION_SYNC_BURST_MESSAGES;

/// How long, in milliseconds, a node waits for the peer's answer to an interest it sent before it
/// counts the interest as unanswered and goes on (`crate::declaration_sync::DeclarationSync`).
/// It bounds `declarations_synced`, and is read whether or not the
/// `declaration-sync-pacing` policy is on. Must be at least `1`. A time and not a table size: it
/// sizes no memory.
pub const DECLARATION_SYNC_FINAL_TIMEOUT_MS: usize = generated::DECLARATION_SYNC_FINAL_TIMEOUT_MS;

/// How long, in milliseconds, a paced declaration replay waits between two turns, when the
/// `declaration-sync-pacing` policy is on. Must be at least `1`. A time and not a table size: it sizes no memory.
pub const DECLARATION_SYNC_INTERVAL_MS: usize = generated::DECLARATION_SYNC_INTERVAL_MS;

/// How long, in milliseconds, a paced declaration replay waits before it tries a turn the link
/// refused again, its own wait and not [`DECLARATION_SYNC_INTERVAL_MS`]
/// ([`crate::replay_pacing::ReplayPacing::after_refusal`]). `0` tries none again: the refusal
/// ends the replay, as it did before this limit. A time and not a table size.
pub const DECLARATION_SYNC_RETRY_INTERVAL_MS: usize = generated::DECLARATION_SYNC_RETRY_INTERVAL_MS;

/// How long, in milliseconds, a paced replay that retries refused turns goes on with no
/// declaration sent before it gives up and the link ends
/// ([`crate::replay_pacing::ReplayPacing::after_refusal`]). `0` gives up only when the link does.
pub const DECLARATION_SYNC_TX_NO_PROGRESS_MS: usize = generated::DECLARATION_SYNC_TX_NO_PROGRESS_MS;

/// How long, in milliseconds, a session waits for the next of its peer's initial declarations
/// before it takes the sync as cut short, when `reliable-gap-reconnect` is not `off`
#[cfg_attr(
    all(feature = "storage-profile", feature = "session-unicast"),
    doc = "([`crate::declaration_sync::stall_deadline`])."
)]
#[cfg_attr(
    not(all(feature = "storage-profile", feature = "session-unicast")),
    doc = "(`declaration_sync::stall_deadline`, in the builds with a storage profile and `session-unicast`)."
)]
/// `0` keeps no watch, as upstream keeps none. A time and not a table size: it sizes no memory.
pub const DECLARATION_SYNC_RX_NO_PROGRESS_MS: usize = generated::DECLARATION_SYNC_RX_NO_PROGRESS_MS;

// The numbers of zenoh-pico's value build switches, as the pico C ABI states them. Each defaults
// to pico's own default (`upstream_switch_map.py` holds that, the `maps` rows of
// `deploy/wz-config.toml` that anchor to these), so the drop-in's default build states what
// pico's does, and a pico built with other numbers is matched by stating them
// (`wz_config.py --env pico <config.h>`). None sizes memory; the two batch sizes bound frames, and the fragment ceiling the
// messages rejoined from them.

/// The batch size a unicast session of the pico ABI advertises, pico's `BATCH_UNICAST_SIZE`
/// (`vendor/zenoh-pico/src/protocol/definitions/transport.c` @
/// `msg._body._init._batch_size = Z_BATCH_UNICAST_SIZE;`). At most `u16::MAX`.
pub const PICO_UNICAST_BATCH_BYTES: usize = generated::PICO_UNICAST_BATCH_BYTES;

/// The most batch size a group session of the pico ABI may advertise in its Join, pico's
/// `BATCH_MULTICAST_SIZE`, and what a group's datagrams are read into. pico requires every member
/// to state one batch alike
/// (`vendor/zenoh-pico/src/transport/multicast/rx.c` @ `(msg->_batch_size != Z_BATCH_MULTICAST_SIZE)`),
/// so a session opens at pico's CMake default where this is more (`[limit.opening]` of
/// `deploy/wz-config.toml`), and its config states up to this. At most `u16::MAX`.
pub const PICO_MULTICAST_BATCH_BYTES: usize = generated::PICO_MULTICAST_BATCH_BYTES;

/// The lease, in milliseconds, a session of the pico ABI advertises, unicast and in a Join: pico's
/// `Z_TRANSPORT_LEASE`.
pub const PICO_LEASE_MS: usize = generated::PICO_LEASE_MS;

/// How long, in milliseconds, one read step of the pico ABI's cooperative engine waits on its
/// link: pico's `Z_CONFIG_SOCKET_TIMEOUT`, its socket's receive timeout. The tokio engine reads
/// nothing by it: its read task is woken by what arrives.
pub const PICO_SOCKET_TIMEOUT_MS: usize = generated::PICO_SOCKET_TIMEOUT_MS;

/// How long, in milliseconds, the pico ABI gives an endpoint to complete its dial and handshake,
/// on either engine: pico's `Z_TRANSPORT_CONNECT_TIMEOUT`, its handshake's receive deadline
/// (`vendor/zenoh-pico/src/transport/unicast/transport.c` @
/// `z_clock_advance_ms(&recv_deadline, Z_TRANSPORT_CONNECT_TIMEOUT);`).
pub const PICO_CONNECT_TIMEOUT_MS: usize = generated::PICO_CONNECT_TIMEOUT_MS;

/// The largest message, in bytes, a session of the pico ABI rejoins from fragments, unicast and in
/// a group: pico's `FRAG_MAX_SIZE`, whose rule is upstream's `transport/link/rx/max_message_size`
/// (`vendor/zenoh-pico/src/transport/unicast/rx.c` @
/// `if ((_z_wbuf_len(dbuf) + msg->_payload.len) > Z_FRAG_MAX_SIZE) {`), so it is the
/// `LinkRxConf` those sessions are given.
pub const PICO_FRAG_MAX_BYTES: usize = generated::PICO_FRAG_MAX_BYTES;

/// How long, in milliseconds, a session that dials a lost endpoint again waits between rounds of
/// dials, and before the first under the reconnect policy fixed-interval: zenoh-pico's reopen,
/// which tries again a second after a try that failed
/// (`vendor/zenoh-pico/src/net/session.c` @ `return _z_fut_fn_result_wake_up_after(1000);`).
pub const RECONNECT_INTERVAL_MS: usize = generated::RECONNECT_INTERVAL_MS;

/// How long, in milliseconds, each dial after a lost link is given to complete its dial and
/// handshake; `0` gives it the link's own open timeout, as zenoh-pico's reopen does, which opens
/// the endpoint as the first open did.
pub const RECONNECT_ATTEMPT_TIMEOUT_MS: usize = generated::RECONNECT_ATTEMPT_TIMEOUT_MS;

/// How long, in milliseconds, a session waits between its tries to join again a multicast group
/// it lost: zenoh-pico's group lease task, which gives the lost group to the same reopen
/// (`vendor/zenoh-pico/src/transport/multicast/lease.c` @ `f._fut_fn = _z_client_reopen_task_fn;`).
pub const MULTICAST_REOPEN_INTERVAL_MS: usize = generated::MULTICAST_REOPEN_INTERVAL_MS;

/// How many keepalives a session of the pico ABI sends in one lease: pico's
/// `Z_TRANSPORT_LEASE_EXPIRE_FACTOR`, the divisor of the adopted lease in its keepalive task
/// (`vendor/zenoh-pico/src/transport/unicast/lease.c` @
/// `return _z_fut_fn_result_wake_up_after((unsigned long)ztu->_common._lease / Z_TRANSPORT_LEASE_EXPIRE_FACTOR);`).
/// At least 1.
pub const PICO_KEEPALIVES_PER_LEASE: usize = generated::PICO_KEEPALIVES_PER_LEASE;

/// How long, in milliseconds, a listening session of the pico ABI gives an inbound link to
/// complete its whole handshake: pico's `Z_TRANSPORT_ACCEPT_TIMEOUT`, the receive deadline of its
/// accept (`vendor/zenoh-pico/src/transport/unicast/transport.c` @
/// `z_clock_advance_ms(&recv_deadline, Z_TRANSPORT_ACCEPT_TIMEOUT);`).
pub const PICO_ACCEPT_TIMEOUT_MS: usize = generated::PICO_ACCEPT_TIMEOUT_MS;

/// The packets a QUIC connection of a fixed-memory build has in flight that its peer must
/// acknowledge: the rows of its table of what it sent (`wz-quic`'s `SENT_ROWS`, which reads this
/// limit from the same declaration). The session core holds no such table.
pub const QUIC_SENT_ROWS: usize = generated::QUIC_SENT_ROWS;

/// The gaps a QUIC connection of a fixed-memory build keeps in what it received, for each of its
/// packet numbers, its stream and a CRYPTO stream (`wz-quic`'s `RANGE_ROWS`).
pub const QUIC_RANGE_ROWS: usize = generated::QUIC_RANGE_ROWS;

/// The bytes of its stream a QUIC connection of a fixed-memory build holds written and not yet
/// acknowledged (`wz-quic`'s `SEND_RING_BYTES`).
pub const QUIC_SEND_RING_BYTES: usize = generated::QUIC_SEND_RING_BYTES;

/// The bytes of its stream a QUIC connection of a fixed-memory build holds received and not yet
/// read, the window it states to its peer (`wz-quic`'s `RECEIVE_RING_BYTES`).
pub const QUIC_RECEIVE_RING_BYTES: usize = generated::QUIC_RECEIVE_RING_BYTES;
