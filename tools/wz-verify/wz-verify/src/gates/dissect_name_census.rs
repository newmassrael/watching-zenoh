// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! `dissect_name_census`: the dissect walkers' field names against the generated codecs'.
//!
//! The gate Layer C0 of `scripts/run-ci.sh` runs, as `scripts/wz-verify.sh
//! dissect_name_census`. It is the port of the script of the same name, whose output it gave byte
//! for byte; that script is deleted, and the rule is this file's. It takes no argparse:
//! `--selftest` as its first argument runs the selftest, any other first argument is the walker
//! file to read in place of `dissect.rs`, and no argument reads the tree.
//!
//! # The rule
//!
//! The dissect walkers' field names agree with the generated codecs'. Four invariants hold: every
//! walker name is a codec field or declared protocol or own vocabulary; every codec field is
//! emitted by a walker, named by an `ext_name` row (the name the walker gives an extension entry,
//! which a codec's kept entry takes), or declared as awaiting one; no declared entry is stale;
//! and every identifier a declaration's reason cites is a live name. A census rather than a golden output: a
//! new walker does not red it, an accidental rename does, and a gap is carried by name with its
//! reason.
//!
//! # Differences from the script
//!
//! 1. A walker file named on the command line is looked up in the corpus first (relative to the
//!    root, or absolute under it) and read from the disk only when the corpus has no such file;
//!    the script reads it from the disk relative to its working directory, which `wz-verify` runs
//!    in the root.
//! 2. `ext_name.rs` is read with its comments blanked by the language's lexer
//!    (`SourceFile::stripped`) where the script removes them with `rust_comments`; the two row
//!    patterns read either the same way, a comment between two tokens being white space to both.
//! 3. `out/wz-codecs` is a directory when the corpus holds a file under it; the script asks the
//!    disk, where an empty directory or one holding only ignored files is a directory too.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::LazyLock;

use wz_corpus::pyre::{self, Re};
use wz_corpus::{py, Literals};

use crate::gate::{Context, Gate, Origin, Reads, Report};
use crate::text::{py_str, py_str_list};

/// What a run reads, which a plan keys the run by (PORTING.md, "Wiring a ported gate", 5).
pub const READS: Reads = Reads {
    graph: false,
    paths: &[
        "crates/wz-session-core/src/dissect.rs",
        "crates/wz-session-core/src/dissect_schema.rs",
        "crates/wz-session-core/src/ext_name.rs",
        "out/wz-codecs",
    ],
    env: &[],
    outside: &[
        "a file the argument names outside the tree's files",
        "the location of the tree",
    ],
};

const DISSECT: &str = "crates/wz-session-core/src/dissect.rs";
const SCHEMA: &str = "crates/wz-session-core/src/dissect_schema.rs";
const EXT_NAME: &str = "crates/wz-session-core/src/ext_name.rs";
const CODECS: &str = "out/wz-codecs";
/// A file an argument names that the tree does not hold, read from the disk.
const GIVEN: &str = "a file the argument names outside the tree's files";

/// The zenoh wire spec's flag letters: neither a codec field nor wz's to choose.
pub const PROTOCOL_FLAGS: &[&str] = &["a", "c", "e", "i", "l", "m", "n", "p", "r", "t", "z", "mid"];

/// The spec's message and body variant names.
pub const PROTOCOL_VARIANTS: &[&str] = &[
    "decl_final",
    "decl_kexpr",
    "decl_queryable",
    "decl_subscriber",
    "decl_token",
    "undecl_kexpr",
    "undecl_queryable",
    "undecl_subscriber",
    "undecl_token",
    "put",
    "del",
    "query",
    "reply",
    "err",
];

