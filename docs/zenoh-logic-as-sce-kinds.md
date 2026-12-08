# Can wz's hand-written protocol logic be written as SCE kinds?

The question: wz wants one SCE source set to generate Rust, C11 and C++, with only
a thin platform seam left hand-written. Before any logic moves, the order is (1)
this census, (2) add the kinds SCE lacks, (3) migrate. This document is step 1
for the logic that is not wire layout; the wire layout has its own census,
`docs/zenoh-as-sce-codec-documents.md`.

The per-item tables are in `docs/zenoh-logic-as-sce-kinds/S1.md` to `S6.md`.
This document joins them: it states the method, the totals, one gap catalogue
whose codes replace the slice-local ones, the order SCE work would take, and
what the census found on the wz side.

## 1. Answer

About 577k production lines of hand-written Rust were classified in twelve
slices. 7.3k already run through generated SCE code (A), 84k are expressible
with a kind SCE has today (K), and 214k are blocked (G). The rest is platform
seam (S, 79k), diagnostics (D, 36k) and glue (X, 156k), which do not move or
move by a separate decision. Slices S1 to S6 were taken first (381k lines); S7
to S10 added the C ABI crates, the MCU runtimes and network stacks, and the
crates and files the first six left out; S11 and S12 added the application
frame layer, its replay and the application transport. `crates.md` names a
slice or a reason for every crate, and `files.md` does the same for every file
of the crates a slice reads (section 2, Coverage).

The blocked lines do not need 214k lines' worth of new language. They meet a
small set of missing elements, and one of them dominates: a machine cannot own a
table keyed by a runtime value (U1, 146 rows, in every slice). After it come
text as data (U2a, 63 rows), unbounded data (U10, 53 rows), shared state with a
stated memory ordering (U8, 40 rows in S1 to S6, a request now withdrawn,
section 5), in-flight request tables (U9, 36 rows, most of which reduce to U1),
and JSON documents (U12, 27 rows). A layout known only at run time (U15) is
decided in section 5.1: the shape is a codec document compiled at build, and a
description that arrives at run time is read by a generated interpreter of the
same language.

The first SCE change is SCE ADR 0108, a statechart that holds a table by key as
a bounded map; its Rust part landed on 2026-11-19 and its C11 part is next
(section 5).

The C build reaches the zenoh-pico preset's C ABI first (S7). On the
cooperative path (`wz-capi-pico` over `wz-capi-port` over `wz-capi-coop`) about
12.0k lines are protocol logic, 8.9k of them blocked. Their completion, cancel,
undeclare and close semantics rest on the count of an `Arc` or the order of a
`Drop`; the S7 and S8 Summaries list each place, and the target structure needs
each as an explicit event. The pico doors S12 adds (end-to-end protection,
instance keys, the message catalogue, replay, stream supervision, the
application transport) select `std`, which an `os-zephyr` build refuses
(`crates/wz-capi-pico/src/lib.rs:113`); of them only 137 lines reach the Zephyr
image.

## 2. Method

- **Yardstick.** The kind catalog SCE emits (`sce-codegen kinds`, SCE
  `d44b0fb8`, which contains the wz pin `9ae6a6b6`), with `SCE_FORGE.md` and
  `docs/SCE_ACCEPTED_SUBSET.md` read from SCE `origin/main` (`b7c2558`). A K or
  G row cites the SCE text it rests on.
- **Slices.**

  | Slice | Scope | Rows |
  |---|---|---|
  | S1 | `wz-session-core`: transport, links, scouting, multicast, session lifecycle, `session_actions.rs` | 73 |
  | S2 | `wz-session-core`: query/reply, pub/sub, declarations, keyexpr | 62 |
  | S3 | `wz-session-core`: the rest (passive, dissect, observer, stats, policy, JSON5) | 66 |
  | S4 | `wz-runtime-tokio`: router, routing, session API; `wz-routing-graph` | 95 |
  | S5 | `wz-runtime-tokio`: the rest (link pipelines, shm, storage services, config); `wz-session-mcu`; `wz-runtime-coop` | 93 |
  | S6 | the `wz-zenoh*` crates; `wz-storage`, `wz-admin`, `wz-ext-pubsub`, `wz-auth`, `wz-access-control` | 93 |
  | S7 | the zenoh-pico preset's C ABI: `wz-capi-pico`, `wz-capi-port`, `wz-capi-coop`, `wz-capi-core` | 106 |
  | S8 | the zenoh-c preset's C ABI: `wz-capi-c` | 73 |
  | S9 | MCU and hosted runtimes, links, network stacks, TLS, time: 26 crates | 87 |
  | S10 | application framing, bridges, the demo, and the files S1 to S6 left out | 85 |
  | S11 | the application frame layer (`.proto` schemas, instance keys, the message catalogue, end-to-end receive and send, segment joining) and its replay, with the SCE documents written for them | 38 |
  | S12 | the application transport, stream supervision and key ids in the session core and both runtimes, and the zenoh-pico doors to S11's code | 44 |

  S7 to S10 were added on 2026-11-20, after the owner ruled that all protocol
  logic is to be in SCE and that the C build is the zenoh-pico preset, and read
  SCE's text at `origin/main` `e7640cec53`. S10's
  rows for files S5 and S6 already counted inside larger rows (A 151, K 902,
  S 606, X 538 lines) are left out of the totals. S11 and S12 were added the
  same day, against SCE `origin/main` `4d3c9309e02`, and the file-level pass
  below added S6 rows 94-95 and S10 row 85 and cited each file in S6's coarser
  rows.

- **Coverage.** `docs/zenoh-logic-as-sce-kinds/crates.md` has a row for every
  crate: the slices that read it, or an exclusion with its kind and reason.
  `docs/zenoh-logic-as-sce-kinds/files.md` has a row for every tracked `.rs`
  file under `src/` of a crate a slice reads: the slices one of whose rows cites
  it, or an exclusion (`test`, `generated`, `scope`) with its reason.
  `scripts/lib/logic_census_coverage_gate.py` holds both tables to the tree, so
  a new crate or a new file is a red until it is placed. The file level was
  added when the crate level was found passing over about 45k lines no row
  cited: S7 named `wz-capi-pico` and never reached its newer doors, S6 cited a
  few files of rows that count whole crates, and the application transport had
  no row at all.
- **Not classified.** The analyzer (`wz-capture` and the crates that follow it),
  whose place in the migration is a separate decision; test, build, binding and
  example crates (each named in the table); test code and `#[cfg(test)]`
  modules; codec layout.
- **Classes.** A: already generated SCE code that wz uses. K: expressible with
  an existing kind. G: blocked, with a gap code. S: platform seam by design.
  D: diagnostics. X: glue, re-exports, configuration plumbing.
- **Unit.** One row per responsibility (a table, a decision procedure, a state
  machine, an algorithm), with its wz `path:line`. Rows that hold a deliberate
  fix (an ordering rule, a race, an upstream divergence) say so; those are the
  places a migration can lose behaviour.
- **Checks on the census itself.** All 187 distinct `crates/...rs:N` citations
  in the six tables point at an existing file and line; two sampled rows were
  read against their source. The SCE claims most rows rest on were read in SCE's
  own text: a `sce-static` statechart has no bounded-collection variable; a
  lookup keyed by a text is refused; `list<T>` holds fixed-width numbers and
  `bool`; a record's string has one write (from a literal or another record's
  field) and one comparison, and a `bytes` field is refused (`SCE_FORGE.md`,
  §4.12 records); only algorithms are called from an algorithm body; `sce:extern`
  appears nowhere in SCE's documents (it is a proposal in this repository's
  `docs/rfc-sce-protocol-synthesis.md` §5.I).
- **Row ids.** A row is cited by its slice and id (`S7 row 216`). The ids the slices held
  on 2026-12-07 stay; a row added after takes a name, lowercase words joined by `-`
  (`S7 row driven-reader`), because the next number on a lane's base is the number another
  lane takes in parallel. `scripts/lib/doc_rows.py` holds the ids and merges the slices by
  their rows, so two lanes' new rows at the end of one table merge with no conflict.
- **Counting.** Line counts are approximate. S2 counts code lines only; the
  other slices count production lines including comments. One G row may carry
  several gap codes, so lines are not summed per gap; rows are counted.

## 3. Totals

| Class | Lines | Share |
|---|---|---|
| A | 7,341 | 1 % |
| K | 84,276 | 15 % |
| G | 214,326 | 37 % |
| S | 78,928 | 14 % |
| D | 36,220 | 6 % |
| X | 156,378 | 27 % |
| Total | 577,469 | |

