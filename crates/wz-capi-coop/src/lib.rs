// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The cooperative engine behind a wz C ABI.
//!
//! A C session here is ONE session-core session over one link, stepped by the program's own
//! calls: [`Session::read`](wz_capi_port::SessionDrive::read) runs the session's task until it
//! has nothing more to do, which is what zenoh-pico's `zp_read` does in its single-threaded arm,
//! and a read task, when the program starts one, is a thread that makes the same call in a loop
//! (`docs/capi-pico-on-coop-engine.md`, decisions D2 and D8). There is no runtime thread and no
//! async executor of its own: between two calls the session does not move.
//!
//! The engine implements the port's [`SessionApi`](wz_capi_port::SessionApi) and
//! [`SessionDrive`](wz_capi_port::SessionDrive), so the ABI over it names neither this crate's
//! types nor the tokio engine's. What it does on a session is session-core's: the application
//! layer's observer keeps the subscribers, what the peer declared and the matching watches, and
//! the session's actions send what the program asks.
//!
//! A session outlives its link: a lost link is dialled again and the session declares over the
//! new one what it holds, as zenoh-pico's client reopens.
//!
//! With `queryable` it answers queries: its queryables' callbacks run outside its lock, as its
//! subscribers' do, and a query a C program keeps holds its Final until it is let go.
//!
//! With `scout` it also scouts: a window a program runs on its own thread, which needs no
//! session (`scout`).
//!
//! With `ticker` it runs a program's periodic jobs from the call that steps the session, which
//! the advanced plane's heartbeat, periodic re-ask and retention sweep are; the plane itself is
//! the neutral `wz-ext-pubsub`'s, hosted over the engine's port.
//!
//! With `group` it also joins multicast groups: each group `CoopConfig::groups` names is a face of
//! its own, whose session is the session shell's group session hosted as a task of the session's
//! local set, over the group the network stack joins. With `group-host` the host's own sockets
//! join it (`host_group`), as the tokio engine's group link does, without `std`.
//!
//! With `serial-host` an ABI composes `serial/` links over the host's ttys beside the links of its
//! sockets (`host_serial`), one way for every ABI, and with `unixpipe-host` `unixpipe/` links over
//! its named FIFOs (`host_unixpipe`).
//!
//! With `remote-declaration-watch` or `declarations-synced-event` it tells a program's watch what
//! the peers of its links declare and retract (`decl_watch`), as the tokio engine does.
//!
//! With `listen` it also listens: the ports `CoopConfig::listen` names take inbound `tcp/` links,
//! and with `udp-listen` `udp/` ones, each a face of its own beside the dial role's
//! (`docs/capi-pico-on-coop-engine.md`, step L3); a `udp/` port is one socket whose peers the
//! stack tells apart by the address each datagram came from.
//!
//! ## Where it builds
//!
//! `no_std` with `alloc`, so the pico C ABI on an MCU runs on this engine and not on a copy of it
//! (`docs/upstream-parity.md` section 5a). What the engine asks of an operating system (its mutex,
//! its read task's thread, its sleep) is `wz-platform`'s `os`; the `std` feature, on by default,
//! gives it the host's, and the runtime's critical sections no lock (`single-context`): the
//! engine reaches each runtime only under the session's lock. Without it the image supplies both: the kernel's answers to `os` and a `critical-section`
//! implementation. Scouting with a socket for each interface (`scout`) and a group joined on the
//! host's sockets (`group-host`) ask a host's multicast sockets and its interface table, which
//! `wz-runtime-posix` gives without `std`; scouting over one datagram socket of the stack, as
//! zenoh-pico scouts where it has no interface iterator, needs no host at all (`scout-datagram`).

