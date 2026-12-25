// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! `analysis-surface-parity`: which surface, the command line or the C ABI, reaches each of
//! wz's analysis capabilities, held in both directions, with the reasons' citations and the
//! delivery scope against the two surfaces.
//!
//! The gate Layer C0 of `scripts/run-ci.sh` runs, as `scripts/wz-verify.sh
//! analysis_surface_parity`. It is the port of the script of the same name, whose output it gave
//! byte for byte; that script is deleted, and the rule is this file's. The reasons' backticked
//! tokens are claims the gate resolves, so a reason is data here.
//!
//! # The rule
//!
//! Which surface, the command line (`wz-analyze`) or the C ABI (`wz-capi-dissect`), reaches each of
//! wz's analysis capabilities is held in both directions. Every capability's declared flag is in
//! the command line's `USAGE` and its declared symbol is exported by the C ABI's source; every flag
//! and every `wz_dissect_*` symbol is named by some capability; every self-report section of
//! `USAGE` is declared; every requirement of the gated delivery tranche is reached by a live row or
//! declared unreached with its reason; and every backticked token of a reason resolves against the
//! tree.
//!
//! The script reads no argument: any argv runs the check, `--selftest` included.
//!
//! # Differences from the script
//! 1. The tracked population (`git ls-files`) is the corpus's: a work tree's untracked files
//!    git does not ignore are in it too, so such a file under `crates/` can resolve a claim the
//!    script would leave unresolved.
//! 2. A missing `crates/wz-analyze/src/lib.rs` or `crates/wz-capi-dissect/src/lib.rs` is a
//!    one-line refusal (exit 1) where the script dies with a traceback (exit 1).
//! 3. A source is read without the universal-newline translation `read_text` applies; a
//!    lone `\r` can only move a claim's needle across a line, which no token holds.

use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::sync::LazyLock;

use wz_corpus::py::{is_space, py_repr_str};
use wz_corpus::pyre::{self, Re};
use wz_corpus::{Corpus, Literals};

use crate::gate::{Context, Gate, Origin, Reads, Report};
use crate::text::fnmatch;

/// What a run reads, which a plan keys the run by (PORTING.md, "Wiring a ported gate", 5).
pub const READS: Reads = Reads {
    graph: false,
    paths: &[""],
    env: &[],
    outside: &[],
};

/// The command line's source: its `USAGE` constant is the surface.
pub const CLI: &str = "crates/wz-analyze/src/lib.rs";
/// The C ABI's source: its `extern "C"` functions are the surface.
pub const CAPI: &str = "crates/wz-capi-dissect/src/lib.rs";

/// A capability both surfaces reach: its flag, its symbol and the requirement numbers it feeds.
pub struct Both {
    pub name: &'static str,
    pub flag: &'static str,
    pub symbol: &'static str,
    pub scope: &'static [u32],
}

/// A capability one surface reaches: its handle (a flag or a symbol), the reason the other does
/// not, and the requirement numbers it feeds.
pub struct OneSided {
    pub name: &'static str,
    pub handle: &'static str,
    pub reason: &'static str,
    pub scope: &'static [u32],
}

/// A section of `USAGE` that reports what the build reads, with the symbol that answers the
/// same question (none when nothing does) and its reason.
pub struct SelfReport {
    pub heading: &'static str,
    pub symbol: Option<&'static str>,
    pub reason: &'static str,
    pub scope: &'static [u32],
}

/// Both surfaces reach these.
pub const BOTH: &[Both] = &[
    Both {
        name: "declaring a link type to be raw serial",
        flag: "--serial",
        symbol: "wz_dissect_live_open_with",
        scope: &[],
    },
    Both {
        name: "keyexpr plane",
        flag: "--throughput",
        symbol: "wz_dissect_pcap_census",
        scope: &[8, 16, 17],
    },
    Both {
        name: "query plane",
        flag: "--exchanges",
        symbol: "wz_dissect_pcap_census",
        scope: &[19],
    },
    Both {
        name: "node plane",
        flag: "--nodes",
        symbol: "wz_dissect_pcap_census",
        scope: &[12],
    },
    Both {
        name: "interest plane",
        flag: "--interests",
        symbol: "wz_dissect_pcap_census",
        scope: &[],
    },
    Both {
        name: "payload plane",
        flag: "--payloads",
        symbol: "wz_dissect_pcap_census",
        scope: &[15],
    },
    Both {
        name: "all planes at once",
        flag: "--census",
        symbol: "wz_dissect_pcap_census",
        scope: &[],
    },
    Both {
        name: "selector over the planes",
        flag: "--select",
        symbol: "wz_dissect_pcap_census_where",
        scope: &[11],
    },
    Both {
        name: "node names in a selector",
        flag: "--node-names",
        symbol: "wz_dissect_selector_bind",
        scope: &[],
    },
    Both {
        name: "flow listing",
        flag: "--flows",
        symbol: "wz_dissect_pcap_summary",
        scope: &[],
    },
    Both {
        name: "a machine-readable document",
        flag: "--json",
        symbol: "wz_dissect_pcap_census",
        scope: &[],
    },
    Both {
        name: "field spans over a capture",
        flag: "--fields",
        symbol: "wz_dissect_pcap_fields",
        scope: &[5, 8, 10],
    },
    Both {
        name: "message listing",
        flag: "--messages",
        symbol: "wz_dissect_pcap_fields",
        scope: &[9],
    },
    Both {
        name: "bound on messages listed",
        flag: "--max-messages",
        symbol: "wz_dissect_pcap_fields",
        scope: &[],
    },
    Both {
        name: "payload format decoding",
        flag: "--payload-format",
        symbol: "wz_dissect_pcap_fields_with_payloads",
        scope: &[15],
    },
    Both {
        name: "naming a decoded payload field",
        flag: "--payload-name",
        symbol: "wz_dissect_pcap_fields_with_payloads",
        scope: &[15],
    },
    Both {
        name: "describing a payload format",
        flag: "--payload-format",
        symbol: "wz_dissect_pcap_fields_with_payloads",
        scope: &[15],
    },
    Both {
        name: "loss and health counters",
        flag: "--health",
        symbol: "wz_dissect_pcap_summary",
        scope: &[6, 7, 18, 20],
    },
    Both {
        name: "reading under the live-tap bounds",
        flag: "--bounded",
        symbol: "wz_dissect_pcap_summary_bounded",
        scope: &[],
    },
    Both {
        name: "bounded read of the analysis planes",
        flag: "--bounded",
        symbol: "wz_dissect_pcap_census_bounded",
        scope: &[],
    },
    Both {
        name: "a narrowed census under a ceiling",
        flag: "--select",
        symbol: "wz_dissect_pcap_census_where_limited",
        scope: &[11],
    },
    Both {
        name: "the field layer under a ceiling",
        flag: "--fields",
        symbol: "wz_dissect_pcap_fields_limited",
        scope: &[5],
    },
    Both {
        name: "incremental read of a link",
        flag: "--interface",
        symbol: "wz_dissect_live_push",
        scope: &[],
    },
    Both {
        name: "a GROWING capture container fed into an open handle",
        flag: "--growing",
        symbol: "wz_dissect_live_follow",
        scope: &[],
    },
    Both {
        name: "TLS decryption from a key log",
        flag: "--keylog",
        symbol: "wz_dissect_pcap_session_table_keyed",
        scope: &[],
    },
    Both {
        name: "the transport summary of a decrypted capture",
        flag: "--keylog",
        symbol: "wz_dissect_pcap_summary_keyed",
        scope: &[],
    },
];

/// Reachable only from the command line, each with the reason it is not on the ABI.
pub const ONLY_CLI: &[OneSided] = &[
    OneSided {
        name: "declaring a UDP port to be QUIC",
        handle: "--quic",
        reason: concat!(
            "DELIBERATE for now: a declaration is a human judgement about a capture that ",
            "begins mid-connection, and the report says which flows were declared rather ",
            "than recognised. Since ABI 61 a declaration crosses as a field of the sized ",
            "options a live handle is opened under, and a port list would be one more field ",
            "there; no linking consumer has read a capture that needs it, so the command ",
            "line is the one surface that takes it.",
        ),
        scope: &[],
    },
    OneSided {
        name: "the short-header connection id length",
        handle: "--quic-cid-len",
        reason: "Rides the row above; it is meaningless without a QUIC declaration.",
        scope: &[],
    },
    OneSided {
        name: "OPENING a live tap",
        handle: "--interface",
        reason: concat!(
            "DELIBERATE, and this is the half of the old reason that survived R2102. Opening ",
            "an interface is a PRIVILEGE -- a raw socket, a capability, a device the ",
            "operator chose -- and moving it across an FFI boundary buys a caller nothing it ",
            "cannot do itself with the API its own platform gives it. What the ABI owes such ",
            "a caller is somewhere to put the packets, and since R2102 it has one: see ",
            "`incremental read of a link` in BOTH. The reason this row used to carry claimed ",
            "that door already existed, and it did not. Round 1999 (item 470), corrected by ",
            "item 524.",
        ),
        scope: &[],
    },
    OneSided {
        name: "a census plane as CSV rows",
        handle: "--csv",
        reason: concat!(
            "DELIBERATE, and the reason is what CSV IS. Every wz_dissect_* entry point hands ",
            "back a JSON document a caller parses; CSV is a rendering for a tool that reads ",
            "tables, and a C consumer holding the census document already has the rows -- it ",
            "would be asking this library to format for it. The EMIT is shared, not the ",
            "flag: `wz_capture::census_csv` reads the same typed tables `census_json` does, ",
            "so an ABI symbol is one call away if a consumer ever wants the bytes rather ",
            "than the fields. Round 2001 (item 473).",
        ),
        scope: &[22],
    },
    OneSided {
        name: "bounding a live read",
        handle: "--for",
        reason: concat!(
            "Rides the row above; a bound is meaningless without a tap to bound, and the ",
            "parser refuses it alone for that reason. A C consumer driving its own tap owns ",
            "its own stop rule.",
        ),
        scope: &[],
    },
];