| Slice | A | K | G | S | D | X |
|---|---|---|---|---|---|---|
| S1 | 45 | 10,871 | 40,472 | 6,581 | 2,697 | 10,424 |
| S2 | 169 | 6,412 | 21,470 | 1,662 | 463 | 3,590 |
| S3 | 184 | 4,174 | 4,058 | 281 | 16,588 | 9,035 |
| S4 | 3,513 | 5,352 | 46,356 | 6,609 | 4,610 | 9,431 |
| S5 | 870 | 11,800 | 24,180 | 30,100 | 980 | 9,750 |
| S6 | 0 | 16,637 | 25,263 | 6,829 | 5,133 | 34,660 |
| S7 | 0 | 3,889 | 22,506 | 5,565 | 1,587 | 25,712 |
| S8 | 0 | 10,624 | 3,438 | 2,766 | 1,294 | 24,631 |
| S9 | 2,452 | 4,147 | 6,393 | 13,655 | 1,497 | 4,986 |
| S10 | 108 | 7,976 | 10,132 | 2,744 | 1,371 | 17,923 |
| S11 | 0 | 1,477 | 8,219 | 322 | 0 | 349 |
| S12 | 0 | 917 | 1,839 | 1,814 | 0 | 5,887 |

S11's and S12's A rows are SCE documents (447 and 185 SCXML lines) that wz's
Rust calls through `out/`; the table counts Rust, so their A is 0 here, and the
Rust that calls the generated code is counted in the rows around it.

S7's G is mostly `wz-capi-core` (13.6k), the tokio engine that zenoh-pico's
default build and the zenoh-c ABI share; it is not on the cooperative path. Of
S9's G, 4.9k lines are `wz-tls-record`, the analyzer's offline TLS and QUIC
decryption, which belongs with the analyzer's decision. S8's and S7's X is the
marshalling of the C structures, by value in pico's case.

S1's A count is the hand-written binding around eight generated statecharts
(1,296 SCXML lines); the statecharts' behaviour is carried by host actions,
of which `session_actions.rs` alone is about 16.8k lines. Of S6's K, 9,176 lines
are `wz-zenoh-codec`, a hand copy of upstream `zenoh-codec` that does not use the
generated `out/wz-codecs`.

## 4. Gap catalogue

Each slice named its gaps with letters of its own, and two letters collided (R
means a codec call in S3 and text operations in S6). The codes below replace
them; section 4.1 maps each slice's letters.

| Code | Missing element | Rows | SCE evidence |
|---|---|---|---|
| U1 | A table keyed by a runtime value (id, zid, keyexpr, name) that a machine owns and mutates: bind, replace, unbind, lookup by key, a counted refusal when full | 146 (S1 12, S2 21, S3 1, S4 34, S5 14, S6 18, S7 28, S8 3, S9 6, S10 3, S11 3, S12 3) | a `sce-static` statechart has no bounded-collection variable; statechart `list<T>` variables append, clear and read by index only; `bounded-collection` addresses entries by handle. SCE ADR 0108 answers it, landed on the Interpreter, Rust and C11; section 7.4 reads the rows whose only gap it is. At the pin `ac5e3072e04` (2026-12-08): ADR 0154 (accepted 2026-12-05) keeps a map's slots in storage its host lends, sized at run time, and names each entry's slot; Rust's `Lent` and `LentIndexed` storages and the 64-bit `SlotIndex` are in it, as is ADR 0108 D4's `Linear` storage |
| U2a | Text as data: parse, produce, slice and compare texts (locators, keys, selectors, ACL subjects) | 63 (S1 8, S6 15, S7 20, S9 3, S10 6, S11 5, S12 6) | a record's string has one write and one comparison; `list<T>` refuses a string element. At the pin `ac5e3072e04` (2026-12-08): a list of bounded texts is accepted (item 4a (iv)); ADR 0163 (accepted 2026-11-29) reads and prints a text by one grammar checked to read it one way in linear time, and the reader's half is built on Rust (the automata, the walker, `<sce:lift codec>`); the printer is not |
| U2b | A table keyed by a text | 22 (S5 4, S7 3, S8 2, S9 1, S10 4, S11 6, S12 2) | a lookup keyed by a text is refused; ADR 0108's map admits a text key. At the pin `ac5e3072e04` (2026-12-08): the key's text is read by ADR 0163's grammar, as U2a's |
| U3 | A record or list element that holds bytes, a list or a collection | 20 (S1 5, S4 8, S7 1, S8 3, S11 3) | a record's fields are fixed-width numbers, `bool`, `enum:` or a bounded string. A bounded `bytes` field is accepted (SCE `docs/SCE_ACCEPTED_SUBSET.md`, "A byte string"), which S1 to S6 read as refused; section 7.4 reads the 20 rows again |
| U4 | A statechart or algorithm step that encodes or decodes a codec value and branches on the result | 11 (S1 9, S3 1, S10 1) | calls are defined between algorithms only; no text lets an algorithm call a codec. Answered by the boundary binding (section 5). Requested of SCE on 2026-12-08 as a codec call from a machine or an algorithm, taken up as SCE ADR 0205; not in the pin |
| U5 | Recursive data: keyexpr trie, JSON5 value tree, persistent-map trie, shm `AllocPolicy` tree | 21 (S3 1, S4 3, S5 6, S6 7, S8 1, S11 3) | no tree kind exists; `docs/rfc-sce-protocol-synthesis.md` §5.H deferred it. At the pin `ac5e3072e04` (2026-12-08): ADR 0164 (accepted 2026-11-29) declares a recursive type in one document, a value a tree of at most its bound of nodes in an arena by index; only the record has landed, nothing of it is built, and its C11 arena's proof tool waits for the owner (its D12) |
| U6 | A general graph: shortest-path trees, reachability, removal of detached nodes | 9 (S4 7, S11 2) | no kind holds a graph. At the pin `ac5e3072e04` (2026-12-08): ADR 0165 (accepted 2026-11-29) declares a graph as a relation over a machine's tables, its searches statements of one proved library; of it only step 2 is built, one total order of keys (`sce-portable-bytes` `compare`, proved) |
| U7 | A bounded pool of statechart instances routed by a runtime key | 10 (S1 4, S7 5, S12 1) | the reassembly, multicast and peer-table routers stay in Rust for this |
| U8 | State shared across execution contexts with a stated memory ordering: locks, RCU snapshots, atomics protocols, fences between lanes | 40 (S1 7, S2 2, S4 20, S5 6, S6 5) | `queue` and `broadcast-log` state their guarantee for their own element only; no `sce:extern` for atomics or fences. Withdrawn as a request (section 5); S7 to S10 classify such state by what it is, behind a door |
| U9 | Many requests in flight, each with its own deadline and cancellation; executor `select` loops | 36 (S1 2, S4 14, S5 2, S6 6, S7 12) | see 4.2: a single deadline is expressible; the table of in-flight requests is U1 |
| U10 | Unbounded data: growable buffers, payload arenas, caches, reorder buffers | 53 (S2 1, S3 1, S4 10, S5 11, S6 8, S7 2, S8 3, S9 5, S10 4, S11 6, S12 2) | AP may hold it; on MCU it is a permanent constraint (`ARCHITECTURE.md` §2.3). Section 5.0 gives every collection a bound in its type and leaves its storage to the deployment; At the pin `ac5e3072e04` (2026-12-08): ADR 0108 D4's storages and ADR 0154's lent storage, sized at run time, are in it |
| U11 | A value-returning host or library function inside a step: HMAC, SHAKE/keccak, lz4, RSA, xxh3, SipHash, RFC 3339, float formatting, a logarithm | 20 (S1 6, S3 1, S4 2, S5 1, S6 5, S9 4, S10 1) | only a procedure's `<sce:helper>` returns a host value; `sce:extern` is absent. SCE ADR 0109 D5 to D7 answer part of it |
| U12 | A JSON / JSON5 document used as data (configuration, admin replies, profiles) | 27 (S5 10, S7 2, S8 1, S10 11, S11 3) | no codec encoding is JSON; `text-template` has no list or record hole. At the pin `ac5e3072e04` (2026-12-08): ADR 0163 derives JSON from a type as a grammar, and ADR 0185 (accepted 2026-12-03) prints a schema's value as that JSON; neither the JSON reader nor the printer is built, only the crate `sce-json-text` the runtime's JSON writers delegate to |
| U13 | A step that reads a value another component computed in the same macrostep (Q), or a host effect per element of a collection (I) | 6 (S3 5, S9 1) | `<sce:action>` returns only whether it ran; `<sce:action>` inside `<foreach>` is refused. At the pin `ac5e3072e04` (2026-12-08): ADR 0167 (accepted 2026-11-29) carries the value as an internal event's data and declares a host effect inside `<foreach>`; nothing of it is built |
| U14 | A document generic over the application's types | 1 (S3) | `docs/rfc-sce-protocol-synthesis.md` §5.G deferred it. At the pin `ac5e3072e04` (2026-12-08): ADR 0166 (accepted 2026-11-29) lets a document take types and bounds as parameters, checked once under their classes, each import generating its instance; steps 1 to 4 and step 5's generation on the Rust lane are built, and every other lane refuses an instance by name. A root document is instantiated by `--type-arg`, with no allocator under `--no-std`. Its row, and S6 row 115 added after the counts, still wait for U10, and for the application's own build to instantiate the document over its types (two gaps requested of SCE on 2026-12-08: a record class that walks a record's fields, and on Rust the call of an algorithm that returns a byte string) |
| U15 | A wire layout known only at run time: a header whose widths, byte order, masks, marks and CRC model arrive as a profile on every call, or a `.proto` schema a deployment hands over at run time | 7 (S10 4, S11 3) | a codec fixes each field's offset, size and order in the document; nothing in SCE reads a layout description at run time. Decided in section 5.1: the shape is a codec document compiled at build, a run-time description is read by a generated interpreter of the same language. At the pin `ac5e3072e04` (2026-12-08): ADR 0180 (proposed 2026-12-02, steps 2 to 5 built) makes a codec a static table of its value's layout, read and written by one interpreter, from the plan its printed form comes from; a description read at run time (item 8) has no record yet |
| U16 | A queue or pool whose capacity is a run-time value (a C program states a channel's capacity when it makes it; W4's lend book) | 7 (S7 1, S11 5, S12 1), and W4 | a `queue` is bounded at build, segmented or intrusive. Requested of SCE on 2026-12-08 as storage sized at run time and lent by the host, taken up as SCE ADR 0206; not in the pin |
| U17 | A full queue that drops the newest or evicts the oldest, with one consumer that removes and several producers | 3 (S7 1, S8 1, S11 1) | a `queue` gives back only its oldest element, and `overwrite-oldest` was refused on it; `broadcast-log` forgets its oldest but is read without removal, with one producer |
| U18 | A post from a thread that is not the machine's owner whose effects must be applied before the posting call returns (zenoh-c runs a session's delivery to itself inside the call) | 1 (S8) | ADR 0084: "no input waits for a macrostep"; only start, stop and the destructor wait |
| P | Expressible, but the generated form would break a measured or stated performance property | 23 (S1 2, S2 8, S3 1, S4 7, S5 1, S6 1, S7 2, S10 1) | each row cites the measurement or `docs/query-answer-path.md` |
| L1 | The codec census's L1 (a body chosen by an extension's identity) | 1 (S2) | `docs/zenoh-as-sce-codec-documents.md` |