#![cfg_attr(not(feature = "std"), no_std)]
// Total functions in release code (docs/c-abi-architecture.md, P6): no panic is reachable from
// input. A module not yet converted is allowed by name with its row of the totality debt register
// (section 7 of that document), which scripts/lib/totality_debt_gate.py holds to these attributes.
#![cfg_attr(
    not(test),
    deny(
        clippy::indexing_slicing,
        clippy::unwrap_used,
        clippy::expect_used,
        clippy::panic,
        clippy::unreachable,
        clippy::todo,
        clippy::unimplemented,
        clippy::arithmetic_side_effects
    )
)]

extern crate alloc;

// The engine is the session shell's heap profile: a build that unified the per-session slot
// profile into its dependencies has none of the forms it is written over, and is refused here by
// name, first, while the macros expand. Called bare rather than around the items: rustfmt does
// not read a macro's body, so modules declared in one are formatted by no `cargo fmt`.
wz_session_core::heap_session_profile!("wz-capi-coop";);

/// What `std`'s prelude gave every module and `alloc` does not: brought in by the modules that
/// use it, so a build without `std` reads the same source. A build's features decide which of
/// these it names, so one that names none of an item is not an error.
#[allow(unused_imports)]
mod prelude {
    pub(crate) use alloc::borrow::ToOwned;
    pub(crate) use alloc::boxed::Box;
    pub(crate) use alloc::format;
    pub(crate) use alloc::string::{String, ToString};
    pub(crate) use alloc::vec;
    pub(crate) use alloc::vec::Vec;
}

// The host's multicast sockets are the POSIX kernels' or Winsock's, and `wz-runtime-posix` is empty
// on another system: a build for one is refused here by name, rather than by the paths it lacks.
#[cfg(all(
    any(feature = "scout", feature = "group-host"),
    not(any(
        target_os = "linux",
        target_os = "android",
        target_os = "nto",
        target_os = "macos",
        windows
    ))
))]
compile_error!(
    "wz-capi-coop: `scout` and `group-host` open a host's multicast sockets, which \
     `wz-runtime-posix` has on Linux, Android, QNX Neutrino, macOS and Windows; an image scouts \
     with `scout-datagram` over its own stack"
);

// The host's serial lines are `wz-runtime-posix`'s, ttys on Linux, Android and macOS and COM
// ports on Windows, and the module is empty on another system: a build for one is refused here by name,
// rather than by the paths it lacks.
#[cfg(all(
    feature = "serial-host",
    not(any(
        target_os = "linux",
        target_os = "android",
        target_os = "macos",
        windows
    ))
))]
compile_error!(
    "wz-capi-coop: `serial-host` opens the host's serial lines, which `wz-runtime-posix` opens \
     on Linux, Android, macOS and Windows only"
);

// The host's named FIFOs are `wz-runtime-posix`'s on Linux, Android and macOS. Another Unix host
// is refused here by name, rather than by the paths it lacks; a host with no named FIFO
// (Windows) is not refused: there the feature is inert, as upstream's unixpipe link compiles
// nothing off Unix (`io/zenoh-links/zenoh-link-unixpipe/src/lib.rs` @ `#[cfg(unix)]`), and an ABI
// gates its composition on `unix`.
#[cfg(all(
    feature = "unixpipe-host",
    unix,
    not(any(target_os = "linux", target_os = "android", target_os = "macos"))
))]
compile_error!(
    "wz-capi-coop: `unixpipe-host` opens the host's named FIFOs, which `wz-runtime-posix` opens \
     on Linux, Android and macOS only"
);