/// The names the dissector invents, each with the reason it is not a codec field, in the
/// script's order.
pub const OWN_VOCABULARY: &[(&str, &str)] = &[
    (
        "hdr",
        "the header byte of a nested record, where the codec's own field is `header`",
    ),
    (
        "ext",
        "one entry of an extension chain; the codec models the chain, not the entry",
    ),
    (
        "ext_id",
        "the extension's id bits, split out of the entry header -- the FOUR bits zenoh's `iext::ID_MASK` gives it, not the five a `& 0x1F` reads",
    ),
    (
        "ext_name",
        "what the entry's eid MEANS in the carrier it was read from (`ext_name::ext_name`). NOT a codec field and not read off the wire: it is a table lookup, which is why it renders as `label` rather than `text`. Absent rather than guessed when the carrier declares no such extension -- a chain is where a later-vintage peer puts what this build has never heard of",
    ),
    (
        "mapping",
        "zenoh-protocol's `WireExpr::mapping`, which the wire carries as the M bit of the header holding the key expression (1 the sender's ids, 0 the receiver's); wz's codec encodes it as the local/nonlocal variant TAG rather than as a field. ABSENT on a `DeclareKeyExpr`, whose header has no M bit to read it from",
    ),
    (
        "has_schema",
        "the packed encoding's bit 0, surfaced as a flag",
    ),
    (
        "schema_bytes",
        "the encoding's `schema` when its bytes are not UTF-8, which upstream accepts: the codec field holds bytes either way, and the walker names the two readings apart so that each path keeps one kind, text or bytes",
    ),
    (
        "zid_len_m1",
        "the zid length is stored minus one; the raw field is named for what it holds rather than for what it means",
    ),
    (
        "locator_entry",
        "one locator record. NOT `locator`: `Field::find` is first-match-by-name and a group sharing its leaf's name shadows it (R311y585)",
    ),
    (
        "slice_entry",
        "one element of a sliced Put payload; the codec models the repeat as the field `slices` and the element only as a type. NOT `slices`: `Field::find` is first-match-by-name and an element sharing its aggregate's name would shadow it, on the rule `locator_entry` records",
    ),
    (
        "value_encoding",
        "the encoding of a Query's value when it follows a shared-memory marker; the codec's field is `encoding` in the Query value's own body codec. NOT `encoding`: the same entry's header already carries a bit-range of that name, and `Field::find` is first-match-by-name, so a group sharing it would be unreachable, on the rule `locator_entry` records (R3046)",
    ),
    (
        "keyexprs",
        "the Declare body's keyexpr group",
    ),
    (
        "subscribers",
        "the Declare body's subscriber group",
    ),
    (
        "queryables",
        "the Declare body's queryable group",
    ),
    (
        "tokens",
        "the Declare body's token group",
    ),
    (
        "current",
        "Interest mode bit",
    ),
    (
        "future",
        "Interest mode bit",
    ),
    (
        "restricted",
        "Interest options bit",
    ),
    (
        "what",
        "Scout's what-am-I-looking-for bits",
    ),
    (
        "what_router",
        "bit 0 of Scout's `what` matcher: the scout asks routers to answer. One flag per role because the matcher is a SET (one-hot in the role's API byte), so one word could not name it",
    ),
    (
        "what_peer",
        "bit 1 of the same matcher: the scout asks peers to answer",
    ),
    (
        "what_client",
        "bit 2 of the same matcher: the scout asks clients to answer",
    ),
    (
        "whatami_name",
        "the role word a `whatami` code means, from `WhatAmI::to_str` (router, peer or client). A `label` beside the raw code, which stays: the code is what the sender wrote, the word what this build makes of it. Absent when the code names no role, which upstream refuses at decode",
    ),
    (
        "consolidation_name",
        "the mode word a Query's or a Reply's consolidation byte names, from `ConsolidationMode::wire_word` on zenoh's numbering (Auto, None, Monotonic or Latest). A `label` beside the raw byte, which stays. Absent for a byte zenoh's decoder does not number",
    ),
    (
        "rest",
        "trailing bytes of a record the walker read but does not name further",
    ),
    (
        "unparsed",
        "bytes after a halt -- the best-effort marker, not a wire field",
    ),
    (
        "sn_res_frame_sn",
        "the frame-SN half of `sn_res`, bits 0-1, as the word upstream spells (`8bit`/`16bit`/`32bit`/`64bit`). A `label` and not a `bits` child because the four codes are in bijection with the four words, so the readable form loses nothing -- and a two-bit code shown as its number would have repeated the complaint the opaque byte was filed for",
    ),
    (
        "sn_res_request_id",
        "the request-ID half of `sn_res`, bits 2-3, same vocabulary. ⛔ NOT `request_id`: that IS a codec field elsewhere (`response.rs`) meaning a request's id rather than its resolution, and this gate's codec-field set is unioned across messages, so the bare name would have been accepted for the wrong reason",
    ),
    (
        "shm_descriptor",
        "the Put/Err payload slot when the body ext chain carries the SHM marker. NOT `payload`: the codec's field is the payload and these bytes are an ADDRESS, so sharing the name is what let a reader take one for the other (R311y597). Opaque on purpose -- wz and stock zenoh put DIFFERENT descriptor layouts here and nothing on the wire tells them apart",
    ),
    (
        "linkstate",
        "the OAM ZBuf body walked as a LinkstateList. The codec models the body as `value`; this name says WHICH body it is, since only the OAM id distinguishes a topology advertisement from an opaque blob (R311y597)",
    ),
    (
        "linkstate_entry",
        "one Linkstate record. NOT `link_states`, which is the aggregate the group itself is named for; same first-match-by-name shadowing rule as `locator_entry`",
    ),
    (
        "responder_id",
        "the `(zid, eid)` ext body on a Response. Held apart from `source_info` because it has no `sn` and a shared walker would read the next extension's header as one",
    ),
    (
        "query_body",
        "the Query VALUE ext body (`encoding || payload`) -- the ext a reader that looks only at the message body never finds",
    ),
    (
        "priority_sn",
        "one row of that table -- upstream's own type name (`zenoh-protocol::transport::PrioritySn`). NOT `qos`, by the same first-match-by-name shadowing rule as `locator_entry`",
    ),
    (
        "shm",
        "the ESTABLISHMENT shm handshake body on an `Init`, walked. Same rule as `linkstate` and `qos`. Held to the Init carrier by the arm's guard: `Join` declares an unrelated `shm` at the same id and encoding",
    ),
    (
        "auth",
        "the `0x3` establishment auth ext body, walked -- and unlike every sibling here it is not a field layout but an ext CHAIN: zenoh multiplexes each configured method into one extension keyed by `auth::id`, so the group's children are `ext` entries whose `ext_name` is the METHOD (`pubkey` / `usrpwd`). Held to Init and Open by the arm's guard, because `0x3` is a `Put`'s user `attachment` and those bytes can parse as a chain",
    ),
    (
        "alice_segment",
        "the segment an InitSyn offers -- upstream's own field name (`zenoh:zenoh-transport` `io/zenoh-transport/src/unicast/establishment/ext/shm/auth.rs` @ `pub(crate) alice_segment: AuthSegmentID,`)",
    ),
    (
        "alice_challenge",
        "the InitAck's proof it could map that segment. The SAME wire position as `alice_segment` in the other half of the handshake, renamed because a reader told `alice_segment` on an ACK would have the direction backwards",
    ),
    (
        "bob_segment",
        "the acceptor's own segment, the InitAck's second VLE",
    ),
    (
        "usrpwd",
        "the usrpwd method's OpenSyn body inside the auth chain, walked. Same rule as `auth` one level up: the codec models the sub-ext body as `value`, and only the chain's carrier plus the method id says a credential is what these bytes hold",
    ),
    (
        "pubkey",
        "the pubkey method's sub-ext body -- one, two or three ZBufs, the count being which stage of the mutual challenge-response this is",
    ),
    (
        "multi_link",
        "`Init`'s `0x4`, which is pubkey's payload `.transmute()`d onto its own ext id with no re-framing, so it shares that walker. NOT `pubkey`: the name says which EXTENSION was read, and a reader told `pubkey` on a multilink Init would look for an auth chain that is not there",
    ),
    (
        "multi_link_syn",
        "the `Open` half of that transmute. Held apart from `multi_link` because `Open` declares BOTH halves at `0x4` and only the ZBuf one has a body",
    ),
    (
        "user",
        "the username in a usrpwd OpenSyn. Upstream's own field name (zenoh `io/zenoh-transport/src/unicast/establishment/ext/auth/usrpwd.rs` @ `Ok(OpenSyn { user, hmac })`)",
    ),
    (
        "user_len",
        "that record's ZBuf length prefix, emitted so the walk TILES the body rather than leaving the two length bytes unaccounted for",
    ),
    (
        "hmac",
        "the HMAC-SHA3-256 tag over the InitAck nonce -- upstream's own field name. Carried as bytes and NOT interpreted: what is inside it is the method's secret, which is the part that really is opaque",
    ),
    (
        "hmac_len",
        "as `user_len`, for the second record",
    ),
    (
        "pubkey_n",
        "the RSA modulus of a serialised public key, `n.to_bytes_le()` (zenoh's `ZPublicKey` `zenoh:WCodec`). NOT `n`: that is already a protocol FLAG letter in this vocabulary, and a reader could not tell a modulus from a header bit",
    ),
    (
        "pubkey_n_len",
        "as `user_len`, for the modulus record",
    ),
    (
        "pubkey_e",
        "the RSA public exponent, `e.to_bytes_le()`. NOT `e`, for the same reason as `pubkey_n`",
    ),
    (
        "pubkey_e_len",
        "as `user_len`, for the exponent record",
    ),
    (
        "challenge",
        "the encrypted nonce of the mutual challenge-response, ciphertext and therefore terminal. Named for what the field IS rather than for its wz-side variable (`challenge_ct`), since the same record is the acceptor's challenge on an InitAck and the initiator's answer on an OpenSyn",
    ),
    (
        "challenge_len",
        "as `user_len`, for the ciphertext record",
    ),
    (
        "priority",
        "which priority band a message or a `priority_sn` row belongs to. TWO emitters, and both carry the BAND'S NAME as a label: the JOIN table's rows, where it is POSITIONAL (the body carries no such field, so it is emitted from the index and aliases the row's span), and the Z64 `qos` reading, where it is the low three bits. The adjudicator behind the name is `crate::qos::Priority::name` plus that module's own test pinning the eight discriminants to the zenoh-pico constants. R311y898 unified the two: this entry used to say a name 'would be a table with no adjudicator behind it' and the JOIN row emitted the raw discriminant, which left one field name carrying two value KINDS the moment the second emitter landed",
    ),
    (
        "congestion",
        "the QoS byte's congestion-control field, read from bits 3 AND 5 (`QoSType::{D_FLAG, F_FLAG}`). A label rather than a delegation to `crate::qos::CongestionControl`, which has two variants where the wire has three: bit 5 alone is upstream's `BlockFirst`, and a reading through the narrower enum would call it `Drop`",
    ),
    (
        "express",
        "the QoS byte's express flag, bit 4 -- upstream's own name (`QoSType::is_express`)",
    ),
    (
        "undefined_bits",
        "whatever the reading did NOT account for, emitted only when non-zero. Upstream drops these silently (`From<ZExtZ64> for QoSType` is `ext.value as u8`), so a walk that showed clean sub-fields for a value with a high bit set would be every field correct and the message misreported",
    ),
    (
        "read_as",
        "the value a conforming RECEIVER acts on, when that is not the value on the wire. Three Z64 rows are narrowed rather than rejected -- `NodeIdType::from` is `ext.value as u16`, `PatchType::from` is `as u8`, and zenoh-codec's Request reader is `BudgetType::new(l.value as u32)` -- so a capture carrying `node_id: 70000` was reported as 70000 while every participant routed on 4464. Emitted only when the two differ, so its presence is a finding",
    ),
    (
        "absent_to_receiver",
        "the third outcome of a narrowing, and only `budget` has it: `BudgetType` is a `NonZeroU32`, so a low word of zero collapses the extension to `None` and the query runs with NO reply budget. Not derivable from `undefined_bits` -- a literal `0` on the wire discards nothing and still means it",
    ),
    (
        "complete",
        "whether a declared queryable can serve the whole query by itself -- upstream's own field name (`QueryableInfoType { complete, distance }`), bit 0 of the z64",
    ),
    (
        "distance",
        "the hop distance to that queryable, bits 8..24 of the same z64 -- upstream's own field name, and the ordering key a BestMatching route is chosen by",
    ),
    (
        "from_default",
        "set on a reading the wire did not carry: the `queryable_info` a DeclareQueryable shows when its chain omits the extension, read from the protocol's default as every receiver reads the omission. Not a codec field: the codec decodes what was sent, and an omission has no field. Absent wherever the reading came off the wire",
    ),
];

