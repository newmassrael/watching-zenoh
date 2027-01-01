// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! # wz-capi-pico-ext
//!
//! The doors of the additional features of the pico C ABI (`zext_e2e_*`,
//! `zext_instance_keyer_*`, `zext_replay_*`,
//! `zext_message_catalog_*`, `zext_message_payload_*`, `zext_transfer_receiver_*`,
//! `zext_transfer_sender_*`, `zext_transfer_endpoint_*` and `zext_additional_interface`) as a library of their own, which runs over the core library
//! (`wz-capi-pico` built with `--cfg wz_additional_apart`) and reaches it through C only.
//!
//! Nothing here is written for this library. The doors are the core crate's own files, compiled
//! again: `crates/wz-capi-pico/src/<door>.rs`. They name the core as `crate::<module>::<item>`,
//! and the layer-direction gate holds every such name to an item of the C ABI or of the extension
//! interface, so each resolves here to its declaration in [`core_view`], an import from the core
//! library, or of a module this library compiles for itself: the gate reads which those are from the
//! declarations below and grades each of their files as it grades a door. The result codes are the core's file too, and the panic guard
//! (`crate::ffi`) is the core's boundary helper, compiled here for this library as the core
//! compiles it for itself.
//!
//! The contract across the boundary is the hourglass the extension interface states
//! (`crates/wz-capi-pico/src/ext_interface.rs`, `docs/capi-pico-additional-library.md`): handles
//! are opaque, each library frees what it allocated, no object of a language runtime crosses, and
//! the interface's version is asked, at load time by the function named by its major version and at
//! run time by `zext_additional_interface`.
//!
//! The library is without `std` in every build that does not unwind, which is every profile its
//! package uses, as the core's library is (`wz-capi-pico-lib`): so it imports what the core imports
//! of the system and no more, and the reading that holds the core to no heap after the open can
//! stand in front of its allocator too. Under a profile that unwinds (the workspace's own build
//! and lint of this crate) it links `std`, whose allocator, panic handler and personality routine
//! stand in for the macro's, since a stable toolchain builds no unwinding library without it.

#![cfg_attr(panic = "abort", no_std)]
// pico's and wz's C type names are snake_case; the doors keep them verbatim, as the core does.
#![allow(non_camel_case_types)]
// Every export has the pico C ABI's one safety contract, as the core's crate root states.
#![allow(clippy::missing_safety_doc)]

// The doors name the heap's types where they live (`alloc`), which a library built without `std`
// has as one built with it does.
extern crate alloc;

// What a library without `std` takes from its last crate, which is this one: its own global
// allocator over the host's heap and its own panic handler, apart from the core's. A block is
// released by the library that took it and no panic crosses the boundary, so neither is shared.
// `std`'s runtime is linked where the library unwinds, and two panic handlers are refused.
#[cfg(panic = "abort")]
wz_cdylib_runtime::c_library_runtime!();

// The core's result codes: its file, constants only, so both libraries answer the same numbers.
#[path = "../../wz-capi-pico/src/result.rs"]
pub mod result;

// The version of the extension interface the doors are built against: the core's file, constants
// only, which the view's `ext_interface` names.
#[path = "../../wz-capi-pico/src/interface_version.rs"]
mod interface_version;

// The kinds those codes are the numbers of: the port's file, compiled here as the core names it
// from the port, a type and its list with nothing to link.
#[path = "../../wz-capi-port/src/result_kind.rs"]
mod result_kind;

// The base of each struct a program sizes: the port's table, numbers alone. Which of them a build
// reads is its doors' choice.
#[allow(dead_code)]
#[path = "../../wz-capi-port/src/struct_bases.rs"]
mod struct_bases;

// The panic guard of an export, with `call-cause` told to the core's record of why a call failed,
// and the thread-crossing pointer, compiled here as the core compiles them. Which of them a build
// uses is its doors' choice, so one it does not use is not a defect.
#[allow(dead_code, unused_imports)]
mod ffi;

// What the doors' machines read of the core through the extension interface: the runtime's rows
// and the program's time base as a clock, compiled here as the core compiles it. Which of them a
// build uses is its doors' choice, as the panic guard's.
#[cfg(any(
    feature = "message-catalog",
    feature = "replay-cache",
    feature = "transfer-receiver",
    feature = "e2e-sender-demux",
    feature = "instance-key",
    all(
        feature = "transfer-endpoint",
        feature = "publication-fallback",
        feature = "face-send-places",
        feature = "link-peer",
        feature = "connectivity"
    )
))]
#[allow(dead_code)]
#[path = "../../wz-capi-pico/src/door_reads.rs"]
mod door_reads;