// The memory a session's open reserves for what its limits size, and the rows it is laid out by.
pub mod arena;
// The atomics of the engine's words, which a build with `model` takes from the model checker.
mod atomic;
// The calls the engine's rows are made through, as the queries' plane names them: only a build
// that keeps queryables names them. A get's call is its row's, read by the read that hands each
// record out.
#[cfg(feature = "queryable")]
mod calls;
mod engine;
// What a session's open took of memory, part by part, for a C ABI's report of it.
#[cfg(feature = "memory-rows")]
mod held_memory;
// The one block a session's open takes: its state, its engine's place and, where the build fixes
// the session's shape, its arena, kept by a count of their holders.
mod image;
// The state of a session whose shape the build fixes, one struct the allocator hands zeroed: a
// session whose tables take their memory on use holds a state of its own instead.
#[cfg(not(wz_on_use))]
pub mod region;
// Three facts of a build choose the session's tables: where they lie (fields of the region the
// build lays out, with the faces' sets lent from the session's arena where faces come and go), when
// they take their memory (at the open, or at each table's first row, `tables-on-use`), and when
// their counts are laid out (when the build is compiled, or at the open from the config,
// `runtime-plan`). The policy that answers the first two is stated once, by the build script
// (`build.rs`, `TablePolicy`), as the cfg of its name: `wz_on_use` where the tables take their
// memory on use, and none where the region the build lays out places them. Every item that differs
// by the policy reads its name, and every item that differs by when the counts are laid out reads
// `runtime-plan`, so the facts are read apart.
/// The storage policy of the session's registry, named once so every table of it and the rows each
/// is given agree on it: placed in the region the build lays out (`region`), or taken from the
/// allocator at each table's first row where the tables take their memory on use (`wz_on_use`).
#[cfg(not(wz_on_use))]
pub(crate) type RowPolicy = wz_session_core::bounded::Region;
/// See the form of a build whose region places its tables.
#[cfg(wz_on_use)]
pub(crate) type RowPolicy = wz_session_core::bounded::OnUse;
/// The storage policy of the faces' sets: the lent policy wherever their rows lie in spans of the
/// session's arena and what their peers write in its pools (`wz_face_spans`: a region whose faces
/// come and go), the registry's otherwise.
#[cfg(wz_face_spans)]
pub(crate) type FacePolicy = wz_session_core::bounded::Lent;
/// See the form of a build whose faces' rows lie in spans.
#[cfg(not(wz_face_spans))]
pub(crate) type FacePolicy = RowPolicy;
// The session takes the memory of its tables when it opens and none after (docs/upstream-parity.md,
// D12): the moment this engine lays its tables out at, which every form above but the on-use one
// answers. A policy that takes its memory at another moment is a form of its own, chosen with the
// moment, so no form builds whose policy disagrees with its moment.
#[cfg(not(wz_on_use))]
const _: () = assert!(
    matches!(
        <RowPolicy as wz_session_core::bounded::Storage>::TAKEN,
        wz_session_core::bounded::Taken::AtOpen
    ),
    "the session's tables take their memory at its open"
);
#[cfg(wz_on_use)]
const _: () = assert!(
    matches!(
        <RowPolicy as wz_session_core::bounded::Storage>::TAKEN,
        wz_session_core::bounded::Taken::AtFirstUse
    ),
    "the session's tables take their memory at their first row"
);
// A session that takes faces beside its dial role's lends its faces' sets their rows from its
// arena and what their peers write from its pools, its tables in the region whether its plan is
// laid out when the build is compiled or at the open, held by name.
#[cfg(all(
    test,
    any(feature = "listen", feature = "group"),
    not(feature = "tables-on-use")
))]
mod faces_lend_tests {
    use core::any::TypeId;

    /// A build that takes faces beside its dial role's lends its faces' sets (`FacePolicy` is the
    /// lent policy) and places its tables in the region, whether or not it lays its plan out at
    /// the open. Turned red by a build script that lets `listen`, `group` or `runtime-plan`
    /// choose the lent tables, or by one that keeps a region's faces' rows in its head.
    #[test]
    fn a_build_that_takes_faces_lends_its_faces_sets() {
        assert_eq!(
            TypeId::of::<crate::FacePolicy>(),
            TypeId::of::<wz_session_core::bounded::Lent>()
        );
        assert_eq!(
            TypeId::of::<crate::RowPolicy>(),
            TypeId::of::<wz_session_core::bounded::Region>()
        );
    }
}
// The policy of a build that names both features, held by name: where the counts come from and
// when the memory is taken are two facts, and the second is `tables-on-use`'s (`build.rs`).
#[cfg(all(test, feature = "tables-on-use", feature = "runtime-plan"))]
mod form_precedence_tests {
    use core::any::TypeId;