### 4.1 Slice letters to catalogue codes

| Slice | Letters |
|---|---|
| S1 | M→U1, H→U2a, R→U3, W→U4, N→U7, C→U8, A→U9, F→U11, P→P |
| S2 | M→U1, H→U10, C→U8, P→P, L1→L1 |
| S3 | M→U1, H→U10, T→U5, R→U4, Q/I→U13, N→U14, F→U11, P→P |
| S4 | M→U1, L→U3, T→U5, N→U6, C→U8, A→U9, H→U10, F→U11, P→P |
| S5 | M→U1, L→U2b, T→U5, C→U8, A→U9, H→U10, F→U11, J→U12, P→P |
| S6 | M→U1, R→U2a, T→U5, C→U8, A→U9, H→U10, F→U11, P→P |

S7 to S12 use the catalogue codes. The elements they found missing are U15 to
U18.

### 4.2 What is not a gap

- **A single deadline.** A delayed `<send>` waits in the machine's own
  scheduler and a `<cancel sendidexpr>` removes it; a host that owns the clock
  drives it with `<machine>_init_with_clock` and `<machine>_advance_time_ms`
  (`docs/SCE_ACCEPTED_SUBSET.md`). The host-owned clock is present at the wz pin
  (C templates `state_machine.h.jinja2`, Rust runtime `clock.rs`). wz arms no
  statechart timer today because its no-std `NoOpHal` clock never advances
  (S1); that is a wz wiring choice, so S1 rows 19-20 are K. What remains of U9
  is the table of in-flight requests, which is U1.
- **`<parallel>`.** `crates/wz-runtime-tokio/src/multicast_glue.rs:16-17` says
  the SCE surface has no `<parallel>`. The pinned subset lists it as a core
  construct, so the three parallel regions that file realises in a host loop
  are not blocked by the language.

## 5. The target structure and the order of the SCE work

The owner ruled on 2026-11-19 that all protocol logic is to be in SCE documents,
and that the C build has to be the zenoh-pico preset only, for now. The
structure below was recommended for that goal with cost ignored, accepted by the
owner, and agreed by the SCE session the same day. The census rows are read
against it.

1. **A sans-I/O core.** The protocol is a deterministic, single-threaded set of
   machines and algorithms, generated for Rust and for C11 from one source set.
   It performs no I/O and reads no clock of its own.
2. **Parsing at the boundary.** Bytes that arrive through a door are decoded by
   a bound codec into a typed schema event before any machine sees them, and a
   `<send>` of a bound schema is encoded on the way out. Text (locators,
   selectors, configuration keys, `.proto` files) is read by a text-grammar
   codec in the same place.
3. **Concurrency in the seam only.** Every input reaches a machine through
   SCE's inbox and processor door (SCE ADR 0084). No lock or atomic guards
   protocol state; a lock whose only job is to guard it disappears with this
   structure, and what stays is the door.
4. **Lifecycles as explicit events.** A completion, an undeclare order and a
   close are events a machine receives, not the count of an `Arc` or the order
   of `Drop`. The C ABI's semantics today rest on both (S7, S8).
5. **N-version testing.** The Rust and C11 emissions run the same traces, with
   zenoh-pico as the oracle for the preset. The C header is generated from one
   interface description, with its layout pinned.

What this changes in the catalogue of section 4:

- **U4** is answered by a boundary binding (item 2), not by letting a step call
  a codec. The binding reuses the declaration of SCE ADR 0102 §1.3 and the door
  of ADR 0084; the lend-in-place encode W4 and W5 need is decided with it.
- **U2a and U2b** are answered by a text-grammar codec: a format of its own,
  ABNF-like and refusing by rule, not an extension of the content-line encoding.
- **U8** is no longer a request for the language. Its rows move behind a door
  (item 3); the state the lock guarded is classified by what it is, usually U1.
- **U11** is SCE ADR 0109's host operations: random values (D5), a keyed digest,
  HMAC-SHA-256 with its verification (D6), and a key's lifecycle (D7). wz asked
  for SHAKE128 (the initial sequence number) and unkeyed SHA-256 (the credential
  identity) as standard algorithms beside them.
- **U1** is SCE ADR 0108: a statechart holds a table by key as a bounded map,
  and a full table answers `full`.

The order, as the SCE session set it and the owner confirmed it (the boundary
binding before ADR 0100). What has landed was read on SCE `origin/main`
`635dd67664a` on 2026-11-22.

1. **ADR 0108, a statechart's table by key.** Landed through step 7b on
   2026-11-20: the map and the set on the Interpreter, Rust and C11, an
   algorithm's map slot (read or `inout`), and the numerical reference. wz's pin
   moved to `7f52c3d78ee` in Round 4594, which also makes a Rust map's storage a
   parameter of its type (`Inline` or `Heap`). The `Linear` storage wz asked for
   small MCU tables (no hash, no seed) is not on SCE main yet. Section 7.4 reads
   U1's rows against it. It is in the pin `ac5e3072e04` (section 5.2).
2. **The literal-shift fix.** `(1 << m)` typed as the literal's width in every
   backend. Landed on 2026-11-20; a shift count at or past the width is still
   unstated, and wz's are below 64.
3. **A freestanding C11 gate (ADR 0110).** Every fixture compiled and linked for
   a Cortex-M target with no host library, with a per-fixture size ratchet and a
   run under qemu. Accepted on 2026-11-20 and landed through its step 5.