// The rule every owned type's null, take and drop follows, compiled here as the core compiles it:
// the doors drop their own types by it, named through the view's `abi` as the core's `abi` names
// it. Which of it a build uses is its doors' choice, as the panic guard's.
#[allow(dead_code, unused_macros, unused_imports)]
#[path = "../../wz-capi-pico/src/owned_rule.rs"]
mod owned_rule;

// Where the headers of the doors are, which the tests of the doors and of the result codes read,
// compiled here as the core compiles it.
#[cfg(test)]
#[path = "../../wz-capi-pico/src/zext_headers/place.rs"]
mod zext_headers;

// The macro each block of imports from the core is written in, naming the core library the build
// names (`build.rs`).
include!(concat!(env!("OUT_DIR"), "/core_imports.rs"));

pub mod core_view;
#[cfg(any(feature = "replay-cache", feature = "transfer-receiver"))]
pub use core_view::closures;
#[cfg(feature = "event-ring")]
pub use core_view::event_log;
#[cfg(any(
    feature = "replay-cache",
    feature = "transfer-sender",
    all(
        feature = "transfer-endpoint",
        feature = "publication-fallback",
        feature = "face-send-places",
        feature = "link-peer",
        feature = "connectivity"
    )
))]
pub use core_view::pubsub;
#[cfg(all(feature = "e2e-supervision", feature = "message-catalog"))]
pub use core_view::stream_supervision;
#[cfg(feature = "time-base")]
pub use core_view::time_base;
#[cfg(all(
    any(feature = "transfer-endpoint", feature = "transfer-sender"),
    not(feature = "replay-cache")
))]
pub use core_view::zid;
// The core's doors a transfer endpoint's binding to a session calls, where the build has them.
#[cfg(all(
    feature = "transfer-endpoint",
    feature = "publication-fallback",
    feature = "face-send-places",
    feature = "link-peer",
    feature = "connectivity",
    feature = "locality-options-sub"
))]
pub use core_view::locality;
#[cfg(any(
    feature = "replay-cache",
    feature = "transfer-sender",
    all(
        feature = "transfer-endpoint",
        feature = "publication-fallback",
        feature = "face-send-places",
        feature = "link-peer",
        feature = "connectivity"
    )
))]
pub use core_view::publication;
pub use core_view::{abi, bytes, ext_interface, keyexpr, session};
#[cfg(all(
    feature = "transfer-endpoint",
    feature = "publication-fallback",
    feature = "face-send-places",
    feature = "link-peer",
    feature = "connectivity"
))]
pub use core_view::{connectivity, link_peer};
// The report of a write's links, which the write's options name and the binding reads: the core's
// file, types and constants alone, so both libraries lay out one report. The words the doors do not
// name are the core's program's.
#[cfg(any(
    feature = "replay-cache",
    feature = "transfer-sender",
    all(
        feature = "transfer-endpoint",
        feature = "publication-fallback",
        feature = "face-send-places",
        feature = "link-peer",
        feature = "connectivity"
    )
))]
#[allow(dead_code)]
#[path = "../../wz-capi-pico/src/link_report/shape.rs"]
pub mod link_report;
#[cfg(feature = "replay-cache")]
pub use core_view::{cancellation, decl_watch, get, get_end, query, zid};