    use wz_session_core::bounded::{Storage, Taken};

    use crate::RowPolicy;

    /// A build with `tables-on-use` and `runtime-plan` takes its tables' memory on use, their
    /// counts laid out from its config, whatever faces its session takes beside its dial role's
    /// (`listen`, `group`, which `--all-features` names): its policy is `OnUse`, whose memory is
    /// taken at each table's first row. Turned red by a build script that lets `runtime-plan`
    /// choose the policy (`TablePolicy::Lent` for a build of both in `build.rs`), or that keeps a
    /// session which takes faces lent, either of which names `Lent`, taken at the open.
    #[test]
    fn a_build_of_both_forms_takes_its_tables_memory_on_use() {
        assert_eq!(
            TypeId::of::<RowPolicy>(),
            TypeId::of::<wz_session_core::bounded::OnUse>()
        );
        assert_eq!(<RowPolicy as Storage>::TAKEN, Taken::AtFirstUse);
    }
}
/// The storage policy of the tables the session core's queries' plane keeps for the engine (the
/// Finals its queryables hold and the requests they refused, the publishes it keeps for its other
/// faces) and of the texts of its
/// endpoints (`wz_runtime_coop::transport::TransportFaces::Policy`): lent, where the open lends
/// them from its arena or the region places them, whichever policy the registry's tables are of;
/// and taken at each table's first row where the tables take their memory on use. A get's rows
/// are the registry's, of its policy (`RowPolicy`).
#[cfg(not(wz_on_use))]
pub(crate) type StatePolicy = wz_session_core::bounded::Lent;
/// See the form of a build whose tables take their memory at the open.
#[cfg(wz_on_use)]
pub(crate) type StatePolicy = wz_session_core::bounded::OnUse;
/// How what a remote peer adds to the session is held past the rows the build fixes: a peer past
/// them refused; or, with `grow-with-peers`, rows grown on the allocator past them up to the bound
/// the session states, whatever policy the tables are of.
#[cfg(not(feature = "grow-with-peers"))]
type GrowthPastRows = wz_session_core::table_growth::FixedTable;
/// See the form of a build that holds what the peers add to the build's rows.
#[cfg(feature = "grow-with-peers")]
type GrowthPastRows = wz_session_core::table_growth::GrowingTable;

/// How what a remote peer adds to the session is held: the chains of the messages it fragments,
/// and a group's members with their fragments' buffers and their rows among the faces' peers. One
/// choice for all of them, as the peers add them all: the rows the build fixes laid out with each
/// table, and past them as [`GrowthPastRows`] holds them.
#[cfg(not(wz_on_use))]
pub(crate) type PeerGrowth = GrowthPastRows;
/// See the form of a build whose tables take their memory at the open. Where they take it on use,
/// a group's member rows up to the build's are taken as each member first reaches its own, in the
/// pages the session's other on-use tables keep their rows in.
#[cfg(wz_on_use)]
pub(crate) type PeerGrowth = wz_session_core::table_growth::OnUseTable<GrowthPastRows>;

/// Where the session's reassembly chains take their buffers
/// (`wz_runtime_coop::reassembly_rx::ChainStore`), as [`PeerGrowth`] holds them.
pub(crate) type ChainPolicy = <PeerGrowth as ChainGrowth>::Policy;

/// The storage policy of the session's reassembly chains under a growth of what the peers add.
pub(crate) trait ChainGrowth {
    /// Where the chains take their buffers.
    type Policy;
}

/// The chains held to the build's rows take their buffers as the tables take their memory.
impl ChainGrowth for wz_session_core::table_growth::FixedTable {
    type Policy = StatePolicy;
}