/// Reachable only from the C ABI, each with the reason it is not on the command line.
pub const ONLY_CAPI: &[OneSided] = &[
    OneSided {
        name: "rows a selector picked",
        handle: "wz_dissect_pcap_fields_where_limited",
        reason: concat!(
            "DEBT, not a decision. Asking the command line for a field document and a ",
            "selector together is refused today, because a selector narrowed only the census ",
            "planes; that premise is what this door changed. Wiring the flag is a round of ",
            "its own, and this row is the standing note that the two surfaces disagree until ",
            "it happens.",
        ),
        scope: &[],
    },
    OneSided {
        name: "a bounded read",
        handle: "wz_dissect_pcap_summary_bounded",
        reason: concat!(
            "DELIBERATE. A cap is a statement about the CALLER's memory, and the command ",
            "line reads a file, which ends. `DissectionLimits::for_live_tap` exists for a ",
            "tap, not for a terminal.",
        ),
        scope: &[],
    },
    OneSided {
        name: "one message's field tree",
        handle: "wz_dissect_transport_message",
        reason: concat!(
            "The CLI walks messages it found itself (`--fields`); this takes bytes the ",
            "CALLER holds. Two different questions rather than one missing flag.",
        ),
        scope: &[5],
    },
    OneSided {
        name: "one message's field tree, read in the light of its session",
        handle: "wz_dissect_transport_message_in",
        reason: concat!(
            "DELIBERATE, on the row above's reasoning with one thing more. The command line ",
            "reads a capture whole and renders every row in the light of the session it ",
            "folded, so it never holds a message apart from its session. A linking consumer ",
            "does: it keeps a row's bytes and the flow's `context` object and wants the tree ",
            "again without re-reading the capture. Without the context a lowlatency ",
            "session's data reads as `Unknown`, which is why the context crosses with the ",
            "bytes; only the ABI has a caller holding both.",
        ),
        scope: &[],
    },
    OneSided {
        name: "diagnosing a selector without a capture",
        handle: "wz_dissect_selector_diagnose",
        reason: concat!(
            "DELIBERATE. It answers 'is this expression valid, and if not where' while it is ",
            "being TYPED. A command line finds that out by running.",
        ),
        scope: &[11],
    },
    OneSided {
        name: "the list of every field a selector can name",
        handle: "wz_dissect_selector_fields",
        reason: concat!(
            "DELIBERATE, on the row above's argument. The list exists for a UI that ",
            "COMPLETES a selector while it is typed and checks it before it is sent, so it ",
            "must not keep its own copy of a vocabulary the dissection widens. A person at ",
            "the command line types a selector and is told, at the word, the names nearest ",
            "the one that was refused; the same refusal and the same nearest names reach ",
            "`--select` through the one parser.",
        ),
        scope: &[11],
    },
    OneSided {
        name: "the selector a field document's node offers",
        handle: "wz_dissect_selector_term",
        reason: concat!(
            "DELIBERATE. It answers a person pointing at a node of a rendered tree and ",
            "asking to filter by it, add it, or exclude it: the gesture of a UI that shows ",
            "the field document. A person at the command line reads a tree as text and types ",
            "the selector, and the field list and the nearest names of a refusal reach ",
            "`--select` through the one parser.",
        ),
        scope: &[11],
    },
    OneSided {
        name: "diagnosing a declaration text without a capture",
        handle: "wz_dissect_declarations_diagnose",
        reason: concat!(
            "DELIBERATE, on exactly the argument the row above makes, arriving for the ",
            "second text a person types. The command line refuses a bad declaration at parse ",
            "time and names the flag, which is the same answer delivered by running; a UI ",
            "needs it before there is anything to run.",
        ),
        scope: &[15],
    },
    OneSided {
        name: "diagnosing one key expression without a capture",
        handle: "wz_dissect_keyexpr_diagnose",
        reason: concat!(
            "DELIBERATE, on the argument the two rows above make, arriving for the third ",
            "text a person types: a pattern is judged WHILE it is typed, and the verdict ",
            "names the chunk, the byte and the reason. The command line refuses a bad ",
            "pattern at parse time through the same validator (`FormatMap::declare` asks it) ",
            "and names the flag, which is the same answer delivered by running.",
        ),
        scope: &[15],
    },
    OneSided {
        name: "a transport message built from fields the caller sets",
        handle: "wz_dissect_transport_build",
        reason: concat!(
            "DELIBERATE. The door exists because a consumer that LINKS this library and has ",
            "to send a message it chose every field of (a conformance tool aimed at its own ",
            "nodes) must not keep a second, unpinned understanding of the layout: it is the ",
            "writing half of `wz_dissect_transport_message`, and the structural report says ",
            "where each field of what it wrote sits, derived from the bytes by the same ",
            "walker that reads them. The command line analyses captures and sends nothing, ",
            "and `wz-replay` mutates bytes a capture already holds; neither builds a message ",
            "from fields.",
        ),
        scope: &[],
    },
    OneSided {
        name: "the structural report of a transport message that already exists",
        handle: "wz_dissect_transport_layout",
        reason: concat!(
            "DELIBERATE. The door exists because a consumer that LINKS this library and ",
            "mutates a captured frame (a length, a sequence number, reserved bits) must know ",
            "what each field MEANS without rebuilding the frame from dissected values, which ",
            "would put a second decoder and encoder in its tree. It is the reading half of ",
            "the report `wz_dissect_transport_build` gives the bytes it built, in the same ",
            "rows and the same closed vocabularies. The command line analyses captures and ",
            "mutates nothing, and `wz-replay` mutates bytes without asking what a field is; ",
            "neither reports a message's fields by kind.",
        ),
        scope: &[],
    },
    OneSided {
        name: "the structural report with the protected frames a Frame's messages carry",
        handle: "wz_dissect_transport_layout_e2e",
        reason: concat!(
            "DELIBERATE, for the reason the report's own row gives, one layer down. A ",
            "consumer that LINKS this library and makes a protected frame's CRC or counter ",
            "wrong in a captured frame must find those fields inside the carried message's ",
            "payload, at a place that moves with the key and the encoding; computing it ",
            "would put a second reader of the network message and of the profile in its ",
            "tree. The command line mutates nothing, and reads a protected frame's header in ",
            "the field document's `e2e` block.",
        ),
        scope: &[],
    },
    OneSided {
        name: "the capture read as sessions, one row per zid pair",
        handle: "wz_dissect_pcap_session_table",
        reason: concat!(
            "DELIBERATE for now. The door exists because a consumer that LINKS this library ",
            "and draws a sessions list must not join the census to the field document and ",
            "decide for itself what a session with two links, a handshake that is not in the ",
            "capture, or an encrypted transport looks like: a second reading of that join is ",
            "a second opinion about what a session is. The command line prints the planes it ",
            "folds (`--nodes` gives the zids and the links, `--fields` the phase of each ",
            "flow) and its reader joins them with their own eyes, so a flag that printed the ",
            "table is a convenience and not a missing capability. The rows are built from ",
            "`wz_capture::session_table`, which is ungated, so a flag would add no code that ",
            "decides what a session is.",
        ),
        scope: &[],
    },
    OneSided {
        name: "the described transfers of a capture, one row each",
        handle: "wz_dissect_pcap_transfers",
        reason: concat!(
            "DELIBERATE for now. The door exists because a consumer that LINKS this library ",
            "and lists transfers must not fold the field document's messages into one for ",
            "itself. The command line prints those messages (`--fields` under a declaration ",
            "text says of each which transfer it is of), and the rows come from ",
            "`wz_capture::transfers_json`, so a flag would add no code that decides what ",
            "became of a transfer.",
        ),
        scope: &[],
    },
    OneSided {
        name: "the described transfers of an OPEN handle that moved AFTER a cursor",
        handle: "wz_dissect_live_transfers_since",
        reason: concat!(
            "DELIBERATE, for the reason the cursor row of the session table gives: the ",
            "command line holds no handle and prints a capture once, so there is no earlier ",
            "answer for a later one to be relative to.",
        ),
        scope: &[],
    },
    OneSided {
        name: "the session table of an OPEN handle",
        handle: "wz_dissect_live_session_table",
        reason: concat!(
            "DELIBERATE, for the reason the live census row gives and the container row ",
            "above it: the command line holds no handle, and the document is the one the ",
            "container door writes, over the handle's own dissection, so a consumer watching ",
            "a running link keeps one reader and one schema.",
        ),
        scope: &[],
    },
    OneSided {
        name: "the session table rows of an OPEN handle that moved AFTER a cursor",
        handle: "wz_dissect_live_session_table_since",
        reason: concat!(
            "DELIBERATE, for the reason the row above gives and the cursor rows of the field ",
            "document give: a consumer that LINKS this library redraws its sessions list at ",
            "every step and needs the rows that moved and the rows that went, from the same ",
            "writer. The command line prints a capture's table once, so there is no earlier ",
            "answer for a later one to be relative to.",
        ),
        scope: &[],
    },
    OneSided {
        name: "keys handed to an OPEN handle, opening what it kept and what follows",
        handle: "wz_dissect_live_add_keylog",
        reason: concat!(
            "DELIBERATE, for the reason the live census row gives. The command line takes ",
            "its key logs before it reads (`--keylog`), and a run has no later moment for ",
            "one to arrive in. A consumer that LINKS this library watches a link while a ",
            "person picks a key file, so the keys arrive after the flows began, and the ",
            "handle is what keeps the records they open.",
        ),
        scope: &[],
    },
    OneSided {
        name: "declarations written from a .proto schema",
        handle: "wz_dissect_declarations_from_proto",
        reason: concat!(
            "DELIBERATE for now. The door exists because a consumer that LINKS this library ",
            "and offers an 'add from file' must not read .proto itself: a second reader of ",
            "the language is a second opinion about which field is which. The command line ",
            "has the other half of the pair already -- `--payload-name` takes the lines this ",
            "door produces -- and its operator reads a schema with the tools that ship with ",
            "it, so a flag that took a .proto file is a convenience and not a missing ",
            "capability. It is the obvious next flag if an operator asks, and the reader ",
            "behind the door (`wz_capture::proto_schema`) is already ungated, so the flag ",
            "would add no code that reads the language.",
        ),
        scope: &[],
    },
    OneSided {
        name: "declarations written from a .proto schema for many keys at once",
        handle: "wz_dissect_declarations_from_proto_many",
        reason: concat!(
            "DELIBERATE for now, for the reason the one-key row above gives: the command ",
            "line takes the lines a schema comes to and does not read the schema. The door ",
            "exists because a consumer that LINKS this library and binds a message database ",
            "to hundreds of keys would otherwise compile one schema once a key and carry its ",
            "files in every answer. Both doors write their text through ",
            "`wz_capture::proto_schema`, so a flag over either would add no code that reads ",
            "the language.",
        ),
        scope: &[],
    },
    OneSided {
        name: "two key expressions related, without a capture",
        handle: "wz_dissect_keyexpr_relate",
        reason: concat!(
            "DELIBERATE. The door exists because a consumer that LINKS this library and ",
            "picks which declared mapping covers a key, or checks before sending that a key ",
            "is one a subscriber would receive, must not keep a second matcher beside the ",
            "router's: a second matcher disagrees exactly where `**` and `$*` are unusual. ",
            "It asks the engines the C drop-in's `z_keyexpr_includes` and ",
            "`z_keyexpr_intersects` ask. The command line analyses captures and relates no ",
            "two key expressions; a flag that did would be a convenience and not a missing ",
            "capability.",
        ),
        scope: &[],
    },
    OneSided {
        name: "a node's answer about its sessions, read by a process that links no session",
        handle: "wz_dissect_lifecycle_read",
        reason: concat!(
            "DELIBERATE. A consumer that asks a node's lifecycle verbs from one process and ",
            "receives the answers in an observer process that links this library and no ",
            "session library must read them with the reader the participant's library uses ",
            "(`wz_capi_c_lifecycle_read`), into the same struct, rather than keep a second ",
            "reader of the node's spelling. The command line reads captures and is handed no ",
            "control-pipe line, so there is nothing on it for this to be parity with.",
        ),
        scope: &[],
    },
    OneSided {
        name: "the declaration rule that covers a key",
        handle: "wz_dissect_declarations_match",
        reason: concat!(
            "DELIBERATE. The door exists because a consumer that LINKS this library and ",
            "holds a key and a declaration text must learn which mapping the decoder applies ",
            "from the decoder's own first-covering-rule judgement and not from a second ",
            "reading of the patterns. The command line reports the rule that won for each ",
            "row of a capture (`matched_rule`), so the same answer reaches an operator by ",
            "running; a flag that took a key and a declaration text and printed the rule is ",
            "a convenience.",
        ),
        scope: &[],
    },
    OneSided {
        name: "a root message of a .proto schema described field by field",
        handle: "wz_dissect_proto_describe",
        reason: concat!(
            "DELIBERATE. The door exists because a consumer that LINKS this library and ",
            "draws an input per field of a message must not read .proto itself: a second ",
            "reader of the language is a second opinion about which field is which and of ",
            "what type. It is the half between `wz_dissect_declarations_from_proto` (names ",
            "and paths) and `wz_dissect_proto_encode` (values to bytes), over the same ",
            "reader. The command line has no screen that asks a person for field values, and ",
            "its operator reads a schema with the tools that ship with it.",
        ),
        scope: &[],
    },
    OneSided {
        name: "a selector's verdict over the rows after a cursor, and the rows that moved",
        handle: "wz_dissect_live_selection_since",
        reason: concat!(
            "DELIBERATE. The door exists because a consumer that LINKS this library and ",
            "keeps a narrowed list current as rows arrive must not read the whole verdict ",
            "document at every step, and judging only the new rows itself would be a second ",
            "opinion about a verdict that can move after it is given. It is the half after ",
            "`wz_dissect_live_selection`, over the same verdict, with the handle remembering ",
            "what it said. The command line analyses a capture once, and a flag that kept a ",
            "cursor between runs has no handle to keep it in.",
        ),
        scope: &[],
    },
    OneSided {
        name: "a selector's verdict over an OPEN handle's rows, samples read by declarations",
        handle: "wz_dissect_live_selection_declaring",
        reason: concat!(
            "DELIBERATE, for the reason the `wz_dissect_live_selection` row gives: the ",
            "command line has no handle and no list to narrow between keystrokes. The ",
            "declaration text is the one the field doors already take, so the profile rules ",
            "that decide a selector's `e2e` terms reach the narrowed list as they reach the ",
            "field document.",
        ),
        scope: &[],
    },
    OneSided {
        name: "the same verdict after a cursor, remembered per selector and declaration text",
        handle: "wz_dissect_live_selection_since_declaring",
        reason: concat!(
            "DELIBERATE, for the reason the `wz_dissect_live_selection_since` row gives: a ",
            "cursor kept between calls needs a handle to keep it in. The handle keeps one ",
            "memory per selector and declaration text, so a judge under one profile never ",
            "revises a word another profile gave.",
        ),
        scope: &[],
    },
    OneSided {
        name: "the capture packets that carried the rows a selector picks",
        handle: "wz_dissect_live_selected_packets",
        reason: concat!(
            "DELIBERATE. The door exists because a consumer that LINKS this library writes ",
            "the picked messages into a file of its own format, and must not re-derive which ",
            "packets a stream message, a WebSocket message or a TLS unit was carried by: ",
            "that is a second reader of a stream layout the handle already holds. The ",
            "command line reads a capture once and prints rows; it writes no file of picked ",
            "packets, so it has no list to hand out. A flag that wrote a cut capture would ",
            "be a new capability of its own, decided apart from this door.",
        ),
        scope: &[],
    },
    OneSided {
        name: "every packet of one link type in a container, with its flags",
        handle: "wz_dissect_pcap_packets_of_link_type",
        reason: concat!(
            "DELIBERATE. The door exists because a consumer that LINKS this library writes ",
            "records of a link type it defined into a pcapng beside the captured traffic, ",
            "and must read them back without a second reader of the container numbering the ",
            "packets apart from every door here. The command line dissects zenoh and reports ",
            "the interfaces it could not read under `skips`; it has no use for records of a ",
            "format it does not know, so it has nothing to print from them.",
        ),
        scope: &[],
    },
    OneSided {
        name: "the custom options of the packets of one link type in a container",
        handle: "wz_dissect_pcap_custom_options_of_link_type",
        reason: concat!(
            "DELIBERATE. The door exists because a consumer that LINKS this library records ",
            "what it knows about a packet in a Custom Option of the packet's block, and must ",
            "read it back without a second reader of the container deciding where an option ",
            "ends. What the option means is its organization's, so the command line, which ",
            "dissects zenoh, has nothing to print from it.",
        ),
        scope: &[],
    },
    OneSided {
        name: "the local-use options of the packets of one link type in a container",
        handle: "wz_dissect_pcap_local_options_of_link_type",
        reason: concat!(
            "DELIBERATE. The door exists because a consumer that LINKS this library records ",
            "what it knows about a packet in an option whose code the format reserves for ",
            "local use, having no organization number, and must read it back without a ",
            "second reader of the container deciding where an option ends. What the option ",
            "means is its writer's, so the command line, which dissects zenoh, has nothing ",
            "to print from it.",
        ),
        scope: &[],
    },
    OneSided {
        name: "how many bytes of a followed container were consumed",
        handle: "wz_dissect_live_followed",
        reason: concat!(
            "DELIBERATE. The door exists because a consumer that LINKS this library and ",
            "feeds a container through `wz_dissect_live_follow` cannot tell a cut capture ",
            "from one still growing by the return code, and the figure is state the handle ",
            "alone holds. The command line reads a whole file once and reports a truncation ",
            "as an error with its offset, so it has no second call to ask the question in.",
        ),
        scope: &[],
    },
    OneSided {
        name: "how many selectors a handle keeps a continuing memory for",
        handle: "wz_dissect_live_set_selector_memories",
        reason: concat!(
            "DELIBERATE. The door exists because a consumer that LINKS this library and ",
            "alternates between selectors on one open handle would otherwise find the memory ",
            "of the census and of `selection_since` emptied by every change of selector. The ",
            "count is state the handle alone holds. The command line analyses a capture once ",
            "with one selector, so it has no second call and no selector to alternate with.",
        ),
        scope: &[],
    },
    OneSided {
        name: "a protected frame's header compared with the values a caller expects",
        handle: "wz_dissect_e2e_open_expecting",
        reason: concat!(
            "DELIBERATE. The door exists because a consumer that LINKS this library and ",
            "shows a protected frame's verdict must be able to say that the Data ID is not ",
            "the declared one, and comparing the opened header's `value` beside the document ",
            "is a second reader of the profile. It is the half after `wz_dissect_e2e_open`, ",
            "which judges the CRC, the length and the counter and holds the header against ",
            "no declaration. The command line judges captures through the rule a declaration ",
            "carries; a flag that took an expected value and printed the difference is a ",
            "convenience.",
        ),
        scope: &[],
    },
    OneSided {
        name: "every message the files of a .proto schema declare",
        handle: "wz_dissect_proto_messages",
        reason: concat!(
            "DELIBERATE. The door exists because a consumer that LINKS this library and lets ",
            "a person pick a message to fill in must show the names first, and reading the ",
            ".proto for them is a second reader of the language. It is the list in front of ",
            "`wz_dissect_proto_describe`, which needs a root, over the same reader. The ",
            "command line analyses captures and asks no person to pick a message; a flag ",
            "that printed the list would be a convenience over the tools that ship with the ",
            "schema.",
        ),
        scope: &[],
    },
    OneSided {
        name: "protobuf bytes written from field values under a .proto schema",
        handle: "wz_dissect_proto_encode",
        reason: concat!(
            "DELIBERATE for now. The door exists because a consumer that LINKS this library ",
            "and lets a person fill in a message must not write the wire format itself: a ",
            "second writer beside the one reader is a second opinion about what a sint32 or ",
            "a packed field looks like on the wire. The command line sends nothing (it ",
            "analyses captures), so a flag that built a message would have no use in the ",
            "analysis it runs, and the writer behind the door (`wz_capture::proto_encode`) ",
            "is ungated, so a flag would add no code that writes the format.",
        ),
        scope: &[],
    },
    OneSided {
        name: "a .proto schema read once, for many messages",
        handle: "wz_dissect_proto_schema_open",
        reason: concat!(
            "DELIBERATE, for the reason the `wz_dissect_proto_encode` row above gives: the ",
            "command line sends nothing, so it builds no message. ",
            "This door reads the schema once ",
            "for a program that builds many.",
        ),
        scope: &[],
    },
    OneSided {
        name: "the release of a read .proto schema",
        handle: "wz_dissect_proto_schema_close",
        reason: concat!("DELIBERATE: it releases what the row above hands out.",),
        scope: &[],
    },
    OneSided {
        name: "a protobuf message planned around bytes the caller lends",
        handle: "wz_dissect_proto_plan_make",
        reason: concat!(
            "DELIBERATE, for the reason the `wz_dissect_proto_encode` row above gives: the ",
            "command line sends nothing, so it builds no message. ",
            "This door judges the ",
            "values of one message and takes its large fields as pointers.",
        ),
        scope: &[],
    },
    OneSided {
        name: "the release of a planned protobuf message",
        handle: "wz_dissect_proto_plan_close",
        reason: concat!("DELIBERATE: it releases what the row above hands out.",),
        scope: &[],
    },
    OneSided {
        name: "a planned protobuf message written into the caller's buffer",
        handle: "wz_dissect_proto_plan_write",
        reason: concat!(
            "DELIBERATE, for the reason the `wz_dissect_proto_encode` row above gives: the ",
            "command line sends nothing, so it builds no message. ",
            "This door writes what the ",
            "plan rows above made.",
        ),
        scope: &[],
    },
    OneSided {
        name: "a protected frame built under a described profile",
        handle: "wz_dissect_e2e_wrap",
        reason: concat!(
            "DELIBERATE for now. The door exists because a consumer that LINKS this library ",
            "and produces frames behind an end-to-end protection header must not carry the ",
            "CRC arithmetic, the feeding order or the mask-then-split rule itself: a second ",
            "copy of them is a second opinion about what a valid frame is. The profile is ",
            "data the caller passes on every call, so nothing about any one protocol is ",
            "built in. The command line has no flag that builds a frame, and the mechanism ",
            "behind the door (`wz_capture::e2e_frame`) is ungated, so a flag would add no ",
            "code that computes a CRC.",
        ),
        scope: &[],
    },
    OneSided {
        name: "a protected frame opened under a described profile",
        handle: "wz_dissect_e2e_open",
        reason: concat!(
            "DELIBERATE for now, on the argument the row above makes for the reading half. A ",
            "command line that analysed a capture would reach this through the payload seam ",
            "(a profile registered once and chosen per key pattern), which is a later step; ",
            "until it exists the door is how a linking consumer reads one frame it holds.",
        ),
        scope: &[],
    },
    OneSided {
        name: "a protected frame opened with its body read by a .proto schema",
        handle: "wz_dissect_e2e_open_body",
        reason: concat!(
            "DELIBERATE for now, on the argument the two rows above make. The door exists ",
            "because a consumer that LINKS this library and holds the schema of a protected ",
            "body must not read the protobuf wire format itself: a second reader beside the ",
            "one writer is a second opinion about what a sint32 or a packed run is. The ",
            "command line has no flag that takes a .proto file, and the reader behind the ",
            "door (`wz_capture::proto_decode`) is ungated, so a flag would add no code that ",
            "reads the format.",
        ),
        scope: &[],
    },
    OneSided {
        name: "the ABI revision",
        handle: "wz_dissect_abi_version",
        reason: concat!(
            "Not an analysis capability -- it is how a consumer refuses a library whose ",
            "memory rules moved. A command line has no such question.",
        ),
        scope: &[],
    },
    OneSided {
        name: "releasing a returned string",
        handle: "wz_dissect_string_free",
        reason: "The memory contract. Not an analysis capability.",
        scope: &[],
    },
    OneSided {
        name: "asking the library where the record's fields are",
        handle: "wz_dissect_record_layout",
        reason: concat!(
            "Not an analysis capability -- it is the record's LAYOUT, and it exists because ",
            "the two pins that used to hold that layout (a Rust test and a C `offsetof` ",
            "block) are edited by the same commit that changes it, so two pins that move ",
            "together are one. A consumer asks the library instead. A command line reads ",
            "fields by NAME out of a document and has no offset to be wrong about, so there ",
            "is nothing here for it to have a counterpart of.",
        ),
        scope: &[],
    },
    OneSided {
        name: "a dissection that outlives the call",
        handle: "wz_dissect_live_open",
        reason: concat!(
            "DELIBERATE and structural. A command line holds its dissection in its own ",
            "process for as long as it runs, so it has no handle to be given and none to ",
            "give back. This is also the ONE exception to this ABI's memory rule, which is ",
            "why it is a symbol a consumer can see rather than a property it has to infer.",
        ),
        scope: &[],
    },
    OneSided {
        name: "decoded messages as BINARY records",
        handle: "wz_dissect_live_drain",
        reason: concat!(
            "DELIBERATE. The command line RENDERS -- its output is for a person reading a ",
            "terminal, and `--json` already covers the machine-readable form of the same ",
            "walk. A live consumer wants the eight scalars that say a message arrived, at ",
            "line rate, into a buffer it sized; a JSON round trip per message is work ",
            "proportional to the traffic for fields that never vary. Records into a CALLER's ",
            "buffer and not a callback is what keeps `no callbacks run` true (see item 237).",
        ),
        scope: &[],
    },
    OneSided {
        name: "what a live ceiling discarded before the CONSUMER took it",
        handle: "wz_dissect_live_lost",
        reason: concat!(
            "DELIBERATE, and a different figure from `--health`'s `dropped_by_limits`, which ",
            "both surfaces have. That one counts what the DISSECTION discarded; this counts ",
            "what was discarded before this consumer drained it, which is a number that can ",
            "only exist where there is a consumer draining incrementally. A terminal reading ",
            "a file has no such gap to fall into.",
        ),
        scope: &[],
    },
    OneSided {
        name: "releasing a live handle",
        handle: "wz_dissect_live_close",
        reason: concat!(
            "The other half of the memory contract, like `wz_dissect_string_free`. Not an ",
            "analysis capability.",
        ),
        scope: &[],
    },
    OneSided {
        name: "the bytes one decoded message was framed out of",
        handle: "wz_dissect_live_message_bytes",
        reason: concat!(
            "DELIBERATE. The terminal never needed a door for this and cannot want one: it ",
            "holds the dissection in its own process, so the bytes are already beside the ",
            "walk that produced them, and what it emits is a RENDERING for a person -- ",
            "`--messages` and `--fields`, or `--json` for a machine. A flag that printed a ",
            "message's raw bytes at a terminal would be a hex dump, which is a picture and ",
            "not a capability; the capability is the bytes CROSSING a boundary, and only one ",
            "of these two surfaces has a boundary to cross. This is the mirror image of ",
            "`--csv` two rows up, where the reasoning runs the other way.",
        ),
        scope: &[4, 5],
    },
    OneSided {
        name: "the buffer a completed fragment chain was joined in",
        handle: "wz_dissect_live_reassembled_bytes",
        reason: concat!(
            "DELIBERATE, on the row above's reasoning: the terminal holds the dissection in ",
            "its own process, and its `--fields` already renders the records walked out of a ",
            "joined chain. What this symbol adds is the buffer CROSSING the boundary so a ",
            "consumer can draw those spans on it, and only the ABI has a boundary to cross.",
        ),
        scope: &[],
    },
    OneSided {
        name: "the captured frame of one packet, by the number a field row names",
        handle: "wz_dissect_pcap_frame_bytes",
        reason: concat!(
            "DELIBERATE, on the two rows above's reasoning: the terminal holds the capture ",
            "file in its own process and its `--fields` already prints each row's ",
            "`first_byte`, so the packet is one it can open beside the walk; a flag that ",
            "printed a packet's raw bytes would be a hex dump, which is a picture and not a ",
            "capability. What this symbol adds is the frame CROSSING the boundary, in the ",
            "coordinate space `frame_offset` indexes, so a consumer can highlight the byte a ",
            "row names without decoding the capture framing itself, and only the ABI has a ",
            "boundary to cross.",
        ),
        scope: &[],
    },
    OneSided {
        name: "a FROZEN capture read into binary records",
        handle: "wz_dissect_pcap_replay",
        reason: concat!(
            "DELIBERATE, and it rides `decoded messages as BINARY records` above. The ",
            "command line already reads a capture file -- that is nearly every flag it has ",
            "-- so what is missing on its side is not the FILE, it is the record: a terminal ",
            "renders for a person, and `--json` is the machine-readable form of the same ",
            "walk. There is no flag that would hand a person 56-byte structs. What this ",
            "symbol changes is on the ABI side only, and it is a gap the CLI never had: a ",
            "linking consumer could reach the records solely by synthesising packets in its ",
            "own code, because the record door took packets and the capture doors returned ",
            "documents. A frozen capture is what a regression test holds still, and until ",
            "this door existed it could not drive the binary half at all.",
        ),
        scope: &[],
    },
    OneSided {
        name: "a FROZEN capture LENT to a handle rather than copied into it",
        handle: "wz_dissect_pcap_replay_lent",
        reason: concat!(
            "DELIBERATE. It answers exactly what `wz_dissect_pcap_replay` answers over the ",
            "same bytes; what it changes is what the handle HOLDS, which is a question only ",
            "a consumer that keeps a handle open beside its own copy of the capture can ask. ",
            "The command line reads a file once and exits, holding one copy of nothing ",
            "between calls, so it has no second copy to give up and no flag to add.",
        ),
        scope: &[],
    },
    OneSided {
        name: "a GROWING capture container LENT to an open handle",
        handle: "wz_dissect_live_follow_lent",
        reason: concat!(
            "DELIBERATE, and it rides the lent replay row above: the same answers as ",
            "`wz_dissect_live_follow` over the same bytes, with the handle keeping no copy ",
            "of the TCP payloads in the container. The growing-container half a PERSON would ",
            "want is `--growing`, filed in BOTH against `wz_dissect_live_follow`, and it is ",
            "not double-counted here.",
        ),
        scope: &[],
    },
    OneSided {
        name: "what an OPEN handle holds in memory, by structure",
        handle: "wz_dissect_live_memory",
        reason: concat!(
            "DELIBERATE. It reports the cost of a handle that stays open beside the program ",
            "that holds it, so that program can budget by it; the command line reads a file ",
            "once and exits, holding no handle between calls, so there is no standing figure ",
            "for it to report and no flag to add. The library's own memory gate reads the ",
            "same document, which is the check that the figure is the heap and not a belief.",
        ),
        scope: &[],
    },
    OneSided {
        name: "the analysis planes of an OPEN handle",
        handle: "wz_dissect_live_census",
        reason: concat!(
            "DELIBERATE, and structurally so. The command line has no handle to take: it ",
            "holds its dissection in its own process, reads a capture and prints the planes, ",
            "so `--census` is already the whole of what a terminal can be asked here. What ",
            "has no counterpart is the ARGUMENT -- a dissection a caller keeps between ",
            "windows -- for the same reason the `wz_dissect_live_open` row above gives. The ",
            "half a PERSON would still want is not this symbol but the growing-container ",
            "flag already filed as open debt against `wz_dissect_live_follow` above, and it ",
            "is not double-counted here.",
        ),
        scope: &[],
    },
    OneSided {
        name: "the field document of an OPEN handle, joined to its records",
        handle: "wz_dissect_live_fields_where",
        reason: concat!(
            "DELIBERATE, for the reason the live census row above gives. What this symbol ",
            "adds is a JOIN between two outputs of one handle -- rows and the 56-byte ",
            "records -- and the command line emits no records to join to: its listing and ",
            "its field document come out of the one dissection it already holds, so the two ",
            "cannot disagree about which row is which. The coordinates are an answer to a ",
            "question only a record consumer has.",
        ),
        scope: &[],
    },
    OneSided {
        name: "the selector's verdict over the rows of an OPEN handle",
        handle: "wz_dissect_live_selection",
        reason: concat!(
            "DELIBERATE, for the reason the row above gives and one more. It is the same ",
            "JOIN -- a row's coordinates against a drained record's -- with the part a ",
            "narrowing consumer does not need taken out: the command line has no records to ",
            "join to and no list to narrow between keystrokes, so its `--select` prints the ",
            "picked rows and is finished. What has no counterpart is the REPEATED question: ",
            "a consumer that re-asks on every chip toggle and would otherwise pay for every ",
            "row's tree each time.",
        ),
        scope: &[],
    },
    OneSided {
        name: "the rows of an OPEN handle's field document AFTER a cursor",
        handle: "wz_dissect_live_fields_since",
        reason: concat!(
            "DELIBERATE, for the reasons the two rows above give and one more. It is the ",
            "field document with the rows a caller already holds left out, and a terminal ",
            "run holds no such caller: `wz-analyze` reads a capture once and prints the ",
            "whole listing, so there is no earlier answer for a later one to be relative to. ",
            "The cursor is a sequence number the HANDLE issues, and the command line has no ",
            "handle whose issuing order could be asked about. What has no counterpart is the ",
            "REPEATED question -- a list that refreshes once per feed step and would ",
            "otherwise be handed, and would parse, every row it already has.",
        ),
        scope: &[],
    },
    OneSided {
        name: "a WINDOW of the rows of an OPEN handle's field document",
        handle: "wz_dissect_live_fields_since_window",
        reason: concat!(
            "DELIBERATE, for the reasons the row above gives. It is the same document with ",
            "one more integer in, a count of sequence numbers, so a consumer that links this ",
            "library can bound the document and the string that builds it to a window. The ",
            "command line writes the listing as a stream and prints it once, so there is no ",
            "document to bound and no cursor to continue from.",
        ),
        scope: &[],
    },
    OneSided {
        name: "the typed values of a few payload field paths for the records AFTER a cursor",
        handle: "wz_dissect_live_field_values_since",
        reason: concat!(
            "DELIBERATE, for the reasons the field document's cursor rows give. It is a ",
            "narrow reading of the payloads the field document decodes, for a consumer that ",
            "LINKS this library and redraws a plot of one field as a capture grows: the ",
            "cursor and the walk kept between calls are what it is for. The command line ",
            "prints each decoded field once, with its type (`--payload-format`), so the ",
            "values are already on its listing and there is no earlier answer for a later ",
            "one to be relative to.",
        ),
        scope: &[],
    },
    OneSided {
        name: "the offset a list shows times in, written onto a selector's clock times",
        handle: "wz_dissect_selector_bind_in_zone",
        reason: concat!(
            "DELIBERATE. A `time` literal with no offset is read in UTC by both surfaces, ",
            "through the one parser. The door is for a list whose zone is a setting the ",
            "reader chose and not text the reader typed; a person at the command line types ",
            "the offset into the literal (`12:04+09:00`), and `--select` reads it as every ",
            "door does.",
        ),
        scope: &[],
    },
    OneSided {
        name: "a zone rule's offsets, written onto a selector's dates and clock times",
        handle: "wz_dissect_selector_bind_in_tz",
        reason: concat!(
            "DELIBERATE. A `time` value with a POSIX TZ rule in brackets is read by both ",
            "surfaces, through the one parser. The door is for a list whose zone is a ",
            "setting the reader chose; a person at the command line types the rule or the ",
            "offset into the literal, and `--select` reads it as every door does.",
        ),
        scope: &[],
    },
    OneSided {
        name: "a WINDOW of the typed values of a few payload field paths after a cursor",
        handle: "wz_dissect_live_field_values_since_window",
        reason: concat!(
            "DELIBERATE, for the reasons the two rows above give. It is the values document ",
            "with one more integer in, a count of sequence numbers, so a consumer that links ",
            "this library can bound the document and the string that builds it to a window. ",
            "The command line prints each decoded field once on its listing, so there is no ",
            "document to bound and no cursor to continue from.",
        ),
        scope: &[],
    },
    OneSided {
        name: concat!(
            "the typed values after a cursor asked for by questions that each name a key, ",
            "with at most a given number of bytes of each",
        ),
        handle: "wz_dissect_live_field_values_asked",
        reason: concat!(
            "DELIBERATE, for the reasons the row above gives. A consumer that LINKS this ",
            "library and draws one line of a value of two megabytes, or one path of each of ",
            "several keys, asks for what it draws at every step. The command line narrows ",
            "its one listing with a selector and prints a value once.",
        ),
        scope: &[],
    },
    OneSided {
        name: concat!(
            "the rows AFTER a cursor without their field trees, as CBOR into a buffer the ",
            "caller owns",
        ),
        handle: "wz_dissect_live_row_facts_since",
        reason: concat!(
            "DELIBERATE, for the reasons the field document's cursor rows give. It is the ",
            "field document's rows in the shape a consumer that LINKS this library and lists ",
            "a live capture at line rate reads at every step: the trees left out, which it ",
            "asks for one picked message at a time, and binary, which it parses without a ",
            "text pass. The command line prints a capture once, with each message's fields ",
            "on its listing, so there is no step to keep up with and no earlier answer for a ",
            "later one to be relative to.",
        ),
        scope: &[],
    },
    OneSided {
        name: concat!(
            "the rows AFTER a cursor without their field trees, leaving out the flow heads ",
            "the caller holds",
        ),
        handle: "wz_dissect_live_row_facts_since_flagged",
        reason: concat!(
            "DELIBERATE, for the reasons the row above gives. A consumer that LINKS this ",
            "library and steps through a live capture of many flows holds every flow's head ",
            "from the step before, and most of them have not moved; the flag writes those as ",
            "their list id and their new rows. The command line prints a capture once and ",
            "holds no earlier head to leave one out against.",
        ),
        scope: &[],
    },
    OneSided {
        name: concat!(
            "the rows AFTER a cursor without their field trees, with at most a given number ",
            "of bytes of each payload value",
        ),
        handle: "wz_dissect_live_row_facts_limited",
        reason: concat!(
            "DELIBERATE, for the reasons the rows above give. A list that shows one line of ",
            "a payload does not need a value of two megabytes at every step, and the limit ",
            "says of each value it cuts how long it is whole. The command line prints a ",
            "capture once.",
        ),
        scope: &[],
    },
    OneSided {
        name: "the row-facts document a handle kept because the caller's buffer was short",
        handle: "wz_dissect_live_row_facts_take",
        reason: concat!(
            "DELIBERATE, for the reason `wz_dissect_live_message_bytes` gives: the ",
            "capability is the bytes CROSSING a boundary into a buffer the caller sized, and ",
            "the door that wrote them moves the handle's memory, so asking again is not how ",
            "a caller sizes. The command line holds its documents in its own process and has ",
            "no boundary for them to cross.",
        ),
        scope: &[],
    },
    OneSided {
        name: concat!(
            "a callback that a long call of an OPEN handle reports progress to and can be ",
            "stopped by",
        ),
        handle: "wz_dissect_live_set_progress",
        reason: concat!(
            "DELIBERATE. The door exists because a consumer that LINKS this library runs a ",
            "census or a field document for tens of seconds inside its own interface and ",
            "needs a way to draw progress and to stop. The command line is a process: its ",
            "progress is on the terminal and its stop is the signal, so it has no callback ",
            "to register and no handle to hold one.",
        ),
        scope: &[],
    },
    OneSided {
        name: "an OPEN handle whose ceilings on decoded messages the caller chooses",
        handle: "wz_dissect_live_open_bounded",
        reason: concat!(
            "DELIBERATE, for the same reason the `wz_dissect_live_open` row above gives. The ",
            "door exists because a consumer that LINKS this library keeps a list of a number ",
            "of rows the person set, and the handle must hold what the list holds: a ceiling ",
            "that is not the list's limit trims rows the list still shows or keeps rows it ",
            "has dropped. The numbers are state of an open handle chosen at the moment it ",
            "opens. The command line reads a capture once; its `--bounded` flag is the ",
            "live-tap preset, and a figure per axis has no list to follow.",
        ),
        scope: &[],
    },
    OneSided {
        name: "an OPEN handle going on into the next container of one capture",
        handle: "wz_dissect_live_follow_next",
        reason: concat!(
            "DELIBERATE, for the reason the row for a dissection that outlives the call ",
            "gives. The door exists for a linking consumer whose capture helper writes one ",
            "capture as several files and who must keep one dissection across them, so the ",
            "lost count, the session context and the packet numbers run on. The command line ",
            "holds its dissection in its own process and has no handle to carry from one ",
            "file to the next.",
        ),
        scope: &[],
    },
    OneSided {
        name: "an OPEN handle LENT the next container of one capture",
        handle: "wz_dissect_live_follow_next_lent",
        reason: concat!(
            "DELIBERATE, for the reason the row for a handle going on into the next ",
            "container gives, and the one for a container lent to a handle: a linking ",
            "consumer keeps the files mapped and the handle reads them in place. The command ",
            "line maps no file for a handle to keep reading.",
        ),
        scope: &[],
    },
    OneSided {
        name: "which containers an OPEN handle still reads",
        handle: "wz_dissect_live_oldest_container",
        reason: concat!(
            "DELIBERATE: the answer exists for a caller that lent a handle its containers ",
            "and must know when to release one. The command line lends no container and has ",
            "nothing to release.",
        ),
        scope: &[],
    },
    OneSided {
        name: "the instant before which an OPEN handle hands out no further record",
        handle: "wz_dissect_live_settled_ns",
        reason: concat!(
            "DELIBERATE: the answer exists for a caller that LINKS this library, drains ",
            "a feed that is still arriving and numbers what it drained in time order, ",
            "so it must know when no earlier record can still come. The command line ",
            "reads a capture to its end, where every record is out and the question ",
            "has one answer.",
        ),
        scope: &[],
    },
    OneSided {
        name: "an OPEN handle letting go of the containers its capture tool deleted",
        handle: "wz_dissect_live_release_containers",
        reason: concat!(
            "DELIBERATE, for the reason the row for a handle going on into the next ",
            "container gives: the door exists for a linking consumer that follows a capture ",
            "written as rotating files and keeps one dissection across them, so when the ",
            "tool deletes the oldest files the handle must let go of what it kept from them. ",
            "The command line reads files that stay and holds no handle across a rotation.",
        ),
        scope: &[],
    },
    OneSided {
        name: "what an OPEN handle still HOLDS, beside its ceilings",
        handle: "wz_dissect_live_retention",
        reason: concat!(
            "DELIBERATE, for the reason the rows above give and one more. The question is a ",
            "window that keeps moving -- how much of a feed that is still arriving has been ",
            "kept, and how far back it reaches -- and a terminal run has no such window: ",
            "`wz-analyze` reads a capture to its last packet and prints what it kept, so ",
            "what it HOLDS is the listing it just printed, and what its ceilings discarded ",
            "is already printed beside it by `--bounded`. The ceilings and the losses have a ",
            "counterpart there; the figure that changes between two looks does not, because ",
            "a run has one look.",
        ),
        scope: &[],
    },
    OneSided {
        name: "what an OPEN handle has LOST OR DOUBTED, beside the flows it is over",
        handle: "wz_dissect_live_health",
        reason: concat!(
            "DELIBERATE, for the reason the retention row above gives, and the counters ",
            "themselves HAVE a counterpart: `--health` prints exactly the object this symbol ",
            "renders, from the same emitter, for a capture that has ended. What has no ",
            "counterpart is reading them while the feed is still arriving, which needs a ",
            "handle a caller keeps between looks and a terminal run does not have. ",
            "`flows_seen` is the one figure the terminal does not print, and it is the ",
            "denominator of figures it does.",
        ),
        scope: &[],
    },
    OneSided {
        name: "declaring a live feed OVER",
        handle: "wz_dissect_live_end",
        reason: concat!(
            "DELIBERATE. A terminal run cannot NOT end its feed: every flag `wz-analyze` has ",
            "goes through `Dissection::from_capture`, which reads a file to its last packet ",
            "and spends the gap patience there, so there is no moment at which a person ",
            "could be offered this choice and none at which withholding it would mean ",
            "anything. The choice exists on this surface only because a tap has no last ",
            "packet -- see the door's own paragraph in ",
            "`crates/wz-capi-dissect/include/wz_dissect.h`.",
        ),
        scope: &[],
    },
];