/// Codec fields no walker emits yet, each with why.
pub const AWAITING_WALKER: &[(&str, &str)] = &[
    (
        "crc32",
        "serial_envelope is LINK framing, not a zenoh message -- outside the dissector's MID space by design",
    ),
    (
        "header_flags",
        "ext_envelope's codec-internal split of the header byte; the walker surfaces those bits individually instead",
    ),
    (
        "after_shm",
        "query_value_zbuf's generated union of its two layouts, chosen by whether the shm marker came before it and not by a byte of this codec; the walker emits the fields of the layout it read",
    ),
    (
        "header_c_or_f",
        "interest's generated union of the C and F header bits around its body; the walker surfaces those bits as flags and the body's fields by their own names",
    ),
    (
        "extensions_has_0x12",
        "msg_put's generated union of its extension chain and the payload layout the shared-memory marker in that chain selects (SCE ADR 0065 section 6 R6); the walker emits the chain as extensions and then the fields of the layout it read",
    ),
    (
        "expr",
        "the wire expression extension's embed of its body: the walker walks those bytes in the entry its `ext_name` row names `wire_expr`, and names the body's own fields",
    ),
    (
        "ext_size",
        "the length a kept entry's body codec reads before the body (a source info, a timestamp, a responder and a wire expression entry); the walker reads the same VLE as the entry's value length, beside the value it bounds",
    ),
    (
        "flags",
        "the header byte of an entity global id and of a wire expression extension's body, which the walker names `hdr`, as it names the header of every nested record",
    ),
    (
        "info",
        "the source info extension's embed of its body: the walker walks those bytes in the entry its `ext_name` row names `source_info`",
    ),
    (
        "responder",
        "a Response's kept responder entry and the responder extension's embed of its body: the walker names that entry by its `ext_name` row, `responder_id`, and walks the body's own fields in it",
    ),
    (
        "scope",
        "a wire expression extension body's key expression id, which the walker reads as the id of the key expression it walks in that entry",
    ),
    (
        "source",
        "the source info body's embed of the entity global id it opens with: the walker walks the id's fields in the `source_info` entry itself, as one record",
    ),
    (
        "ts",
        "the timestamp extension's embed of its body: the walker walks those bytes in the entry its `ext_name` row names `timestamp`",
    ),
    (
        "options_h",
        "linkstate's generated union of the H option bit and the two lists of one count it gates (SCE ADR 0065 section 6 R5); the walker surfaces the bit among the options and the links and weights by their own names",
    ),
];

/// Identifiers a reason backticks that are deliberately not names on this surface.
pub const REASON_NON_NAMES: &[(&str, &str)] = &[
    (
        "challenge_ct",
        "the wz-side VARIABLE the record is built from. The reason names it so a reader can find the producer; the FIELD is `challenge`",
    ),
    (
        "label",
        "a `FieldValue` RENDER KIND. That reason says how the value is SHOWN, not what the field is called",
    ),
    (
        "text",
        "the sibling render kind, cited in the same contrast as `label`",
    ),
    (
        "bits",
        "the render kind for a coded value shown as its number. Cited to say how a value is SHOWN, in the same contrast as `label` and `text`",
    ),
];

static SCHEMA_NAME: LazyLock<Re> = LazyLock::new(|| {
    Re::new(
        r"(?:\bname:|\bc\.[a-z_0-9]+\()\s*(?:crate::)?dissect_schema::([A-Z][A-Z0-9_]*)\b",
        pyre::NONE,
    )
});
static EXT_ZBUF_MATCH: LazyLock<Re> = LazyLock::new(|| {
    Re::new(
        concat!(
            r"fn zbuf_body_walker\b.*?\blet hit: \(&'static str, ZbufBodyWalker\) = match name \{",
            r"(?P<arms>.*?)\n    \}"
        ),
        pyre::S,
    )
});
static ARM_HEAD: LazyLock<Re> =
    LazyLock::new(|| Re::new(r"^        (?P<pat>\S.*?)\s*(?:\bif\b.*?)?=>", pyre::M));
static ARM_CONST: LazyLock<Re> =
    LazyLock::new(|| Re::new(r"(?:crate::)?ext_name::[A-Z][A-Z0-9_]*", pyre::NONE));
