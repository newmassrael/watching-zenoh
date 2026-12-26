// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

#![no_std]

//! Application frames: the header an application writes in front of its
//! payload, or in front of each piece of a message it splits over several
//! samples on one key.
//!
//! Zenoh carries such a payload as opaque bytes. The header inside it is the
//! application's: an end-to-end protection header (a CRC, a counter, a length,
//! an identifier) that lets a receiver judge whether a frame arrived intact,
//! in order and in time, or a segment header that says where a piece sits in
//! the whole message it belongs to. This crate builds, opens and judges both
//! kinds, for any node that publishes or receives them: a session runtime, a C
//! ABI, or the capture crate's analysis planes.
//!
//! # Why nothing is hard-coded
//!
//! The repository is public, and the widths, masks, field orders and CRC
//! parameters of a header a deployment uses are that deployment's. So a header
//! is described as DATA, by a profile the caller hands over, and the crate owns
//! only the mechanism. The tests run on synthetic profiles deliberately unlike
//! any deployed one; the only fixed constants are the published CRC catalogue
//! entries the CRC engine is graded against.
//!
//! # Modules
//!
//! | module | what it is | feature |
//! |---|---|---|
//! | `e2e_crc` | a CRC engine for the widths 8, 16, 32 and 64, parameterised by the Rocksoft model | always |
//! | `e2e_judge` | the receiver's judgment of one stream of frames: CRC, counter and timeout | always |
//! | `e2e_profile` | the profile of an end-to-end protection header, read from a JSON document (`wz-app-schema`'s) | `alloc` |
//! | `e2e_frame` | building and opening a protected frame under a profile | `alloc` |
//! | `e2e_stream_sender` | the sender of one message: a counter per stream, and a CRC cache for an unchanged payload | `alloc` |
//! | `e2e_receiver` | the receiving judge of one message: a judge per stream or per sender, the profile's rules, a verdict per frame | `alloc` |
//! | `replay_admission` | whether a reply of a replay reaches that judge: judged, a duplicate of its baseline, or a frame it has passed | `replay` |
//! | `replay_pieces` | the pieces of a segmented message, live and replied, joined into the frames they cut | `replay` |
//! | `message_layout` | a message read and written by the table of where its numbers stand | always |
//! | `segment_profile` | the profile of the header in front of each piece of a split message (read by `wz-app-schema`), and a payload read as a piece, its CRC and its place | `alloc` |
//! | `segment_chain` | the joining state of those pieces: a transfer per stream, a verdict per piece, the whole message on the piece that completes it | `alloc` |
//! | `segment_sender` | the writer of those pieces: one message cut under a segment profile | `alloc` |
//! | `key_table` | the keys an application's messages are put on, by number (`wz-app-schema`'s) | `alloc` |
//! | `transfer_message` | one message of such a transfer, read and written by that description as plain data, and where a piece stands | always |
//! | `transfer_protocol` | the description of how an application moves a message larger than a sample (read by `wz-app-schema`), and its messages read and written | `alloc` |
//! | `transfer_endpoint` | a node that sends and receives such messages, in storage the caller lends, with no allocation | `transfer-endpoint` |
//! | `transfer_reassembly` | the joining of one stream's protected segments into storage the caller lends, with no allocation | always |
//! | `transfer_sender` | one message cut into segments, each protected on one stream and handed out as its own frame, written into an area the caller holds | `alloc` |
//! | `message_catalog_table` | a deployment's message catalog as static tables, for an image that links it (`wz-app-schema`'s) | always |
//! | `message_catalog` | a message catalog read (by `wz-app-schema`'s reader) and judged against its profiles, and the senders, receivers and supervision rows made from it | `alloc` |
//! | `proto_types` | the type tables a linked schema is, whichever reader made them (`wz-app-schema`'s) | `proto` |
//! | `proto_descriptor` | the `FileDescriptorSet` `protoc` compiles a schema into, read into those tables (`wz-app-schema`'s) | `proto` |
//! | `proto_schema` | the `.proto` schema reader: files read, imports resolved, names linked, the field tree walked (`wz-app-schema`'s) | `proto-text` |
//! | `proto_decode` | a protobuf payload read by the types its schema gives it | `proto` |
//! | `message_payload` | one message set and read field by field at paths, its protobuf bytes encoded and decoded | `message-payload` |
//! | `proto_lex`, `proto_parse` | the tokenizer and the parser behind the schema reader (`wz-app-schema`'s) | `proto-text` |
//! | `proto_nanopb` | the nanopb options a schema states, merged as nanopb's generator merges them, and the largest size a message encodes to (`wz-app-schema`'s) | `proto` |
//! | `proto_range` | the integers a field may hold: by its type, or narrowed by the nanopb `int_size` in force | `proto` |
//! | `proto_write` | the one writer of protobuf wire bytes: tags, scalars, presence, packing, map entries, and the range a writer holds an integer to | `proto` |
//! | `instance_key` | the instance of a message a sample is, read from payload fields; a stream and a last value per instance | `instance-key` |
//!
//! `no_std`, with no third-party dependency. The CRC engine and the judge need
//! no allocator, so a build without `alloc` links none; the three profile
//! modules read a JSON document and keep its fields on the heap, and the piece
//! writer builds each piece in a `Vec`.