/// Flags that are no capability.
pub const NOT_A_CAPABILITY: &[&str] = &["-h, --help"];

/// The delivery tranches and the requirement numbers each holds.
pub const DELIVERY_TRANCHES: &[(u32, &[u32])] = &[
    (1, &[1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11]),
    (
        2,
        &[12, 13, 14, 15, 16, 17, 18, 19, 20, 21, 22, 23, 24, 25, 26],
    ),
];

/// The tranches the scope axis gates.
pub const GATED_TRANCHES: &[u32] = &[1];

/// Requirement numbers no capability of either surface reaches, each with the reason.
pub const NO_REACH_PATH: &[(u32, &str)] = &[
    (
        1,
        concat!(
            "OUT OF SURFACE. No capability of either consumption surface feeds this number: ",
            "nothing in it is a dissection of captured bytes, so there is no flag for it to ",
            "be asked for by and no symbol for it to be linked through. The entry exists so ",
            "that the absence is a statement.",
        ),
    ),
    (
        2,
        concat!(
            "OUT OF SURFACE, and reached elsewhere in this tree rather than nowhere. What ",
            "feeds it is configuration EMISSION -- ",
            "`",
            crate::pylib::config_reader_source::zenoh_config_rs!(),
            "` -- which neither of these two ",
            "surfaces reads or writes; they take capture bytes and hand back documents. Its ",
            "own instrument is `scripts/lib/deepenable_audit.py`, and answering for it here ",
            "would put one fact under two labels. R2210 (item 564) made the clause after the ",
            "dash a DERIVATION rather than this sentence: ",
            "`tools/wz-verify/wz-verify/src/gates/analysis_surface_config_free.rs` finds this entry by the file it ",
            "names and goes red when either surface reaches configuration by dependency, by ",
            "a copied key, or by a door or flag that carries the word -- none of which the ",
            "contradiction check below can see, because it fires only when a capability ROW ",
            "names this number.",
        ),
    ),
    (
        3,
        concat!(
            "OUT OF SURFACE, on the same argument as the number above. What feeds it is the ",
            "deployment manifest and its checker (`deploy/*.yaml`, ",
            "`scripts/validate-deploy.sh`), which is not a dissection either.",
        ),
    ),
];