4. **The boundary binding with the lend contract (ADR 0111).** Accepted on
   2026-11-22: a link imported as an event type, a batch split into events with
   the receive pool's slots lent, the send side's stages and idle, a pool whose
   count is a run-time value up to its build bound (U16), and an ask answered
   later (U18). U4, W4 and W5, and the build entry another repository calls (the
   `sce-codegen` command line, a CMake module, a `build.rs` helper) are in it.
   Before its implementation the SCE session put:
   - **4a.** What a value may hold, each found by wz's probes at the pin:
     (i) Rust copies no record with a bounded byte-string field into a map,
     where C11 does; (ii) a statechart variable's record field or element that
     is a list (ADR 0086 §7.3); (iii) a map whose value is a map or a list (ADR
     0108 D10, by D12: a nested place, a write in place, a put of an empty
     container, a seed per depth; queued on SCE with Rust and C11); (iv) a list
     of texts.
   - **4b.** U17's own ADR: a full queue that drops or evicts, with several
     producers.
   - **4c.** U7: a pool of statechart instances by key (ADR 0108's keys with
     ADR 0045's child sessions).
5. **ADR 0100.** The codec census's L1 to L5: a masked tag, refusal by rule,
   fixed values, value ranges, and where a list ends. Then, in this order:
   - **5b. A field over several bit runs, and a word under a mask** (amends ADR
     0095): a field's value is its runs joined in declared order; a mask belongs
     to a declared run of bytes, the word, and is applied after every field is
     placed, so a bit no field owns carries the mask's bit, and decoding undoes
     the mask and reads the fields' bits only.
   - **5c. Derived elements** (extends ADR 0058): a checksum of the Rocksoft
     model over a cover list in the document's order, which need not be the
     wire's; a length over a cover; for each, `on-mismatch` refuse or report,
     a report being a typed verdict in the decoded result; and codec inputs, a
     typed bounded value the caller gives, read by a derived field's expression
     (with `& | ^ << >>`) and folded to a constant when a deployment fixes it.
   - **5d. A `message-catalog` kind**: a typed table over imported codecs whose
     references, uniqueness and ranges SCE checks, generating its tables and row
     types for Rust and C11, a header adapter per message, `const` tables and
     adapter tables of function pointers in read-only memory, and (once item 8
     exists) the descriptor binding 3 reads. W13's single source.
6. **The text-grammar codec ADR.** U2a and U2b.
7. **ADR 0109's C11 lane and SHAKE128.** U11. ADR 0109 builds for Rust and C++
   first (its D0), and opens C11 on wz's request.
8. **A codec document read at run time** (U15's binding 3, section 5.1): the
   descriptor schema, its canonical form ADR 0101's deterministic CBOR; the
   generated interpreter of the encode and decode plan; the differential
   `interpret(descriptor(d), b) == compile(d)(b)` over every byte case of the
   conformance reference; a `protobuf` codec format (varint, tag dispatch,
   unknown fields kept in a bounded list, packed and unpacked repeated fields),
   which a positional layout does not describe; and the build-time `.proto`
   compiler into it.

The SCE session placed 5b to 5d and 8 on 2026-11-20, after section 5.1's
decision and the questions of watching-zenoh-79's catalogue design; items 1 to
7 did not move.

Of the elements this census found missing, U3 is in 4a, U16 and U18 in ADR
0111, U17 in 4b and U7 in 4c. U5, U6, U13 and U14 (trees, graphs, a step
reading another component's value, a document generic over the application's
types) were sent the SCE session for the record on 2026-11-20, to be placed
after the zenoh-pico preset; U10 and U12 were left per preset. The owner's
ruling of 2026-11-28 schedules all six in the forms of section 5.0, and the
SCE session wrote them as ADR 0164 (U5), ADR 0165 (U6), ADR 0167 (U13), ADR
0166 (U14) and ADR 0163 with ADR 0185 (U12); section 5.2 says what of each is
built. U15 is
decided below. U9 is U1 once a single deadline is a statechart timer (section
4.2). P rows are measured one by one when their slice moves.

Of the slices, S7 (the zenoh-pico preset's C ABI on the cooperative engine) and
the MCU rows of S5 and S9 are what the C build reaches first.

### 5.0 Every remaining gap is scheduled, in the textbook form (2026-11-28)

The owner ruled on 2026-11-28, cost ignored, for the structure that is right in the long run
and textbook: what is left of wz is SCE documents and thin seams, so no gap of section 4 is left
"for the record" or "per preset". Each gets the form below, and each is requested of SCE with
its models (ADR 0156: a kind comes with what the model generator reads of it).

- **U10, unbounded data: no collection is unbounded.** Every list, map, queue and buffer has a
  bound in its type, and the deployment chooses its storage (ADR 0108's storage parameter, ADR
  0154's lent slots): fixed storage on an MCU, storage that grows on use on an AP, where the bound
  is a quota checked when it is reached and its refusal counted, as wz's limits already are
  (`deploy/wz-config.toml`). "Unbounded" on an AP is a large declared bound, not the absence of
  one, so one document is the MCU's and the AP's and the model has a finite state space for
  every deployment. `ARCHITECTURE.md` §2.3 stays: an MCU image states small bounds.
- **U12, JSON documents: the schema comes first.** JSON (RFC 8259) and JSON5 are encodings of the
  text-grammar codec (item 6), bound to typed records, unions, lists and maps as the codec
  language binds a wire layout: configuration, admin replies and profiles are typed values with
  a generated reader and printer. A schema written elsewhere (JSON Schema) is imported into a
  document at build, as a `.proto` is (section 5.1, item 4). A value whose type is not known is
  ADR 0101's any-value, bounded, never an untyped tree the logic walks.
- **U5, recursive data: inductive types in an arena.** A recursive record or union is a type of
  the language; its nodes live in a bounded arena addressed by index (no pointer, so the C11 and
  Rust forms are the same and a node is a value the model can hold), and an algorithm over it is
  structural recursion, terminating by the size of what it recurses on. A keyexpr trie is a map
  keyed by a chunk path where that suffices, a recursive type where it does not.
- **U6, graphs: a graph is a relation.** A node table and an edge table (U1's maps) and the
  algorithms over them (reachability, breadth-first search, shortest paths, removal of what is no
  longer reachable) from SCE's standard library, written and proved once. No pointer graph kind.
- **U13, a value another component computed in the same macrostep, and an effect per element.**
  The value travels as the data of an internal event (`<raise>`), so the order is the
  statechart's and no component reads another's state; an effect per element of a collection is
  a declared host effect inside `<foreach>`, ordered by the iteration.
- **U14, a document generic over the application's types.** A document takes type parameters,
  checked once on the document and instantiated at generation, as a Rust generic is
  monomorphized; no erased type reaches the generated code.
- **U2a and U2b, text.** The text-grammar codec (item 6) is a grammar whose parse is total and
  refuses by rule, from which the reader and the printer are generated as a pair held to
  `parse(print(v)) = v`; ADR 0149's automata judge the regular parts.

### 5.1 U15: a layout is a type, with one language and two bindings (2026-11-20)

The owner asked for the structure that is right in the long run with cost
ignored, and left the choice to this track. U15's rows take a frame's layout as
a profile on every call so that a deployment's constants never enter this public
repository (`crates/wz-app-schema/src/e2e_profile.rs:18`); the decision keeps
that, and moves the layout from a value the product interprets to a type the
build compiles.

1. **The shape is written in SCE's codec language.** Which fields a header has,
   their widths, byte order, masks, bit splits and marks, the CRC model and the
   order the CRC covers are a codec document, in the same language as every other
   codec. A deployment whose shape is confidential keeps that document in its own
   repository and generates from it there; this repository holds the language,
   never the shape. This compiled binding is the only one an MCU image or the
   zenoh-pico preset carries. U15's rows become K once the codec language states
   what these headers need (ADR 0095's bit fields, ADR 0100), the cover order
   being an algorithm.
2. **What does not change the shape is run-time data.** A data id, `max_gap`, a
   timeout, a CRC's initial value at a fixed width: a declared record checked
   against a bound fixed at build, as ADR 0108 D3 and D4 treat a capacity.
3. **Where a shape is known only at run time, the description is a message and
   its reader is generated.** An analyzer reading another deployment's capture
   has no build to compile the shape into. There the layout description is a
   message of one fixed descriptor schema, itself a codec document (as protobuf's
   `FileDescriptorProto` describes a `.proto` file in protobuf), and SCE
   generates a bounded interpreter of the codec language for it. Its meaning is
   defined as the compiled binding's: for every document `d` and input `b`,
   `interpret(d, b) = compile(d)(b)`, which is a differential test between the
   two bindings of the kind section 5's N-version testing asks for. It is not a
   kind with semantics of its own, and it is not on an MCU image.
4. **A `.proto` schema is a layout in another language.** A schema compiler
   imports it into a codec document at build time (the role `protoc` has for
   generated code); reading `.proto` text is the text-grammar codec (U2), and
   reading one at run time is binding 3.
5. **A deployment's message catalogue has one source, a document SCE reads**
   (W13). The JSON schema, `scripts/lib/message_catalog.py` and the Rust reader
   are generated from it or removed.

Rejected: a run-time layout kind as the primary form (the census's option (b)).
It is a second codec language with its own semantics and checker, it puts an
interpreter of untrusted layout text on the device, and it configures a frame's
protection at run time where the practice for end-to-end protection (AUTOSAR's
E2E profiles) fixes each profile at integration. Rejected also: keeping the
profile text and checking it at run time against a closed list, which is
binding 3 everywhere with a smaller language.

What it changes: the pico and zenoh-c doors that take profile text at run time
(S12, S8) belong to binding 3, which selects `std` and does not reach the Zephyr
image (section 1); a device build reaches binding 1 through a door generated
for its deployment. Binding 1 rests on ADR 0095 and ADR 0100, and on what
neither states, according to the SCE session: a field may be several bit runs,
its value their concatenation in declared order, and may be carried under a
constant mask, the wire being the value XOR the mask after the runs are joined
(S10 rows 3-5 and 9). That is an amendment of ADR 0095 with one encode-plan step
every lane prints, order item 5b. Binding 3 and the schema compiler are order
item 8, after the text-grammar codec: the identity `interpret(d, b) =
compile(d)(b)` means something only once the language it interprets is whole,
and the interpreter reads the same encode and decode plan every backend prints,
not the document's text, so the differential compares one plan read two ways.

### 5.2 Where the order stands at the pin (2026-12-08)

Read from the records' own status lines and order of work at the SCE pin `ac5e3072e04`
(`vendor/sce`), which SCE `origin/main` was 33 commits past when this was read. A record
accepted is a decision; "built" is what its status line says has landed.

| Item | Record | At the pin |
|---|---|---|
| 1 | ADR 0108, amended by ADR 0154 | The map and the set on the Interpreter, Rust and C11, as in section 7.4; D4's `Linear` storage (no hash, no seed); ADR 0154 (accepted 2026-12-05): Rust's `Lent` and `LentIndexed` storages, sized at run time, and the 64-bit `SlotIndex` that ADR 0111's pool takes too |
| 2 | the literal-shift fix | Landed 2026-11-20 |
| 3 | ADR 0110 | Accepted 2026-11-20, landed through its step 5 |
| 4 | ADR 0111 | Amended 2026-11-28 (a machine asks for a link by one dial per locator; the host ends what it holds explicitly). Built: step 2 (the pool, Rust and C11, the lending form a header of its own), the first part of step 3 (a link's stages, open, append and arm, batches in its pool's slots; the contract observer and the door of host handles, amendment of 2026-12-05) and step 8 (the build entry, amendment of 2026-12-06); step 4's decisions written 2026-12-07. Not yet: the rest of step 3, step 3a (the dial), and steps 5 to 7 (the receive coupling, typed carriage in C11, the drive and the ask) |
| 4a | ADR 0108 D10 and D12, ADR 0086 section 7.3 | (i) a map's record value with a bounded byte string, Rust and C11 (2026-11-22; a Rust map keyed by such a record stays refused); (iii) a map whose value is a map, a set, a list or a record that holds a list, on the Interpreter, Rust and C11; (iv) a statechart's list of bounded texts. (ii) in part: a statechart's record variable and a map's record value may hold a list, and an algorithm reads a record that holds a list only as a parameter, on Rust. Section 7.4 reads U3's rows against it |
| 4b | ADR 0157 (U17) | Accepted 2026-11-28; D2 and D3 built on seven lanes, D4 as far as the grammar, the checker and the Interpreter |
| 4c | (U7) | No record; ADR 0111 names it as this item |
| 5 | ADR 0100, then 5b to 5d | ADR 0100 accepted 2026-11-14. No record at the pin states a field over several bit runs, a derived checksum, or a `message-catalog` kind |
| beside 5 | ADR 0180 (proposed 2026-12-02) | Steps 2 to 5 built: a codec off the hot path is a static table of its value's layout, read and written by one interpreter, from the plan its printed form comes from. It is the interpreter binding 3 (section 5.1) asks for over a table fixed at build, not yet over a description read at run time |
| 6 | ADR 0163 (U2a, U2b, U12), amended by ADR 0185 | Accepted 2026-11-29. Built on Rust: the automata (`sce-rust-regexp`), the crate `sce-json-text`, a grammar's checks and plan, the walker `sce_forge_runtime::grammar::text` and `<sce:lift codec>`. Not yet: the printer, the path, JSON and JSON5 as grammars, and the steps after. ADR 0185 (accepted 2026-12-03, not built) prints a schema's value as JSON |
| 7 | ADR 0109's C11 lane, SHAKE128 | ADR 0109 is built on Rust and C++ (its D0); no record at the pin opens its C11 lane or names SHAKE128 |
| 8 | (U15's binding 3) | No record |
| 5.0 | ADR 0164 (U5) | Accepted 2026-11-29; only the record has landed, and its C11 arena's proof tool waits for the owner (D12) |
| 5.0 | ADR 0165 (U6) | Accepted 2026-11-29; step 2 built (one total order of keys, `compare` in `sce-portable-bytes`, proved) |
| 5.0 | ADR 0166 (U14) | Accepted 2026-11-29; steps 1 to 4 built, and step 5's generation on the Rust lane: an import with arguments generates one unit per instance, which declares no generic parameter; every other lane refuses an instance by name |
| 5.0 | ADR 0167 (U13) | Accepted 2026-11-29; nothing built |

## 6. Behaviour a migration must carry

Each slice's Summary lists the rows that hold a deliberate fix. The densest are
S4 rows 19-22, 27-29 and 89-90 (the last-out final gate, the bounded self-echo
queue, sends held until the lock is released, the deregister grace period,
batched writes, writer-first after 10 ms, RCU publish, drain-not-discard, the
control fence behind staged data). A migrated slice keeps the Rust
implementation as its oracle until those rows have a test that judges the
generated form.

## 7. What this census found on the wz side

Recorded here, not changed: this document changes no code.

- **W1.** `sources/algorithms/keyexpr_includes.scxml` and
  `keyexpr_intersect.scxml` compare two `uint32` ids (`entry_id === target_id`).
  Nothing in `out/` is generated from them and no Rust calls them. Wildcard
  matching is hand-written twice: `wz-session-core` `keyexpr_match.rs` and the
  dynamic programs of `wz-zenoh-keyexpr` (S2 row 1, S6 row 1).
- **W2.** `docs/query-answer-path.md:73` names the KeyFacts scan as an SCE
  algorithm, `sources/algorithms/key_facts.scxml`. No such file has existed in
  this repository's history; the scan is hand-written (S2 row 2).
- **W3.** `wz-zenoh-codec` (9,176 lines) is a hand copy of upstream
  `zenoh-codec` and does not read through the generated `out/wz-codecs` (S6).
- **W4.** The cooperative engine's TX lend book re-implements buffer-pool logic
  by hand instead of using the generated `session_tx_pool_mcu` (S5 row C6).
- **W5.** `sources/links/lwip_udp_scout.scxml` and `lwip_udp_session.scxml`
  generate nothing: `out/wz-link-lwip/` holds only buffer pools. The `link` kind
  has not been exercised in wz (S5 row C5).
- **W6.** `multicast_glue.rs:16-17` states SCE has no `<parallel>`; it has
  (section 4.2).
- **W7.** The `_time` grammar is implemented twice (S6 rows 25 and 80).
- **W8.** `vendor/sce/target/release/sce-codegen` on the build machine that ran
  this census was built at SCE `d3db11c4`, thousands of commits before the pin;
  it refuses every codec with an unbounded `tlv-chain`. A measurement must name
  the binary's revision (`sce-codegen --version`).

### 7.1 What has been done about them (2026-11-19, Rounds 4527 and after)

The list above is the census as taken. This list records what changed since.

- **W2, fixed.** The scan is `sources/algorithms/key_facts.scxml`, returning the
  record of `key_facts_schema.scxml`; `KeyFacts::of` calls the generated
  function, held to the hand-written rule by the existing oracle test on both
  backings. `docs/query-answer-path.md` L0 says what was built.
- **W6, fixed in the prose.** The three places that said SCE has no
  `<parallel>` (`multicast_glue.rs`, `multicast_dispatch.rs`,
  `session_fsm_multicast.scxml`) now say that the document keeps Running a leaf
  by choice. Moving the regions into it is S5 row 47, a K row.
- **W8, a hand run, and a defect found beside it.** No wz script runs
  `sce-codegen` without its provenance check, so the census ran the stale binary
  by hand. Reading the check found that the shell gate
  (`scripts/lib/sce-codegen-oracle.sh`) and `scripts/verify-codegen.sh` named
  the binary at `vendor/sce/target/release` while `scripts/build-sce.sh` and the
  Rust door place it by the artifact-root rule: under a `WZ_ARTIFACT_ROOT` the
  gate read a binary the build never wrote. The library now states the place
  once and the two scripts read it. A hand run uses the binary
  `scripts/build-sce.sh` leaves and names its `--version`.
- **W7, fixed.** The grammar, the RFC3339 reader (humantime's, with its three
  refusals), the resolution and the membership test are
  `crates/wz-session-core/src/time_range.rs`, `no_std` and generic over the
  caller's instant type (a `Clock`), so every sum is that type's own checked
  arithmetic. `wz-ext-pubsub` reads it in wall-clock time; `wz-zenoh-util` keeps
  upstream's types and rebuilds upstream's error texts from the grammar's
  refusal, and the E18 differential test against upstream zenoh-util passes on
  every string of its grid and its seeded draws. The two had differed on a fixed
  start with a negative `;` duration (upstream panics): it now moves the start
  back, as upstream moves a `now()` start, and the range holds nothing. In a
  query that form cannot arrive, since a parameter list splits on `;`.
- **W1, fixed.** The keyexpr matcher is SCE documents
  (`sources/algorithms/keyexpr_*.scxml`): intersects, includes and matches
  read the two key texts, a greedy walk with one backtrack frame where `**`
  stands on one side at most, a dynamic programme with `uint64` rows where it
  stands on both. wz-session-core's `keyexpr_match` and the upstream-shaped
  wz-zenoh-keyexpr both answer through it, so S2 row 1 and S6 row 1 are one
  implementation; the uint32 placeholders are gone. The generated relations
  answer what the hand-written descent answered on every pair of one to three
  chunks over every chunk kind, and the E18 differential tests against
  upstream zenoh-keyexpr pass. Every caller holds the key text now (no chunk
  views), and a Put delivered in place costs the growable backing no
  allocation. A host instrument times it at 1.10 of the hand-written descent
  in one process; the kit reading is the next step.
- **W4 and W5, gaps of SCE, not wz edits.** The lend book needs of a pool what
  the `buffer-pool` kind does not state: a slot count fixed at run time, a
  headroom the lender writes before the slot (the stream length prefix), a
  handle rebuilt from the slot index that crosses the link trait, and shared
  (`&self`) access. The `link` kind's Rust form sends a frame by copy
  (`TxFrame<&[u8]>`), where wz's links lend the transmit slot in place. Both are
  candidates for the catalogue of section 4, for the SCE session to judge.
- **W3, open.** Not yet scoped beyond the census row.
- **W11, fixed (2026-11-22).** A start of the cooperative engine's read task
  that the system gives no thread is answered: the port's start says
  `ReadTaskStartRefused::NoThread`, `zp_start_read_task` returns
  `_Z_ERR_SYSTEM_GENERIC` and `z_open` fails with it and drops the session, as
  zenoh-pico's task creation and `z_open` do where `pthread_create` refuses. It
  had panicked, and `zp_start_read_task` caught no panic, so the process
  aborted; `z_open` ignored the start's answer.
- **W9, fixed (2026-11-22).** Upstream installs a listener and then reports the
  history (`zenoh/src/api/session.rs` @ `for transport in self.runtime().get_transports() {`),
  so a face that comes up between the two can be reported twice and none is
  lost. wz reported the history first and then installed its watch, so such a
  face was lost, and one that went down there was reported up and never down.
  The zenoh-c ABI's listeners now install the watch first, as upstream does, and
  hold what it is told while the history is reported, reporting it after in
  order, as the zenoh-pico ABI's listeners already did.
- **W10, fixed (2026-11-22).** `wz-ap-demo-app`'s `register_bindings` restated
  the sidecar's two rows by hand, so its dynamic registry and the generated
  static dispatch agreed only by inspection. The switchboard generator now also
  writes the parsed sidecar as a value (`out/wz-ap-demo-app/switchboard_spec.rs`),
  from the same parse as the dispatch, and `register_bindings` hands it to
  `SwitchboardRegistry::apply_spec`, which owns the mapping from a document row
  to a registry row. The demo reads no YAML at run time.
- **The reset-generation pilot (S2 row 30 and S5 row M5), half done.** The rule
  is `sources/algorithms/take_generation.scxml`, an algorithm that takes the
  table `inout` (SCE ADR 0108, a `map<record, uint64>` keyed by the zid as its
  two halves) and answers taken, duplicate or no room.
  `wz-session-core::reset_generations` holds it in a `ResetGenerations<N, S>`,
  whose map storage `S` is a type (SCE ADR 0108, D4), not a feature of the
  build (Round 4594, SCE `7f52c3d78ee`). The heap profile's `lifecycle_query`
  answers through it in `Heap` storage (row 30), its bound one no node reaches
  and its seed the host's entropy. The fixed-memory profile's connect manager
  (row M5) still holds its `FixedVec`. Moved onto the map in `Inline` storage it
  is all zero bytes in `.bss`, and it costs the `zephyr-admin-fixed-tls` image
  2,288 bytes of text and 96 of data, 1,480 of them the map's hashing (SipHash
  and its probe), for a table of two peers that a linear search reads for less;
  the kit's text and stack gates refuse it. The move waits for a map of a small
  bound without a hash, asked of the SCE side; the three client images are
  unchanged by it.

### 7.2 What S7 to S10 found (2026-11-20)

Recorded, not changed.

- **W5, in detail.** Generating the two `sources/links/lwip_udp_*.scxml`
  documents as written would not give the hand-written link (S9). Both name the
  transport Frame body as their framer, where a session datagram is a batch of
  whole transport messages and a scouting datagram is a bare scouting message.
  The session document says `block` where the code drops and counts in both
  directions. The documents bind none of the six generated pools the link uses,
  and the `link` kind's Rust form sends by copy where wz lends in place.
- **W9, a race to check.** With `history`, zenoh-c's event listener lists the
  connected faces and only then installs its watch (S8 row 44). A face that
  comes up between the two is reported by neither, and one that goes down there
  is reported up and never down. Not yet compared with upstream's order.
- **W10, a hand copy.** `wz-ap-demo-app`'s `register_bindings` restates the two
  binding rows of the generated sidecar for the dynamic registry (S10 row 29).
- **W11, a divergence from pico.** Where the system gives the cooperative C ABI
  no thread, it panics; zenoh-pico returns `_Z_ERR_SYSTEM_TASK_FAILED` (S7 row
  17).

### 7.3 What S11 and S12 found (2026-11-20)

Recorded, not changed.

- **W12, two counter rules.** The end-to-end stream sender's
  `Rollover::Wrap` returns to 0 and the segment sender's `Rollover::Restart`
  returns to its first value; both are hand-written beside each other (S11,
  S10 row 8). The receiver's step and verdict are generated
  (`e2e_counter_step.scxml`, `e2e_counter_verdict.scxml`, S11 row 7), so the
  judge S10 row 2 read as hand-written now calls them for that part.
- **W13, the catalogue three times.** A deployment's message catalogue is
  stated as a JSON schema, generated into static tables by
  `scripts/lib/message_catalog.py`, and read again by the Rust reader
  (`crates/wz-app-frame/src/message_catalog.rs`); SCE generates none of the
  three (S11).
- **W14, a stale count.** `xtask regen` says it emits "12 statecharts + 2
  algorithms" (`xtask/src/main.rs:556`); it emits 13 statecharts and 24
  algorithms (S11).
- **W15, callbacks under a door's lock.** The stream supervisor's loss callback
  and the replay subscriber's delivery run inside the C door's own lock, where
  the engine never runs a C callback under its lock (S7 row 6). Both doors
  state it as their contract (S12 rows 13 and 41).

### 7.4 U1's rows and U3's rows against SCE at the pin (2026-11-22)

Read at wz's pin `7f52c3d78ee`, where ADR 0108's map and set run on the
Interpreter, Rust and C11 (section 5, item 1). What the pin accepts was checked
in `docs/SCE_ACCEPTED_SUBSET.md` ("Map and set variables" to "An algorithm's
map slot") and, for the shapes in doubt, by `sce-codegen check` on probe
documents. Each row's code was read again at today's lines; several of the
slices' line numbers have moved.

**The 51 rows whose only gap is U1** (S1 to S6 by their letter M, S7 to S12 by
the code; 17,930 lines).
| Verdict | Rows | What decides it |
|---|---|---|
| Fits now: 31 | S1 55, 68; S2 7, 8, 9, 10, 14, 17, 21, 27, 30, 32, 37, 39, 43; S4 25, 26, 55; S5 41, M2, M4, M5, M17; S7 3, 4, 10, 13; S8 53; S9 9; S10 22; S11 2 | Every table is a `map<K, V>[N]` or `set<K>[N]` of accepted keys and values, written by put, remove and clear and walked in first-put order; callbacks, sinks, handles and sockets stay in a host table under the same key. S2 30's AP rule is already generated (section 7.1) and S5 M5 waits for its MCU move. S5 41 and S5 M17 own no keyed table (two slots; pools of host objects), so U1 was a misreading for them. S5 M2 needs its key, `Endpoint(slot) | Node(zid)`, written as a record of a kind and its fields. S7 3's bound is a configured `max_faces`, so its `N` is a build constant at least the configured value. S7 13 states its bound since W16's first table (below): a `map<record:FinalKey, record:FinalHold>[N]` and a `set<record:FinalKey>[N]`, checked by a probe at the pin (Rust and C11 ok). S7 10 and S2 39 state theirs since W16's second and third tables (below), and S1 55, S2 7, S8 53 and S10 22 since its fourth to seventh (below) |
| Waits for a nested value, item 4a (iii): 6 | S1 47; S2 34; S4 23; S5 61; S7 52, 76 | A value holds a set, a map, a queue or an optional list: the member scope's three sets (S1 47, which also runs one machine per member, U7), the consolidation cache inside each pending query (S2 34), a hat's own tables (S4 23), a request's optional path list (S5 61), a listener's replay queue (S7 52), a match's set of faces and a face's map of matches (S7 76) |
| Retires with the tokio engine: 2 | S2 44; S4 58 | Tables of the tokio engine's session alone, which row T9 of `docs/design/tokio-engine-exit.md` retires with `wz-runtime-tokio`; the cooperative engine does the same work in bounded tables (W16) |
| Waits for the router's table bounds: 1 | S4 24 | Fits the map; it holds one entry for each declaration the router's tables hold, and those tables state no bound yet (W16) |
| Reads a minimum by deadline: 3 | S2 31, 42; S7 18 | `next_deadline_ms` and the ticker's next due take the least deadline. A walk folds it (a P row to measure); S2 31 also lets two pending queries share a request id, which one key cannot hold, and S7 18 states no bound |
| Walks in key order: 4 | S2 41; S4 61; S5 17, 57 | The accepted walk is in first-put order. S5 57 puts the protocols on the wire in ascending order and S2 41 drops a lost link's tokens lowest id first, with a second map kept in step; S4 61 and S5 17 order replies and admin leaves by key. S5 17 and S5 57 state no bound either. A walk in key order was requested of SCE on 2026-12-08, taken up as SCE ADR 0207; not in the pin |
| Has a key the pin does not accept: 2 | S1 61; S4 73 | A key that is a sum type carrying data (`PeerKey`, `MeshDialKey` with an address or a path) needs a record encoding first; S1 61 also holds a generated machine in every entry (U7) and walks its keys in order |
| Reads entries by place: 1 | S7 8 | The declaration replay finds the n-th entry of a kind and moves every face's cursor when one is inserted or removed; a map reads by key only |
| Owns no table yet: 1 | S8 47 | A chunk's holders are an `Arc`'s strong count; a machine needs a chunk id the host mints and a bound on live chunks |

- **W16, tables with no bound.** Nine keyed tables state no limit on how many
  entries they hold (section 7.4): the link book (S1 55), the namespace ingress
  sets (S2 7), the matching watches (S2 39), the declaration sync (S2 44), a
  face's declaration numbers (S4 24), the matching interests (S4 58), the
  cooperative engine's interests, write filters and match listeners (S7 10),
  the C ABI's SHM client storage (S8 53) and the mesh client's held
  declarations (S10 22). The tenth, the cooperative engine's held
  `ResponseFinal`s (S7 13), read `caps.rs`'s `MAX_PENDING_FINALS` nowhere. Since
  2026-11-22 it is held to the session's `MAX_PENDING_FINALS`, and a request
  with no row left is refused before its callback runs, with no reply and no
  Final, as zenoh-pico refuses a query it cannot build and as the session
  core refuses a request it cannot owe a Final for. S7 10's tables are rows of
  the session's one table set: the write filters held to `MAX_PUBLISHERS`,
  `MAX_QUERIERS` and the key listeners' rows, their Interests one per filter
  at most, the matching listeners to `MAX_MATCHING_LISTENERS`
  (`crates/wz-session-core/src/session_tables.rs` @
  `pub const fn write_filters(&self) -> usize {`). S2 39's watches, those
  of a heap session's publishers and queriers together, are held to the same
  `MAX_MATCHING_LISTENERS`, and a listener past it is refused before its
  watch or its Interest (`crates/wz-session-core/src/observer.rs` @
  `pub fn admits_matching_listener(&self) -> bool {`). The link book (S1 55)
  holds the rows `admitted_links` reserves, the dial and the `MAX_FACES` and
  `MAX_ACCEPT_PENDING` a node's limits state, and gives a link past them no row
  (`crates/wz-session-core/src/link_admission.rs` @
  `pub fn admitted_links(limits: &SessionLimits) -> Quota {`); where a heap
  build leaves either open, the tokio runtime's accept loop holds zenoh's
  `max_sessions` and `accept_pending`. The namespace ingress (S2 7) remembers
  the declarations it drops up to `MAX_REMOTE_DECLS` of a kind, the interests
  up to `MAX_INBOUND_SUB_INTERESTS` and the definitions it parks up to
  `MAX_PEER_KEYEXPR_ALIASES`; past a bound the message is dropped all the same
  and its withdrawal reaches tables that hold nothing under its id
  (`crates/wz-session-core/src/namespace.rs` @
  `fn remember(set: &mut HashSet<u64>, id: u64, quota: Quota) {`). zenoh-pico
  has no namespace to compare with. The C ABI's SHM client storage (S8 53)
  resolves at most `SHM_PROTOCOL_SLOTS` protocols, the slots of the auth
  segment that lists them, and a list that resolves to more is refused with
  `Z_EINVAL`. The mesh client's held declarations (S10 22) are kept only for a
  declaration its session admitted, so they are held to the session's
  `MAX_SUBSCRIPTIONS`, `MAX_LIVELINESS_SUBSCRIPTIONS` and `MAX_LOCAL_TOKENS`
  together (`crates/wz-mesh-client/src/lib.rs` @
  `fn keep(held: &mut HashMap<u64, Box<dyn Any>>, next_id: &mut u64, what: Box<dyn Any>) -> u64 {`).
  Three remain, and two of them are given no bound, since they leave with the
  engine that holds them. The declaration sync (S2 44) and the declaration
  cache it waits beside exist only under wz-session-core's
  `session-reconnect`, which only the tokio engine turns on
  (`crates/wz-runtime-tokio/Cargo.toml` @ `session-reconnect = [`);
  wz-router-core names it for the sessions of its own tests alone. The
  matching interests (S4 58), which `declare_publisher` and
  `declare_querier` take with no way to refuse, are a table of the tokio
  session. Both retire with `wz-runtime-tokio` at row T9 of
  `docs/design/tokio-engine-exit.md`. The cooperative engine does their work
  in bounded tables: each link's replay of the session's declarations
  (`crates/wz-capi-coop/src/engine.rs` @
  `pub fn declarations_synced(&self) -> bool {`) and one Interest for each
  write filter (S7 10). The third, a face's declaration numbers (S4 24),
  holds one id for each declaration the router's tables hold, and
  wz-router-core states no bound on those tables; its bound waits for theirs,
  a design of the router's table limits, as S7 3's bound waited for a
  configured `max_faces`.

**U3's 20 rows.** Read with a bounded byte-string field accepted, which S1 to S6
read as refused, and checked by probes: a list of records with a `bytes[16]`
field passes on every lane; a map whose value is such a record passes on C11 and
is refused by Rust; a statechart record with a list field, a map whose value is a
map, and a map whose value is a list are refused on every lane.

Read again at the pin `ac5e3072e04` (2026-12-08) from SCE's ADR 0108 (D10, D12)
and ADR 0086 section 7.3, not probed. (i) landed on 2026-11-22 and is in every
wz pin since `2d736122d01`: a map's value may be a record with a bounded byte
string on Rust and C11, and a Rust map keyed by such a record stays refused.
(iii) is in the pin: a map's value may be a map, a list or a record whose field
is a list, on the Interpreter, Rust and C11 (D12); a record whose field is a map
is no such value, and a list whose element is a map stays refused. (ii) is in
the pin in part: a statechart's record variable and a map's record value may
hold a list, and an algorithm reads a record that holds a list only as a
parameter, on Rust; a list whose element is such a record, and an algorithm's
local, return or optional of one, stay refused. None of what stays refused is
on SCE's `origin/main` past the pin on 2026-12-08, so those rows wait for SCE,
not for a pin move: SCE took them up on 2026-12-08 as a revision of ADR 0108.

| Rows | What they hold | Leaves U3 with | Besides U3 (section 4) |
|---|---|---|---|
| S1 8, 13, 16; S7 72; S8 31, 61; S11 15, 35 | A record with a bounded byte string and no list | Now, as a list element and as a map value (4a (i), in the pin); a row that would key a Rust map by such a record waits for SCE (ADR 0108 revision) | S1 8: U4 (S1's W, the actions build and send codec messages; SCE ADR 0205) and U11 (S1's F, the cookie's HMAC). S1 13: none in its row; the logic left is the chain's encode, U4. S1 16: U11 (the methods' host crypto) and U4 (the envelope is a codec). S7 72: P (the fan-out's measured send path) and U10 (a payload of no bound). S8 31: U10 (replies per callback and their payloads have no bound). S8 61: U10 (parked while a query is open) and the walk in timestamp order, which a map does not give (section 7.4, "Walks in key order"; SCE ADR 0207). S11 15, 35: U16 (the count and the room of each are run-time values in the caller's storage; SCE ADR 0206) |
| S4 72 | A record with a list field, as a map's value (a Hello's locators under its zid) | Now (4a (ii) in part, in the pin) | None: U1 is in the pin (section 4, U1) |
| S1 58, 63; S4 48, 49, 60 | A list whose element is a record with a list field (decoded Hellos with their locators; filter and rule lists whose rules hold lists) | The rest of 4a (ii), not on SCE's `origin/main`: waits for SCE (ADR 0108 revision) | S1 58: U4 (S1's W; SCE ADR 0205). S4 48, 60: U8 (S4's C, state shared across contexts). S1 63, S4 49: none |
| S4 13; S8 59; S11 29 | A map whose value is a map or a list (keyexpr to zid to value; a ring per key; a ring per instance) | Now (4a (iii), in the pin); S4 13's table is the SCE session's fixture `linkstate_interest` | S4 13: none (U1 in the pin). S8 59: U2b, in the pin (a map admits a text key). S11 29: U16 (the rings' count and size are run-time values; SCE ADR 0206) |
| S4 3, 7 | A map whose value is a record of several keyed tables (a hat per region) | Waits for SCE (ADR 0108 revision): a record whose field is a map is no map value under D12; written as maps keyed by region and the inner key it fits now | None (U1 in the pin) |
| S4 8 | A fold over a runtime set of holders, each a keyed table | Now as a map by holder whose value is the holder's map (D12); a list of maps stays refused | None (U1 in the pin) |

A row leaves U3 now on U3 alone; the last column names the gaps of section 4
that still hold it. Where one does, what moves now is the decision a row makes,
written as an algorithm the Rust calls, with the row's storage left as it is:
replacing a storage that moves no decision only grows the code. On 2026-12-08:
S8 31 makes no decision to move (its reply QoS and an error's encoding are one
statement each in session-core already); S8 61's delivery order is a derived
order on its keys, and its parking time stamp now takes the session's NTP64
layout instead of a copy of it; S11 15's admission is the algorithm
`instance_value_admission`, which S11 29's rings ask too, and S11 35's the
algorithm `held_sample_cell`. U4, U16,
U3's rest and the walk in key order are requests to SCE: ADR 0205, ADR 0206, a
revision of ADR 0108 and ADR 0207, none in the pin. A row moves when its ADR
lands and the pin moves to it.

## 8. Open points

- U4 rests on the absence of any text that lets an algorithm call a codec. If
  such a call exists, U4's rows move to K.
- S6: whether one algorithm may call another that takes a `bytes` parameter,
  and whether `lookup` accepts a text key for a closed set (row 48), were not
  settled.
- S3 rows 34, 51 and 53, and S6 keyexpr rows, are K only once a bound on the
  text length is declared.
- The classification of the analyzer (`wz-capture` and the crates that follow
  it, `docs/zenoh-logic-as-sce-kinds/crates.md`) is outside this census.
  `wz-tls-record` is classified in S9 although it is the analyzer's.
- S9 reads the chip drivers' protocols (bring-up, PHY negotiation, OA-TC6;
  about 2.4k lines) as K. If a whole chip driver is read as seam, they are S.
- S8 row 37: zenoh-c's FIFO channel is K only if the producer's end of stream
  travels as a queue element; the `queue` kind states no close.
- S12 rows 18-23 (the runtimes' links over a C program's stack) are S as link
  seams; if a link adapter's decisions are protocol, they are K. S12 row 4 is K
  only once the writable counter moves into `app_link.scxml`.
- S11 reads a `.proto` schema handed over at run time as U15 and its wire
  decode (row 26) as part of this census, although a fixed protobuf layout
  would be codec layout. Under section 5.1 a fixed one is codec layout
  (binding 1) and a run-time one is binding 3.

## 9. How much reaches C11 today

Measured on the tree of 2026-11-20 (`main` `d8e96f368`). The SCE sources under
`sources/` number 123:

| Sources | Count | Emitted as C11 by a wz lane |
|---|---|---|
| Codecs (`sources/codecs/`) | 65 | Emitted; Layer B checks the emit exits 0 and writes a file |
| Algorithms (`sources/algorithms/`) | 32 | Emitted, as the codecs |
| Statecharts (`sources/session/` 7, `reassembly_slot`) | 8 | No |
| Buffer pools (`sources/network/*_pool_*`) | 13 | No |
| Links (`sources/links/`) | 2 | No; the Rust form is not generated either (W5) |
| Event schemas (`hello_received_schema`, `fragment_chunk_schema`) | 2 | No |
| Feature manifest (`sources/features/`) | 1 | No |

The emitted C11 is not compiled, linked or run by any lane:
`scripts/verify-codegen.sh` emits it, and its Layer 1 judges that the emit
succeeded. `out/` holds Rust only (117 files). The zenoh-pico preset's C ABI
(`wz-capi-pico` on `wz-capi-coop`) is Rust compiled to a library, and none of
its protocol behaviour runs through a C11 emission. The freestanding gate of
section 5, step 3, is what turns the second column into a claim about a C
build.

### What Layer Bc judges (2026-11-27)

`scripts/c11-lane.sh` (Layer Bc) generates every document under `sources/` as one
C11 set under `deploy/codec_node.yaml`, at the SCE pin `2d736122d0`, compiles
each unit for a Cortex-M4 with no C library and weighs it. A document the
generator refuses is left out of the set, and `deploy/c11/refusals.tsv` states
the words it is refused with. At the SCE pin `66e9b2b9536` (the fix of the alias
defect below) every codec and algorithm unit compiles. The sources number 136:

| Sources | Count | Layer Bc |
|---|---|---|
| Codecs (`sources/codecs/`) | 65 | Each header compiled alone, weighed, its vectors run on the host and, for the codecs, on the Rust emission too. Until `66e9b2b9536` the 39 units that include a codec imported under an alias were refused: SCE called it by the alias |
| Algorithms (`sources/algorithms/`) | 41 | As the codecs |
| Statecharts (`sources/session/` 12, `reassembly_slot`) | 13 | 11 compiled as SCE's gate compiles a machine, its `.c` with D3's flags; each leaves undefined only memory functions and libgcc. `clock_quality` and `session_fsm_unicast` are refused by the generator: they carry feature conditions, C11 generates one variant at a time, and `orchestrate` takes no `--features` |
| Buffer pools (`sources/network/*_pool_*`) | 13 | Each header compiles and calls `__assert_func`: `sce/sample.h` traps with `assert` |
| Links (`sources/links/`) | 2 | Refused by the generator: the codec deployment declares no machine to hold a link (W5) |
| Event schema (`hello_received_schema`) | 1 | Compiled alone and weighed. `fragment_chunk_schema` left `sources/` with `efae340bfb` |
| Feature model (`sources/features/`) | 1 | In the set; a feature model emits no C11 |

No statechart runs on the target yet. SCE's gate runs a machine on QEMU's
`mps2-an386` from a replay scenario, which `sce-codegen scenario-table` turns
into a C table, and no statechart of `sources/` has a scenario.