static ROW_NAME_CONST: LazyLock<Re> = LazyLock::new(|| {
    Re::new(
        r#"\bconst\s+([A-Z][A-Z0-9_]*)\s*:\s*&str\s*=\s*"([a-z0-9_]+)""#,
        pyre::NONE,
    )
});
static ROW_TUPLE: LazyLock<Re> = LazyLock::new(|| {
    Re::new(
        r"\(\s*0x[0-9A-Fa-f]+\s*,\s*\w+\s*,\s*\w+\s*,\s*([^)]+?)\s*\)",
        pyre::NONE,
    )
});
static REASON_BACKTICK: LazyLock<Re> = LazyLock::new(|| Re::new(r"`([^`]+)`", pyre::NONE));
static REASON_IDENT: LazyLock<Re> = LazyLock::new(|| Re::new(r"[a-z][a-z0-9_]*", pyre::NONE));
static OVERRIDES_STRUCT: LazyLock<Re> =
    LazyLock::new(|| Re::new(r"^pub struct \w+Overrides\b.*?^\}", pyre::MS));
static GROUP_ENUM: LazyLock<Re> =
    LazyLock::new(|| Re::new(r"^pub enum \w+<[^>]*> \{\n(?P<body>.*?)^\}", pyre::MS));
static GROUP_FIELD: LazyLock<Re> =
    LazyLock::new(|| Re::new(r"^        ([a-z_][a-z0-9_]*)\s*:", pyre::M));
static GROUP_ALIGNED: LazyLock<Re> = LazyLock::new(|| {
    Re::new(
        concat!(
            r"^        /// The `([a-z_][a-z0-9_]*)` and `([a-z_][a-z0-9_]*)` lists, of one count\.\n",
            r"        ([a-z_][a-z0-9_]*)\s*:"
        ),
        pyre::M,
    )
});
static PUB_FIELD: LazyLock<Re> =
    LazyLock::new(|| Re::new(r"^\s*pub ([a-z_][a-z0-9_]*)\s*:", pyre::M));
static FIELD_CONSTRUCTOR: LazyLock<Re> =
    LazyLock::new(|| Re::new(FIELD_CONSTRUCTOR_PATTERN, pyre::NONE));