/// Headings of `USAGE` that structure the help and report nothing.
pub const STRUCTURAL_HEADINGS: &[&str] = &["USAGE:", "OPTIONS:"];

/// The sections of `USAGE` that report what the build reads.
pub const SELF_REPORT: &[SelfReport] = &[
    SelfReport {
        heading: "LINK TYPES READ:",
        symbol: Some("wz_dissect_readable_surfaces"),
        reason: concat!(
            "An unread capture reports `messages decoded: 0`, and so does a capture with no ",
            "zenoh traffic, so a consumer that cannot ask which link types this build ",
            "decodes cannot tell its operator to re-capture.",
        ),
        scope: &[26],
    },
    SelfReport {
        heading: "EXT BODIES READ:",
        symbol: Some("wz_dissect_readable_surfaces"),
        reason: concat!(
            "An extension body this build does not open is COUNTED and NAMED and rendered as ",
            "`value`, which reads exactly like a body that had no structure in it. Both ",
            "surfaces now answer which ones it opens, from the same dispatch-driven renderer.",
        ),
        scope: &[10],
    },
    SelfReport {
        heading: "PAYLOAD FIELD TYPES:",
        symbol: Some("wz_dissect_readable_surfaces"),
        reason: concat!(
            "A layout is written before there is a capture to run it against, so a consumer ",
            "that cannot ask which field types exist has to guess, and a guessed spelling is ",
            "refused at the moment it is least useful. The door reports it beside the link ",
            "types and the extension bodies because they are one question -- what can you ",
            "read? -- and the document's revision moved to 2 rather than the key being added ",
            "silently.",
        ),
        scope: &[15],
    },
];