/// Chains that grow take their buffers of the allocator, each as its chain starts and grown as it
/// is written, whatever policy the tables are of.
#[cfg(feature = "grow-with-peers")]
impl ChainGrowth for wz_session_core::table_growth::GrowingTable {
    type Policy = wz_session_core::bounded::OnUse;
}

/// Rows taken on use change where the member rows lie, not where the chains take their buffers.
#[cfg(wz_on_use)]
impl<G: ChainGrowth> ChainGrowth for wz_session_core::table_growth::OnUseTable<G> {
    type Policy = G::Policy;
}
// How the engine's calls stand to its threads, and the locks that choice decides.
mod form;

// What `build.rs` does with each statement of its dependencies, compiled here for its tests.
#[cfg(test)]
mod dep_statements;

/// How the handles on the parts of one link of the engine's sessions are counted: what a stack the
/// engine opens its links over is counted by (`counted_by`) before it is handed to the open. One
/// task's count where one thread steps the session, or where the build gives no value a lock of its
/// own; one face's where several threads drive the session's faces, each face's link handles moved
/// between threads with the face whole. The terms are the form's (`threads` outside the one-lock
/// form, which the build script takes where the target has no host's lock), whose lock kind counts
/// a link's parts so. Each part made of the tables the open lent and of nothing else: the open
/// lends them before any link opens, so no stack of the engine names the heap for a link's cell or
/// buffers.
#[cfg(all(feature = "threads", not(wz_one_lock), not(wz_on_use)))]
type LinkCells = wz_runtime_coop::link_cells::OnLent<wz_runtime_coop::link_cells::OneFace>;
/// How the handles on the parts of one link of the engine's sessions are counted: one task's,
/// each part made of the tables the open lent.
#[cfg(all(not(all(feature = "threads", not(wz_one_lock))), not(wz_on_use)))]
type LinkCells = wz_runtime_coop::link_cells::OnLent<wz_runtime_coop::link_cells::OneTask>;
/// How the handles on the parts of one link of the engine's sessions are counted where the tables
/// take their memory on use: one face's, each part made on the heap as its link opens, so no stack
/// and no transport of the session names a table of cells.
#[cfg(all(feature = "threads", not(wz_one_lock), wz_on_use))]
type LinkCells = wz_runtime_coop::link_cells::OnHeap<wz_runtime_coop::link_cells::OneFace>;
/// One task's, each part made on the heap as its link opens.
#[cfg(all(not(all(feature = "threads", not(wz_one_lock))), wz_on_use))]
type LinkCells = wz_runtime_coop::link_cells::OnHeap<wz_runtime_coop::link_cells::OneTask>;
/// How the handles on the parts of one link of the engine's sessions are counted, and where its
/// buffers are taken: as `LinkCells` says, of the tables the open lent or of the heap.
#[cfg(not(wz_link_pipeline))]
pub type LinkCount = LinkCells;
/// How the handles on the parts of one link of the engine's sessions are counted (`LinkCells`),
/// each link's buffers its pipeline's, of the heap (`build.rs`, `LinkSupply::Pipeline`): the
/// batches of each priority's queue and the pool of receive buffers the session's config states.
#[cfg(wz_link_pipeline)]
pub type LinkCount = wz_runtime_coop::link_cells::Piped<LinkCells>;
/// Whether a link the engine's open makes may be refused for want of memory
/// (`LinkOpenError::NoMemory`): where a link's cell or buffers may be taken of the heap
/// (`CountKind::MEMORY_REFUSES`), or a group's own receive buffer or a serial line's home is. A
/// build whose links stand in the tables its open lent alone meets no such refusal, so what answers
/// one is no part of it.
pub const LINK_MEMORY_REFUSES: bool =
    <LinkCount as wz_runtime_coop::link_cells::CountKind>::MEMORY_REFUSES
        || cfg!(any(feature = "group", feature = "serial-host"));
