// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

#![no_std]

//! The readers of the documents an application describes its payloads and its messages by: what a
//! node runs once, when it is handed a schema, a profile or a message catalog, to turn its text
//! into the tables it then reads every payload by; and the node of a transfer protocol, most of
//! which runs a few times for a message of many samples.
//!
//! | module | what it is | feature |
//! |---|---|---|
//! | `message_catalog_table` | a deployment's message catalog as static tables, for an image that links it | always |
//! | `crc_table` | the parameters of a CRC, checked, and the table derived from them once | always |
//! | `e2e_profile` | the profile of an end-to-end protection header: its data model and its reader | `alloc` |
//! | `e2e_values` | the values a protected frame is built from, judged against its profile | `alloc` |
//! | `key_plan` | the fields that say which instance of a message a sample is: their description read against the schema | `alloc` |
//! | `layout_table` | where the numbers of one kind of message stand in its bytes, as plain data, and a message read and written by it | always |
//! | `message_layout` | the reader of such a layout | `alloc` |
//! | `named` | the values a document names, each found by its name | `alloc` |
//! | `key_table` | the keys an application's messages are put on, by number: its reader | `alloc` |
//! | `transfer_endpoint` | a node that sends and receives the messages of a transfer, in storage the caller lends, with no allocation | `transfer-endpoint` |
//! | `transfer_message` | one message of a transfer, read and written by its protocol's plain data, and where a piece stands | always |
//! | `transfer_options` | how a node conducts its transfers, judged once against the protocol it runs | always |
//! | `transfer_plan` | that description as plain data, for a node that runs it with no allocator | always |
//! | `transfer_protocol` | how an application moves a message larger than a sample: its data model and its reader | `alloc` |
//! | `piece_runs` | the runs of a message's bytes that have arrived, and a piece put where it stands in the message | always |
//! | `segment_profile` | the profile of the header in front of each piece of a split message: its data model and its reader | `alloc` |
//! | `judge_config` | what a receiver's judge of a stream of frames is configured with | always |
//! | `json_doc` | a JSON document read under a bound on its nesting, the pointer a reader walks it with, and the refusal at that pointer | `alloc` |
//! | `catalog_plan` | the reader of a message catalog: every rule judged in the order a refusal is reported, the catalog resolved into plain data | `alloc` |
//! | `proto_types` | the type tables a linked schema is, whichever reader made them | `alloc` |
//! | `proto_wire` | the protobuf wire format, one value at a time, and what a refusal of its bytes says | `alloc` |
//! | `proto_descriptor` | the `FileDescriptorSet` `protoc` compiles a schema into, read into those tables | `alloc` |
//! | `proto_nanopb` | the nanopb options a schema states, merged as nanopb's generator merges them, and the largest size a message encodes to | `alloc` |
//! | `proto_lex` | the `.proto` tokenizer | `proto-text` |
//! | `proto_parse` | the `.proto` parser: one file's text into its syntax tree | `proto-text` |
//! | `proto_schema` | the schema reader: files read, imports resolved, names linked, the field tree walked | `proto-text` |
//!
//! The typed reader and the one writer of the wire, the profiles' frames, and what else reads or
//! writes a sample, are `wz-app-frame`'s, which re-exports these modules at its own paths. The
//! split is the boundary between what runs once, or a few times for a message, and what runs per
//! sample: the optimised profiles build this crate for size, the other for speed. A function here
//! that every sample runs is `#[inline]`, so it is built in the crate that calls it, at that
//! crate's level. Without `alloc` the crate is the static tables, the layouts of a message, the
//! messages of a transfer, the runs of a message's bytes, the CRC parameters and table and the judge's configuration, which an
//! image with no allocator links.
//!
//! A schema compiled when the program is built (`protoc`'s `FileDescriptorSet`) is read into
//! the same tables by `proto_descriptor`; a build that
//! takes only those leaves `proto-text` off and links no tokenizer, parser or linker.

#[cfg(test)]
use wz_test_panics as _;

#[cfg(feature = "alloc")]
extern crate alloc;

#[cfg(feature = "alloc")]
pub mod catalog_plan;
pub mod crc_table;
#[cfg(feature = "alloc")]
pub mod e2e_profile;
#[cfg(feature = "alloc")]
pub mod e2e_values;
#[cfg(feature = "alloc")]
pub mod json_doc;
pub mod judge_config;
#[cfg(feature = "alloc")]
pub mod key_plan;
#[cfg(feature = "alloc")]
pub mod key_table;
pub mod layout_table;
pub mod message_catalog_table;
#[cfg(feature = "alloc")]
pub mod message_layout;
#[cfg(feature = "alloc")]
pub mod named;
pub mod piece_runs;
#[cfg(feature = "alloc")]
pub mod proto_descriptor;
#[cfg(feature = "proto-text")]
pub mod proto_lex;
#[cfg(feature = "alloc")]
pub mod proto_nanopb;
#[cfg(feature = "proto-text")]
pub mod proto_parse;
#[cfg(feature = "proto-text")]
pub mod proto_schema;
#[cfg(feature = "alloc")]
pub mod proto_types;
#[cfg(feature = "alloc")]
pub mod proto_wire;
#[cfg(feature = "alloc")]
pub mod segment_profile;
#[cfg(feature = "transfer-endpoint")]
pub mod transfer_endpoint;
pub mod transfer_message;
pub mod transfer_options;
pub mod transfer_plan;
#[cfg(feature = "alloc")]
pub mod transfer_protocol;