static USAGE_RE: LazyLock<Re> =
    LazyLock::new(|| Re::new(r#"pub const USAGE: &str = "\\\n(.*?)\n";"#, pyre::S));
static FLAG_RE: LazyLock<Re> =
    LazyLock::new(|| Re::new(r"^ {4}(-[A-Za-z0-9-]+(?:, --[a-z0-9-]+)?)", pyre::M));
static SYMBOL_RE: LazyLock<Re> = LazyLock::new(|| {
    Re::new(
        r#"pub (?:unsafe )?extern "C" fn (wz_dissect_[a-z_0-9]+)"#,
        pyre::NONE,
    )
});
static HEADING_RE: LazyLock<Re> = LazyLock::new(|| Re::new(r"^([A-Z][A-Z /]*:)$", pyre::M));
static CLAIM_RE: LazyLock<Re> = LazyLock::new(|| Re::new(r"`([^`]+)`", pyre::NONE));

const NAME: &str = "analysis-surface-parity";

/// Why a run ended before its verdict: the lines on stderr and exit 1.
fn stop(lines: &[String]) -> Report {
    let mut report = Report {
        code: 1,
        ..Report::default()
    };
    for line in lines {
        report.err(line);
    }
    report
}

/// The text of `path`, or the refusal of a run that cannot read it.
fn source<'c>(corpus: &'c Corpus, path: &str) -> Result<&'c str, Report> {
    match corpus.text(path) {
        Ok(Some(text)) => Ok(text),
        Ok(None) => Err(Report::refused(format!(
            "{NAME}: FAIL -- {path} is not there to read"
        ))),
        Err(e) => Err(Report::refused(format!("{NAME}: FAIL -- {e}"))),
    }
}