#[cfg(feature = "group-host")]
pub mod host_group;
#[cfg(feature = "serial-host")]
pub mod host_serial;
#[cfg(all(
    feature = "unixpipe-host",
    any(target_os = "linux", target_os = "android", target_os = "macos")
))]
pub mod host_unixpipe;
// Where the session's ports are reached, which a Hello, the admin space, the session's answer to
// where it listens and a node's link-state name.
#[cfg(any(
    feature = "host-locators",
    all(feature = "admin-space", feature = "listen")
))]
mod advertised;
// The runtime admin space a session of this engine answers.
#[cfg(feature = "admin-space")]
pub mod admin_space;
// What an open reads its session's config from, and how the endpoints' texts reach its rows.
#[cfg(feature = "open-plan")]
pub mod open_plan;
// What an IP endpoint's `#` config states for the links of a session opened from a plan.
#[cfg(feature = "open-plan")]
pub mod endpoint_tails;
// Where an open reads its config to: the session's block, taken first where its memory allows it.
pub mod open_ahead;
// What a session's `tls/` and `quic/` links are made of, read where each is made.
pub mod open_source;
// What the ports of a session's listen list share their budget of handshakes with.
pub use wz_session_core::listen_shares::{ListenShare, ListenShares};
// A session's clock, its word and its links, made together for the one engine they go to.
#[cfg(feature = "quic")]
pub mod quic;
#[cfg(feature = "scout")]
pub mod scout;
#[cfg(feature = "open-plan")]
pub mod secure_material;
pub mod session_time;
// What the open of a peer or a router waits for once its session reads.
#[cfg(all(feature = "open-plan", feature = "listen"))]
pub mod start_window;
// A node that is found: the Scouts of the session's scouting group answered by its read.
#[cfg(feature = "scout-answer")]
pub mod scout_answer;
#[cfg(feature = "scout-datagram")]
pub mod scout_datagram;
// The one stepped scout: the sockets a scout asks by and the windows it runs over them, which a
// dial walk's lookup steps at each turn and `z_scout` runs to the end of its budget.
#[cfg(any(feature = "scout-datagram", feature = "lookup-walk"))]
pub mod scout_port;
// A client's lookup of its node in its dial walk, beside the engine's dials.
#[cfg(feature = "lookup-walk")]
pub mod look_up;
#[cfg(any(feature = "tls-mbedtls", feature = "tls-rustls"))]
pub mod tls;
/// The session shell's links over a transport the program supplies, which an ABI opens this
/// engine with in place of its host's sockets (`Session::open_made_in` over
/// `app_link::AppLinks`).
#[cfg(feature = "app-transport")]
pub use wz_runtime_coop::app_link;
// The calls a C program supplies as its transport, as every C ABI over this engine makes the
// transport of them, so the ABIs hold one behaviour for what the program answers.
#[cfg(feature = "app-transport")]
pub mod program_port;
/// The host's links and the program's transport as one stack, which an ABI that opens over either
/// opens this engine with, so the engine it reaches is one type (`either_links::EitherLinks`).
#[cfg(feature = "app-transport")]
pub use wz_runtime_coop::either_links;
/// The place of one of two sockets, nested for more, and of each socket alone, its leaves: what a
/// composer states the place of its links' sockets with (`ComposedLinks::PlacedIn`).
pub use wz_runtime_coop::erased_socket::{OneDatagram, OneOf, OneStream};
pub mod held_sockets;
/// What an ABI composes the links of its system's sockets of, by the links its build carries: the
/// IP stack's links over a datagram socket and a stream dial (`IpLinks`), the datagram socket of
/// a build that links no `udp/` link (`NoDatagramOf`), the dial of one that links no stream
/// (`NoDial`), and the joiner of no group (`NoGroups`).
pub mod ip_links {
    pub use wz_runtime_coop::group_transport::NoGroups;
    pub use wz_runtime_coop::ip_stack::IpLinks;
    pub use wz_runtime_coop::stream_link::NoDial;
    pub use wz_runtime_coop::udp_link::NoDatagramOf;
}
/// The joiner of the groups over raw Ethernet (`raweth_group::RawethJoiner`), which an ABI wraps
/// the host's groups in where its build joins `reth/` groups.
#[cfg(feature = "raweth")]
pub use wz_runtime_coop::raweth_group;
// The tests are a host's: they run a router stand-in on threads of `std`.
#[cfg(all(test, feature = "std"))]
mod tests;