// The doors, gated as the core's crate root gates them.
#[cfg(any(
    feature = "e2e-sender",
    feature = "e2e-receiver",
    feature = "e2e-supervision",
    feature = "instance-key",
    feature = "message-catalog",
    feature = "replay-cache",
    feature = "transfer-endpoint"
))]
#[path = "../../wz-capi-pico/src/additional.rs"]
pub mod additional;
#[cfg(any(
    feature = "e2e-sender",
    feature = "e2e-receiver",
    feature = "instance-key",
    feature = "message-payload",
    feature = "transfer-endpoint"
))]
#[path = "../../wz-capi-pico/src/e2e.rs"]
mod e2e;
#[cfg(feature = "e2e-receiver")]
#[path = "../../wz-capi-pico/src/e2e_receiver.rs"]
pub mod e2e_receiver;
// A judge's verdict as C reads it, with its writer, compiled here as the core compiles it.
#[cfg(feature = "e2e-sender")]
#[path = "../../wz-capi-pico/src/e2e_sender.rs"]
pub mod e2e_sender;
#[cfg(feature = "e2e-receiver")]
#[path = "../../wz-capi-pico/src/e2e_verdict.rs"]
pub mod e2e_verdict;
#[cfg(feature = "instance-key")]
#[path = "../../wz-capi-pico/src/instance_key.rs"]
pub mod instance_key;
#[cfg(feature = "message-catalog")]
#[path = "../../wz-capi-pico/src/message_catalog.rs"]
pub mod message_catalog;
// Memory a program lends through a door: the core's file, compiled here as the core's crate compiles
// it, since this library links no Rust crate of the core. Which of its parts a build uses is its
// doors' choice, as the panic guard's.
#[cfg(any(
    feature = "instance-key",
    feature = "message-payload",
    feature = "replay-cache",
    feature = "transfer-receiver"
))]
#[allow(dead_code)]
#[path = "../../wz-capi-port/src/lent.rs"]
mod lent;
#[cfg(feature = "message-payload")]
#[path = "../../wz-capi-pico/src/message_payload.rs"]
pub mod message_payload;
#[cfg(all(
    feature = "proto-text",
    any(feature = "instance-key", feature = "message-payload")
))]
#[path = "../../wz-capi-pico/src/proto_file.rs"]
pub mod proto_file;
// The slot a door writes the reason of its refusal in, compiled here as the core compiles it.
#[cfg(any(
    feature = "e2e-sender",
    feature = "e2e-receiver",
    feature = "instance-key",
    feature = "message-catalog",
    feature = "message-payload",
    feature = "transfer-endpoint"
))]
#[path = "../../wz-capi-pico/src/refusal_slot.rs"]
mod refusal_slot;
// The puts of a message sent in pieces, compiled here as the core compiles them.
#[cfg(any(feature = "replay-cache", feature = "transfer-sender"))]
#[path = "../../wz-capi-pico/src/piece_put.rs"]
mod piece_put;
#[cfg(feature = "replay-cache")]
#[path = "../../wz-capi-pico/src/replay_publisher.rs"]
pub mod replay_publisher;
#[cfg(feature = "replay-cache")]
#[path = "../../wz-capi-pico/src/replay_subscriber.rs"]
pub mod replay_subscriber;
// The structs a door writes, in every build: the core view states one of them.
#[allow(dead_code)]
#[path = "../../wz-capi-pico/src/sized.rs"]
mod sized;
#[cfg(any(
    feature = "e2e-sender",
    feature = "e2e-receiver",
    feature = "instance-key",
    feature = "message-payload",
    feature = "replay-cache",
    feature = "transfer-endpoint"
))]
#[path = "../../wz-capi-pico/src/sized_in.rs"]
mod sized_in;
#[cfg(any(
    feature = "e2e-sender",
    feature = "e2e-receiver",
    feature = "instance-key",
    feature = "message-payload",
    feature = "replay-cache",
    feature = "transfer-endpoint"
))]
#[path = "../../wz-capi-pico/src/sized_options.rs"]
mod sized_options;
// The one writer of an options struct's defaults and the rows the doors hand it, compiled here as
// the core compiles them. Which of them a build uses is its doors' choice, so one it does not use
// is not a defect.
#[allow(dead_code, unused_imports, unused_macros)]
#[cfg(any(
    feature = "e2e-sender",
    feature = "e2e-receiver",
    feature = "instance-key",
    feature = "message-payload",
    feature = "replay-cache",
    feature = "transfer-endpoint"
))]
#[path = "../../wz-capi-pico/src/option_defaults.rs"]
mod option_defaults;
#[cfg(feature = "transfer-endpoint")]
#[path = "../../wz-capi-pico/src/transfer_endpoint.rs"]
pub mod transfer_endpoint;
#[cfg(feature = "transfer-receiver")]
#[path = "../../wz-capi-pico/src/transfer_receiver.rs"]
pub mod transfer_receiver;
#[cfg(feature = "transfer-sender")]
#[path = "../../wz-capi-pico/src/transfer_sender.rs"]
pub mod transfer_sender;