/// The body of `USAGE` in the command line's source.
fn usage_block(src: &str) -> Option<&str> {
    USAGE_RE.search(src).map(|caps| caps.g(1))
}

/// Every option `USAGE` lists; none when it has no `USAGE`.
pub fn cli_flags(src: &str) -> Option<BTreeSet<String>> {
    usage_block(src).map(|block| FLAG_RE.findall(block).into_iter().collect())
}

/// Every `wz_dissect_*` function the ABI's source declares.
pub fn capi_symbols(src: &str) -> BTreeSet<String> {
    SYMBOL_RE.findall(src).into_iter().collect()
}

/// Every all-caps section heading `USAGE` carries.
pub fn cli_self_report_headings(src: &str) -> BTreeSet<String> {
    usage_block(src)
        .map(|block| HEADING_RE.findall(block).into_iter().collect())
        .unwrap_or_default()
}

/// One row of any table: its name, its command line handle, its ABI handle and its numbers.
type Row = (
    &'static str,
    Option<&'static str>,
    Option<&'static str>,
    &'static [u32],
);

/// `Some` of a handle Python's truthiness keeps.
fn handle(s: &'static str) -> Option<&'static str> {
    (!s.is_empty()).then_some(s)
}

/// Every row of the four capability tables, a self-report's heading as its command line handle.
fn rows() -> Vec<Row> {
    let mut out: Vec<Row> = Vec::new();
    for row in BOTH {
        out.push((row.name, handle(row.flag), handle(row.symbol), row.scope));
    }
    for row in ONLY_CLI {
        out.push((row.name, handle(row.handle), None, row.scope));
    }
    for row in ONLY_CAPI {
        out.push((row.name, None, handle(row.handle), row.scope));
    }
    for row in SELF_REPORT {
        out.push((
            row.heading,
            handle(row.heading),
            row.symbol.and_then(handle),
            row.scope,
        ));
    }
    out
}

/// How many rows name at least one requirement number.
fn annotated_rows() -> usize {
    rows().iter().filter(|row| !row.3.is_empty()).count()
}

/// A requirement number as the gate prints it.
fn req(number: u32) -> String {
    format!("REQ-{number:03}")
}

/// Per tranche: reached by a live handle, declared unreached, and the numbers neither.
type Accounting = BTreeMap<u32, (usize, usize, Vec<u32>)>;

fn tranche_accounting(reach: &BTreeMap<u32, Vec<String>>) -> Accounting {
    let declared_unreached: HashSet<u32> = NO_REACH_PATH.iter().map(|(n, _)| *n).collect();
    let mut out = Accounting::new();
    for (tranche, nums) in DELIVERY_TRANCHES {
        let (mut reached, mut declared) = (0, 0);
        let mut unaccounted = Vec::new();
        let mut sorted = nums.to_vec();
        sorted.sort_unstable();
        for number in sorted {
            if reach.get(&number).is_some_and(|paths| !paths.is_empty()) {
                reached += 1;
            } else if declared_unreached.contains(&number) {
                declared += 1;
            } else {
                unaccounted.push(number);
            }
        }
        out.insert(*tranche, (reached, declared, unaccounted));
    }
    out
}

fn joined(numbers: &[u32]) -> String {
    numbers
        .iter()
        .map(|n| req(*n))
        .collect::<Vec<_>>()
        .join(", ")
}

/// The delivery scope against the surfaces: the findings and every tranche's accounting.
fn scope_axis(
    flags: &BTreeSet<String>,
    symbols: &BTreeSet<String>,
    headings: &BTreeSet<String>,
) -> (Vec<String>, Accounting) {
    let mut findings = Vec::new();
    let mut tranches: Vec<&(u32, &[u32])> = DELIVERY_TRANCHES.iter().collect();
    tranches.sort_by_key(|(tranche, _)| *tranche);
    let mut numbering: Vec<u32> = Vec::new();
    for (tranche, nums) in tranches {
        if nums.is_empty() {
            findings.push(format!(
                "delivery tranche {tranche} is declared with no requirement in it, so whatever \
                 it was meant to hold is now unmeasured"
            ));
        }
        numbering.extend_from_slice(nums);
    }
    let space: BTreeSet<u32> = numbering.iter().copied().collect();
    let duplicated: Vec<u32> = space
        .iter()
        .copied()
        .filter(|n| numbering.iter().filter(|m| *m == n).count() > 1)
        .collect();
    if !duplicated.is_empty() {
        findings.push(format!(
            "requirement(s) {} are in more than one delivery tranche, so which tranche is \
             gated depends on reading order",
            joined(&duplicated)
        ));
    }
    match space.iter().max() {
        None => findings.push(
            "no requirement number is declared at all, so this axis would be green over an \
             empty set -- which is indistinguishable from every requirement being reached"
                .to_string(),
        ),
        Some(&most) => {
            let hole: Vec<u32> = (1..=most).filter(|n| !space.contains(n)).collect();
            if !hole.is_empty() {
                findings.push(format!(
                    "the delivery numbering has a hole at {}. The scope is contiguous, so a \
                     missing number is a requirement that was dropped from this table rather \
                     than from the delivery -- a scope cannot be shrunk by deleting a line",
                    joined(&hole)
                ));
            }
        }
    }

    let mut reach: BTreeMap<u32, Vec<String>> = BTreeMap::new();
    for (name, cli_handle, capi_handle, scope) in rows() {
        for &number in scope {
            if !space.contains(&number) {
                findings.push(format!(
                    "row `{name}` names {} and no delivery tranche declares that number -- \
                     either the scope moved or this is a typo, and both are answered here",
                    req(number)
                ));
                continue;
            }
            if let Some(flag) = cli_handle {
                if flags.contains(flag) || headings.contains(flag) {
                    reach
                        .entry(number)
                        .or_default()
                        .push(format!("CLI `{flag}` ({name})"));
                }
            }
            if let Some(symbol) = capi_handle {
                if symbols.contains(symbol) {
                    reach
                        .entry(number)
                        .or_default()
                        .push(format!("ABI `{symbol}` ({name})"));
                }
            }
        }
    }

    if annotated_rows() == 0 {
        findings.push(
            "not one row names a requirement number, so every requirement below would be \
             reported unreached for a reason that is about this file rather than about the \
             surfaces"
                .to_string(),
        );
    }

    let declared: BTreeSet<u32> = NO_REACH_PATH.iter().map(|(n, _)| *n).collect();
    for number in declared.intersection(&space) {
        let paths: BTreeSet<&String> = reach.get(number).into_iter().flatten().collect();
        if !paths.is_empty() {
            let paths: Vec<&str> = paths.into_iter().map(String::as_str).collect();
            findings.push(format!(
                "{} is declared to have no reach path and it HAS one: {}. The declaration has \
                 outlived the fact under it -- drop the entry from NO_REACH_PATH",
                req(*number),
                paths.join("; ")
            ));
        }
    }
    for number in declared.difference(&space) {
        findings.push(format!(
            "NO_REACH_PATH declares {}, which no delivery tranche holds. A declaration about a \
             number outside the scope entirely is prose wearing a table's clothes",
            req(*number)
        ));
    }

    let accounting = tranche_accounting(&reach);

    if GATED_TRANCHES.is_empty() {
        findings.push(
            "no delivery tranche is gated at all, so this axis would pass over an empty \
             population -- which is the state item 533 was filed to make impossible"
                .to_string(),
        );
    }
    let gated: BTreeSet<u32> = GATED_TRANCHES.iter().copied().collect();
    for tranche in gated {
        let Some(nums) = DELIVERY_TRANCHES
            .iter()
            .find(|(t, _)| *t == tranche)
            .map(|(_, nums)| nums)
        else {
            findings.push(format!(
                "delivery tranche {tranche} is named as gated and no such tranche is declared"
            ));
            continue;
        };
        if nums.is_empty() {
            findings.push(format!(
                "delivery tranche {tranche} is gated and holds no requirement, so the axis would \
                 pass over an empty population"
            ));
        }
        for number in &accounting[&tranche].2 {
            findings.push(format!(
                "{} is in gated delivery tranche {tranche} and no row names it with a live \
                 handle, nor does NO_REACH_PATH say why none does. Name it on the row of the \
                 capability that feeds it, or declare it -- a requirement nobody wrote down \
                 reads exactly like one that is delivered",
                req(*number)
            ));
        }
    }
    (findings, accounting)
}

/// A table's rows: per row (a key, or an index), the strings of the row.
type Rows = Vec<(String, Vec<&'static str>)>;

/// Every table that carries strings, in the order the script's `sorted(dir(module))` visits
/// them: its name and its rows.
fn tables() -> Vec<(&'static str, Rows)> {
    let one_sided = |table: &[OneSided]| -> Rows {
        table
            .iter()
            .map(|row| (row.name.to_string(), vec![row.handle, row.reason]))
            .collect()
    };
    vec![
        (
            "BOTH",
            BOTH.iter()
                .map(|row| (row.name.to_string(), vec![row.flag, row.symbol]))
                .collect(),
        ),
        (
            "NOT_A_CAPABILITY",
            NOT_A_CAPABILITY
                .iter()
                .enumerate()
                .map(|(i, s)| (i.to_string(), vec![*s]))
                .collect(),
        ),
        (
            "NO_REACH_PATH",
            NO_REACH_PATH
                .iter()
                .map(|(n, reason)| (n.to_string(), vec![*reason]))
                .collect(),
        ),
        ("ONLY_CAPI", one_sided(ONLY_CAPI)),
        ("ONLY_CLI", one_sided(ONLY_CLI)),
        (
            "SELF_REPORT",
            SELF_REPORT
                .iter()
                .map(|row| {
                    let mut strings: Vec<&'static str> = row.symbol.into_iter().collect();
                    strings.push(row.reason);
                    (row.heading.to_string(), strings)
                })
                .collect(),
        ),
        (
            "STRUCTURAL_HEADINGS",
            STRUCTURAL_HEADINGS
                .iter()
                .enumerate()
                .map(|(i, s)| (i.to_string(), vec![*s]))
                .collect(),
        ),
    ]
}

/// `(table, row, token)` for every backticked token of every table's strings.
pub fn reason_claims() -> Vec<(&'static str, String, String)> {
    let mut out = Vec::new();
    for (table, rows) in tables() {
        for (row, strings) in rows {
            for text in strings {
                for token in CLAIM_RE.findall(text) {
                    out.push((table, row.clone(), token));
                }
            }
        }
    }
    out
}

/// What the claims resolve against: the tracked paths, their top-level directories and each
/// source under `crates/` as (code, whole file).
struct Surfaces<'c> {
    paths: Vec<&'c str>,
    top_levels: HashSet<&'c str>,
    blobs: Vec<(String, String)>,
}

fn surfaces(corpus: &Corpus) -> Surfaces<'_> {
    let paths: Vec<&str> = corpus.entries().keys().map(String::as_str).collect();
    let top_levels = paths
        .iter()
        .filter_map(|p| p.split_once('/').map(|(top, _)| top))
        .collect();
    let sources: Vec<&wz_corpus::SourceFile> = corpus
        .files()
        .iter()
        .filter(|f| f.path().starts_with("crates/"))
        .filter(|f| {
            let ext = f.path().rsplit('.').next().unwrap_or("");
            matches!(ext, "rs" | "c" | "h")
        })
        .collect();
    let blobs = corpus
        .par_map(&sources, |file| {
            let bytes = file.bytes().ok()?;
            std::str::from_utf8(bytes).ok()?;
            let whole = file.text().ok()?;
            let code = file.stripped(Literals::Keep).ok()?;
            Some((code.to_string(), whole.to_string()))
        })
        .into_iter()
        .flatten()
        .collect();
    Surfaces {
        paths,
        top_levels,
        blobs,
    }
}