/// Whether this build carries out a publish's admission retry (policy
/// `publisher-admission-retry`): with `admission-retry`, on a build that takes faces on its
/// ports, whether its faces' legs are sent apart or under the session's lock. Any other build
/// refuses a stated retry by name, whatever the session's policy.
pub const CARRIES_ADMISSION_RETRY: bool =
    cfg!(all(feature = "admission-retry", feature = "listen"));

/// Whether this build carries out a publish that states the all-or-none form (policy
/// `multi-route-atomic-tx`): with `atomic-tx`, on a build that takes faces on its ports, whether
/// its faces' legs are sent apart or under the session's lock. Any other build refuses the form by
/// name, whatever the session's policy.
pub const CARRIES_ATOMIC_TX: bool = cfg!(wz_atomic_tx);

/// The word of the calling thread, as the engine names its threads: the reader a C ABI whose
/// sessions the application may drive makes its transports with (`program_port::transport`),
/// and names a session's drive thread by.
pub fn calling_thread() -> usize {
    wz_platform::os::current_word()
}

#[cfg(feature = "time-base")]
pub mod time_base;

// The wall clock a session's own clock tells, by which its node stamps.
#[cfg(feature = "node-clock")]
mod wall;
/// The process's owners of faces turned by a driver of the program's executor.
#[cfg(feature = "driven-reader")]
pub use engine::drive_read_team;
/// How many threads own faces in the process, the pool every session's faces go to.
#[cfg(feature = "read-team")]
pub use engine::name_read_team;
/// How many threads step the faces of the process's sessions at once.
pub use engine::read_team_width;
/// How long those threads look for their faces' input awake before they sleep.
#[cfg(feature = "read-team")]
pub use engine::set_read_spin;
/// A write filter's row lent to a change of what its entity sends with.
#[cfg(any(test, feature = "filter-room"))]
pub use engine::HeldWriteFilter;
/// Why the share of the rows kept for history caches a session states was refused.
#[cfg(feature = "queryable")]
pub use engine::HistoryShareRefused;
/// The thread that runs those turns beside the read, on a host with `std`.
#[cfg(all(feature = "lease-beside-read", feature = "std"))]
pub use engine::LeaseTask;
/// Why a session's fragments cannot be paced in this build ([`OpenError::FragmentPacing`]).
#[cfg(feature = "fragment-pacing")]
pub use engine::PacingRefused;
/// Why a session runs no task a path asks ([`OpenError::PathTasks`]).
#[cfg(feature = "link-settings")]
pub use engine::PathTaskRefused;
/// Why a door of the read task run on the program's thread refused.
#[cfg(feature = "threads")]
pub use engine::ProgramTaskRefused;
/// The deadlines a program states of a session's read task's start and stop.
#[cfg(feature = "task-deadlines")]
pub use engine::ReadTaskTiming;
/// Why a count of those threads was refused.
#[cfg(feature = "read-team")]
pub use engine::ReadTeamRefused;
/// What a read the program made came to, where the program steps its reads.
#[cfg(not(feature = "threads"))]
pub use engine::ReadTook;
/// Why the process's runtime variable refused an open ([`OpenError::RuntimeVariable`]).
#[cfg(wz_owners)]
pub use engine::RuntimeVariableRefused;
/// Where a session is in its life, as a program reads it.
#[cfg(feature = "session-state")]
pub use engine::SessionPhase;
#[cfg(feature = "task-attributes")]
pub use engine::TaskAttributesRefused;
/// What a session's transport is, which the doors a program steps answer by.
pub use engine::TransportHeld;
#[cfg(feature = "query")]
pub use engine::{get_row_fits, GetRowReading};
/// A callback's mark that it is about to wait, and why one is refused.
#[cfg(any(test, feature = "callback-waits"))]
pub use engine::{mark_wait_in_callback, BlockedOwner, CallbackWait, CallbackWaitRefused};
pub use engine::{
    AfterStart, BatchStepped, BuiltCallback, BuiltCallbacks, ClockMovesWord, CloseUnsettled,
    ComposedLinks, CoopConfig, CoopDrive, CoopLinks, DialFrom, DialSet, EndpointAt,
    EndpointRefusal, EngineHold, EngineWeak, GossipAsk, InitialFinal, InterestTimeout,
    KeyWireFormRefused, LeaseBesideRead, Life, LinksAt, LivelinessToSelf, MadeLinks, NodeAsk,
    NodeClockAsk, OpenError, OpenKeyIds, OpenPersistence, OpenRetry, OpenUntil, PaceRule,
    Reconnect, Refusal, ScoutAnswerAsk, Session, SessionCompression, SessionHandshakeOffer,
    SessionMaxLinks, SessionNamespace, SessionPubKey, SessionRegion, SessionSampleJudge,
    SessionShm, SessionStats, SessionTrafficPolicy, SessionTransport, SessionUsrPwd, StartRefused,
    StepReport,
};
/// A close that keeps its session closing until it is done, under one deadline.
#[cfg(feature = "held-close")]
pub use engine::{CloseRefusing, CloseWithin, HeldClose, HoldCloseRefused};
/// The process's table of engines and the reach of an engine through it, in a build with a reader
/// of it (`engine-rows`, which the requesting end, the answering end and the connectivity plane
/// turn on).
#[cfg(any(feature = "engine-rows", test))]
pub use engine::{EngineHandle, RowClaim, RowsRefused};
/// A turn of the keep-alives of a session that sends them beside the read, and why one was not made.
#[cfg(feature = "lease-beside-read")]
pub use engine::{LeaseTurn, LeaseTurnRefused};
/// What a program states of a thread the engine makes for a session's task.
#[cfg(feature = "task-attributes")]
pub use wz_platform::os::{
    AttributeRefused, SchedulingPolicy, ThreadAttributes, ThreadName, ThreadPriority,
    THREAD_NAME_BYTES,
};
/// Why the session's runtime had no task for a link or a group ([`OpenError::NoTask`]).
pub use wz_runtime_core::error::SpawnRefusal;

/// Whether the messages this engine hands out name the node at the far end of the link each came
/// over (`wz_session_core::link_peer`): the read hands each record out as it reads it and knows
/// its face in every form, so an ABI answers each message's peer where an engine of another path
/// answers the doors unsupported.
#[cfg(feature = "link-peer")]
pub const LINK_PEER_CARRIED: bool = true;
/// The grammar this engine reads an endpoint's text with when it dials or listens on it, and the
/// protocols a locator it reads names: what an ABI reads an endpoint with when it answers for an
/// open of this engine without opening it.
pub use wz_runtime_coop::locator_text;
pub use wz_runtime_coop::session_drive::{LinkProto, LinksShape, LocatorKind};
/// The entropy source of the platform a session's links run on, which its stack states as a type
/// ([`CoopLinks`]), and whose cell the session's image holds.
pub use wz_runtime_coop::session_runtime::LinksEntropy;
/// The clock a session of this engine runs on, which every timer of the session reads: an ABI
/// opens the engine with its host's, or with one of its own (a time base the program supplies).
pub use wz_runtime_coop::ClockSource;