#[cfg(test)]
use wz_test_panics as _;

// The allocator is linked by the profile modules (`alloc`) and by the unit
// tests, and by nothing else: a build without `alloc` that names a `Vec` is
// refused here, by the compiler.
#[cfg(any(feature = "alloc", test))]
extern crate alloc;

// The tables the catalog generator writes name this crate by its name, as an image that links them
// does; the tests that include them are inside it.
#[cfg(test)]
extern crate self as wz_app_frame;

pub mod e2e_crc;
pub mod e2e_judge;
// The catalog's static tables are data an image links with no allocator, beside the catalog's
// reader in the crate built for size; they stay at the path they had here.
pub use wz_app_schema::message_catalog_table;

#[cfg(feature = "alloc")]
pub mod e2e_frame;
// A profile is read once, when a node is handed it: its data model and reader are in the crate
// built for size, at the path they had here.
#[cfg(feature = "alloc")]
pub use wz_app_schema::e2e_profile;
#[cfg(feature = "alloc")]
pub mod e2e_receiver;
#[cfg(feature = "alloc")]
pub mod e2e_stream_sender;
// The number a sender's next message carries after one it sent: the rollover rule the end-to-end
// stream sender and the segment sender share, one SCE algorithm document
// (`sources/algorithms/counter_after.scxml`) generated into `out/wz-app-frame/` and included here
// once for both (regenerated by `scripts/regen-codegen.sh`).
#[cfg(feature = "alloc")]
mod sending_counter {
    include!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../out/wz-app-frame",
        "/counter_after.rs"
    ));
}

// The model tests of the profile's judging rules, the receiver and the sender, on
// synthetic profiles.
#[cfg(all(test, feature = "alloc"))]
mod e2e_rules_tests;
// The model tests of the rules a profile or a caller turns on, each off by default.
#[cfg(all(test, feature = "alloc"))]
mod e2e_optional_rules_tests;
#[cfg(feature = "instance-key")]
pub mod instance_key;
// The model tests of the instance keys, on a synthetic schema read from text and profile.
#[cfg(all(test, feature = "instance-key", feature = "proto-text"))]
mod instance_key_tests;
#[cfg(feature = "alloc")]
pub mod message_catalog;
pub mod message_layout;
// The model tests of a message's layout: its bytes laid by hand, and what was written read back.
#[cfg(all(test, feature = "alloc"))]
mod message_layout_tests;
#[cfg(feature = "message-payload")]
pub mod message_payload;
// The model tests of the message payload, on a synthetic schema read from text.
#[cfg(all(test, feature = "message-payload", feature = "proto-text"))]
mod message_payload_tests;
#[cfg(feature = "proto")]
pub mod proto_decode;
#[cfg(feature = "proto")]
pub use wz_app_schema::proto_descriptor;
// The descriptor reader against the text reader on one schema, and its refusals.
#[cfg(all(test, feature = "proto"))]
mod proto_descriptor_tests;
// The schema's readers run once, when a schema is handed over, and are built for size in a crate of
// their own; they stay at the paths they had here.
#[cfg(feature = "proto-text")]
pub use wz_app_schema::proto_lex;
#[cfg(feature = "proto")]
pub use wz_app_schema::proto_nanopb;
#[cfg(feature = "proto-text")]
pub use wz_app_schema::proto_parse;
#[cfg(feature = "proto")]
pub mod proto_range;
#[cfg(feature = "proto-text")]
pub use wz_app_schema::proto_schema;
#[cfg(feature = "proto")]
pub use wz_app_schema::proto_types;
#[cfg(feature = "proto")]
pub mod proto_write;
// The model tests of the writer, its bytes laid by hand, on synthetic schemas read from text.
#[cfg(all(test, feature = "proto-text"))]
mod proto_write_tests;
// The model tests of the catalog reader: the synthetic catalog, its handles, the generator's
// tables of it, and the corpus of refused catalogs.
#[cfg(all(test, feature = "alloc"))]
mod message_catalog_tests;
// The conformance corpus of the fixed records a protected frame is opened into and judged by
// (`conformance/`), run through the hand-written builder and opener.
#[cfg(all(test, feature = "alloc"))]
mod fixed_records_tests;
#[cfg(feature = "replay")]
pub mod replay_admission;
#[cfg(feature = "replay")]
pub mod replay_pieces;
#[cfg(feature = "alloc")]
pub mod segment_chain;
#[cfg(feature = "alloc")]
pub mod segment_profile;
#[cfg(feature = "alloc")]
pub mod segment_sender;
#[cfg(feature = "alloc")]
pub use wz_app_schema::key_table;
// The node of a transfer runs mostly a few times for a message of many pieces, so it is built for
// size beside the schema's readers; what a piece runs is built where it is called.
#[cfg(feature = "transfer-endpoint")]
pub use wz_app_schema::transfer_endpoint;
pub use wz_app_schema::transfer_message;
#[cfg(feature = "alloc")]
pub mod transfer_protocol;
// The model tests of the transfer protocols: their refusals, and unlike protocols in one language.
#[cfg(all(test, feature = "alloc"))]
mod transfer_protocol_tests;
pub mod transfer_reassembly;
#[cfg(feature = "alloc")]
pub mod transfer_sender;