impl Surfaces<'_> {
    fn is_repo_path(&self, token: &str) -> bool {
        if !token.contains('/') || token.chars().any(is_space) {
            return false;
        }
        let top = token.split('/').next().unwrap_or("");
        self.top_levels.contains(top)
    }

    fn path_claim_holds(&self, token: &str) -> bool {
        if self.paths.contains(&token) {
            return true;
        }
        if !token.contains(['*', '?', '[']) {
            return false;
        }
        self.paths.iter().any(|path| fnmatch(token, path))
    }

    /// Where `token` still exists, or none when it resolves nowhere.
    fn resolve_claim(
        &self,
        token: &str,
        flags: &BTreeSet<String>,
        symbols: &BTreeSet<String>,
    ) -> Option<&'static str> {
        if token.starts_with('-') {
            return flags
                .iter()
                .any(|flag| flag.contains(token))
                .then_some("USAGE");
        }
        if token.starts_with("wz_dissect_") {
            return symbols.contains(token).then_some("ABI exports");
        }
        if self.is_repo_path(token) {
            return self.path_claim_holds(token).then_some("tracked files");
        }
        let row_key = BOTH.iter().any(|row| row.name == token)
            || ONLY_CLI.iter().any(|row| row.name == token)
            || ONLY_CAPI.iter().any(|row| row.name == token);
        if row_key {
            return Some("this table");
        }
        let phrase = token.contains(' ');
        let needle = token.rsplit("::").next().unwrap_or(token);
        self.blobs
            .iter()
            .any(|(code, whole)| (if phrase { whole } else { code }).contains(needle))
            .then_some("a source file")
    }
}

fn analyse(corpus: &Corpus) -> Report {
    let cli = match source(corpus, CLI) {
        Ok(text) => text,
        Err(report) => return report,
    };
    let Some(flags) = cli_flags(cli) else {
        return stop(&[format!(
            "{NAME}: FAIL -- wz-analyze's USAGE constant was not found. A surface read from \
             nothing is not a surface."
        )]);
    };
    let symbols = match source(corpus, CAPI) {
        Ok(text) => capi_symbols(text),
        Err(report) => return report,
    };
    if flags.is_empty() || symbols.is_empty() {
        return stop(&[format!(
            "{NAME}: FAIL -- read {} flag(s) and {} symbol(s). An empty population is \
             indistinguishable from total compliance, so it cannot pass.",
            flags.len(),
            symbols.len()
        )]);
    }

    let mut named_flags: BTreeSet<&str> = BOTH.iter().filter_map(|row| handle(row.flag)).collect();
    named_flags.extend(NOT_A_CAPABILITY.iter().copied());
    named_flags.extend(ONLY_CLI.iter().map(|row| row.handle));
    let mut named_symbols: BTreeSet<&str> =
        BOTH.iter().filter_map(|row| handle(row.symbol)).collect();
    named_symbols.extend(ONLY_CAPI.iter().map(|row| row.handle));
    named_symbols.extend(
        SELF_REPORT
            .iter()
            .filter_map(|row| row.symbol.and_then(handle)),
    );

    let mut findings: Vec<String> = Vec::new();
    for flag in named_flags.iter().filter(|f| !flags.contains(**f)) {
        findings.push(format!(
            "the table names CLI flag `{flag}` and wz-analyze's USAGE does not have it -- the \
             row is stale"
        ));
    }
    for symbol in named_symbols.iter().filter(|s| !symbols.contains(**s)) {
        findings.push(format!(
            "the table names C symbol `{symbol}` and wz-capi-dissect does not export it -- the \
             row is stale"
        ));
    }
    for flag in flags.iter().filter(|f| !named_flags.contains(f.as_str())) {
        findings.push(format!(
            "wz-analyze has `{flag}` and this table does not name it. Add it to BOTH, to \
             ONLY_CLI with the reason the ABI cannot reach it, or to NOT_A_CAPABILITY -- the \
             question 'and the other surface?' is what this gate exists to force somebody to \
             answer"
        ));
    }
    for symbol in symbols
        .iter()
        .filter(|s| !named_symbols.contains(s.as_str()))
    {
        findings.push(format!(
            "wz-capi-dissect exports `{symbol}` and this table does not name it. Add it to \
             BOTH or to ONLY_CAPI with its reason"
        ));
    }

    let headings = cli_self_report_headings(cli);
    if headings.is_empty() {
        findings.push(
            "no section heading was read out of USAGE at all, so this axis would be green over \
             an empty set"
                .to_string(),
        );
    }
    let declared: BTreeSet<&str> = SELF_REPORT.iter().map(|row| row.heading).collect();
    for heading in declared.iter().filter(|h| !headings.contains(**h)) {
        findings.push(format!(
            "this table declares the self-report section `{heading}` and wz-analyze's USAGE no \
             longer has it -- the row is stale"
        ));
    }
    for heading in headings
        .iter()
        .filter(|h| !declared.contains(h.as_str()) && !STRUCTURAL_HEADINGS.contains(&h.as_str()))
    {
        findings.push(format!(
            "wz-analyze's USAGE carries the self-report section `{heading}` and this table does \
             not name it. Add it to SELF_REPORT with the ABI symbol that answers the same \
             question, or with the reason there is none -- a section is a capability a consumer \
             reads, and until this axis existed neither of the two here was ever asked about"
        ));
    }
    for symbol in SELF_REPORT
        .iter()
        .filter_map(|row| row.symbol.and_then(handle))
    {
        if !symbols.contains(symbol) {
            findings.push(format!(
                "SELF_REPORT names C symbol `{symbol}` and wz-capi-dissect does not export it \
                 -- the row is stale"
            ));
        }
    }

    let (scope_findings, accounting) = scope_axis(&flags, &symbols, &headings);
    findings.extend(scope_findings);

    if !findings.is_empty() {
        let mut lines = vec![format!("{NAME}: FAIL")];
        lines.extend(findings.iter().map(|f| format!("  - {f}")));
        lines.push(String::new());
        lines.push("  Edit analysis_surface_parity.rs in the same commit as the change.".into());
        return stop(&lines);
    }

    let mut tagged_reasons: Vec<&str> = ONLY_CLI
        .iter()
        .chain(ONLY_CAPI)
        .map(|row| row.reason)
        .collect();
    tagged_reasons.extend(SELF_REPORT.iter().map(|row| row.reason));
    tagged_reasons.extend(NO_REACH_PATH.iter().map(|(_, reason)| *reason));
    let mis_tagged: Vec<&str> = tagged_reasons
        .iter()
        .copied()
        .filter(|reason| reason.contains("OPEN DEBT") && !reason.starts_with("OPEN DEBT"))
        .collect();
    if !mis_tagged.is_empty() {
        let mut lines = vec![format!("{NAME}: FAIL")];
        for reason in mis_tagged {
            let head: String = reason.chars().take(80).collect();
            lines.push(format!(
                "  - a reason calls an item an OPEN DEBT without leading with the tag, so it \
                 counts as nothing: {head}..."
            ));
        }
        return stop(&lines);
    }

    let claims = reason_claims();
    if claims.is_empty() {
        return stop(&[format!(
            "{NAME}: FAIL -- no reason names anything at all. The population is derived from \
             the table's own backticks; zero of them means this axis is checking nothing and \
             reporting green."
        )]);
    }
    let surfaces = surfaces(corpus);
    if surfaces.blobs.is_empty() {
        return stop(&[format!(
            "{NAME}: FAIL -- no tracked source was read, so every claim below would resolve \
             nowhere for the wrong reason."
        )]);
    }
    let unresolved: Vec<&(&str, String, String)> = claims
        .iter()
        .filter(|(_, _, token)| surfaces.resolve_claim(token, &flags, &symbols).is_none())
        .collect();
    if !unresolved.is_empty() {
        let mut lines = vec![format!("{NAME}: FAIL")];
        for (table, row, token) in unresolved {
            lines.push(format!(
                "  - {table}[{}] gives a reason naming `{token}`, and nothing on that surface \
                 has that name any more. Either the reason is describing code that moved, or it \
                 is asserting something unfalsifiable -- if it is prose, drop the backticks.",
                py_repr_str(row)
            ));
        }
        return stop(&lines);
    }

    let open_debt = tagged_reasons
        .iter()
        .filter(|reason| reason.starts_with("OPEN DEBT"))
        .count();
    let mut report = Report::default();
    report.out(format!(
        "  {NAME}: {} capability(ies) on both surfaces, {} CLI-only, {} ABI-only, {} \
         self-report section(s), {open_debt} of those an OPEN DEBT; {} flag(s), {} symbol(s) \
         and {} section(s) accounted for",
        BOTH.len(),
        ONLY_CLI.len(),
        ONLY_CAPI.len(),
        SELF_REPORT.len(),
        flags.len(),
        symbols.len(),
        headings.len()
    ));
    let reasons: HashSet<(&str, &str)> = claims
        .iter()
        .map(|(table, row, _)| (*table, row.as_str()))
        .collect();
    let table_count: HashSet<&str> = claims.iter().map(|(table, _, _)| *table).collect();
    report.out(format!(
        "  analysis-surface-reasons: {} claim(s) named by {} reason(s) across {} table(s) still \
         resolve to a flag, a symbol, a tracked path, a row or a source file",
        claims.len(),
        reasons.len(),
        table_count.len()
    ));
    let mut tranches: Vec<&(u32, &[u32])> = DELIVERY_TRANCHES.iter().collect();
    tranches.sort_by_key(|(tranche, _)| *tranche);
    for (tranche, nums) in tranches {
        let (reached, declared, unaccounted) = &accounting[tranche];
        let total = nums.len();
        if GATED_TRANCHES.contains(tranche) {
            report.out(format!(
                "  analysis-surface-scope: delivery tranche {tranche} GATED -- {total} \
                 requirement(s), {reached} reached by a named path on at least one surface, \
                 {declared} declared unreached"
            ));
        } else {
            report.out(format!(
                "  analysis-surface-scope: delivery tranche {tranche} NOT gated -- {total} \
                 requirement(s), {reached} already reached, {} not yet written down ({}). It \
                 becomes gateable when that count is zero and it is added to GATED_TRANCHES",
                unaccounted.len(),
                joined(unaccounted)
            ));
        }
    }
    report.out(format!(
        "  analysis-surface-scope: {} row(s) carry a requirement number; {} of {} tranche(s) \
         gated",
        annotated_rows(),
        GATED_TRANCHES.len(),
        DELIVERY_TRANCHES.len()
    ));
    report
}