const FIELD_CONSTRUCTOR_PATTERN: &str = r"\bfn\s+([a-z_0-9]+)\(\s*name:\s*&'static str";
static CURSOR_CALL: LazyLock<Re> =
    LazyLock::new(|| Re::new(r#"\bc\.[a-z_0-9]+\(\s*"([a-z0-9_]+)""#, pyre::NONE));
static CURSOR_HELPER: LazyLock<Re> =
    LazyLock::new(|| Re::new(r"\b[a-z_0-9]+\(\s*c,(.*?)\)\s*\?", pyre::S));
static LITERAL: LazyLock<Re> = LazyLock::new(|| Re::new(r#""([a-z0-9_]+)""#, pyre::NONE));
static NAME_FIELD: LazyLock<Re> =
    LazyLock::new(|| Re::new(r#"name:\s*"([a-z0-9_]+)""#, pyre::NONE));

/// Every field name the walkers emit, and the lines it was read from, in the order claimed.
pub type Sites = BTreeMap<String, Vec<usize>>;

/// The byte offset of `part`, a slice of `text`, in `text`: where a group's match starts.
fn offset_in(text: &str, part: &str) -> usize {
    part.as_ptr() as usize - text.as_ptr() as usize
}

fn newlines(text: &str) -> usize {
    text.bytes().filter(|b| *b == b'\n').count()
}

fn claim(names: &mut Sites, pattern: &Re, text: &str, base: usize) {
    for m in pattern.finditer(text) {
        let line = newlines(&text[..m.start()]) + 1 + base;
        names.entry(m.g(1).to_string()).or_default().push(line);
    }
}

/// `walker_sites`: the five producing forms, over the raw file. `schema_consts` maps the
/// declared shape's constants to their values; none reads none. An error is the script's
/// `SystemExit` text.
pub fn walker_sites(
    src: &str,
    schema_consts: Option<&BTreeMap<String, String>>,
) -> Result<Sites, String> {
    let mut names = Sites::new();
    claim(&mut names, &CURSOR_CALL, src, 0);
    for call in CURSOR_HELPER.finditer(src) {
        let base = newlines(&src[..offset_in(src, call.g(1))]);
        claim(&mut names, &LITERAL, call.g(1), base);
    }
    let constructors = constructor_pattern(src)?;
    claim(&mut names, &constructors, src, 0);
    claim(&mut names, &NAME_FIELD, src, 0);
    for m in SCHEMA_NAME.finditer(src) {
        let constant = m.g(1);
        let Some(value) = schema_consts.and_then(|consts| consts.get(constant)) else {
            return Err(format!(
                "dissect-name-census: `dissect_schema::{constant}` names a field and resolves to no \
                 `const _: &str` in dissect_schema.rs -- the name it emits cannot be read, and skipping \
                 it is a census over less than the walker emits"
            ));
        };
        let line = newlines(&src[..m.start()]) + 1;
        names.entry(value.clone()).or_default().push(line);
    }
    Ok(names)
}

/// The `const NAME: &str = "value"` declarations of a text; a name declared twice keeps its last.
pub fn schema_name_consts(text: &str) -> BTreeMap<String, String> {
    ROW_NAME_CONST
        .finditer(text)
        .iter()
        .map(|m| (m.g(1).to_string(), m.g(2).to_string()))
        .collect()
}

/// The name-producing constructors a source defines: a free function whose first parameter is
/// the field name.
pub fn field_constructors(src: &str) -> Vec<String> {
    let found: BTreeSet<String> = FIELD_CONSTRUCTOR.findall(src).into_iter().collect();
    found.into_iter().collect()
}

/// The claim pattern for [`field_constructors`], or the script's refusal of a source with none.
fn constructor_pattern(src: &str) -> Result<Re, String> {
    let found = field_constructors(src);
    if found.is_empty() {
        return Err(format!(
            "dissect-name-census: no field constructor matches {} -- the derivation is dead and \
             this arm would sweep nothing while reporting a clean census",
            py_str(FIELD_CONSTRUCTOR_PATTERN)
        ));
    }
    Ok(Re::new(
        &format!(r#"\b(?:{})\(\s*"([a-z0-9_]+)""#, found.join("|")),
        pyre::NONE,
    ))
}

/// The walker's ZBuf-body dispatch must name `ext_name`'s constants, never a literal.
pub fn ext_zbuf_arms_from_the_table(src: &str) -> Vec<String> {
    let Some(block) = EXT_ZBUF_MATCH.search(src) else {
        return vec![concat!(
            "cannot find `zbuf_body_walker`'s `let hit: (&'static str, ZbufBodyWalker) = match name {` ",
            "-- the arm-provenance rule (item 387) measured NOTHING. Re-anchor this regex on ",
            "whatever the walker's dispatch is called now"
        )
        .to_string()];
    };
    let arms: Vec<&str> = ARM_HEAD
        .finditer(block.g(1))
        .iter()
        .map(|m| py::strip(m.g(1)))
        .collect();
    let named: Vec<&str> = arms.into_iter().filter(|arm| *arm != "_").collect();
    if named.is_empty() {
        return vec![concat!(
            "`zbuf_body_walker` dispatches on no named extension -- either the match lost its ",
            "arms or this gate stopped seeing them"
        )
        .to_string()];
    }
    named
        .into_iter()
        .filter(|arm| ARM_CONST.fullmatch(arm).is_none())
        .map(|arm| {
            format!(
                "`zbuf_body_walker` matches {}, which is not an `ext_name::` constant -- spell the arm \
                 as the table's own constant so a renamed row carries the walker with it (R311y893, \
                 open-debt item 387)",
                py_str(arm)
            )
        })
        .collect()
}

/// Every row name of `ext_name`'s per-carrier tables, read from the text with its comments
/// already blanked. An error is the script's `SystemExit` text.
pub fn ext_name_rows_stripped(stripped: &str) -> Result<BTreeSet<String>, String> {
    let consts = schema_name_consts(stripped);
    let mut names = BTreeSet::new();
    let mut unresolved = BTreeSet::new();
    for raw in ROW_TUPLE.findall(stripped) {
        let item = py::strip(&raw);
        if item.starts_with('"') && item.ends_with('"') && item.len() >= 2 {
            names.insert(item[1..item.len() - 1].to_string());
        } else if item == "\"" {
            names.insert(String::new());
        } else if let Some(value) = consts.get(item) {
            names.insert(value.clone());
        } else {
            unresolved.insert(item.to_string());
        }
    }
    if !unresolved.is_empty() {
        return Err(format!(
            "dissect-name-census: ext_name row name(s) {} resolve to neither a literal nor a \
             `const _: &str` in ext_name.rs -- the second namespace would be short by that many and \
             invariant 4 would demand a declaration for a live name",
            unresolved.into_iter().collect::<Vec<_>>().join(", ")
        ));
    }
    if names.is_empty() {
        return Err(
            "dissect-name-census: ext_name declares no rows -- the second namespace is \
                    dead, and every citation of one would read as an invention"
                .to_string(),
        );
    }
    Ok(names)
}

/// [`ext_name_rows_stripped`] of a raw text.
pub fn ext_name_rows(src: &str) -> Result<BTreeSet<String>, String> {
    ext_name_rows_stripped(&wz_corpus::strip(src, Literals::Keep))
}

/// Every backticked plain identifier in a reason, and which rows cite it, in citation order.
pub fn reason_citations(tables: &[&[(&str, &str)]]) -> BTreeMap<String, Vec<String>> {
    let mut out: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for table in tables {
        for (row, reason) in *table {
            for quoted in REASON_BACKTICK.findall(reason) {
                if REASON_IDENT.fullmatch(&quoted).is_some() {
                    out.entry(quoted).or_default().push(row.to_string());
                }
            }
        }
    }
    out
}

/// The fields held in the arms of one generated codec's groups.
pub fn group_fields(text: &str) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    for group in GROUP_ENUM.finditer(text) {
        let body = group.g(1);
        if !format!("\n{body}").contains("\n    /// While ") {
            continue;
        }
        let joined: BTreeMap<&str, (&str, &str)> = GROUP_ALIGNED
            .finditer(body)
            .iter()
            .map(|m| (m.g(3), (m.g(1), m.g(2))))
            .collect();
        for field in GROUP_FIELD.findall(body) {
            match joined.get(field.as_str()) {
                Some((a, b)) => {
                    out.insert(a.to_string());
                    out.insert(b.to_string());
                }
                None => {
                    out.insert(field);
                }
            }
        }
    }
    out
}

/// Every field of one generated codec, its Overrides struct aside.
pub fn message_fields(text: &str) -> BTreeSet<String> {
    let text = OVERRIDES_STRUCT.sub_str(text, "");
    let mut fields: BTreeSet<String> = PUB_FIELD.findall(&text).into_iter().collect();
    fields.extend(group_fields(&text));
    fields
}

/// Every field of every generated codec, and which codecs declare it.
fn codec_fields(codecs: &[(String, String)]) -> BTreeMap<String, Vec<String>> {
    let mut out: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for (stem, text) in codecs {
        for field in message_fields(text) {
            out.entry(field).or_default().push(stem.clone());
        }
    }
    out
}

/// Whether a codec field has a name on the walkers' side: one a walker emits, the `ext_name` row
/// an extension entry is named by (which a codec's kept entry takes its name from), or one
/// declared as awaiting a walker.
fn named_by_walkers(
    name: &str,
    walkers: &BTreeSet<&str>,
    ext_named: &BTreeSet<&str>,
    awaiting: &BTreeSet<&str>,
) -> bool {
    walkers.contains(name) || ext_named.contains(name) || awaiting.contains(name)
}

/// The gate.
pub struct DissectNameCensus;

/// The gate, as the registry finds it.
pub const GATE: &dyn Gate = &DissectNameCensus;

fn refused(message: impl AsRef<str>) -> Report {
    Report::refused(message)
}

/// The walker file the script reads: its display name, its file name and its text (none when
/// it is no file).
fn walker_file(
    cx: &Context,
    arg: Option<&str>,
) -> Result<(String, String, Option<String>), String> {
    let corpus = cx
        .corpus()
        .map_err(|e| format!("dissect-name-census: {e}"))?;
    let root = cx.root();
    let (shown, relative, disk) = match arg {
        None => (
            root.join(DISSECT).display().to_string(),
            Some(DISSECT.to_string()),
            None,
        ),
        Some(arg) => {
            let path = std::path::Path::new(arg);
            let relative = if path.is_absolute() {
                path.strip_prefix(root)
                    .ok()
                    .map(|p| p.to_string_lossy().into_owned())
            } else {
                Some(py::normpath(arg))
            };
            (
                arg.to_string(),
                relative,
                Some(if path.is_absolute() {
                    path.to_path_buf()
                } else {
                    root.join(path)
                }),
            )
        }
    };
    let name = py::basename(&shown).to_string();
    if let Some(relative) = &relative {
        if let Some(text) = corpus
            .text(relative)
            .map_err(|e| format!("dissect-name-census: {e}"))?
        {
            return Ok((shown, name, Some(text.to_string())));
        }
    }
    let given = cx.tracer().outside(GIVEN);
    let text = disk
        .filter(|path| given.is_file(path))
        .and_then(|path| given.read(path).ok())
        .map(|bytes| py::decode_replace(&bytes));
    Ok((shown, name, text))
}

fn census(cx: &Context, arg: Option<&str>) -> Report {
    let corpus = match cx.corpus() {
        Ok(corpus) => corpus,
        Err(e) => return refused(format!("dissect-name-census: {e}")),
    };
    let root = cx.root();
    let (shown, where_, src) = match walker_file(cx, arg) {
        Ok(found) => found,
        Err(message) => return refused(message),
    };
    let Some(src) = src else {
        return refused(format!("dissect-name-census: cannot read {shown}"));
    };
    let codec_paths = match corpus.glob(&format!("{CODECS}/*.rs")) {
        Ok(paths) => paths,
        Err(message) => return refused(message),
    };
    if corpus.under(CODECS).is_empty() {
        return refused(format!(
            "dissect-name-census: cannot read {}",
            root.join(CODECS).display()
        ));
    }
    let read = |path: &str| -> Result<Option<String>, String> {
        corpus
            .text(path)
            .map(|text| text.map(str::to_string))
            .map_err(|e| format!("dissect-name-census: {e}"))
    };
    let Some(ext_name) = corpus.file(EXT_NAME) else {
        return refused(format!(
            "dissect-name-census: cannot read {}",
            root.join(EXT_NAME).display()
        ));
    };
    let schema = match read(SCHEMA) {
        Ok(Some(text)) => text,
        Ok(None) => {
            return refused(format!(
                "dissect-name-census: cannot read {}",
                root.join(SCHEMA).display()
            ))
        }
        Err(message) => return refused(message),
    };
    let consts = schema_name_consts(&schema);
    let sites = match walker_sites(&src, Some(&consts)) {
        Ok(sites) => sites,
        Err(message) => return refused(message),
    };
    let walkers: BTreeSet<&str> = sites.keys().map(String::as_str).collect();
    let at = |name: &str| -> String {
        let lines: Vec<usize> = sites[name]
            .iter()
            .copied()
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect();
        let shown = lines
            .iter()
            .take(3)
            .map(|n| format!("{where_}:{n}"))
            .collect::<Vec<_>>()
            .join(", ");
        if lines.len() <= 3 {
            shown
        } else {
            format!("{shown} (+{} more)", lines.len() - 3)
        }
    };
    let mut codec_texts = Vec::new();
    for path in &codec_paths {
        match read(path) {
            Ok(Some(text)) => {
                let stem = py::basename(path);
                let stem = stem.strip_suffix(".rs").unwrap_or(stem).to_string();
                codec_texts.push((stem, text));
            }
            Ok(None) => {}
            Err(message) => return refused(message),
        }
    }
    let codecs = codec_fields(&codec_texts);
    let codec_names: BTreeSet<&str> = codecs.keys().map(String::as_str).collect();
    let protocol: BTreeSet<&str> = PROTOCOL_FLAGS
        .iter()
        .chain(PROTOCOL_VARIANTS)
        .copied()
        .collect();
    let own: BTreeSet<&str> = OWN_VOCABULARY.iter().map(|(name, _)| *name).collect();
    let awaiting: BTreeSet<&str> = AWAITING_WALKER.iter().map(|(name, _)| *name).collect();
    let declared: BTreeSet<&str> = protocol.union(&own).copied().collect();

    let ext_rows = match ext_name
        .stripped(Literals::Keep)
        .map_err(|e| format!("dissect-name-census: {e}"))
        .and_then(ext_name_rows_stripped)
    {
        Ok(rows) => rows,
        Err(message) => return refused(message),
    };
    let ext_named: BTreeSet<&str> = ext_rows.iter().map(String::as_str).collect();

    let mut failures = ext_zbuf_arms_from_the_table(&src);
    for name in declared.intersection(&codec_names) {
        failures.push(format!(
            "declared vocabulary {} IS a codec field ({}) -- remove it from the declaration and \
             let the codec own the name",
            py_str(name),
            codecs[*name].join(", ")
        ));
    }
    for name in own.intersection(&protocol) {
        failures.push(format!(
            "{} is declared as both protocol and own vocabulary",
            py_str(name)
        ));
    }
    for name in awaiting.intersection(&declared) {
        failures.push(format!(
            "{} is declared as awaiting a walker AND as vocabulary",
            py_str(name)
        ));
    }
    for name in &walkers {
        if codec_names.contains(name) || declared.contains(name) {
            continue;
        }
        failures.push(format!(
            "{} is read at {} and is neither a codec field nor declared vocabulary -- name it \
             after the codec's field, or add it to OWN_VOCABULARY with the reason it differs. \
             This census claims any such literal, a doc comment's and a test's included, so \
             read the site before assuming a walker emits it",
            py_str(name),
            at(name)
        ));
    }
    for name in &codec_names {
        if named_by_walkers(name, &walkers, &ext_named, &awaiting) {
            continue;
        }
        failures.push(format!(
            "codec field {} ({}) is emitted by no walker and is not declared as awaiting one",
            py_str(name),
            codecs[*name].join(", ")
        ));
    }
    for name in awaiting.intersection(&walkers) {
        failures.push(format!(
            "{} is declared as awaiting a walker, but it is now read at {} -- delete the \
             AWAITING_WALKER entry",
            py_str(name),
            at(name)
        ));
    }
    for name in own.difference(&walkers) {
        failures.push(format!(
            "{} is declared as own vocabulary but no walker emits it -- delete the \
             OWN_VOCABULARY entry",
            py_str(name)
        ));
    }

    let mut live: BTreeSet<&str> = walkers.clone();
    live.extend(&codec_names);
    live.extend(&declared);
    live.extend(&awaiting);
    live.extend(ext_rows.iter().map(String::as_str));
    let cited = reason_citations(&[OWN_VOCABULARY, AWAITING_WALKER]);
    if cited.is_empty() {
        failures.push(
            "no reason cites a single backticked identifier -- either the vocabulary lost every \
             cross-reference it had or this sweep stopped seeing them, and reporting success over \
             an empty population is the way this invariant would be worst wrong"
                .to_string(),
        );
    }
    let non_names: BTreeSet<&str> = REASON_NON_NAMES.iter().map(|(name, _)| *name).collect();
    for (token, rows) in &cited {
        if live.contains(token.as_str()) || non_names.contains(token.as_str()) {
            continue;
        }
        let rows: BTreeSet<&str> = rows.iter().map(String::as_str).collect();
        failures.push(format!(
            "the reason for {} cites `{token}`, which is neither a name on this surface nor an \
             `ext_name` row -- if that name went away the reason now argues about nothing, and if it \
             never was one, declare it in REASON_NON_NAMES with what it is instead",
            rows.into_iter().collect::<Vec<_>>().join(", ")
        ));
    }
    for token in &non_names {
        if live.contains(token) {
            failures.push(format!(
                "`{token}` is declared in REASON_NON_NAMES as not a name on this surface, and it \
                 IS one now -- every reason citing it is arguing against a state of the tree that \
                 has moved. This is the exact shape R311y898 found in the `priority` row"
            ));
        }
        if !cited.contains_key(*token) {
            failures.push(format!(
                "`{token}` is declared in REASON_NON_NAMES but no reason cites it any more -- \
                 delete the entry (rule 3)"
            ));
        }
    }

    let matched = walkers.intersection(&codec_names).count();
    let mut report = Report::default();
    report.out(format!(
        "dissect-name-census: {} walker name(s), {} codec field(s), {matched} shared; {} own \
         vocabulary, {} awaiting a walker",
        walkers.len(),
        codecs.len(),
        OWN_VOCABULARY.len(),
        AWAITING_WALKER.len()
    ));
    report.out(format!(
        "  reasons adjudicated: {} citation(s) of {} identifier(s), against {} live name(s) ({} \
         of them ext_name rows); {} declared non-name(s)",
        cited.values().map(Vec::len).sum::<usize>(),
        cited.len(),
        live.len(),
        ext_rows.len(),
        REASON_NON_NAMES.len()
    ));
    report.out(format!(
        "  constructors swept (derived from the source, not listed here): {}",
        field_constructors(&src).join(", ")
    ));
    if !failures.is_empty() {
        for line in failures {
            report.err(format!("  FAIL {line}"));
        }
        report.code = 1;
    }
    report
}

impl Gate for DissectNameCensus {
    fn origin(&self) -> Origin {
        Origin::Retired("wz-verify dissect_name_census")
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
        census(cx, None)
    }

    fn selftest(&self, _cx: &Context) -> Report {
        let mut bad = Vec::new();
        let mut names = 0;
        for (_, case) in CASES {
            match case() {
                Ok((lines, count)) => {
                    bad.extend(lines);
                    names = names.max(count);
                }
                Err(message) => return refused(message),
            }
        }
        let mut report = Report::default();
        for line in &bad {
            report.out(format!("  dissect-name-census FAIL -- {line}"));
        }
        if !bad.is_empty() {
            report.code = 1;
            return report;
        }
        report.out(format!(
            "  dissect-name-census: selftest ok -- the fourth form claims a comment's literals on \
             purpose ({names} name(s) in the fixture); the ext_name sweep does NOT, and refuses \
             both an unresolved row and an empty table"
        ));
        report
    }

    fn main(&self, cx: &Context, argv: &[String]) -> Report {
        match argv.first().map(String::as_str) {
            Some("--selftest") => self.selftest(cx),
            arg => census(cx, arg),
        }
    }
}

const FIXTURE: &str = concat!(
    "fn flag(name: &'static str, at: usize) -> Field {\n",
    "    Field::new(name, at)\n",
    "}\n",
    "fn probe(c: &mut SpanCursor<'_>) -> Result<Vec<Field>, CodecError> {\n",
    "    // read_zbuf_field(c, \"wz_probe_len\", \"wz_probe\", &mut out)?;\n",
    "    read_zbuf_field(c, \"real_len\", \"real\", &mut out)?;\n",
    "    Ok(out)\n",
    "}\n",
);

/// A selftest case: the lines it found wrong and, for the fourth form's case, how many names
/// the fixture holds; an error is a refusal the script would have raised.
type Case = fn() -> Result<(Vec<String>, usize), String>;

/// The selftest's checks, in its order; each is a test of its own too.
const CASES: &[(&str, Case)] = &[
    ("fourth_form", case_fourth_form),
    ("fifth_form", case_fifth_form),
    ("ext_name_rows", case_ext_name_rows),
    ("ext_name_refusals", case_ext_name_refusals),
    ("citations", case_citations),
    ("overrides", case_overrides),
];

/// The fourth form claims a comment's literals and a real call's, and nothing in no call.
fn case_fourth_form() -> Result<(Vec<String>, usize), String> {
    let sites = walker_sites(FIXTURE, None)?;
    let mut bad = Vec::new();
    for name in ["wz_probe", "wz_probe_len"] {
        if !sites.contains_key(name) {
            bad.push(format!(
                "the fourth form stopped claiming {} from a comment -- if that is now deliberate, \
                 this selftest is the place to say so",
                py_str(name)
            ));
        }
    }
    if sites.get("wz_probe") != Some(&vec![5]) {
        bad.push(format!(
            "a comment's literal must report the COMMENT's line, not a walker's: got {}",
            sites.get("wz_probe").map_or_else(
                || "None".to_string(),
                |lines| format!(
                    "[{}]",
                    lines
                        .iter()
                        .map(usize::to_string)
                        .collect::<Vec<_>>()
                        .join(", ")
                )
            )
        ));
    }
    if !sites.contains_key("real") {
        bad.push("the fourth form stopped claiming a REAL call's literal".to_string());
    }
    if sites.contains_key("wz_absent") {
        bad.push("a name in no call at all was claimed".to_string());
    }
    Ok((bad, sites.len()))
}

/// A name spelled as the declared shape's constant is claimed under its value, whether a field
/// is built with it or the cursor is handed it, and an unresolved constant is refused.
fn case_fifth_form() -> Result<(Vec<String>, usize), String> {
    let consts = schema_name_consts("pub const WZ_REST: &str = \"wz_rest\";\n");
    let shaped = walker_sites(
        &format!(
            "{FIXTURE}fn tail() -> Field {{\n    Field {{ name: crate::dissect_schema::WZ_REST.into() }}\n}}\n"
        ),
        Some(&consts),
    )?;
    let mut bad = Vec::new();
    if !shaped.contains_key("wz_rest") || shaped.contains_key("WZ_REST") {
        bad.push(format!(
            "a `dissect_schema` constant was not claimed under its value: got {}",
            py_str_list(&shaped.keys().collect::<Vec<_>>())
        ));
    }
    let handed = walker_sites(
        &format!("{FIXTURE}    out.push(c.bytes(crate::dissect_schema::WZ_REST, left)?);\n"),
        Some(&consts),
    )?;
    if !handed.contains_key("wz_rest") {
        bad.push(format!(
            "a `dissect_schema` constant handed to the cursor was not claimed: got {}",
            py_str_list(&handed.keys().collect::<Vec<_>>())
        ));
    }
    match walker_sites(
        &format!("{FIXTURE}    name: dissect_schema::WZ_UNDECLARED.into(),\n"),
        Some(&consts),
    ) {
        Ok(_) => bad
            .push("a `dissect_schema` constant that resolves to nothing was ACCEPTED".to_string()),
        Err(message) if !message.contains("WZ_UNDECLARED") => bad.push(format!(
            "an unresolved `dissect_schema` constant was refused, but said: {message}"
        )),
        Err(_) => {}
    }
    Ok((bad, 0))
}

/// The row sweep reads a literal row and a constant row, and not a commented-out one.
fn case_ext_name_rows() -> Result<(Vec<String>, usize), String> {
    let rows = ext_name_rows(concat!(
        "pub const AUTH: &str = \"auth\";\n",
        "const T: &[Row] = &[\n",
        "    (0x1, OPT, EXT_ENC_UNIT, \"qos\"),\n",
        "    (0x3, OPT, EXT_ENC_ZBUF, AUTH),\n",
        "    // (0x9, OPT, EXT_ENC_UNIT, \"wz_commented_row\"),\n",
        "];\n",
    ))?;
    let want: BTreeSet<String> = ["qos", "auth"].map(String::from).into();
    if rows != want {
        return Ok((
            vec![format!(
                "ext_name_rows read {} from a fixture holding a literal row, a CONST row and a \
                 commented-out one -- expected the first two and only those",
                py_str_list(&rows.iter().collect::<Vec<_>>())
            )],
            0,
        ));
    }
    Ok((Vec::new(), 0))
}

/// The row sweep refuses a row that resolves to nothing and a table with no row.
fn case_ext_name_refusals() -> Result<(Vec<String>, usize), String> {
    let mut bad = Vec::new();
    let mut refuses = |src: &str, needle: &str, why: &str| match ext_name_rows(src) {
        Err(message) if !message.contains(needle) => {
            bad.push(format!("ext_name_rows refused {why}, but said: {message}"))
        }
        Err(_) => {}
        Ok(_) => bad.push(format!("ext_name_rows ACCEPTED {why} instead of refusing")),
    };
    refuses(
        concat!(
            "pub const AUTH: &str = \"auth\";\n",
            "const T: &[Row] = &[(0x1, OPT, EXT_ENC_UNIT, WZ_UNRESOLVED)];\n",
        ),
        "resolve to neither",
        "a row whose name resolves to nothing",
    );
    refuses(
        "// every row commented out\n",
        "declares no rows",
        "an empty table",
    );
    Ok((bad, 0))
}

/// A bare identifier is a citation; a path, a type, an expression or a file is not.
fn case_citations() -> Result<(Vec<String>, usize), String> {
    let table: &[(&str, &str)] = &[(
        "row",
        "cites `locator` and `budget`; `QoSType::is_express`, `ext.value as u8`, `network/request.rs` and `OpenSyn { user }` belong to upstream and are not adjudicable here",
    )];
    let cites = reason_citations(&[table]);
    let got: Vec<&String> = cites.keys().collect();
    if got != ["budget", "locator"] {
        return Ok((
            vec![format!(
                "the citation sweep claimed {} -- expected the two bare identifiers and none of \
                 the four upstream tokens",
                py_str_list(&got)
            )],
            0,
        ));
    }
    Ok((Vec::new(), 0))
}

/// A codec's own fields are claimed and its Overrides struct's are not.
fn case_overrides() -> Result<(Vec<String>, usize), String> {
    let fields = message_fields(concat!(
        "pub struct Probe<'a> {\n",
        "    pub header: u8,\n",
        "    pub probe_id: u64,\n",
        "}\n",
        "pub struct ProbeOverrides {\n",
        "    pub header_c: Option<bool>,\n",
        "}\n",
        "pub struct Other {\n",
        "    pub tail: u8,\n",
        "}\n",
    ));
    let want: BTreeSet<String> = ["header", "probe_id", "tail"].map(String::from).into();
    if fields != want {
        return Ok((
            vec![format!(
                "the codec field sweep claimed {} -- expected the fields of both messages and \
                 none of the Overrides struct between them",
                py_str_list(&fields.iter().collect::<Vec<_>>())
            )],
            0,
        ));
    }
    Ok((Vec::new(), 0))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_gate_is_wired_so_parity_has_no_script_to_compare() {
        assert!(super::GATE.wired());
        assert_eq!(super::GATE.name(), "dissect_name_census");
    }

    fn holds(case: Case) {
        let (bad, _) = case().expect("the case refuses nothing");
        assert_eq!(bad, Vec::<String>::new());
    }

    #[test]
    fn dissect_name_census_claims_a_comments_literal_on_purpose() {
        holds(case_fourth_form);
        assert_eq!(case_fourth_form().unwrap().1, 4);
    }

    #[test]
    fn dissect_name_census_claims_a_schema_constant_under_its_value() {
        holds(case_fifth_form);
    }

    #[test]
    fn dissect_name_census_row_sweep_skips_a_commented_row() {
        holds(case_ext_name_rows);
    }

    #[test]
    fn dissect_name_census_row_sweep_refuses_unresolved_and_empty() {
        holds(case_ext_name_refusals);
    }

    #[test]
    fn dissect_name_census_cites_only_bare_identifiers() {
        holds(case_citations);
    }

    #[test]
    fn dissect_name_census_leaves_an_overrides_struct_out() {
        holds(case_overrides);
    }

    #[test]
    fn dissect_name_census_selftest_runs_every_case() {
        assert_eq!(CASES.len(), 6);
    }

    #[test]
    fn dissect_name_census_refuses_a_source_with_no_constructor() {
        let error = walker_sites("fn f() {}\n", None).unwrap_err();
        assert_eq!(
            error,
            "dissect-name-census: no field constructor matches \"\\\\bfn\\\\s+([a-z_0-9]+)\\\\(\\\\s*name:\\\\s*&'static str\" -- the derivation is dead and this arm would sweep nothing while reporting a clean census"
        );
    }

    #[test]
    fn dissect_name_census_reads_the_dispatch_arms() {
        let src = concat!(
            "fn zbuf_body_walker(name: &str) {\n",
            "    let hit: (&'static str, ZbufBodyWalker) = match name {\n",
            "        ext_name::QOS => x,\n",
            "        crate::ext_name::AUTH if carrier == 1 => y,\n",
            "        \"shm\" => z,\n",
            "        _ => return None,\n",
            "    };\n",
            "}\n",
        );
        assert_eq!(
            ext_zbuf_arms_from_the_table(src),
            ["`zbuf_body_walker` matches '\"shm\"', which is not an `ext_name::` constant -- spell the arm as the table's own constant so a renamed row carries the walker with it (R311y893, open-debt item 387)"]
        );
        assert_eq!(ext_zbuf_arms_from_the_table("fn other() {}\n").len(), 1);
    }

    #[test]
    fn dissect_name_census_reads_a_group_and_its_aligned_lists() {
        let text = concat!(
            "pub enum Gate<'a> {\n",
            "    /// While H is set.\n",
            "    H {\n",
            "        /// The `links` and `weights` lists, of one count.\n",
            "        links_weights: Aligned,\n",
            "        flag: u8,\n",
            "    },\n",
            "}\n",
            "pub enum Variant<'a> {\n",
            "    A {\n",
            "        tag: u8,\n",
            "    },\n",
            "}\n",
        );
        let fields: Vec<String> = group_fields(text).into_iter().collect();
        assert_eq!(fields, ["flag", "links", "weights"]);
    }

    /// A codec's kept extension entry takes the `ext_name` row's name, which the walker gives the
    /// entry: it is named on the walkers' side. Turned red by `named_by_walkers` reading the
    /// walkers' and the awaiting names alone.
    #[test]
    fn dissect_name_census_takes_an_ext_name_row_as_the_walkers_name() {
        let walkers: BTreeSet<&str> = ["zid"].into();
        let ext_named: BTreeSet<&str> = ["attachment"].into();
        let awaiting: BTreeSet<&str> = ["crc32"].into();
        for name in ["zid", "attachment", "crc32"] {
            assert!(
                named_by_walkers(name, &walkers, &ext_named, &awaiting),
                "{name}"
            );
        }
        assert!(!named_by_walkers("scope", &walkers, &ext_named, &awaiting));
    }

    #[test]
    fn dissect_name_census_vocabulary_holds_no_key_twice() {
        for table in [OWN_VOCABULARY, AWAITING_WALKER, REASON_NON_NAMES] {
            let keys: BTreeSet<&str> = table.iter().map(|(k, _)| *k).collect();
            assert_eq!(keys.len(), table.len());
        }
    }
}