/// The gate.
pub struct AnalysisSurfaceParity;

/// The gate, as the registry finds it.
pub const GATE: &dyn Gate = &AnalysisSurfaceParity;

impl Gate for AnalysisSurfaceParity {
    fn origin(&self) -> Origin {
        Origin::Retired("wz-verify analysis_surface_parity")
    }

    fn wired(&self) -> bool {
        true
    }

    fn reads(&self) -> Option<Reads> {
        Some(READS)
    }

    fn check_args(&self) -> &'static [&'static str] {
        &[]
    }

    fn check(&self, cx: &Context) -> Report {
        match cx.corpus() {
            Ok(corpus) => analyse(corpus),
            Err(e) => Report::refused(format!("{NAME}: FAIL -- {e}")),
        }
    }

    /// The script has no selftest: `--selftest` is an argument it does not read.
    fn selftest(&self, cx: &Context) -> Report {
        self.check(cx)
    }

    fn main(&self, cx: &Context, _argv: &[String]) -> Report {
        self.check(cx)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_gate_is_wired_so_parity_has_no_script_to_compare() {
        assert!(super::GATE.wired());
        assert_eq!(super::GATE.name(), "analysis_surface_parity");
    }

    const CLI_SRC: &str = "pub const USAGE: &str = \"\\\nUSAGE:\n    wz-analyze [OPTIONS] <FILE>\n\nOPTIONS:\n    -h, --help\n    --json      print JSON\n      --not-a-flag\n\nLINK TYPES READ:\n  ethernet\n\";\n";

    fn strings(items: &[&str]) -> BTreeSet<String> {
        items.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn analysis_surface_parity_reads_the_flags_and_headings_of_usage() {
        assert_eq!(cli_flags(CLI_SRC), Some(strings(&["-h, --help", "--json"])));
        assert_eq!(
            cli_self_report_headings(CLI_SRC),
            strings(&["USAGE:", "OPTIONS:", "LINK TYPES READ:"])
        );
        assert_eq!(cli_flags("pub const OTHER: &str = \"\";\n"), None);
        assert!(cli_self_report_headings("").is_empty());
    }

    #[test]
    fn analysis_surface_parity_reads_the_exported_symbols() {
        let src = "pub extern \"C\" fn wz_dissect_a() {}\npub unsafe extern \"C\" fn wz_dissect_b_2() {}\nfn wz_dissect_c() {}\n";
        assert_eq!(
            capi_symbols(src),
            strings(&["wz_dissect_a", "wz_dissect_b_2"])
        );
    }

    #[test]
    fn analysis_surface_parity_scope_is_green_when_every_handle_is_live() {
        let flags: BTreeSet<String> = BOTH
            .iter()
            .map(|row| row.flag)
            .chain(ONLY_CLI.iter().map(|row| row.handle))
            .map(str::to_string)
            .collect();
        let symbols: BTreeSet<String> = BOTH
            .iter()
            .map(|row| row.symbol)
            .chain(ONLY_CAPI.iter().map(|row| row.handle))
            .map(str::to_string)
            .collect();
        let headings: BTreeSet<String> =
            SELF_REPORT.iter().map(|r| r.heading.to_string()).collect();
        let (findings, accounting) = scope_axis(&flags, &symbols, &headings);
        assert_eq!(findings, Vec::<String>::new());
        let (reached, declared, unaccounted) = &accounting[&1];
        assert_eq!((reached + declared, unaccounted.len()), (11, 0));
    }

    #[test]
    fn analysis_surface_parity_scope_refuses_a_gated_number_no_live_handle_reaches() {
        let none = BTreeSet::new();
        let (findings, accounting) = scope_axis(&none, &none, &none);
        assert!(findings
            .iter()
            .any(|f| f.starts_with("REQ-004 is in gated delivery tranche 1 and no row names it")));
        assert_eq!(accounting[&1].1, NO_REACH_PATH.len());
        assert!(!findings.iter().any(|f| f.starts_with("REQ-001 ")));
    }

    #[test]
    fn analysis_surface_parity_tables_name_each_row_once_and_tag_debt_first() {
        let mut names = HashSet::new();
        for row in rows() {
            assert!(names.insert(row.0), "{} is a row twice", row.0);
        }
        let reasons = ONLY_CLI
            .iter()
            .chain(ONLY_CAPI)
            .map(|row| row.reason)
            .chain(SELF_REPORT.iter().map(|row| row.reason))
            .chain(NO_REACH_PATH.iter().map(|(_, reason)| *reason));
        for reason in reasons {
            assert!(!reason.contains("OPEN DEBT") || reason.starts_with("OPEN DEBT"));
        }
        assert!(annotated_rows() > 0);
    }

    #[test]
    fn analysis_surface_parity_claims_are_the_backticked_tokens_of_every_table() {
        let claims = reason_claims();
        assert!(claims.contains(&(
            "NO_REACH_PATH",
            "2".to_string(),
            crate::pylib::config_reader_source::ZENOH_CONFIG_RS.to_string()
        )));
        assert!(claims.iter().all(|(table, _, _)| [
            "NO_REACH_PATH",
            "ONLY_CAPI",
            "ONLY_CLI",
            "SELF_REPORT"
        ]
        .contains(table)));
        assert_eq!(py_repr_str("2"), "'2'");
    }

    #[test]
    fn analysis_surface_parity_resolves_a_claim_by_its_shape() {
        let corpus = Corpus::in_memory([
            (
                "crates/a/src/lib.rs",
                "fn real_name() {}\n// only_in_comment\n/// no callbacks run\n",
            ),
            ("crates/a/src/data.txt", "not_a_source\n"),
            ("deploy/x.yaml", "a: 1\n"),
        ]);
        let surfaces = surfaces(&corpus);
        let flags = strings(&["-h, --help", "--json"]);
        let symbols = strings(&["wz_dissect_a"]);
        let resolve = |token: &str| surfaces.resolve_claim(token, &flags, &symbols);
        assert_eq!(resolve("--json"), Some("USAGE"));
        assert_eq!(resolve("--help"), Some("USAGE"));
        assert_eq!(resolve("--gone"), None);
        assert_eq!(resolve("wz_dissect_a"), Some("ABI exports"));
        assert_eq!(resolve("wz_dissect_gone"), None);
        assert_eq!(resolve("deploy/x.yaml"), Some("tracked files"));
        assert_eq!(resolve("deploy/*.yaml"), Some("tracked files"));
        assert_eq!(resolve("deploy/*.toml"), None);
        assert_eq!(resolve("deploy/missing.yaml"), None);
        assert_eq!(resolve("keyexpr plane"), Some("this table"));
        assert_eq!(resolve("real_name"), Some("a source file"));
        assert_eq!(resolve("a::b::real_name"), Some("a source file"));
        assert_eq!(resolve("only_in_comment"), None);
        assert_eq!(resolve("no callbacks run"), Some("a source file"));
        assert_eq!(resolve("not_a_source"), None);
        assert_eq!(resolve("demo/real_name"), None);
    }
}
